//! Documents: images into one PDF, merging and splitting PDFs, PDF text, Markdown/HTML/TXT and
//! text documents laid out as PDF with the system's fonts.
//!
//! Not here: drawing PDF pages as pictures (PDF → PNG). That needs a full PDF renderer
//! (pdfium, MuPDF), which is C/C++, not pure Rust; the app doesn't offer it.

use std::collections::BTreeMap;
use std::fs;
use std::io::Cursor;
use std::path::{Path, PathBuf};

use lopdf::content::{Content, Operation};
use lopdf::{dictionary, Document, Object, ObjectId, Stream};
use pulldown_cmark::{CodeBlockKind, Event, HeadingLevel, Options, Parser, Tag, TagEnd};

use super::data_conv::read_text;
use super::image_conv;
use super::{discard, write_output, OutputPlan};
use crate::models::GlobalConversionOptions;

// ---------------------------------------------------------------------------------------------
// Images → PDF

const A4: (f32, f32) = (595.28, 841.89);
const IMAGE_MARGIN: f32 = 24.0;

/// Every image on its own A4 page (turned to landscape for wide pictures), shrunk to fit,
/// never blown up past its own size at 96 dpi.
pub fn images_to_pdf(
    inputs: &[PathBuf],
    opts: &GlobalConversionOptions,
    plan: &OutputPlan,
    report: &(dyn Fn(u8) + Sync),
) -> Result<PathBuf, String> {
    let mut doc = Document::with_version("1.5");
    let pages_id = doc.new_object_id();
    let mut kids: Vec<Object> = Vec::new();
    for (i, input) in inputs.iter().enumerate() {
        let format = super::normalized_format(input);
        let img = image_conv::load(input, &format, opts, true)
            .map_err(|e| format!("{}: {e}", input.file_name().unwrap_or_default().to_string_lossy()))?;
        let (w, h) = (img.width() as f32, img.height() as f32);
        let jpeg = image_conv::encode_jpeg(&img, opts.quality.max(60))?;
        drop(img);
        let (pw, ph) = if w > h { (A4.1, A4.0) } else { A4 };
        let scale = ((pw - 2.0 * IMAGE_MARGIN) / w)
            .min((ph - 2.0 * IMAGE_MARGIN) / h)
            .min(0.75);
        let (dw, dh) = (w * scale, h * scale);
        let (x, y) = ((pw - dw) / 2.0, (ph - dh) / 2.0);

        let mut image = Stream::new(
            dictionary! {
                "Type" => "XObject",
                "Subtype" => "Image",
                "Width" => w as i64,
                "Height" => h as i64,
                "ColorSpace" => "DeviceRGB",
                "BitsPerComponent" => 8,
                "Filter" => "DCTDecode",
            },
            jpeg,
        );
        image.allows_compression = false;
        let image_id = doc.add_object(image);
        let content = Content {
            operations: vec![
                Operation::new("q", vec![]),
                Operation::new("cm", vec![dw.into(), 0.into(), 0.into(), dh.into(), x.into(), y.into()]),
                Operation::new("Do", vec!["Im0".into()]),
                Operation::new("Q", vec![]),
            ],
        };
        let content_id = doc.add_object(Stream::new(dictionary! {}, content.encode().map_err(|e| e.to_string())?));
        let page_id = doc.add_object(dictionary! {
            "Type" => "Page",
            "Parent" => pages_id,
            "MediaBox" => vec![0.into(), 0.into(), pw.into(), ph.into()],
            "Contents" => content_id,
            "Resources" => dictionary! { "XObject" => dictionary! { "Im0" => image_id } },
        });
        kids.push(page_id.into());
        report((5 + 85 * (i + 1) / inputs.len()) as u8);
    }
    let count = kids.len() as i64;
    doc.objects.insert(
        pages_id,
        Object::Dictionary(dictionary! { "Type" => "Pages", "Kids" => kids, "Count" => count }),
    );
    let catalog_id = doc.add_object(dictionary! { "Type" => "Catalog", "Pages" => pages_id });
    doc.trailer.set("Root", catalog_id);
    save_pdf(&mut doc, plan.reserve("pdf")?)
}

fn save_pdf(doc: &mut Document, out: PathBuf) -> Result<PathBuf, String> {
    let mut buf = Vec::new();
    if let Err(e) = doc.save_to(&mut buf) {
        discard(&out);
        return Err(e.to_string());
    }
    write_output(&out, &buf)?;
    Ok(out)
}

// ---------------------------------------------------------------------------------------------
// Merge, split, text

fn open_pdf(path: &Path) -> Result<Document, String> {
    let name = path.file_name().unwrap_or_default().to_string_lossy().into_owned();
    let mut doc = Document::load(path).map_err(|e| format!("{name}: {e}"))?;
    if doc.is_encrypted() && doc.decrypt("").is_err() {
        return Err(format!("{name}: PDF_PASSWORD"));
    }
    Ok(doc)
}

