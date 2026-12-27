//! Parallel directory-walk indexer: the non-elevated fallback when raw volume
//! access (USN enumeration) is unavailable. Walks configured roots with rayon,
//! one task per top-level subdirectory.

use std::collections::HashSet;
use std::fs;
use std::path::{Path, PathBuf};

use rayon::prelude::*;

use crate::engine::{FileIndex, IndexBuilder, NO_PARENT};

#[cfg(windows)]
const FILE_ATTRIBUTE_REPARSE_POINT: u32 = 0x400;

#[cfg(windows)]
pub const DEFAULT_SKIP_DIRS: &[&str] = &[
    ".git",
    "node_modules",
    "__pycache__",
    ".cache",
    "target",
    "AppData",
    "$Recycle.Bin",
    "System Volume Information",
    "Windows.old",
];

#[cfg(not(windows))]
pub const DEFAULT_SKIP_DIRS: &[&str] = &[
    ".git",
    "node_modules",
    "__pycache__",
    ".cache",
    ".local/share/Trash",
    "target",
    "/proc",
    "/sys",
    "/dev",
];

struct LocalEntry {
    name: String,
    parent: u32, // local index within the subtree; entry 0 is the subtree root
    is_dir: bool,
}

struct SkipRules {
    names: HashSet<String>,
    suffixes: Vec<String>,
    prefixes: Vec<PathBuf>,
}

impl SkipRules {
    fn new(skip_dirs: &[String]) -> Self {
        let mut names = HashSet::new();
        let mut suffixes = Vec::new();
        #[cfg_attr(not(unix), allow(unused_mut))]
        let mut prefixes = Vec::new();
        for entry in skip_dirs {
            let trimmed = entry.trim();
            if trimmed.is_empty() {
                continue;
            }
            #[cfg(unix)]
            if trimmed.starts_with('/') {
                prefixes.push(PathBuf::from(trimmed));
                continue;
            }
            let normalized = trimmed.replace('\\', "/");
            if normalized.contains('/') {
                suffixes.push(normalized.trim_matches('/').to_ascii_lowercase());
            } else {
                names.insert(trimmed.to_ascii_lowercase());
            }
        }
        Self {
            names,
            suffixes,
            prefixes,
        }
    }

    fn matches(&self, path: &Path, name: &str) -> bool {
        if is_virtual_unix_dir(path) {
            return true;
        }
        if self.names.contains(&name.to_ascii_lowercase()) {
            return true;
        }
        if !self.prefixes.is_empty() && self.prefixes.iter().any(|p| path == p || path.starts_with(p)) {
            return true;
        }
        if !self.suffixes.is_empty() {
            let norm = path.to_string_lossy().replace('\\', "/").to_ascii_lowercase();
            for suf in &self.suffixes {
                if norm == *suf || norm.ends_with(&format!("/{suf}")) {
                    return true;
                }
            }
        }
        false
    }
}

#[cfg(unix)]
fn is_virtual_unix_dir(path: &Path) -> bool {
    path == Path::new("/proc")
        || path.starts_with("/proc")
        || path == Path::new("/sys")
        || path.starts_with("/sys")
        || path == Path::new("/dev")
        || path.starts_with("/dev")
}

#[cfg(not(unix))]
fn is_virtual_unix_dir(_path: &Path) -> bool {
    false
}

fn is_reparse_point(entry: &fs::DirEntry) -> bool {
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        entry
            .metadata()
            .map(|m| m.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0)
            .unwrap_or(true)
    }
    #[cfg(not(windows))]
    {
        entry
            .file_type()
            .map(|t| t.is_symlink())
            .unwrap_or(true)
    }
}

