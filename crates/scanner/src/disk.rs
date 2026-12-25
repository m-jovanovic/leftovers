//! How much room things take. Only looks at names and sizes, never into files.

use std::{
    collections::HashMap,
    fs::{self, DirEntry, Metadata},
    path::Path,
    sync::atomic::{AtomicBool, Ordering},
    thread,
};

use serde::{Deserialize, Serialize};

use crate::{cleanup::Target, docker, in_parallel};

/// The space that deleting something gives back.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct Size {
    pub bytes: u64,
    /// It may be more: something could not be read.
    pub at_least: bool,
}

/// Measures worktrees and volumes, and calls `found` with each answer as it
/// comes. Says nothing about what it cannot measure, or about processes and
/// containers. Can take minutes; ends early once `stop` is set.
pub fn measure(
    targets: &[Target],
    stop: &AtomicBool,
    found: &(dyn Fn(Vec<(Target, Size)>) + Sync),
) {
    let volumes: Vec<&Target> =
        targets.iter().filter(|target| matches!(target, Target::Volume(_))).collect();
    let folders: Vec<&Path> = targets
        .iter()
        .filter_map(|target| match target {
            Target::Worktree(path) => Some(path.as_path()),
            _ => None,
        })
        .collect();
    thread::scope(|scope| {
        if !volumes.is_empty() {
            scope.spawn(|| {
                let sizes = docker::volume_sizes();
                let size = |target: &Target| match target {
                    Target::Volume(name) => sizes.get(name).copied(),
                    _ => None,
                };
                let known = volumes.iter().filter_map(|target| {
                    Some(((*target).clone(), Size { bytes: size(target)?, at_least: false }))
                });
                found(known.collect());
            });
        }
        in_parallel(&folders, |folder| {
            if let Some(size) = of_folder(folder, stop) {
                found(vec![(Target::Worktree(folder.to_path_buf()), size)]);
            }
        });
    });
}

/// What a folder holds that nothing else on the disk shares. Links are not
/// followed. `None` when the folder itself cannot be read, or when stopped.
fn of_folder(folder: &Path, stop: &AtomicBool) -> Option<Size> {
    let mut size = Size::default();
    let mut shared: HashMap<system::Id, (u64, u64)> = HashMap::new();
    let mut folders = vec![folder.to_owned()];
    let mut entries = fs::read_dir(folder).ok();
    entries.as_ref()?;
    while let Some(folder) = folders.pop() {
        // An open folder can keep Windows from deleting it.
        if stop.load(Ordering::Relaxed) {
            return None;
        }
        let Some(entries) = entries.take().or_else(|| fs::read_dir(&folder).ok()) else {
            size.at_least = true;
            continue;
        };
        for entry in entries {
            // On Windows, this comes with the listing. It never follows links.
            let Ok((entry, data)) = entry.and_then(|entry| {
                let data = entry.metadata()?;
                Ok((entry, data))
            }) else {
                size.at_least = true;
                continue;
            };
            if data.is_dir() {
                folders.push(entry.path());
            } else if data.is_file() {
                let bytes = system::bytes(&data);
                match system::links(&entry, &data) {
                    Some((id, links)) if links > 1 => {
                        shared.entry(id).or_insert((bytes, links)).1 -= 1;
                    }
                    _ => size.bytes += bytes,
                }
            }
        }
    }
    // Package managers link the same file into many projects. It only goes when
    // every link to it does.
    size.bytes +=
        shared.values().filter(|(_, elsewhere)| *elsewhere == 0).map(|it| it.0).sum::<u64>();
    Some(size)
}

#[cfg(unix)]
mod system {
    use std::os::unix::fs::MetadataExt;

    use super::{DirEntry, Metadata};

    pub type Id = (u64, u64);

    /// What it takes on the disk, which is less than its length for a file
    /// with holes.
    pub fn bytes(data: &Metadata) -> u64 {
        data.blocks() * 512
    }

    pub fn links(_: &DirEntry, data: &Metadata) -> Option<(Id, u64)> {
        Some(((data.dev(), data.ino()), data.nlink()))
    }
}

#[cfg(windows)]
mod system {
    use std::{
        fs::OpenOptions,
        mem::zeroed,
        os::windows::{fs::OpenOptionsExt, io::AsRawHandle},
    };

    use windows_sys::Win32::Storage::FileSystem::{
        BY_HANDLE_FILE_INFORMATION, FILE_FLAG_OPEN_REPARSE_POINT, FILE_READ_ATTRIBUTES,
        FILE_SHARE_DELETE, FILE_SHARE_READ, FILE_SHARE_WRITE, GetFileInformationByHandle,
    };