/// Copies what a page inherits from its parents (resources, page size, rotation) onto the page
/// itself, so it can be moved under another parent.
fn pin_inherited(doc: &mut Document, page_id: ObjectId) {
    const INHERITED: [&[u8]; 4] = [b"Resources", b"MediaBox", b"CropBox", b"Rotate"];
    let mut found: Vec<(&[u8], Object)> = Vec::new();
    let Ok(page) = doc.get_dictionary(page_id) else { return };
    let mut parent = page.get(b"Parent").and_then(Object::as_reference).ok();
    let mut hops = 0;
    while let Some(id) = parent {
        let Ok(node) = doc.get_dictionary(id) else { break };
        for key in INHERITED {
            let on_page = doc.get_dictionary(page_id).map(|p| p.has(key)).unwrap_or(true);
            if !on_page && !found.iter().any(|(k, _)| *k == key) {
                if let Ok(value) = node.get(key) {
                    found.push((key, value.clone()));
                }
            }
        }
        parent = node.get(b"Parent").and_then(Object::as_reference).ok();
        hops += 1;
        if hops > 64 {
            break;
        }
    }
    if let Ok(page) = doc.get_dictionary_mut(page_id) {
        for (key, value) in found {
            page.set(key, value);
        }
    }
}

pub fn merge_pdfs(inputs: &[PathBuf], plan: &OutputPlan, report: &(dyn Fn(u8) + Sync)) -> Result<PathBuf, String> {
    let mut next_id = 1;
    let mut objects: BTreeMap<ObjectId, Object> = BTreeMap::new();
    let mut pages: Vec<ObjectId> = Vec::new();
    for (i, input) in inputs.iter().enumerate() {
        let mut doc = open_pdf(input)?;
        doc.renumber_objects_with(next_id);
        next_id = doc.max_id + 1;
        for (_, page_id) in doc.get_pages() {
            pin_inherited(&mut doc, page_id);
            pages.push(page_id);
        }
        objects.extend(doc.objects);
        report((5 + 70 * (i + 1) / inputs.len()) as u8);
    }

    let mut merged = Document::with_version("1.7");
    merged.objects = objects;
    merged.max_id = next_id;
    let pages_id = merged.new_object_id();
    for page_id in &pages {
        if let Ok(page) = merged.get_dictionary_mut(*page_id) {
            page.set("Parent", pages_id);
        }
    }
    merged.objects.insert(
        pages_id,
        Object::Dictionary(dictionary! {
            "Type" => "Pages",
            "Kids" => pages.iter().map(|id| Object::Reference(*id)).collect::<Vec<_>>(),
            "Count" => pages.len() as i64,
        }),
    );
    let catalog_id = merged.add_object(dictionary! { "Type" => "Catalog", "Pages" => pages_id });
    merged.trailer.set("Root", catalog_id);
    // The old catalogs and page trees are unreachable now.
    merged.prune_objects();
    merged.renumber_objects();
    merged.compress();
    report(90);
    save_pdf(&mut merged, plan.reserve("pdf")?)
}

/// "1-3, 5, 8-" → [[1,2,3],[5],[8..last]]. Empty → one range per page.
pub fn parse_ranges(spec: &str, page_count: u32) -> Result<Vec<Vec<u32>>, String> {
    if page_count == 0 {
        return Err("PDF has no pages".into());
    }
    if spec.trim().is_empty() {
        return Ok((1..=page_count).map(|p| vec![p]).collect());
    }
    let mut out = Vec::new();
    for part in spec.split([',', ';']).map(str::trim).filter(|p| !p.is_empty()) {
        let parse = |s: &str, default: u32| -> Result<u32, String> {
            let s = s.trim();
            if s.is_empty() {
                Ok(default)
            } else {
                s.parse::<u32>().map_err(|_| format!("PDF_RANGE:{part}"))
            }
        };
        let (from, to) = match part.split_once('-') {
            Some((a, b)) => (parse(a, 1)?, parse(b, page_count)?),
            None => {
                let n = parse(part, 1)?;
                (n, n)
            }
        };
        if from == 0 || from > to || to > page_count {
            return Err(format!("PDF_RANGE:{part}"));
        }
        out.push((from..=to).collect());
    }
    Ok(out)
}

fn range_label(range: &[u32]) -> String {
    match (range.first(), range.last()) {
        (Some(a), Some(b)) if a == b => format!("-p{a}"),
        (Some(a), Some(b)) => format!("-p{a}-{b}"),
        _ => String::new(),
    }
}

