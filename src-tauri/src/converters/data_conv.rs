//! JSON, CSV, YAML, TOML and XML into each other, and into Markdown tables. Everything goes
//! through `serde_json::Value`. Input in any common encoding is read; output is always UTF-8.

use std::fs;
use std::path::{Path, PathBuf};

use quick_xml::events::{BytesDecl, BytesEnd, BytesStart, BytesText, Event};
use serde_json::{Map, Value};

use super::{write_output, OutputPlan};
use crate::models::GlobalConversionOptions;

/// Reads a text file as UTF-8 whatever it was saved in: UTF-8 (with or without BOM), UTF-16
/// with BOM, or the Windows Turkish/Western code page as the last guess.
pub fn read_text(path: &Path) -> Result<String, String> {
    let bytes = fs::read(path).map_err(|e| e.to_string())?;
    Ok(decode_text(&bytes))
}

pub fn decode_text(bytes: &[u8]) -> String {
    if let Some((encoding, bom)) = encoding_rs::Encoding::for_bom(bytes) {
        return encoding.decode_without_bom_handling(&bytes[bom..]).0.into_owned();
    }
    match std::str::from_utf8(bytes) {
        Ok(text) => text.to_string(),
        Err(_) => encoding_rs::WINDOWS_1254.decode_without_bom_handling(bytes).0.into_owned(),
    }
}

// ---------------------------------------------------------------------------------------------
// Reading

fn delimiter_byte(choice: &str, sample: &str) -> u8 {
    match choice {
        "," => b',',
        ";" => b';',
        "\\t" | "\t" | "tab" => b'\t',
        "|" => b'|',
        _ => {
            // Auto: whichever of , ; tab | appears most in the first line.
            let first = sample.lines().next().unwrap_or("");
            (*b",;\t|")
                .into_iter()
                .max_by_key(|d| first.bytes().filter(|b| b == d).count())
                .filter(|d| first.bytes().any(|b| b == *d))
                .unwrap_or(b',')
        }
    }
}

/// A CSV cell as JSON: numbers and true/false become themselves, the rest stays text. "007"
/// and "1e5" stay text, so IDs and codes survive a round trip.
fn csv_cell(cell: &str) -> Value {
    let t = cell.trim();
    if t == "true" || t == "false" {
        return Value::Bool(t == "true");
    }
    let digits = t.trim_start_matches('-');
    let numeric = !digits.is_empty() && digits.chars().all(|c| c.is_ascii_digit() || c == '.');
    let leading_zero = digits.len() > 1 && digits.starts_with('0') && !digits.starts_with("0.");
    // "3.10" would come back as 3.1.
    let trailing_zero = digits.contains('.') && digits.ends_with('0');
    if numeric && !leading_zero && !trailing_zero {
        if let Ok(n) = t.parse::<i64>() {
            return Value::from(n);
        }
        if let Ok(f) = t.parse::<f64>() {
            if let Some(n) = serde_json::Number::from_f64(f) {
                return Value::Number(n);
            }
        }
    }
    Value::String(cell.to_string())
}

fn parse_csv(text: &str, delimiter: &str) -> Result<Value, String> {
    let mut reader = csv::ReaderBuilder::new()
        .delimiter(delimiter_byte(delimiter, text))
        .flexible(true)
        .from_reader(text.as_bytes());
    let headers: Vec<String> = reader
        .headers()
        .map_err(|e| format!("CSV: {e}"))?
        .iter()
        .enumerate()
        .map(|(i, h)| if h.trim().is_empty() { format!("column{}", i + 1) } else { h.to_string() })
        .collect();
    let mut rows = Vec::new();
    for record in reader.records() {
        let record = record.map_err(|e| format!("CSV: {e}"))?;
        let mut row = Map::new();
        for (i, cell) in record.iter().enumerate() {
            let key = headers.get(i).cloned().unwrap_or_else(|| format!("column{}", i + 1));
            row.insert(key, csv_cell(cell));
        }
        rows.push(Value::Object(row));
    }
    Ok(Value::Array(rows))
}

fn toml_to_json(value: toml::Value) -> Value {
    match value {
        toml::Value::String(s) => Value::String(s),
        toml::Value::Integer(i) => Value::from(i),
        toml::Value::Float(f) => serde_json::Number::from_f64(f).map(Value::Number).unwrap_or(Value::Null),
        toml::Value::Boolean(b) => Value::Bool(b),
        toml::Value::Datetime(d) => Value::String(d.to_string()),
        toml::Value::Array(a) => Value::Array(a.into_iter().map(toml_to_json).collect()),
        toml::Value::Table(t) => Value::Object(t.into_iter().map(|(k, v)| (k, toml_to_json(v))).collect()),
    }
}

