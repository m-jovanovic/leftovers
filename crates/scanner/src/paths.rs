//! Path comparison that behaves the same on every system.

use std::path::{Path, PathBuf};

/// Resolves symlinks where the path exists, without Windows' `\\?\` prefix.
/// A path that no longer exists keeps its spelling below the nearest
/// existing parent.
pub fn normalize(path: &Path) -> PathBuf {
    if let Ok(found) = dunce::canonicalize(path) {
        return found;
    }
    match (path.parent(), path.file_name()) {
        (Some(parent), Some(name)) if !parent.as_os_str().is_empty() => {
            normalize(parent).join(name)
        }
        _ => path.to_path_buf(),
    }
}

/// Whether `child` is `parent` or sits inside it. Both must be normalized.
pub fn contains(parent: &Path, child: &Path) -> bool {
    let mut child = child.components();
    parent
        .components()
        .all(|part| child.next().is_some_and(|other| same(part.as_os_str(), other.as_os_str())))
}

#[cfg(any(windows, target_os = "macos"))]
fn same(a: &std::ffi::OsStr, b: &std::ffi::OsStr) -> bool {
    a == b || a.to_string_lossy().to_lowercase() == b.to_string_lossy().to_lowercase()
}

#[cfg(not(any(windows, target_os = "macos")))]
fn same(a: &std::ffi::OsStr, b: &std::ffi::OsStr) -> bool {
    a == b
}

pub fn home() -> Option<PathBuf> {
    std::env::home_dir().filter(|home| !home.as_os_str().is_empty()).map(|home| normalize(&home))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn contains_compares_whole_names() {
        assert!(contains(Path::new("/a/b"), Path::new("/a/b")));
        assert!(contains(Path::new("/a/b"), Path::new("/a/b/c")));
        assert!(!contains(Path::new("/a/b"), Path::new("/a/bc")));
        assert!(!contains(Path::new("/a/b/c"), Path::new("/a/b")));
    }

    #[test]
    fn normalize_keeps_the_missing_part_of_a_path() {
        let dir = tempfile::tempdir().unwrap();
        let gone = dir.path().join("gone").join("deeper");
        assert_eq!(normalize(&gone), normalize(dir.path()).join("gone").join("deeper"));
    }
}