pub fn split_pdf(
    input: &Path,
    opts: &GlobalConversionOptions,
    plan: &OutputPlan,
    report: &(dyn Fn(u8) + Sync),
) -> Result<Vec<PathBuf>, String> {
    let doc = open_pdf(input)?;
    let count = doc.get_pages().len() as u32;
    let ranges = parse_ranges(&opts.pdf_ranges, count)?;
    let mut written = Vec::new();
    for (i, range) in ranges.iter().enumerate() {
        let mut part = doc.clone();
        let drop: Vec<u32> = (1..=count).filter(|p| !range.contains(p)).collect();
        part.delete_pages(&drop);
        part.prune_objects();
        part.compress();
        let out = match plan.reserve_suffixed(&range_label(range), "pdf") {
            Ok(out) => out,
            Err(e) => {
                written.iter().for_each(|p: &PathBuf| discard(p));
                return Err(e);
            }
        };
        match save_pdf(&mut part, out) {
            Ok(path) => written.push(path),
            Err(e) => {
                written.iter().for_each(|p| discard(p));
                return Err(e);
            }
        }
        report((5 + 90 * (i + 1) / ranges.len()) as u8);
    }
    Ok(written)
}

fn pdf_text(input: &Path) -> Result<String, String> {
    let doc = open_pdf(input)?;
    let pages: Vec<u32> = doc.get_pages().keys().copied().collect();
    let mut text = String::new();
    for page in pages {
        // A page whose fonts can't be read is skipped, not the whole file.
        if let Ok(page_text) = doc.extract_text(&[page]) {
            text.push_str(page_text.trim_end());
            text.push_str("\n\n");
        }
    }
    if text.trim().is_empty() {
        return Err("PDF_NO_TEXT".into());
    }
    Ok(text)
}

// ---------------------------------------------------------------------------------------------
// Markdown, HTML, text

fn markdown_options() -> Options {
    Options::ENABLE_TABLES
        | Options::ENABLE_STRIKETHROUGH
        | Options::ENABLE_TASKLISTS
        | Options::ENABLE_FOOTNOTES
        | Options::ENABLE_HEADING_ATTRIBUTES
}

fn escape_html(text: &str) -> String {
    text.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;")
}

/// A standalone page around converted HTML, readable on its own.
fn html_page(title: &str, body: &str) -> String {
    format!(
        "<!doctype html>\n<html>\n<head>\n<meta charset=\"utf-8\">\n<meta name=\"viewport\" content=\"width=device-width, initial-scale=1\">\n<title>{}</title>\n<style>\nbody{{max-width:46rem;margin:2rem auto;padding:0 1rem;font:16px/1.6 \"Segoe UI\",system-ui,sans-serif;color:#3b1729}}\npre,code{{font-family:Consolas,monospace;background:#fff0f6;border-radius:4px}}\npre{{padding:.8rem;overflow:auto}}\ncode{{padding:.1rem .3rem}}\ntable{{border-collapse:collapse}}\nth,td{{border:1px solid #f7b3cf;padding:.3rem .6rem}}\nblockquote{{border-left:4px solid #f7b3cf;margin-left:0;padding-left:1rem;color:#8a5570}}\nimg{{max-width:100%}}\n</style>\n</head>\n<body>\n{}\n</body>\n</html>\n",
        escape_html(title),
        body
    )
}

pub fn markdown_to_html(markdown: &str, title: &str) -> String {
    let mut body = String::new();
    pulldown_cmark::html::push_html(&mut body, Parser::new_ext(markdown, markdown_options()));
    html_page(title, &body)
}

fn text_to_html(text: &str, title: &str) -> String {
    let body: Vec<String> = text
        .split("\n\n")
        .filter(|p| !p.trim().is_empty())
        .map(|p| format!("<p>{}</p>", escape_html(p.trim()).replace('\n', "<br>\n")))
        .collect();
    html_page(title, &body.join("\n"))
}

fn decode_entity(entity: &str) -> Option<char> {
    Some(match entity {
        "amp" => '&',
        "lt" => '<',
        "gt" => '>',
        "quot" => '"',
        "apos" => '\'',
        "nbsp" => ' ',
        "copy" => '©',
        "reg" => '®',
        "hellip" => '…',
        "mdash" => '—',
        "ndash" => '–',
        "laquo" => '«',
        "raquo" => '»',
        _ => {
            let num = entity.strip_prefix('#')?;
            let code = match num.strip_prefix(['x', 'X']) {
                Some(hex) => u32::from_str_radix(hex, 16).ok()?,
                None => num.parse().ok()?,
            };
            return char::from_u32(code);
        }
    })
}

