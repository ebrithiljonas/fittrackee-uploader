//! Filing away uploaded files. Nothing is ever overwritten, and the original is only removed
//! once the new copy is complete.

use std::{
    fs::{self, OpenOptions},
    io,
    path::{Path, PathBuf},
};

/// Leaves room for a collision counter within the 255 bytes most file systems allow.
const MAX_NAME_BYTES: usize = 200;
const MAX_COLLISIONS: u32 = 999;

/// Makes `text` usable as part of a file name on Linux, Windows and FAT formatted devices.
pub fn sanitize(text: &str) -> String {
    let cleaned: String = text
        .chars()
        .map(|c| match c {
            '/' | '\\' | ':' | '*' | '?' | '"' | '<' | '>' | '|' => '-',
            c if c.is_control() => ' ',
            c => c,
        })
        .collect();
    cleaned
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .trim_matches([' ', '.'])
        .to_owned()
}

fn truncate(text: &str, max_bytes: usize) -> &str {
    let mut end = text.len().min(max_bytes);
    while !text.is_char_boundary(end) {
        end -= 1;
    }
    &text[..end]
}

fn is_reserved_on_windows(stem: &str) -> bool {
    let base = stem
        .split('.')
        .next()
        .unwrap_or_default()
        .to_ascii_uppercase();
    matches!(base.as_str(), "CON" | "PRN" | "AUX" | "NUL")
        || (base.len() == 4
            && (base.starts_with("COM") || base.starts_with("LPT"))
            && base.ends_with(|c: char| c.is_ascii_digit()))
}

/// `{stem}_{sport}_{title}.{ext}`; empty parts are left out.
pub fn annotated_name(original: &Path, sport_label: &str, title: &str) -> String {
    let stem = original.file_stem().unwrap_or_default().to_string_lossy();
    // "Cycling (Sport)" becomes "cycling".
    let sport = sport_label
        .split('(')
        .next()
        .unwrap_or_default()
        .to_lowercase()
        .replace(' ', "");
    let extension = original
        .extension()
        .map(|e| format!(".{}", e.to_string_lossy()))
        .unwrap_or_default();
    let joined = [stem.as_ref(), &sport, title]
        .iter()
        .map(|part| sanitize(part))
        .filter(|part| !part.is_empty())
        .collect::<Vec<_>>()
        .join("_");
    let mut name = truncate(&joined, MAX_NAME_BYTES.saturating_sub(extension.len()))
        .trim_end_matches([' ', '.'])
        .to_owned();
    if name.is_empty() {
        name = "workout".into();
    }
    if is_reserved_on_windows(&name) {
        name.insert(0, '_');
    }
    name + &extension
}

fn numbered(name: &str, number: u32) -> String {
    if number == 1 {
        return name.to_owned();
    }
    match name.rsplit_once('.') {
        Some((stem, extension)) => format!("{stem} ({number}).{extension}"),
        None => format!("{name} ({number})"),
    }
}

/// Moves `source` into `directory` as `name`, adding a number if that name is taken. Works across
/// file systems, e.g. from a watch mounted as a drive.
pub fn move_into(source: &Path, directory: &Path, name: &str) -> io::Result<PathBuf> {
    if !directory.is_dir() {
        return Err(io::Error::new(
            io::ErrorKind::NotFound,
            format!("{} is not a folder", directory.display()),
        ));
    }
    for number in 1..=MAX_COLLISIONS {
        let target = directory.join(numbered(name, number));
        match copy_new(source, &target) {
            Ok(()) => {
                if let Err(error) = fs::remove_file(source) {
                    // Leave things as they were rather than keeping two copies around.
                    let _ = fs::remove_file(&target);
                    return Err(error);
                }
                return Ok(target);
            }
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => {}
            Err(e) => return Err(e),
        }
    }
    Err(io::Error::new(
        io::ErrorKind::AlreadyExists,
        format!("too many files named {name}"),
    ))
}

/// Creates `target` with the content of `source`; fails if it exists.
fn copy_new(source: &Path, target: &Path) -> io::Result<()> {
    let mut input = fs::File::open(source)?;
    let mut output = OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(target)?;
    let result = io::copy(&mut input, &mut output).and_then(|_| output.sync_all());
    if result.is_err() {
        drop(output);
        let _ = fs::remove_file(target);
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn builds_safe_names() {
        let name = |sport, title| annotated_name(Path::new("2026-11-12.FIT"), sport, title);
        assert_eq!(
            name("Cycling (Sport)", "Sunday: up/down?"),
            "2026-11-12_cycling_Sunday- up-down-.FIT"
        );
        assert_eq!(
            name("Open Water Swimming", ""),
            "2026-11-12_openwaterswimming.FIT"
        );
        assert_eq!(name("", "../.. "), "2026-11-12_-.FIT");
        assert_eq!(annotated_name(Path::new("CON.fit"), "", ""), "_CON.fit");
        let long = name("Running", &"ü".repeat(500));
        assert!(long.len() <= MAX_NAME_BYTES && long.ends_with(".FIT"));
    }

    #[test]
    fn never_overwrites() {
        let dir = tempfile::tempdir().unwrap();
        let done = dir.path().join("done");
        fs::create_dir(&done).unwrap();
        fs::write(done.join("a.fit"), "first").unwrap();
        let source = dir.path().join("a.fit");
        fs::write(&source, "second").unwrap();

        let target = move_into(&source, &done, "a.fit").unwrap();
        assert_eq!(target, done.join("a (2).fit"));
        assert_eq!(fs::read_to_string(done.join("a.fit")).unwrap(), "first");
        assert_eq!(fs::read_to_string(target).unwrap(), "second");
        assert!(!source.exists());
    }

    #[test]
    fn keeps_the_source_if_the_folder_is_missing() {
        let dir = tempfile::tempdir().unwrap();
        let source = dir.path().join("a.fit");
        fs::write(&source, "x").unwrap();
        assert!(move_into(&source, &dir.path().join("nope"), "a.fit").is_err());
        assert!(source.exists());
    }
}
