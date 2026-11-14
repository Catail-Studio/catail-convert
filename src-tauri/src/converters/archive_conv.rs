//! Packing files and folders into .zip / .tar.gz, and turning one archive format into the
//! other. Entries are streamed one by one; nothing is unpacked to disk.

use std::collections::HashSet;
use std::fs::{self, File};
use std::io::{self, BufReader, BufWriter, Write};
use std::path::{Component, Path, PathBuf};

use flate2::read::GzDecoder;
use flate2::write::GzEncoder;
use flate2::Compression;
use zip::write::SimpleFileOptions;

use super::{discard, OutputPlan};

pub fn folder_size(path: &Path) -> u64 {
    let mut total = 0;
    let mut stack = vec![path.to_path_buf()];
    while let Some(dir) = stack.pop() {
        let Ok(entries) = fs::read_dir(&dir) else { continue };
        for entry in entries.flatten() {
            match entry.file_type() {
                Ok(t) if t.is_dir() => stack.push(entry.path()),
                Ok(t) if t.is_file() => total += entry.metadata().map(|m| m.len()).unwrap_or(0),
                _ => {}
            }
        }
    }
    total
}

/// Every file under `root` as (path on disk, name inside the archive), folders first-seen order.
fn walk(root: &Path, name: &str, out: &mut Vec<(PathBuf, String, bool)>) {
    out.push((root.to_path_buf(), format!("{name}/"), true));
    let Ok(entries) = fs::read_dir(root) else { return };
    let mut entries: Vec<_> = entries.flatten().collect();
    entries.sort_by_key(|e| e.file_name());
    for entry in entries {
        let child = format!("{name}/{}", entry.file_name().to_string_lossy());
        match entry.file_type() {
            Ok(t) if t.is_dir() => walk(&entry.path(), &child, out),
            Ok(t) if t.is_file() => out.push((entry.path(), child, false)),
            _ => {}
        }
    }
}

/// The archive's entries for the given inputs; same-named inputs get " (1)", " (2)"…
fn entries_for(inputs: &[PathBuf]) -> Vec<(PathBuf, String, bool)> {
    let mut taken: HashSet<String> = HashSet::new();
    let mut out = Vec::new();
    for input in inputs {
        let base = input.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| "file".into());
        let mut name = base.clone();
        let mut n = 1;
        while !taken.insert(name.to_lowercase()) {
            name = match base.rsplit_once('.') {
                Some((stem, ext)) if !input.is_dir() => format!("{stem} ({n}).{ext}"),
                _ => format!("{base} ({n})"),
            };
            n += 1;
        }
        if input.is_dir() {
            walk(input, &name, &mut out);
        } else {
            out.push((input.clone(), name, false));
        }
    }
    out
}

fn zip_options() -> SimpleFileOptions {
    SimpleFileOptions::default()
        .compression_method(zip::CompressionMethod::Deflated)
        .large_file(true)
}

fn write_zip(entries: &[(PathBuf, String, bool)], out: &Path, report: &(dyn Fn(u8) + Sync)) -> Result<(), String> {
    let file = File::create(out).map_err(|e| e.to_string())?;
    let mut zip = zip::ZipWriter::new(BufWriter::new(file));
    for (i, (path, name, is_dir)) in entries.iter().enumerate() {
        if *is_dir {
            zip.add_directory(name.as_str(), zip_options()).map_err(|e| e.to_string())?;
            continue;
        }
        zip.start_file(name.as_str(), zip_options()).map_err(|e| e.to_string())?;
        let mut source = File::open(path).map_err(|e| format!("{}: {e}", path.display()))?;
        io::copy(&mut source, &mut zip).map_err(|e| e.to_string())?;
        report((5 + 90 * (i + 1) / entries.len()) as u8);
    }
    zip.finish().map_err(|e| e.to_string())?.flush().map_err(|e| e.to_string())
}

fn write_tar_gz(entries: &[(PathBuf, String, bool)], out: &Path, report: &(dyn Fn(u8) + Sync)) -> Result<(), String> {
    let file = File::create(out).map_err(|e| e.to_string())?;
    let mut tar = tar::Builder::new(GzEncoder::new(BufWriter::new(file), Compression::default()));
    tar.follow_symlinks(false);
    for (i, (path, name, is_dir)) in entries.iter().enumerate() {
        if *is_dir {
            tar.append_dir(name.trim_end_matches('/'), path).map_err(|e| e.to_string())?;
        } else {
            tar.append_path_with_name(path, name).map_err(|e| format!("{}: {e}", path.display()))?;
        }
        report((5 + 90 * (i + 1) / entries.len()) as u8);
    }
    let gz = tar.into_inner().map_err(|e| e.to_string())?;
    gz.finish().map_err(|e| e.to_string())?.flush().map_err(|e| e.to_string())
}