/// The readable text of an HTML page: scripts and styles dropped, block elements on their own
/// lines, list items bulleted, entities decoded.
pub fn html_to_text(html: &str) -> String {
    let mut out = String::new();
    let mut rest = html;
    let mut skip_until: Option<&str> = None;
    while !rest.is_empty() {
        if let Some(end_tag) = skip_until {
            match rest.to_ascii_lowercase().find(end_tag) {
                Some(pos) => {
                    rest = &rest[pos..];
                    skip_until = None;
                }
                None => break,
            }
        }
        match rest.find(['<', '&']) {
            None => {
                out.push_str(rest);
                break;
            }
            Some(pos) => {
                out.push_str(&rest[..pos]);
                rest = &rest[pos..];
            }
        }
        if rest.starts_with('&') {
            let end = rest.find(';').filter(|e| *e <= 10);
            match end.and_then(|e| decode_entity(&rest[1..e]).map(|c| (e, c))) {
                Some((e, c)) => {
                    out.push(c);
                    rest = &rest[e + 1..];
                }
                None => {
                    out.push('&');
                    rest = &rest[1..];
                }
            }
            continue;
        }
        if rest.starts_with("<!--") {
            rest = rest.find("-->").map(|e| &rest[e + 3..]).unwrap_or("");
            continue;
        }
        let Some(end) = rest.find('>') else {
            break;
        };
        let tag = rest[1..end].trim().to_ascii_lowercase();
        rest = &rest[end + 1..];
        let closing = tag.starts_with('/');
        let name: String = tag
            .trim_start_matches('/')
            .chars()
            .take_while(|c| c.is_ascii_alphanumeric())
            .collect();
        match name.as_str() {
            "script" if !closing => skip_until = Some("</script"),
            "style" if !closing => skip_until = Some("</style"),
            "head" if !closing => skip_until = Some("</head"),
            "br" => out.push('\n'),
            "li" if !closing => out.push_str("\n• "),
            "td" | "th" if closing => out.push('\t'),
            "p" | "div" | "section" | "article" | "header" | "footer" | "h1" | "h2" | "h3" | "h4" | "h5" | "h6"
            | "ul" | "ol" | "tr" | "table" | "blockquote" | "pre" | "hr" => out.push_str("\n\n"),
            _ => {}
        }
    }
    // Collapse runs of spaces and blank lines left by the markup.
    let mut text = String::new();
    let mut blank = 0;
    for line in out.lines() {
        let line = line.split_whitespace().collect::<Vec<_>>().join(" ");
        if line.is_empty() {
            blank += 1;
            continue;
        }
        if !text.is_empty() {
            text.push_str(if blank > 0 { "\n\n" } else { "\n" });
        }
        blank = 0;
        text.push_str(&line);
    }
    text.push('\n');
    text
}

// ---------------------------------------------------------------------------------------------
// Laying text out on PDF pages

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum FontKind {
    Regular,
    Bold,
    Italic,
    Mono,
}

#[derive(Clone, Debug)]
pub struct Run {
    pub text: String,
    pub font: FontKind,
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum BlockKind {
    Heading(u8),
    Paragraph,
    Code,
    Rule,
}

#[derive(Clone, Debug)]
pub struct Block {
    pub kind: BlockKind,
    /// Left indent in points (lists, quotes).
    pub indent: f32,
    pub runs: Vec<Run>,
}

impl Block {
    fn new(kind: BlockKind, indent: f32) -> Self {
        Self { kind, indent, runs: vec![] }
    }

    fn push(&mut self, text: &str, font: FontKind) {
        if let Some(last) = self.runs.last_mut() {
            if last.font == font {
                last.text.push_str(text);
                return;
            }
        }
        self.runs.push(Run { text: text.to_string(), font });
    }