/// Adds `value` under `key`, turning a repeated key into an array.
fn insert_child(map: &mut Map<String, Value>, key: String, value: Value) {
    match map.get_mut(&key) {
        Some(Value::Array(items)) => items.push(value),
        Some(existing) => {
            let first = existing.take();
            *existing = Value::Array(vec![first, value]);
        }
        None => {
            map.insert(key, value);
        }
    }
}

/// XML as JSON: attributes become "@name", text next to child elements "#text", repeated
/// children arrays, and an element with only text becomes that text.
fn parse_xml(text: &str) -> Result<Value, String> {
    // Not trimmed piece by piece: "a &amp; b" arrives in three pieces and keeps its spaces.
    let mut reader = quick_xml::Reader::from_str(text);
    // (name, attributes and children, text)
    let mut stack: Vec<(String, Map<String, Value>, String)> = vec![("#document".into(), Map::new(), String::new())];
    let err = |e: &dyn std::fmt::Display, reader: &quick_xml::Reader<&[u8]>| format!("XML ({}): {e}", reader.buffer_position());
    let open = |e: &BytesStart, reader: &quick_xml::Reader<&[u8]>| -> Result<(String, Map<String, Value>), String> {
        let name = String::from_utf8_lossy(e.name().as_ref()).into_owned();
        let mut attrs = Map::new();
        for attr in e.attributes() {
            let attr = attr.map_err(|x| err(&x, reader))?;
            let key = format!("@{}", String::from_utf8_lossy(attr.key.as_ref()));
            let value = attr.unescape_value().map_err(|x| err(&x, reader))?.into_owned();
            attrs.insert(key, Value::String(value));
        }
        Ok((name, attrs))
    };
    let close = |stack: &mut Vec<(String, Map<String, Value>, String)>| {
        let (name, mut map, text) = stack.pop().expect("element on the stack");
        let text = text.trim().to_string();
        let value = if map.is_empty() {
            Value::String(text)
        } else {
            if !text.is_empty() {
                map.insert("#text".into(), Value::String(text));
            }
            Value::Object(map)
        };
        if let Some(parent) = stack.last_mut() {
            insert_child(&mut parent.1, name, value);
        }
    };
    loop {
        match reader.read_event() {
            Ok(Event::Start(e)) => {
                let (name, attrs) = open(&e, &reader)?;
                stack.push((name, attrs, String::new()));
            }
            Ok(Event::Empty(e)) => {
                let (name, attrs) = open(&e, &reader)?;
                stack.push((name, attrs, String::new()));
                close(&mut stack);
            }
            Ok(Event::End(_)) => {
                if stack.len() < 2 {
                    return Err("XML: unexpected closing tag".into());
                }
                close(&mut stack);
            }
            Ok(Event::Text(t)) => {
                let text = t.decode().map_err(|e| err(&e, &reader))?;
                let text = quick_xml::escape::unescape(&text).map_err(|e| err(&e, &reader))?;
                if let Some(top) = stack.last_mut() {
                    top.2.push_str(&text);
                }
            }
            Ok(Event::GeneralRef(r)) => {
                let name = r.decode().map_err(|e| err(&e, &reader))?;
                let text = quick_xml::escape::unescape(&format!("&{name};")).map_err(|e| err(&e, &reader))?.into_owned();
                if let Some(top) = stack.last_mut() {
                    top.2.push_str(&text);
                }
            }
            Ok(Event::CData(t)) => {
                if let Some(top) = stack.last_mut() {
                    top.2.push_str(&String::from_utf8_lossy(&t));
                }
            }
            Ok(Event::Eof) => break,
            Ok(_) => {}
            Err(e) => return Err(err(&e, &reader)),
        }
    }
    if stack.len() != 1 {
        return Err("XML: unclosed element".into());
    }
    let (_, root, _) = stack.pop().expect("document");
    if root.is_empty() {
        return Err("XML: no root element".into());
    }
    Ok(Value::Object(root))
}

