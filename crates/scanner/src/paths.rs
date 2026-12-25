//! Path comparison that behaves the same on every system.

use std::{
    collections::HashMap,
    ffi::OsStr,
    path::{Path, PathBuf},
};

/// Whether "App" and "app" are one folder.
const IGNORES_CASE: bool = cfg!(any(windows, target_os = "macos"));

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
    holds(parent, child, IGNORES_CASE)
}

fn holds(parent: &Path, child: &Path, ignores_case: bool) -> bool {
    let same = |a: &OsStr, b: &OsStr| a == b || ignores_case && lower(a) == lower(b);
    let mut child = child.components();
    parent
        .components()
        .all(|part| child.next().is_some_and(|other| same(part.as_os_str(), other.as_os_str())))
}

fn lower(name: &OsStr) -> String {
    name.to_string_lossy().to_lowercase()
}

/// Many folders, to find the innermost one that `contains` a path without
/// comparing it with each of them.
pub(crate) struct Folders<T> {
    by_path: HashMap<Vec<u8>, T>,
    ignores_case: bool,
}

impl<T> Folders<T> {
    /// Of two that are the same folder, the first counts.
    pub fn new<'a>(folders: impl IntoIterator<Item = (&'a Path, T)>) -> Self {
        Self::with_case(folders, IGNORES_CASE)
    }

    fn with_case<'a>(folders: impl IntoIterator<Item = (&'a Path, T)>, ignores_case: bool) -> Self {
        let mut found = Self { by_path: HashMap::new(), ignores_case };
        for (folder, item) in folders {
            let mut key = Vec::new();
            for part in folder.components() {
                found.extend(&mut key, part.as_os_str());
            }
            found.by_path.entry(key).or_insert(item);
        }
        found
    }

    pub fn innermost(&self, path: &Path) -> Option<&T> {
        let mut key = Vec::new();
        let mut found = self.by_path.get(&key);
        for part in path.components() {
            self.extend(&mut key, part.as_os_str());
            found = self.by_path.get(&key).or(found);
        }
        found
    }

    /// Adds one part of a path. Its length goes first, so that two paths only
    /// have the same key when all of their parts are the same.
    fn extend(&self, key: &mut Vec<u8>, part: &OsStr) {
        let mut add = |part: &[u8]| {
            key.extend(part.len().to_ne_bytes());
            key.extend(part);
        };
        match self.ignores_case {
            true => add(lower(part).as_bytes()),
            false => add(part.as_encoded_bytes()),
        }
    }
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
    fn folders_agree_with_contains() {
        // Every path of up to four of these parts, below each kind of start.
        let parts = ["a", "A", "ab", "b", "É", "é", "İ", "ß", "a b"];
        let starts = ["", "/", "a", "//server/share", r"C:\", "c:/", r"\\?\C:\"];
        let mut paths: Vec<PathBuf> = starts.iter().map(PathBuf::from).collect();
        let mut level = paths.clone();
        for _ in 0..3 {
            level = level
                .iter()
                .step_by(5)
                .flat_map(|path| parts.map(|part| path.join(part)))
                .collect();
            paths.extend(level.iter().cloned());
        }
        #[cfg(unix)]
        for odd in [&b"/a/\xff"[..], b"/a/\xfe", b"/a/\xef\xbf\xbd", b"/a\0b", b"/a\0/b"] {
            use std::os::unix::ffi::OsStrExt;
            paths.push(Path::new(OsStr::from_bytes(odd)).join("b"));
            paths.push(OsStr::from_bytes(odd).into());
        }

        let folders: Vec<&Path> = paths.iter().step_by(3).map(PathBuf::as_path).collect();
        for ignores_case in [false, true] {
            // Without the empty path, which holds everything.
            for folders in [&folders[..], &folders[1..]] {
                let index = Folders::with_case(folders.iter().copied().zip(0..), ignores_case);
                for path in &paths {
                    let mut deepest: Option<usize> = None;
                    for (i, folder) in folders.iter().enumerate() {
                        let depth = |i: usize| folders[i].components().count();
                        if holds(folder, path, ignores_case)
                            && deepest.is_none_or(|best| depth(i) > depth(best))
                        {
                            deepest = Some(i);
                        }
                    }
                    assert_eq!(index.innermost(path).copied(), deepest, "{}", path.display());
                }
            }
        }
        assert_eq!(contains(Path::new("/A"), Path::new("/a/b")), IGNORES_CASE);
        let folders = Folders::new([(Path::new("/A"), ())]);
        assert_eq!(folders.innermost(Path::new("/a/b")).is_some(), IGNORES_CASE);
    }

    #[test]
    fn folders_that_are_the_same_or_empty() {
        let find = |folders: &[&'static str], path: &str, ignores_case| {
            let folders = folders.iter().map(|folder| (Path::new(*folder), *folder));
            Folders::with_case(folders, ignores_case).innermost(Path::new(path)).copied()
        };
        for ignores_case in [false, true] {
            let find = |folders, path| find(folders, path, ignores_case);
            assert_eq!(find(&["/code/app/", "/code/app"], "/code/app/web"), Some("/code/app/"));
            assert_eq!(find(&["/code/app", "/code/app/"], "/code/app"), Some("/code/app"));
            assert_eq!(find(&["/code/app"], "/code"), None);
            assert_eq!(find(&["/code/app"], ""), None);
            assert_eq!(find(&["", "/code"], "/other"), Some(""));
            assert_eq!(find(&["", "/code"], ""), Some(""));
            assert_eq!(find(&[], "/code"), None);
        }
        // Where "App" and "app" are one folder, the first counts as well.
        assert_eq!(find(&["/code/App", "/code/app"], "/code/app/web", true), Some("/code/App"));
        assert_eq!(find(&["/code/App", "/code/app"], "/code/app/web", false), Some("/code/app"));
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