    fn is_empty(&self) -> bool {
        self.runs.iter().all(|r| r.text.trim().is_empty())
    }
}

/// Markdown as blocks of styled text.
pub fn markdown_blocks(markdown: &str) -> Vec<Block> {
    let mut blocks = Vec::new();
    let mut current: Option<Block> = None;
    let mut lists: Vec<Option<u64>> = Vec::new();
    let mut quote = 0usize;
    let (mut bold, mut italic) = (0, 0);
    let mut in_code = false;
    let indent = |lists: &Vec<Option<u64>>, quote: usize| 18.0 * lists.len() as f32 + 14.0 * quote as f32;
    let font = |bold: i32, italic: i32| {
        if bold > 0 {
            FontKind::Bold
        } else if italic > 0 {
            FontKind::Italic
        } else {
            FontKind::Regular
        }
    };
    let flush = |current: &mut Option<Block>, blocks: &mut Vec<Block>| {
        if let Some(block) = current.take() {
            if !block.is_empty() || block.kind == BlockKind::Rule {
                blocks.push(block);
            }
        }
    };

    for event in Parser::new_ext(markdown, markdown_options()) {
        match event {
            Event::Start(Tag::Heading { level, .. }) => {
                flush(&mut current, &mut blocks);
                let n = match level {
                    HeadingLevel::H1 => 1,
                    HeadingLevel::H2 => 2,
                    HeadingLevel::H3 => 3,
                    HeadingLevel::H4 => 4,
                    HeadingLevel::H5 => 5,
                    HeadingLevel::H6 => 6,
                };
                current = Some(Block::new(BlockKind::Heading(n), 0.0));
            }
            Event::Start(Tag::Paragraph) => {
                // A loose list item's first paragraph continues the bullet's block.
                if current.as_ref().is_some_and(|b| b.is_empty() && b.kind == BlockKind::Paragraph) {
                    continue;
                }
                flush(&mut current, &mut blocks);
                current = Some(Block::new(BlockKind::Paragraph, indent(&lists, quote)));
            }
            Event::Start(Tag::List(start)) => {
                flush(&mut current, &mut blocks);
                lists.push(start);
            }
            Event::End(TagEnd::List(_)) => {
                flush(&mut current, &mut blocks);
                lists.pop();
            }
            Event::Start(Tag::Item) => {
                flush(&mut current, &mut blocks);
                let marker = match lists.last_mut() {
                    Some(Some(n)) => {
                        let m = format!("{n}. ");
                        *n += 1;
                        m
                    }
                    _ => "• ".into(),
                };
                let mut block = Block::new(BlockKind::Paragraph, indent(&lists, quote) - 12.0);
                block.push(&marker, FontKind::Regular);
                current = Some(block);
            }
            Event::Start(Tag::BlockQuote(_)) => {
                flush(&mut current, &mut blocks);
                quote += 1;
            }
            Event::End(TagEnd::BlockQuote(_)) => {
                flush(&mut current, &mut blocks);
                quote = quote.saturating_sub(1);
            }
            Event::Start(Tag::CodeBlock(kind)) => {
                flush(&mut current, &mut blocks);
                let _ = matches!(kind, CodeBlockKind::Fenced(_));
                in_code = true;
                current = Some(Block::new(BlockKind::Code, indent(&lists, quote) + 8.0));
            }
            Event::End(TagEnd::CodeBlock) => {
                in_code = false;
                flush(&mut current, &mut blocks);
            }
            Event::Start(Tag::TableRow) | Event::Start(Tag::TableHead) => {
                flush(&mut current, &mut blocks);
                current = Some(Block::new(BlockKind::Paragraph, indent(&lists, quote)));
            }
            Event::End(TagEnd::TableCell) => {
                if let Some(block) = current.as_mut() {
                    block.push("   ", FontKind::Regular);
                }
            }
            Event::End(TagEnd::Heading(_))
            | Event::End(TagEnd::Paragraph)
            | Event::End(TagEnd::Item)
            | Event::End(TagEnd::TableRow)
            | Event::End(TagEnd::TableHead) => flush(&mut current, &mut blocks),
            Event::Start(Tag::Strong) => bold += 1,
            Event::End(TagEnd::Strong) => bold -= 1,
            Event::Start(Tag::Emphasis) => italic += 1,
            Event::End(TagEnd::Emphasis) => italic -= 1,
            Event::Rule => {
                flush(&mut current, &mut blocks);
                blocks.push(Block::new(BlockKind::Rule, 0.0));
            }
            Event::Text(text) => {
                let block = current.get_or_insert_with(|| Block::new(BlockKind::Paragraph, indent(&lists, quote)));
                let kind = if in_code { FontKind::Mono } else { font(bold, italic) };
                block.push(&text, kind);
            }
            Event::Code(text) => {
                let block = current.get_or_insert_with(|| Block::new(BlockKind::Paragraph, indent(&lists, quote)));
                block.push(&text, FontKind::Mono);
            }
            Event::SoftBreak => {
                if let Some(block) = current.as_mut() {
                    block.push(" ", font(bold, italic));
                }
            }
            Event::HardBreak => {
                if let Some(block) = current.as_mut() {
                    block.push("\n", font(bold, italic));
                }
            }
            Event::TaskListMarker(done) => {
                if let Some(block) = current.as_mut() {
                    block.push(if done { "[x] " } else { "[ ] " }, FontKind::Regular);
                }
            }
            _ => {}
        }
    }
    flush(&mut current, &mut blocks);
    blocks
}

/// Plain text as paragraphs; single line breaks are kept.
pub fn text_blocks(text: &str) -> Vec<Block> {
    text.replace("\r\n", "\n")
        .split("\n\n")
        .filter(|p| !p.trim().is_empty())
        .map(|p| {
            let mut block = Block::new(BlockKind::Paragraph, 0.0);
            block.push(p.trim_matches('\n'), FontKind::Regular);
            block
        })
        .collect()
}

struct LoadedFont {
    data: Vec<u8>,
}

impl LoadedFont {
    fn face(&self) -> Option<ttf_parser::Face<'_>> {
        ttf_parser::Face::parse(&self.data, 0).ok()
    }
}

/// Windows' own fonts, read from disk: nothing is downloaded or bundled.
fn system_font(kind: FontKind) -> Option<LoadedFont> {
    let dir = PathBuf::from(std::env::var("WINDIR").unwrap_or_else(|_| "C:\\Windows".into())).join("Fonts");
    let names: &[&str] = match kind {
        FontKind::Regular => &["segoeui.ttf", "arial.ttf", "calibri.ttf"],
        FontKind::Bold => &["segoeuib.ttf", "arialbd.ttf", "calibrib.ttf"],
        FontKind::Italic => &["segoeuii.ttf", "ariali.ttf", "calibrii.ttf"],
        FontKind::Mono => &["consola.ttf", "cour.ttf"],
    };
    names
        .iter()
        .find_map(|name| fs::read(dir.join(name)).ok())
        .map(|data| LoadedFont { data })
}

