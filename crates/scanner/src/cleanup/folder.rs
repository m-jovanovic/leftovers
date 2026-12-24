//! Looks through a folder for what must not be deleted along with it, and for
//! what would stop git in the middle.

use std::{fs, path::Path};

use crate::{discover, paths::normalize};

/// `path` must be normalized and exist.
pub fn check(path: &Path) -> Result<(), String> {
    let explain = |error: std::io::Error| format!("Could not look inside it: {error}");
    // Something else may have taken its place, such as a link.
    let top = fs::symlink_metadata(path).map_err(explain)?;
    if !top.is_dir() || normalize(path) != path {
        return Err("Its folder is a link to another one now".into());
    }

    if let Some(mount) = system::find_mount(path)? {
        let mount = mount.strip_prefix(path).unwrap_or(&mount).display().to_string();
        return Err(format!("Another folder is mounted in it: {mount}"));
    }

    let mut folders = vec![(path.to_path_buf(), false)];
    while let Some((dir, in_dependencies)) = folders.pop() {
        let place = || dir.strip_prefix(path).unwrap_or(&dir).display().to_string();
        let unreadable = |error| format!("Could not look inside {}: {error}", place());
        let below_dependencies =
            in_dependencies || dir != path && discover::holds_dependencies(&dir);
        let mut may_be_repository = false;
        for entry in fs::read_dir(&dir).map_err(unreadable)? {
            let entry = entry.map_err(unreadable)?;
            let kind = entry.file_type().map_err(unreadable)?;
            let name = entry.file_name();
            may_be_repository |= name == ".git" || name == "HEAD";
            let entry = entry.path();
            if kind.is_symlink() {
                system::check_link(path, &entry)?;
            } else if kind.is_dir() {
                folders.push((entry, below_dependencies));
            }
        }
        if dir == path {
            continue;
        }
        // Ignored by git, so git would delete it with everything in it.
        if may_be_repository && !in_dependencies && discover::is_repository(&dir) {
            return Err(format!("Another repository is inside it: {}", place()));
        }
        let folder = fs::symlink_metadata(&dir).map_err(unreadable)?;
        system::check_folder(&top, &folder)
            .map_err(|why| format!("{why}, so git could not delete it safely: {}", place()))?;
    }
    Ok(())
}

#[cfg(unix)]
mod system {
    use std::{
        fs::Metadata,
        os::unix::fs::MetadataExt,
        path::{Path, PathBuf},
    };

    /// A folder mounted from the same drive has the same device number, so
    /// `check_folder` cannot tell. Only Linux has such mounts.
    #[cfg(target_os = "linux")]
    pub fn find_mount(top: &Path) -> Result<Option<PathBuf>, String> {
        let table = std::fs::read("/proc/self/mountinfo")
            .map_err(|error| format!("Could not read what is mounted: {error}"))?;
        Ok(mount_in(&table, top))
    }

    /// The fifth word of each line is where something is mounted, with spaces
    /// and the like written as `\040`.
    #[cfg(target_os = "linux")]
    pub(super) fn mount_in(table: &[u8], top: &Path) -> Option<PathBuf> {
        use std::{ffi::OsString, os::unix::ffi::OsStringExt};

        table.split(|byte| *byte == b'\n').find_map(|line| {
            let word = line.split(|byte| *byte == b' ').nth(4)?;
            let (mut place, mut at) = (Vec::new(), 0);
            while at < word.len() {
                let code = word.get(at + 1..at + 4).filter(|_| word[at] == b'\\');
                let code = code.and_then(|code| std::str::from_utf8(code).ok());
                match code.and_then(|code| u8::from_str_radix(code, 8).ok()) {
                    Some(byte) => (place.push(byte), at += 4),
                    None => (place.push(word[at]), at += 1),
                };
            }
            let place = PathBuf::from(OsString::from_vec(place));
            (place != top && place.starts_with(top)).then_some(place)
        })
    }

    #[cfg(not(target_os = "linux"))]
    pub fn find_mount(_top: &Path) -> Result<Option<PathBuf>, String> {
        Ok(None)
    }

    /// Git deletes links themselves, never what they lead to.
    pub fn check_link(_top: &Path, _link: &Path) -> Result<(), String> {
        Ok(())
    }

    pub fn check_folder(top: &Metadata, folder: &Metadata) -> Result<(), String> {
        if folder.dev() != top.dev() {
            return Err("Another drive is connected in it".into());
        }
        // Go keeps its downloads this way.
        if folder.mode() & 0o222 == 0 {
            return Err("A folder in it is read-only".into());
        }
        // As containers leave behind.
        if folder.uid() != top.uid() && folder.mode() & 0o022 == 0 {
            return Err("A folder in it belongs to another user".into());
        }
        Ok(())
    }
}

#[cfg(not(unix))]
mod system {
    use std::{
        fs::Metadata,
        path::{Path, PathBuf},
    };

    use crate::paths::{contains, normalize};

    pub fn find_mount(_top: &Path) -> Result<Option<PathBuf>, String> {
        Ok(None)
    }