pub fn parse(text: &str, format: &str, opts: &GlobalConversionOptions) -> Result<Value, String> {
    match format {
        "json" => serde_json::from_str(text).map_err(|e| format!("JSON: {e}")),
        "yaml" => serde_yaml::from_str(text).map_err(|e| format!("YAML: {e}")),
        "toml" => toml::from_str::<toml::Table>(text)
            .map(|t| toml_to_json(toml::Value::Table(t)))
            .map_err(|e| format!("TOML: {e}")),
        "csv" => parse_csv(text, &opts.csv_delimiter),
        "xml" => parse_xml(text),
        other => Err(format!("{other}: not a data format")),
    }
}

// ---------------------------------------------------------------------------------------------
// Writing

/// The records a table is made of: an array, or the only array inside an object.
fn records(value: &Value) -> Option<&Vec<Value>> {
    match value {
        Value::Array(items) => Some(items),
        Value::Object(map) => {
            let arrays: Vec<&Vec<Value>> = map.values().filter_map(Value::as_array).collect();
            if map.len() == 1 && arrays.len() == 1 {
                Some(arrays[0])
            } else {
                None
            }
        }
        _ => None,
    }
}

/// Nested objects as dotted columns: {"a":{"b":1}} → "a.b" = 1.
fn flatten_into(prefix: &str, value: &Value, out: &mut Vec<(String, String)>) {
    match value {
        Value::Object(map) if !map.is_empty() => {
            for (k, v) in map {
                let key = if prefix.is_empty() { k.clone() } else { format!("{prefix}.{k}") };
                flatten_into(&key, v, out);
            }
        }
        Value::String(s) => out.push((prefix.to_string(), s.clone())),
        Value::Null => out.push((prefix.to_string(), String::new())),
        Value::Array(_) | Value::Object(_) => out.push((prefix.to_string(), value.to_string())),
        other => out.push((prefix.to_string(), other.to_string())),
    }
}

/// Rows of (column, text) and the columns in first-seen order.
fn table(value: &Value) -> (Vec<String>, Vec<Vec<(String, String)>>) {
    let rows: Vec<Vec<(String, String)>> = match records(value) {
        Some(items) => items
            .iter()
            .map(|item| {
                let mut cells = Vec::new();
                match item {
                    Value::Object(_) => flatten_into("", item, &mut cells),
                    other => flatten_into("value", other, &mut cells),
                }
                cells
            })
            .collect(),
        None => {
            let mut cells = Vec::new();
            flatten_into(if value.is_object() { "" } else { "value" }, value, &mut cells);
            vec![cells]
        }
    };
    let mut columns: Vec<String> = Vec::new();
    for row in &rows {
        for (key, _) in row {
            if !columns.contains(key) {
                columns.push(key.clone());
            }
        }
    }
    (columns, rows)
}

fn cell<'a>(row: &'a [(String, String)], column: &str) -> &'a str {
    row.iter().find(|(k, _)| k == column).map(|(_, v)| v.as_str()).unwrap_or("")
}

fn to_csv(value: &Value, delimiter: &str) -> Result<Vec<u8>, String> {
    let (columns, rows) = table(value);
    let delim = match delimiter_byte(delimiter, ",") {
        b'|' => b',',
        d => d,
    };
    // A BOM so Excel opens Turkish characters right; still UTF-8.
    let mut out = vec![0xEF, 0xBB, 0xBF];
    {
        let mut writer = csv::WriterBuilder::new().delimiter(delim).from_writer(&mut out);
        writer.write_record(&columns).map_err(|e| e.to_string())?;
        for row in &rows {
            writer
                .write_record(columns.iter().map(|c| cell(row, c)))
                .map_err(|e| e.to_string())?;
        }
        writer.flush().map_err(|e| e.to_string())?;
    }
    Ok(out)
}

fn to_markdown_table(value: &Value) -> String {
    let (columns, rows) = table(value);
    let esc = |s: &str| s.replace('|', "\\|").replace('\n', "<br>");
    let mut out = String::new();
    out.push_str(&format!("| {} |\n", columns.iter().map(|c| esc(c)).collect::<Vec<_>>().join(" | ")));
    out.push_str(&format!("|{}|\n", columns.iter().map(|_| " --- ").collect::<Vec<_>>().join("|")));
    for row in &rows {
        out.push_str(&format!(
            "| {} |\n",
            columns.iter().map(|c| esc(cell(row, c))).collect::<Vec<_>>().join(" | ")
        ));
    }
    out
}