const MM_PER_PT: f32 = 25.4 / 72.0;

struct Metrics<'a> {
    faces: [Option<ttf_parser::Face<'a>>; 4],
}

impl Metrics<'_> {
    fn width(&self, kind: FontKind, text: &str, size: f32) -> f32 {
        let Some(face) = self.faces[kind as usize].as_ref().or(self.faces[0].as_ref()) else {
            return text.chars().count() as f32 * size * 0.5;
        };
        let units = face.units_per_em() as f32;
        text.chars()
            .map(|c| {
                face.glyph_index(c)
                    .and_then(|g| face.glyph_hor_advance(g))
                    .map(|a| a as f32)
                    .unwrap_or(units * 0.5)
            })
            .sum::<f32>()
            / units
            * size
    }
}

/// One positioned piece of a line.
struct Piece {
    text: String,
    font: FontKind,
    x: f32,
}

/// Breaks a block's runs into lines no wider than `width`.
fn wrap(block: &Block, size: f32, width: f32, metrics: &Metrics) -> Vec<Vec<Piece>> {
    let mut lines: Vec<Vec<Piece>> = vec![vec![]];
    let mut x = 0.0f32;
    let place = |text: &str, font: FontKind, lines: &mut Vec<Vec<Piece>>, x: &mut f32| {
        let line = lines.last_mut().expect("at least one line");
        match line.last_mut() {
            Some(last) if last.font == font => last.text.push_str(text),
            _ => line.push(Piece { text: text.to_string(), font, x: *x }),
        }
        *x += metrics.width(font, text, size);
    };
    for run in &block.runs {
        // Words with the space before them, and line breaks on their own.
        let mut tokens: Vec<&str> = Vec::new();
        let mut start = 0;
        let text = run.text.as_str();
        for (i, c) in text.char_indices() {
            if c == '\n' {
                if start < i {
                    tokens.push(&text[start..i]);
                }
                tokens.push("\n");
                start = i + 1;
            } else if c == ' ' && i > start && !text[start..i].ends_with(' ') {
                tokens.push(&text[start..i]);
                start = i;
            }
        }
        if start < text.len() {
            tokens.push(&text[start..]);
        }
        for token in tokens {
            if token == "\n" {
                lines.push(vec![]);
                x = 0.0;
                continue;
            }
            let w = metrics.width(run.font, token, size);
            if x + w <= width || x == 0.0 && w <= width {
                place(token, run.font, &mut lines, &mut x);
                continue;
            }
            let word = token.trim_start();
            let ww = metrics.width(run.font, word, size);
            if ww <= width {
                lines.push(vec![]);
                x = 0.0;
                place(word, run.font, &mut lines, &mut x);
                continue;
            }
            // Longer than a whole line: cut it by characters.
            for c in word.chars() {
                let mut buf = [0u8; 4];
                let s = c.encode_utf8(&mut buf);
                if x + metrics.width(run.font, s, size) > width && x > 0.0 {
                    lines.push(vec![]);
                    x = 0.0;
                }
                place(s, run.font, &mut lines, &mut x);
            }
        }
    }
    lines
}