/// Packs files and folders into one archive.
pub fn pack(inputs: &[PathBuf], target: &str, plan: &OutputPlan, report: &(dyn Fn(u8) + Sync)) -> Result<PathBuf, String> {
    let entries = entries_for(inputs);
    if entries.is_empty() {
        return Err("nothing to pack".into());
    }
    let out = plan.reserve(target)?;
    let result = match target {
        "zip" => write_zip(&entries, &out, report),
        "tar.gz" => write_tar_gz(&entries, &out, report),
        other => Err(format!("{other}: not an archive format")),
    };
    result.map(|_| out.clone()).inspect_err(|_| discard(&out))
}

/// "a/../../evil" and "/etc/x" can't escape: only the plain parts of a path are kept.
fn safe_name(path: &Path) -> Option<String> {
    let parts: Vec<String> = path
        .components()
        .filter_map(|c| match c {
            Component::Normal(part) => Some(Some(part.to_string_lossy().into_owned())),
            Component::CurDir => None,
            _ => Some(None),
        })
        .collect::<Option<Vec<_>>>()?;
    if parts.is_empty() {
        None
    } else {
        Some(parts.join("/"))
    }
}

fn zip_to_tar_gz(input: &Path, out: &Path, report: &(dyn Fn(u8) + Sync)) -> Result<(), String> {
    let mut archive = zip::ZipArchive::new(BufReader::new(File::open(input).map_err(|e| e.to_string())?))
        .map_err(|e| format!("ZIP: {e}"))?;
    let file = File::create(out).map_err(|e| e.to_string())?;
    let mut tar = tar::Builder::new(GzEncoder::new(BufWriter::new(file), Compression::default()));
    let count = archive.len().max(1);
    for i in 0..archive.len() {
        let mut entry = archive.by_index(i).map_err(|e| format!("ZIP: {e}"))?;
        let Some(name) = entry.enclosed_name().as_deref().and_then(safe_name) else { continue };
        let mut header = tar::Header::new_gnu();
        let mode = entry.unix_mode().unwrap_or(if entry.is_dir() { 0o755 } else { 0o644 });
        header.set_mode(mode & 0o7777);
        header.set_mtime(
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_secs())
                .unwrap_or(0),
        );
        if entry.is_dir() {
            header.set_entry_type(tar::EntryType::Directory);
            header.set_size(0);
            tar.append_data(&mut header, format!("{name}/"), io::empty()).map_err(|e| e.to_string())?;
        } else {
            header.set_entry_type(tar::EntryType::Regular);
            header.set_size(entry.size());
            tar.append_data(&mut header, &name, &mut entry).map_err(|e| format!("{name}: {e}"))?;
        }
        report((5 + 90 * (i + 1) / count) as u8);
    }
    let gz = tar.into_inner().map_err(|e| e.to_string())?;
    gz.finish().map_err(|e| e.to_string())?.flush().map_err(|e| e.to_string())
}

fn tar_to_zip(input: &Path, gzipped: bool, out: &Path, report: &(dyn Fn(u8) + Sync)) -> Result<(), String> {
    let file = BufReader::new(File::open(input).map_err(|e| e.to_string())?);
    let reader: Box<dyn io::Read> = if gzipped { Box::new(GzDecoder::new(file)) } else { Box::new(file) };
    let mut archive = tar::Archive::new(reader);
    let mut zip = zip::ZipWriter::new(BufWriter::new(File::create(out).map_err(|e| e.to_string())?));
    let mut seen = 0u32;
    for entry in archive.entries().map_err(|e| format!("TAR: {e}"))? {
        let mut entry = entry.map_err(|e| format!("TAR: {e}"))?;
        let path = entry.path().map_err(|e| format!("TAR: {e}"))?.into_owned();
        let Some(name) = safe_name(&path) else { continue };
        match entry.header().entry_type() {
            tar::EntryType::Directory => {
                zip.add_directory(format!("{name}/"), zip_options()).map_err(|e| e.to_string())?;
            }
            tar::EntryType::Regular | tar::EntryType::Continuous | tar::EntryType::GNUSparse => {
                let options = match entry.header().mode() {
                    Ok(mode) => zip_options().unix_permissions(mode & 0o7777),
                    Err(_) => zip_options(),
                };
                zip.start_file(name.as_str(), options).map_err(|e| e.to_string())?;
                io::copy(&mut entry, &mut zip).map_err(|e| format!("{name}: {e}"))?;
            }
            // Links and special files have no place in a zip.
            _ => {}
        }
        seen += 1;
        // The entry count isn't known up front; creep towards the end.
        report((5 + 90 - 90 / (1 + seen / 4)).min(95) as u8);
    }
    zip.finish().map_err(|e| e.to_string())?.flush().map_err(|e| e.to_string())
}

