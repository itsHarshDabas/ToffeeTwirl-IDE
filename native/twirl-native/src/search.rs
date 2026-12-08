//! Find in Files. Runs on a background thread (never the UI thread), honours .gitignore like
//! VS Code's ripgrep search, skips binary and huge files, and stops at a cap so a common word
//! can't fill memory with matches.

use std::io::Read;
use std::path::{Path, PathBuf};

pub const MAX_HITS: usize = 2000;
const MAX_FILE_BYTES: u64 = 4 * 1024 * 1024;

#[derive(Clone, Debug, PartialEq)]
pub struct Hit {
    pub path: PathBuf,
    /// 0-based line.
    pub line: u32,
    /// 0-based column, in characters.
    pub column: u32,
    pub preview: String,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Results {
    pub hits: Vec<Hit>,
    pub files_searched: usize,
    pub capped: bool,
}

pub fn search(root: &Path, query: &str, case_sensitive: bool) -> Results {
    let mut results = Results::default();
    if query.is_empty() {
        return results;
    }
    let needle = if case_sensitive { query.to_string() } else { query.to_lowercase() };
    let walker = ignore::WalkBuilder::new(root).hidden(false).filter_entry(|e| e.file_name() != ".git").build();
    for entry in walker.flatten() {
        if !entry.file_type().is_some_and(|t| t.is_file()) {
            continue;
        }
        if entry.metadata().map(|m| m.len() > MAX_FILE_BYTES).unwrap_or(true) {
            continue;
        }
        let Some(text) = read_text(entry.path()) else { continue };
        results.files_searched += 1;
        for (line_ix, line) in text.lines().enumerate() {
            let hay = if case_sensitive { std::borrow::Cow::Borrowed(line) } else { std::borrow::Cow::Owned(line.to_lowercase()) };
            if let Some(byte) = hay.find(&needle) {
                let column = hay[..byte].chars().count() as u32;
                let preview: String = line.trim_start().chars().take(160).collect();
                results.hits.push(Hit { path: entry.path().to_path_buf(), line: line_ix as u32, column, preview });
                if results.hits.len() >= MAX_HITS {
                    results.capped = true;
                    return results;
                }
            }
        }
    }
    results
}

/// The file as UTF-8 text, or None for a binary file (a NUL in its first 8 KB, as Git decides).
pub fn read_text(path: &Path) -> Option<String> {
    let mut file = std::fs::File::open(path).ok()?;
    let mut bytes = Vec::new();
    file.read_to_end(&mut bytes).ok()?;
    if bytes[..bytes.len().min(8192)].contains(&0) {
        return None;
    }
    Some(String::from_utf8(bytes).unwrap_or_else(|e| String::from_utf8_lossy(e.as_bytes()).into_owned()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    #[test]
    fn finds_lines_honours_gitignore_and_skips_binary() {
        let dir = std::env::temp_dir().join(format!("twirl-search-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(dir.join("target")).unwrap();
        fs::create_dir_all(dir.join(".git")).unwrap();
        fs::write(dir.join(".gitignore"), "target/\n").unwrap();
        fs::write(dir.join("a.rs"), "fn main() {\n    let Grace = 1;\n}\n").unwrap();
        fs::write(dir.join("target/out.rs"), "grace").unwrap();
        fs::write(dir.join("blob.bin"), b"grace\0\0").unwrap();
        let r = search(&dir, "grace", false);
        assert_eq!(r.hits.len(), 1);
        assert_eq!((r.hits[0].line, r.hits[0].column), (1, 8));
        assert_eq!(r.hits[0].preview, "let Grace = 1;");
        assert!(search(&dir, "grace", true).hits.is_empty());
    }
}