/// Lays the blocks out on A4 pages with Windows' fonts and returns the PDF.
pub fn blocks_to_pdf(blocks: &[Block], title: &str) -> Result<Vec<u8>, String> {
    use printpdf::{Color, Line, Mm, PdfDocument, Point, Rgb};

    let regular = system_font(FontKind::Regular).ok_or("NO_SYSTEM_FONT")?;
    let loaded = [
        Some(regular),
        system_font(FontKind::Bold),
        system_font(FontKind::Italic),
        system_font(FontKind::Mono),
    ];
    let metrics = Metrics {
        faces: [
            loaded[0].as_ref().and_then(LoadedFont::face),
            loaded[1].as_ref().and_then(LoadedFont::face),
            loaded[2].as_ref().and_then(LoadedFont::face),
            loaded[3].as_ref().and_then(LoadedFont::face),
        ],
    };

    let (page_w, page_h) = (A4.0, A4.1);
    let margin = 56.0f32;
    // printpdf writes the title's bytes as they are, which readers show as Latin-1.
    let title = if title.is_ascii() { title } else { "Catail Convert" };
    let (doc, first_page, first_layer) = PdfDocument::new(title, Mm(210.0), Mm(297.0), "text");
    let mut fonts = Vec::new();
    for font in &loaded {
        let data = font.as_ref().or(loaded[0].as_ref()).map(|f| f.data.as_slice()).unwrap_or_default();
        fonts.push(doc.add_external_font(Cursor::new(data)).map_err(|e| e.to_string())?);
    }
    let mut layer = doc.get_page(first_page).get_layer(first_layer);
    let mut y = page_h - margin;
    let ink = Color::Rgb(Rgb::new(0.23, 0.09, 0.16, None));
    let soft = Color::Rgb(Rgb::new(0.97, 0.70, 0.81, None));
    layer.set_fill_color(ink.clone());

    for block in blocks {
        let (size, before, font_override) = match block.kind {
            BlockKind::Heading(1) => (22.0, 14.0, Some(FontKind::Bold)),
            BlockKind::Heading(2) => (17.0, 12.0, Some(FontKind::Bold)),
            BlockKind::Heading(3) => (14.0, 10.0, Some(FontKind::Bold)),
            BlockKind::Heading(_) => (12.0, 8.0, Some(FontKind::Bold)),
            BlockKind::Code => (9.5, 6.0, Some(FontKind::Mono)),
            BlockKind::Paragraph | BlockKind::Rule => (11.0, 6.0, None),
        };
        let line_height = size * 1.42;
        y -= before;
        if block.kind == BlockKind::Rule {
            if y - 8.0 < margin {
                let (p, l) = doc.add_page(Mm(210.0), Mm(297.0), "text");
                layer = doc.get_page(p).get_layer(l);
                layer.set_fill_color(ink.clone());
                y = page_h - margin;
            }
            layer.set_outline_color(soft.clone());
            layer.set_outline_thickness(0.8);
            layer.add_line(Line {
                points: vec![
                    (Point::new(Mm(margin * MM_PER_PT), Mm((y - 4.0) * MM_PER_PT)), false),
                    (Point::new(Mm((page_w - margin) * MM_PER_PT), Mm((y - 4.0) * MM_PER_PT)), false),
                ],
                is_closed: false,
            });
            y -= 10.0;
            continue;
        }
        let mut styled = block.clone();
        if let Some(kind) = font_override {
            for run in &mut styled.runs {
                if !(kind == FontKind::Bold && run.font == FontKind::Mono) {
                    run.font = kind;
                }
            }
        }
        let left = margin + block.indent.max(0.0);
        let width = page_w - margin - left;
        for line in wrap(&styled, size, width, &metrics) {
            if y - line_height < margin {
                let (p, l) = doc.add_page(Mm(210.0), Mm(297.0), "text");
                layer = doc.get_page(p).get_layer(l);
                layer.set_fill_color(ink.clone());
                y = page_h - margin;
            }
            y -= line_height;
            for piece in line {
                if piece.text.trim().is_empty() {
                    continue;
                }
                layer.use_text(
                    piece.text.as_str(),
                    size,
                    Mm((left + piece.x) * MM_PER_PT),
                    Mm((y + size * 0.3) * MM_PER_PT),
                    &fonts[piece.font as usize],
                );
            }
        }
    }
    doc.save_to_bytes().map_err(|e| e.to_string())
}

// ---------------------------------------------------------------------------------------------

pub fn convert(
    input: &Path,
    format: &str,
    target: &str,
    opts: &GlobalConversionOptions,
    plan: &OutputPlan,
    report: &(dyn Fn(u8) + Sync),
) -> Result<Vec<PathBuf>, String> {
    if format == "pdf" {
        return match target {
            "pdf-split" => split_pdf(input, opts, plan, report),
            "txt" => {
                let text = pdf_text(input)?;
                let out = plan.reserve("txt")?;
                write_output(&out, text.as_bytes())?;
                Ok(vec![out])
            }
            other => Err(format!("pdf → {other}: unsupported")),
        };
    }
    let source = read_text(input)?;
    report(30);
    let title = plan.stem.clone();
    let bytes: Vec<u8> = match (format, target) {
        ("md", "html") => markdown_to_html(&source, &title).into_bytes(),
        ("md", "pdf") => blocks_to_pdf(&markdown_blocks(&source), &title)?,
        ("md", "txt") => {
            // Markdown's text without its marks.
            let blocks = markdown_blocks(&source);
            let mut text = String::new();
            for block in blocks {
                let line: String = block.runs.iter().map(|r| r.text.as_str()).collect();
                text.push_str(&line);
                text.push_str("\n\n");
            }
            text.into_bytes()
        }
        ("txt", "html") => text_to_html(&source, &title).into_bytes(),
        ("txt", "pdf") => blocks_to_pdf(&text_blocks(&source), &title)?,
        ("html", "txt") => html_to_text(&source).into_bytes(),
        ("html", "pdf") => blocks_to_pdf(&text_blocks(&html_to_text(&source)), &title)?,
        (from, to) => return Err(format!("{from} → {to}: unsupported")),
    };
    report(90);
    let out = plan.reserve(super::target_extension(target))?;
    write_output(&out, &bytes)?;
    Ok(vec![out])
}

#[cfg(test)]
mod tests {
    use super::*;

    fn plan(dir: &Path, stem: &str) -> OutputPlan {
        OutputPlan {
            dir: dir.to_path_buf(),
            stem: stem.into(),
        }
    }