    use super::{DirEntry, Metadata};

    pub type Id = (u32, u32, u32);

    /// Asking for the links of a file means opening it, which is slow. Smaller
    /// ones add up to little.
    const WORTH_ASKING: u64 = 64 << 10;

    pub fn bytes(data: &Metadata) -> u64 {
        data.len()
    }

    pub fn links(entry: &DirEntry, data: &Metadata) -> Option<(Id, u64)> {
        if data.len() < WORTH_ASKING {
            return None;
        }
        // The right to read attributes is not the right to read the file, and
        // it gets in nobody's way.
        let file = OpenOptions::new()
            .access_mode(FILE_READ_ATTRIBUTES)
            .share_mode(FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE)
            .custom_flags(FILE_FLAG_OPEN_REPARSE_POINT)
            .open(entry.path())
            .ok()?;
        // SAFETY: the handle is open and the structure is plain numbers.
        let (read, info) = unsafe {
            let mut info: BY_HANDLE_FILE_INFORMATION = zeroed();
            (GetFileInformationByHandle(file.as_raw_handle(), &mut info), info)
        };
        let id = (info.dwVolumeSerialNumber, info.nFileIndexHigh, info.nFileIndexLow);
        (read != 0).then_some((id, u64::from(info.nNumberOfLinks)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const BIG: usize = 200 << 10;
    static GO: AtomicBool = AtomicBool::new(false);

    fn size(folder: &Path) -> u64 {
        let size = of_folder(folder, &GO).unwrap();
        assert!(!size.at_least);
        size.bytes
    }

    fn near(actual: u64, files: usize) {
        let expected = (files * BIG) as u64;
        assert!(actual.abs_diff(expected) < 64 << 10, "{actual} is not {expected}");
    }

    #[test]
    fn counts_what_deleting_gives_back() {
        let dir = tempfile::tempdir().unwrap();
        let folder = dir.path().join("worktree");
        fs::create_dir_all(folder.join("a/b")).unwrap();
        fs::write(folder.join("one"), vec![1; BIG]).unwrap();
        fs::write(folder.join("a/b/two"), vec![2; BIG]).unwrap();
        near(size(&folder), 2);

        // A package store outside keeps its file.
        let store = dir.path().join("store");
        fs::write(&store, vec![3; BIG]).unwrap();
        fs::hard_link(&store, folder.join("a/linked")).unwrap();
        near(size(&folder), 2);

        // Two names for one file, both in here.
        fs::hard_link(folder.join("one"), folder.join("a/again")).unwrap();
        near(size(&folder), 2);
    }

    #[test]
    fn does_not_follow_links() {
        let dir = tempfile::tempdir().unwrap();
        let (folder, other) = (dir.path().join("worktree"), dir.path().join("other"));
        fs::create_dir(&folder).unwrap();
        fs::create_dir(&other).unwrap();
        fs::write(other.join("big"), vec![1; BIG]).unwrap();
        #[cfg(unix)]
        std::os::unix::fs::symlink(&other, folder.join("link")).unwrap();
        #[cfg(windows)]
        if std::os::windows::fs::symlink_dir(&other, folder.join("link")).is_err() {
            return; // Needs a right that not everyone has.
        }
        near(size(&folder), 0);
    }

    #[test]
    fn says_when_it_could_not_see_everything() {
        let dir = tempfile::tempdir().unwrap();
        assert_eq!(of_folder(&dir.path().join("gone"), &GO), None);
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let closed = dir.path().join("closed");
            fs::create_dir(&closed).unwrap();
            fs::set_permissions(&closed, fs::Permissions::from_mode(0o000)).unwrap();
            // The administrator may read it anyway.
            let readable = fs::read_dir(&closed).is_ok();
            assert_eq!(of_folder(dir.path(), &GO).unwrap().at_least, !readable);
            fs::set_permissions(&closed, fs::Permissions::from_mode(0o700)).unwrap();
        }
    }

    #[test]
    fn measures_until_it_is_stopped() {
        let dir = tempfile::tempdir().unwrap();
        fs::write(dir.path().join("big"), vec![1; BIG]).unwrap();
        let targets = [Target::Worktree(dir.path().into()), Target::Worktree("/no/such".into())];
        let ask = |stop| {
            let found = std::sync::Mutex::new(Vec::new());
            measure(&targets, &AtomicBool::new(stop), &|some| found.lock().unwrap().extend(some));
            found.into_inner().unwrap()
        };
        let found = ask(false);
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].0, targets[0]);
        near(found[0].1.bytes, 1);
        assert!(ask(true).is_empty());
    }
}