    /// Git for Windows can take a junction for a folder and delete what is on
    /// the other side.
    pub fn check_link(top: &Path, link: &Path) -> Result<(), String> {
        let target = normalize(link);
        if link.metadata().is_ok_and(|target| target.is_file()) || contains(top, &target) {
            return Ok(());
        }
        let link = link.strip_prefix(top).unwrap_or(link);
        Err(format!(
            "{} leads to a folder outside of it, which git could delete too. Remove that link \
             first",
            link.display()
        ))
    }

    pub fn check_folder(_top: &Metadata, _folder: &Metadata) -> Result<(), String> {
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn folder() -> (tempfile::TempDir, std::path::PathBuf) {
        let dir = tempfile::tempdir().unwrap();
        let path = normalize(dir.path()).join("tree");
        fs::create_dir_all(path.join("src").join("deep")).unwrap();
        fs::write(path.join(".git"), "gitdir: /x/.git/worktrees/tree\n").unwrap();
        (dir, path)
    }

    #[test]
    fn another_repository_inside_is_noticed() {
        let (_dir, path) = folder();
        assert_eq!(check(&path), Ok(()));
        let repository = |parts: &[&str]| {
            let dir = parts.iter().fold(path.clone(), |dir, part| dir.join(part)).join(".git");
            fs::create_dir_all(&dir).unwrap();
            fs::write(dir.join("HEAD"), "ref: refs/heads/main\n").unwrap();
        };
        // Downloaded, so nobody works in it.
        repository(&["node_modules", "library"]);
        repository(&["vendor", "acme", "library"]);
        assert_eq!(check(&path), Ok(()));
        repository(&["src", "deep"]);
        let found = check(&path).unwrap_err();
        assert!(found.starts_with("Another repository is inside it: src"), "{found}");
    }

    #[test]
    fn a_repository_in_a_hidden_or_output_folder_is_noticed() {
        for parts in [&[".scratch", "library"][..], &[".library"], &["dist"]] {
            let (_dir, path) = folder();
            let dir = parts.iter().fold(path.clone(), |dir, part| dir.join(part)).join(".git");
            fs::create_dir_all(&dir).unwrap();
            fs::write(dir.join("HEAD"), "ref: refs/heads/main\n").unwrap();
            let found = check(&path).unwrap_err();
            assert!(found.starts_with("Another repository is inside it"), "{found}");
        }
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn folders_mounted_from_the_same_drive_are_noticed() {
        let table = "57 29 254:0 /home/me/data /code/my\\040app/data rw,relatime - ext4 /dev/vda rw\n\
                     58 29 254:0 / /code/other rw,relatime - ext4 /dev/vda rw\n";
        let inside = |path: &str| system::mount_in(table.as_bytes(), Path::new(path));
        assert_eq!(inside("/code/my app"), Some("/code/my app/data".into()));
        assert_eq!(inside("/code/my"), None);
        // The folder itself may be one.
        assert_eq!(inside("/code/other"), None);
    }

    #[test]
    fn a_folder_that_is_gone_is_an_error() {
        let (_dir, path) = folder();
        assert!(check(&path.join("no")).unwrap_err().starts_with("Could not look inside it"));
    }

    #[cfg(unix)]
    #[test]
    fn links_and_read_only_folders() {
        use std::os::unix::fs::{PermissionsExt, symlink};

        let (dir, path) = folder();
        let outside = normalize(dir.path()).join("outside");
        fs::create_dir(&outside).unwrap();
        symlink(&outside, path.join("link")).unwrap();
        assert_eq!(check(&path), Ok(()));
        symlink(&path, dir.path().join("alias")).unwrap();
        assert!(check(&normalize(dir.path()).join("alias")).unwrap_err().contains("a link"));

        let locked = path.join("src").join("deep");
        fs::set_permissions(&locked, fs::Permissions::from_mode(0o555)).unwrap();
        let found = check(&path);
        fs::set_permissions(&locked, fs::Permissions::from_mode(0o755)).unwrap();
        assert!(found.unwrap_err().starts_with("A folder in it is read-only"));
    }

    #[cfg(windows)]
    #[test]
    fn a_junction_that_leads_outside_is_noticed() {
        let (dir, path) = folder();
        let outside = normalize(dir.path()).join("outside");
        fs::create_dir(&outside).unwrap();
        let link = |name: &str, target: &Path| {
            let made = std::process::Command::new("cmd")
                .args(["/c", "mklink", "/J"])
                .args([&path.join(name), target])
                .output()
                .unwrap();
            assert!(made.status.success(), "{made:?}");
        };
        link("inner", &path.join("src"));
        assert_eq!(check(&path), Ok(()));
        link("outer", &outside);
        assert!(check(&path).unwrap_err().starts_with("outer leads to a folder outside"));
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn another_drive_is_noticed() {
        let (_dir, path) = folder();
        let (top, other) = (fs::metadata(&path).unwrap(), fs::metadata("/proc").unwrap());
        assert_eq!(system::check_folder(&top, &top), Ok(()));
        assert_eq!(
            system::check_folder(&top, &other).unwrap_err(),
            "Another drive is connected in it"
        );
    }
}