    fn png(dir: &Path, name: &str, w: u32, h: u32) -> PathBuf {
        let path = dir.join(name);
        image::RgbImage::from_pixel(w, h, image::Rgb([247, 179, 207])).save(&path).unwrap();
        path
    }

    #[test]
    fn images_merge_split_roundtrip() {
        let dir = tempfile::tempdir().unwrap();
        let inputs = [png(dir.path(), "a.png", 40, 30), png(dir.path(), "b.png", 30, 40), png(dir.path(), "c.png", 50, 50)];
        let opts = GlobalConversionOptions::default();
        let one = images_to_pdf(&inputs[..2], &opts, &plan(dir.path(), "one"), &|_| {}).unwrap();
        let two = images_to_pdf(&inputs[2..], &opts, &plan(dir.path(), "two"), &|_| {}).unwrap();
        assert_eq!(Document::load(&one).unwrap().get_pages().len(), 2);

        let merged = merge_pdfs(&[one, two], &plan(dir.path(), "merged"), &|_| {}).unwrap();
        assert_eq!(Document::load(&merged).unwrap().get_pages().len(), 3);

        let opts = GlobalConversionOptions {
            pdf_ranges: "1-2, 3".into(),
            ..Default::default()
        };
        let parts = split_pdf(&merged, &opts, &plan(dir.path(), "merged"), &|_| {}).unwrap();
        assert_eq!(parts.len(), 2);
        assert_eq!(Document::load(&parts[0]).unwrap().get_pages().len(), 2);
        assert_eq!(Document::load(&parts[1]).unwrap().get_pages().len(), 1);
        assert!(parts[0].ends_with("merged-p1-2.pdf"));
    }

    #[test]
    fn parses_page_ranges() {
        assert_eq!(parse_ranges("", 3).unwrap(), vec![vec![1], vec![2], vec![3]]);
        assert_eq!(parse_ranges("2-, 1", 3).unwrap(), vec![vec![2, 3], vec![1]]);
        assert!(parse_ranges("4", 3).is_err());
        assert!(parse_ranges("3-1", 3).is_err());
        assert!(parse_ranges("x", 3).is_err());
    }

    #[test]
    fn html_becomes_text() {
        let text = html_to_text("<html><head><title>x</title><style>p{}</style></head><body><h1>Başlık</h1><p>Kedi &amp; kutu&nbsp;&#x1F431;</p><ul><li>bir</li><li>iki</li></ul><script>alert(1)</script></body></html>");
        assert_eq!(text, "Başlık\n\nKedi & kutu 🐱\n\n• bir\n• iki\n");
    }

    #[test]
    fn markdown_blocks_keep_structure() {
        let blocks = markdown_blocks("# Title\n\nSome **bold** and `code`.\n\n- one\n- two\n\n---\n\n```\nfn x() {}\n```\n");
        assert_eq!(blocks[0].kind, BlockKind::Heading(1));
        assert!(blocks[1].runs.iter().any(|r| r.font == FontKind::Bold && r.text == "bold"));
        assert!(blocks[1].runs.iter().any(|r| r.font == FontKind::Mono && r.text == "code"));
        assert!(blocks[2].runs[0].text.starts_with("• "));
        assert!(blocks.iter().any(|b| b.kind == BlockKind::Rule));
        assert!(blocks.iter().any(|b| b.kind == BlockKind::Code));
    }

    #[test]
    fn markdown_becomes_html_and_pdf() {
        let dir = tempfile::tempdir().unwrap();
        let md = dir.path().join("notes.md");
        let long = "Çok uzun bir satır, ğüşıöç İĞŞ. ".repeat(80);
        fs::write(&md, format!("# Kedi notları\n\n{long}\n\n## İkinci\n\n- madde\n")).unwrap();
        let opts = GlobalConversionOptions::default();
        let html = convert(&md, "md", "html", &opts, &plan(dir.path(), "notes"), &|_| {}).unwrap();
        let html = fs::read_to_string(&html[0]).unwrap();
        assert!(html.contains("<h1>Kedi notları</h1>"));
        let pdf = convert(&md, "md", "pdf", &opts, &plan(dir.path(), "notes"), &|_| {}).unwrap();
        let doc = Document::load(&pdf[0]).unwrap();
        assert!(!doc.get_pages().is_empty());
        // Subset fonts keep the file small.
        assert!(fs::metadata(&pdf[0]).unwrap().len() < 400_000, "{}", fs::metadata(&pdf[0]).unwrap().len());
    }

    #[test]
    fn broken_pdf_is_an_error() {
        let dir = tempfile::tempdir().unwrap();
        let bad = dir.path().join("bad.pdf");
        fs::write(&bad, b"%PDF-1.4 nonsense").unwrap();
        assert!(split_pdf(&bad, &GlobalConversionOptions::default(), &plan(dir.path(), "bad"), &|_| {}).is_err());
        assert!(merge_pdfs(&[bad.clone(), bad], &plan(dir.path(), "m"), &|_| {}).is_err());
    }
}