/// One archive into the other format.
pub fn convert(input: &Path, format: &str, target: &str, plan: &OutputPlan, report: &(dyn Fn(u8) + Sync)) -> Result<PathBuf, String> {
    let out = plan.reserve(target)?;
    let result = match (format, target) {
        ("zip", "tar.gz") => zip_to_tar_gz(input, &out, report),
        ("tar.gz", "zip") => tar_to_zip(input, true, &out, report),
        ("tar", "zip") => tar_to_zip(input, false, &out, report),
        ("tar", "tar.gz") => {
            // Just compress it.
            (|| -> Result<(), String> {
                let mut source = File::open(input).map_err(|e| e.to_string())?;
                let mut gz = GzEncoder::new(BufWriter::new(File::create(&out).map_err(|e| e.to_string())?), Compression::default());
                io::copy(&mut source, &mut gz).map_err(|e| e.to_string())?;
                gz.finish().map_err(|e| e.to_string())?.flush().map_err(|e| e.to_string())
            })()
        }
        (from, to) => Err(format!("{from} → {to}: unsupported")),
    };
    result.map(|_| out.clone()).inspect_err(|_| discard(&out))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Read;

    fn plan(dir: &Path, stem: &str) -> OutputPlan {
        OutputPlan {
            dir: dir.to_path_buf(),
            stem: stem.into(),
        }
    }

    #[test]
    fn packs_converts_and_back() {
        let dir = tempfile::tempdir().unwrap();
        let src = dir.path().join("src");
        fs::create_dir_all(src.join("inner")).unwrap();
        fs::write(src.join("a.txt"), "miyav").unwrap();
        fs::write(src.join("inner/b.txt"), "mırr").unwrap();
        let loose = dir.path().join("a.txt");
        fs::write(&loose, "ikinci").unwrap();

        let zip_path = pack(&[src.clone(), loose.clone(), loose], "zip", &plan(dir.path(), "pack"), &|_| {}).unwrap();
        let mut archive = zip::ZipArchive::new(File::open(&zip_path).unwrap()).unwrap();
        let names: Vec<String> = (0..archive.len()).map(|i| archive.by_index(i).unwrap().name().to_string()).collect();
        assert!(names.contains(&"src/inner/b.txt".to_string()), "{names:?}");
        assert!(names.contains(&"a (1).txt".to_string()), "{names:?}");

        let tgz = convert(&zip_path, "zip", "tar.gz", &plan(dir.path(), "pack"), &|_| {}).unwrap();
        let back = convert(&tgz, "tar.gz", "zip", &plan(dir.path(), "back"), &|_| {}).unwrap();
        let mut archive = zip::ZipArchive::new(File::open(&back).unwrap()).unwrap();
        let mut text = String::new();
        archive.by_name("src/inner/b.txt").unwrap().read_to_string(&mut text).unwrap();
        assert_eq!(text, "mırr");
    }

    #[test]
    fn rejects_escaping_paths() {
        assert_eq!(safe_name(Path::new("a/b.txt")).as_deref(), Some("a/b.txt"));
        assert_eq!(safe_name(Path::new("../x")), None);
        assert_eq!(safe_name(Path::new("/etc/passwd")), None);
    }

    #[test]
    fn broken_archive_is_an_error() {
        let dir = tempfile::tempdir().unwrap();
        let bad = dir.path().join("bad.zip");
        fs::write(&bad, b"PK nope").unwrap();
        assert!(convert(&bad, "zip", "tar.gz", &plan(dir.path(), "bad"), &|_| {}).is_err());
        assert!(!dir.path().join("bad.tar.gz").exists());
    }
}