/// TOML has no null and needs a table on top.
fn tomlable(value: &Value) -> Value {
    fn strip_nulls(value: &Value) -> Value {
        match value {
            Value::Object(map) => Value::Object(
                map.iter()
                    .filter(|(_, v)| !v.is_null())
                    .map(|(k, v)| (k.clone(), strip_nulls(v)))
                    .collect(),
            ),
            Value::Array(items) => Value::Array(items.iter().filter(|v| !v.is_null()).map(strip_nulls).collect()),
            other => other.clone(),
        }
    }
    match strip_nulls(value) {
        Value::Object(map) => Value::Object(map),
        other => {
            let mut map = Map::new();
            map.insert(if other.is_array() { "items" } else { "value" }.into(), other);
            Value::Object(map)
        }
    }
}

/// A valid XML name from any key.
fn xml_name(key: &str) -> String {
    let mut name: String = key
        .chars()
        .map(|c| if c.is_alphanumeric() || matches!(c, '_' | '-' | '.') { c } else { '_' })
        .collect();
    if name.is_empty() || !name.chars().next().is_some_and(|c| c.is_alphabetic() || c == '_') {
        name.insert(0, '_');
    }
    name
}

fn scalar_text(value: &Value) -> String {
    match value {
        Value::String(s) => s.clone(),
        Value::Null => String::new(),
        other => other.to_string(),
    }
}

fn write_xml_element(writer: &mut quick_xml::Writer<Vec<u8>>, name: &str, value: &Value) -> Result<(), String> {
    let io = |e: std::io::Error| e.to_string();
    match value {
        Value::Array(items) => {
            for item in items {
                write_xml_element(writer, name, item)?;
            }
        }
        Value::Object(map) => {
            let tag = xml_name(name);
            let mut start = BytesStart::new(tag.as_str());
            for (k, v) in map {
                if let Some(attr) = k.strip_prefix('@') {
                    start.push_attribute((xml_name(attr).as_str(), scalar_text(v).as_str()));
                }
            }
            let children: Vec<(&String, &Value)> = map.iter().filter(|(k, _)| !k.starts_with('@')).collect();
            if children.is_empty() {
                writer.write_event(Event::Empty(start)).map_err(io)?;
                return Ok(());
            }
            writer.write_event(Event::Start(start)).map_err(io)?;
            for (k, v) in children {
                if k == "#text" {
                    writer.write_event(Event::Text(BytesText::new(&scalar_text(v)))).map_err(io)?;
                } else {
                    write_xml_element(writer, k, v)?;
                }
            }
            writer.write_event(Event::End(BytesEnd::new(tag.as_str()))).map_err(io)?;
        }
        scalar => {
            let tag = xml_name(name);
            writer.write_event(Event::Start(BytesStart::new(tag.as_str()))).map_err(io)?;
            writer.write_event(Event::Text(BytesText::new(&scalar_text(scalar)))).map_err(io)?;
            writer.write_event(Event::End(BytesEnd::new(tag.as_str()))).map_err(io)?;
        }
    }
    Ok(())
}

fn to_xml(value: &Value) -> Result<Vec<u8>, String> {
    let mut writer = quick_xml::Writer::new_with_indent(Vec::new(), b' ', 2);
    writer
        .write_event(Event::Decl(BytesDecl::new("1.0", Some("UTF-8"), None)))
        .map_err(|e| e.to_string())?;
    match value {
        // A single top-level key is the root element (what parse_xml makes).
        Value::Object(map) if map.len() == 1 && !map.values().next().is_some_and(Value::is_array) => {
            let (name, inner) = map.iter().next().expect("one entry");
            write_xml_element(&mut writer, name, inner)?;
        }
        Value::Array(items) => {
            let wrapped = Value::Object(Map::from_iter([("item".to_string(), Value::Array(items.clone()))]));
            write_xml_element(&mut writer, "root", &wrapped)?;
        }
        other => write_xml_element(&mut writer, "root", other)?,
    }
    let mut out = writer.into_inner();
    out.push(b'\n');
    Ok(out)
}

pub fn render(value: &Value, target: &str, opts: &GlobalConversionOptions) -> Result<Vec<u8>, String> {
    Ok(match target {
        "json" => {
            let mut s = serde_json::to_string_pretty(value).map_err(|e| e.to_string())?;
            s.push('\n');
            s.into_bytes()
        }
        "json-min" => serde_json::to_vec(value).map_err(|e| e.to_string())?,
        "yaml" => serde_yaml::to_string(value).map_err(|e| e.to_string())?.into_bytes(),
        "toml" => toml::to_string_pretty(&tomlable(value)).map_err(|e| format!("TOML: {e}"))?.into_bytes(),
        "csv" => to_csv(value, &opts.csv_delimiter)?,
        "xml" => to_xml(value)?,
        "md-table" => to_markdown_table(value).into_bytes(),
        other => return Err(format!("{other}: not a data format")),
    })
}