/// Iterative walk of one subtree into local (name, parent) records.
fn walk_subtree(root: &Path, skip: &SkipRules, use_ignore_files: bool) -> Vec<LocalEntry> {
    let root_name = root
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default();
    let mut out = vec![LocalEntry {
        name: root_name,
        parent: NO_PARENT,
        is_dir: true,
    }];

    let mut stack: Vec<(PathBuf, u32, Vec<String>)> = vec![(root.to_path_buf(), 0, Vec::new())];
    while let Some((dir, parent_idx, inherited_ignores)) = stack.pop() {
        let mut local_ignores = inherited_ignores;
        if use_ignore_files {
            for ig_name in [".gitignore", ".ignore"] {
                let p = dir.join(ig_name);
                if let Ok(text) = fs::read_to_string(p) {
                    for line in text.lines() {
                        let t = line.trim();
                        if t.is_empty() || t.starts_with('#') || t.starts_with('!') || t.contains('*') {
                            continue;
                        }
                        let clean = t.trim_matches('/').to_ascii_lowercase();
                        if !clean.is_empty() && !clean.contains('/') && !local_ignores.contains(&clean) {
                            local_ignores.push(clean);
                        }
                    }
                }
            }
        }
        let Ok(read) = fs::read_dir(&dir) else {
            continue;
        };
        for entry in read.flatten() {
            let name = entry.file_name().to_string_lossy().into_owned();
            let low = name.to_ascii_lowercase();
            if use_ignore_files && local_ignores.contains(&low) {
                continue;
            }
            let is_dir = entry.file_type().map(|t| t.is_dir()).unwrap_or(false);
            let idx = out.len() as u32;
            out.push(LocalEntry {
                name,
                parent: parent_idx,
                is_dir,
            });
            let entry_path = entry.path();
            if is_dir
                && !skip.matches(&entry_path, &out[idx as usize].name)
                && !is_reparse_point(&entry)
            {
                stack.push((entry_path, idx, local_ignores.clone()));
            }
        }
    }
    out
}

fn merge_subtree(builder: &mut IndexBuilder, subtree: Vec<LocalEntry>, root_parent: u32) {
    let base = builder.len() as u32;
    for entry in subtree {
        let parent = if entry.parent == NO_PARENT {
            root_parent
        } else {
            base + entry.parent
        };
        builder.add(&entry.name, parent, entry.is_dir);
    }
}

/// Index the given roots. Each root becomes a top-level entry whose name is the
/// full root path, so resolved paths come out absolute.
pub fn build(roots: &[PathBuf], skip_dirs: &[String], use_ignore_files: bool) -> FileIndex {
    let skip = SkipRules::new(skip_dirs);
    let mut builder = IndexBuilder::new();

    for root in roots {
        if is_virtual_unix_dir(root) {
            continue;
        }
        let root_name = root.to_string_lossy();
        let root_name = root_name.trim_end_matches('\\');
        #[cfg(not(windows))]
        let root_name = if root_name == "/" {
            root_name
        } else {
            root_name.trim_end_matches('/')
        };
        let root_idx = builder.add(root_name, NO_PARENT, true);

        // First level sequentially; fan out one rayon task per subdirectory.
        let Ok(read) = fs::read_dir(root) else {
            continue;
        };
        let mut subdirs: Vec<PathBuf> = Vec::new();
        for entry in read.flatten() {
            let name = entry.file_name().to_string_lossy().into_owned();
            let entry_path = entry.path();
            let is_dir = entry.file_type().map(|t| t.is_dir()).unwrap_or(false);
            if is_dir {
                if !skip.matches(&entry_path, &name) && !is_reparse_point(&entry) {
                    subdirs.push(entry_path);
                } else if !is_virtual_unix_dir(&entry_path) {
                    builder.add(&name, root_idx, true);
                }
            } else {
                builder.add(&name, root_idx, false);
            }
        }

        let subtrees: Vec<Vec<LocalEntry>> = subdirs
            .par_iter()
            .map(|dir| walk_subtree(dir, &skip, use_ignore_files))
            .collect();
        for subtree in subtrees {
            merge_subtree(&mut builder, subtree, root_idx);
        }
    }

    builder.finish()
}
