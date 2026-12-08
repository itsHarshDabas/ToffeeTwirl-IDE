//! The Explorer's model: the folder tree as the flat list of rows in view.
//!
//! Lazy, as VSRustium's `FileTree` is: a folder is read only when it is expanded, and its
//! listing is kept until the folder's modification time changes. Nothing walks the whole
//! project up front, so a folder with 100,000 files costs what its open folders cost.
//! No GPUI here: plain data, tested with plain `#[test]`s.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::time::SystemTime;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Entry {
    pub path: PathBuf,
    pub name: String,
    pub is_dir: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Row {
    pub entry: Entry,
    pub depth: usize,
    pub expanded: bool,
}

/// Names never listed: version-control internals. Everything else shows, as in VS Code's
/// default `files.exclude`.
const HIDDEN: &[&str] = &[".git", ".svn", ".hg", ".DS_Store", "Thumbs.db"];

pub struct FileTree {
    root: PathBuf,
    expanded: HashSet<PathBuf>,
    cache: HashMap<PathBuf, (Option<SystemTime>, Vec<Entry>)>,
    rows: Vec<Row>,
}

impl FileTree {
    pub fn new(root: impl Into<PathBuf>) -> Self {
        let mut tree = Self { root: root.into(), expanded: HashSet::new(), cache: HashMap::new(), rows: Vec::new() };
        tree.refresh();
        tree
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    pub fn rows(&self) -> &[Row] {
        &self.rows
    }

    /// Expand a collapsed folder or collapse an expanded one.
    pub fn toggle(&mut self, path: &Path) {
        if !self.expanded.remove(path) {
            self.expanded.insert(path.to_path_buf());
        }
        self.refresh();
    }

    /// Expand every folder from the root down to `path`, so a file opened from elsewhere shows.
    pub fn reveal(&mut self, path: &Path) {
        let mut changed = false;
        for ancestor in path.ancestors().skip(1) {
            if !ancestor.starts_with(&self.root) || ancestor == self.root {
                break;
            }
            changed |= self.expanded.insert(ancestor.to_path_buf());
        }
        if changed {
            self.refresh();
        }
    }

    /// Rebuild the rows in view. Folders whose modification time did not change are not read again.
    pub fn refresh(&mut self) {
        let mut rows = Vec::new();
        let root = self.root.clone();
        self.push_rows(&root, 0, &mut rows);
        self.rows = rows;
    }

    fn push_rows(&mut self, dir: &Path, depth: usize, rows: &mut Vec<Row>) {
        for entry in self.list(dir) {
            let expanded = entry.is_dir && self.expanded.contains(&entry.path);
            let path = entry.path.clone();
            rows.push(Row { entry, depth, expanded });
            if expanded {
                self.push_rows(&path, depth + 1, rows);
            }
        }
    }

    fn list(&mut self, dir: &Path) -> Vec<Entry> {
        let mtime = std::fs::metadata(dir).and_then(|m| m.modified()).ok();
        if let Some((cached_mtime, entries)) = self.cache.get(dir) {
            if *cached_mtime == mtime && mtime.is_some() {
                return entries.clone();
            }
        }
        let entries = read_dir_sorted(dir);
        self.cache.insert(dir.to_path_buf(), (mtime, entries.clone()));
        entries
    }
}

/// Folders first, then files, each by name without case, as VS Code's Explorer sorts.
pub fn read_dir_sorted(dir: &Path) -> Vec<Entry> {
    let Ok(read) = std::fs::read_dir(dir) else {
        return Vec::new();
    };
    let mut entries: Vec<Entry> = read
        .flatten()
        .filter_map(|e| {
            let name = e.file_name().to_string_lossy().into_owned();
            if HIDDEN.contains(&name.as_str()) {
                return None;
            }
            let is_dir = e.file_type().map(|t| t.is_dir()).unwrap_or(false)
                || (e.file_type().map(|t| t.is_symlink()).unwrap_or(false) && e.path().is_dir());
            Some(Entry { path: e.path(), name, is_dir })
        })
        .collect();
    entries.sort_by(|a, b| b.is_dir.cmp(&a.is_dir).then_with(|| a.name.to_lowercase().cmp(&b.name.to_lowercase())));
    entries
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    fn fixture() -> PathBuf {
        let dir = std::env::temp_dir().join(format!("twirl-explorer-{}-{:?}", std::process::id(), std::thread::current().id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(dir.join("src/deep")).unwrap();
        fs::create_dir_all(dir.join(".git")).unwrap();
        fs::write(dir.join("README.md"), "hi").unwrap();
        fs::write(dir.join("b.txt"), "").unwrap();
        fs::write(dir.join("src/main.rs"), "fn main() {}").unwrap();
        fs::write(dir.join("src/deep/x.rs"), "").unwrap();
        dir
    }

    fn names(tree: &FileTree) -> Vec<String> {
        tree.rows().iter().map(|r| format!("{}{}", "  ".repeat(r.depth), r.entry.name)).collect()
    }

    #[test]
    fn lists_folders_first_and_hides_git() {
        let dir = fixture();
        let tree = FileTree::new(&dir);
        assert_eq!(names(&tree), ["src", "b.txt", "README.md"]);
    }

    #[test]
    fn reads_a_folder_only_when_expanded() {
        let dir = fixture();
        let mut tree = FileTree::new(&dir);
        assert!(!tree.cache.contains_key(&dir.join("src")));
        tree.toggle(&dir.join("src"));
        assert_eq!(names(&tree), ["src", "  deep", "  main.rs", "b.txt", "README.md"]);
        tree.toggle(&dir.join("src"));
        assert_eq!(names(&tree), ["src", "b.txt", "README.md"]);
    }

    #[test]
    fn reveal_expands_the_ancestors() {
        let dir = fixture();
        let mut tree = FileTree::new(&dir);
        tree.reveal(&dir.join("src/deep/x.rs"));
        assert_eq!(names(&tree), ["src", "  deep", "    x.rs", "  main.rs", "b.txt", "README.md"]);
    }

    #[test]
    fn sees_a_new_file_after_refresh() {
        let dir = fixture();
        let mut tree = FileTree::new(&dir);
        std::thread::sleep(std::time::Duration::from_millis(20));
        fs::write(dir.join("a.txt"), "").unwrap();
        tree.refresh();
        assert!(names(&tree).contains(&"a.txt".to_string()));
    }
}