pub fn convert_file(
    input: &Path,
    format: &str,
    target: &str,
    opts: &GlobalConversionOptions,
    plan: &OutputPlan,
) -> Result<PathBuf, String> {
    let text = read_text(input)?;
    let value = parse(&text, format, opts)?;
    let bytes = render(&value, target, opts)?;
    let out = plan.reserve(super::target_extension(target))?;
    write_output(&out, &bytes)?;
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn opts() -> GlobalConversionOptions {
        GlobalConversionOptions::default()
    }

    #[test]
    fn csv_to_json_and_back() {
        let value = parse("ad;yaş;kod\nMırnav;3;007\nPamuk;5;010\n", "csv", &opts()).unwrap();
        assert_eq!(value[0]["ad"], "Mırnav");
        assert_eq!(value[0]["yaş"], 3);
        assert_eq!(value[0]["kod"], "007");
        let csv = String::from_utf8(render(&value, "csv", &opts()).unwrap()).unwrap();
        assert_eq!(csv.trim_start_matches('\u{feff}'), "ad,yaş,kod\nMırnav,3,007\nPamuk,5,010\n");
    }

    #[test]
    fn json_to_every_format() {
        let value: Value = serde_json::from_str(r#"{"cats":[{"name":"Tekir","age":2,"toy":{"kind":"ball"}},{"name":"Duman","age":null}]}"#).unwrap();
        for target in ["json", "json-min", "yaml", "toml", "xml", "csv", "md-table"] {
            let out = render(&value, target, &opts()).unwrap();
            assert!(!out.is_empty(), "{target}");
        }
        let csv = String::from_utf8(render(&value, "csv", &opts()).unwrap()).unwrap();
        assert!(csv.contains("name,age,toy.kind"));
        let md = String::from_utf8(render(&value, "md-table", &opts()).unwrap()).unwrap();
        assert!(md.starts_with("| name | age | toy.kind |"));
        let toml_text = String::from_utf8(render(&value, "toml", &opts()).unwrap()).unwrap();
        assert!(toml::from_str::<toml::Table>(&toml_text).is_ok());
        let yaml_back: Value = serde_yaml::from_slice(&render(&value, "yaml", &opts()).unwrap()).unwrap();
        assert_eq!(yaml_back, value);
    }

    #[test]
    fn xml_roundtrip() {
        let xml = r#"<?xml version="1.0"?><shelter city="İzmir"><cat id="1">Tekir</cat><cat id="2">Duman &amp; Pamuk</cat><note>kutu</note></shelter>"#;
        let value = parse(xml, "xml", &opts()).unwrap();
        assert_eq!(value["shelter"]["@city"], "İzmir");
        assert_eq!(value["shelter"]["cat"][1]["#text"], "Duman & Pamuk");
        assert_eq!(value["shelter"]["note"], "kutu");
        let back = String::from_utf8(render(&value, "xml", &opts()).unwrap()).unwrap();
        assert!(back.contains(r#"<shelter city="İzmir">"#), "{back}");
        assert_eq!(parse(&back, "xml", &opts()).unwrap(), value);
    }

    #[test]
    fn toml_and_yaml_inputs() {
        let value = parse("title = \"x\"\nwhen = 2026-11-14\n[owner]\nname = \"Umut\"\n", "toml", &opts()).unwrap();
        assert_eq!(value["when"], "2026-11-14");
        assert_eq!(value["owner"]["name"], "Umut");
        let value = parse("a: 1\nb: [x, y]\n", "yaml", &opts()).unwrap();
        assert_eq!(value["b"][1], "y");
    }

    #[test]
    fn invalid_input_is_an_error() {
        assert!(parse("{\"a\":", "json", &opts()).is_err());
        assert!(parse("<a><b></a>", "xml", &opts()).is_err());
        assert!(parse("a = = 1", "toml", &opts()).is_err());
    }

    #[test]
    fn decodes_legacy_encodings() {
        // "Şişe" in Windows-1254.
        assert_eq!(decode_text(&[0xDE, 0x69, 0xFE, 0x65]), "Şişe");
        // UTF-16 LE with BOM.
        assert_eq!(decode_text(&[0xFF, 0xFE, b'a', 0, b'b', 0]), "ab");
        assert_eq!(decode_text("\u{feff}ok".as_bytes()), "ok");
    }
}
