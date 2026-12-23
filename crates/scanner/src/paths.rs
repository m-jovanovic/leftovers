//! Path comparison that behaves the same on every system.

use std::path::{Path, PathBuf};

/// Resolves symlinks where the path exists, without Windows' `\\?\` prefix.
/// A path that no longer exists keeps its spelling below the nearest
/// existing parent.
pub fn normalize(path: &Path) -> PathBuf {
    if let Ok(found) = dunce::canonicalize(path) {
        return plain(found);
    }
    match (path.parent(), path.file_name()) {
        (Some(parent), Some(name)) if !parent.as_os_str().is_empty() => {
            normalize(parent).join(name)
        }
        _ => path.to_path_buf(),
    }
}

/// Without the `\\?\` prefix that `dunce` leaves on long paths and network
/// folders. Git never writes it, so one folder would have two spellings.
#[cfg(windows)]
fn plain(path: PathBuf) -> PathBuf {
    use std::path::{Component, Prefix};

    let mut parts = path.components();
    let Some(Component::Prefix(prefix)) = parts.next() else { return path };
    let mut plain = match prefix.kind() {
        Prefix::VerbatimDisk(disk) => PathBuf::from(format!(r"{}:\", char::from(disk))),
        Prefix::VerbatimUNC(server, share) => {
            let mut root = std::ffi::OsString::from(r"\\");
            root.push(server);
            root.push(r"\");
            root.push(share);
            root.push(r"\");
            root.into()
        }
        _ => return path,
    };
    for part in parts {
        let Component::Normal(name) = part else { continue };
        // Names such as "con" and "app." need the prefix.
        let alone = Path::new(r"\\?\C:\").join(name);
        if dunce::simplified(&alone) == alone {
            return path;
        }
        plain.push(name);
    }
    plain
}

#[cfg(not(windows))]
fn plain(path: PathBuf) -> PathBuf {
    path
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

    #[cfg(windows)]
    #[test]
    fn long_and_network_paths_have_one_spelling() {
        let dir = tempfile::tempdir().unwrap();
        let base = normalize(dir.path());
        let long = (0..8).fold(base.clone(), |path, _| path.join("x".repeat(40)));
        std::fs::create_dir_all(&long).unwrap();
        assert_eq!(normalize(&long), long);
        assert_eq!(plain(format!(r"\\?\{}", long.display()).into()), long);
        assert!(contains(&base, &normalize(&long)));

        assert_eq!(plain(r"\\?\UNC\server\share\app".into()), Path::new(r"\\server\share\app"));
        assert_eq!(plain(r"\\?\UNC\server\share".into()), Path::new(r"\\server\share"));
        // Without the prefix, these mean something else.
        for odd in [r"\\?\C:\app\con", r"\\?\C:\app.", r"\\?\Volume{1}\app"] {
            assert_eq!(plain(odd.into()), Path::new(odd));
        }
    }
}
