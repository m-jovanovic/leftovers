//! How much room things take. Only looks at names and sizes, never into files.

use std::{
    collections::HashMap,
    fs::{self, DirEntry, Metadata},
    mem,
    path::{Path, PathBuf},
    sync::{
        Mutex,
        atomic::{AtomicBool, Ordering},
    },
    thread,
};

use serde::{Deserialize, Serialize};

use crate::{cleanup::Target, docker, in_parallel, threads};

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
    let folders: Vec<&Path> = targets
        .iter()
        .filter_map(|target| match target {
            Target::Worktree(path) => Some(path.as_path()),
            _ => None,
        })
        .collect();
    thread::scope(|scope| {
        if targets.iter().any(|target| matches!(target, Target::Volume(_))) {
            scope.spawn(|| {
                let sizes = docker::volume_sizes();
                let known = targets.iter().filter_map(|target| {
                    let Target::Volume(name) = target else { return None };
                    let bytes = *sizes.get(name)?;
                    Some((target.clone(), Size { bytes, at_least: false }))
                });
                found(known.collect());
            });
        }
        // A few at once: what is known of each stays in memory until it is done.
        for some in folders.chunks(threads()) {
            of_folders(some, stop, &|folder, size| {
                found(vec![(Target::Worktree(folder.to_path_buf()), size)]);
            });
        }
    });
}

/// What is known so far of one of the folders to measure.
#[derive(Default)]
struct Counted {
    size: Size,
    /// Files with several names: their size, and how many names are elsewhere.
    shared: HashMap<system::Id, (u64, u64)>,
    /// How many folders in it are still to be read.
    left: usize,
}

/// Tells `found` what each folder holds that nothing else on the disk shares.
/// Links are not followed. Says nothing about a folder that cannot be read, or
/// that it did not finish when stopped. Goes down one level at a time, so that
/// all threads have work also when there is only one large folder.
fn of_folders(tops: &[&Path], stop: &AtomicBool, found: &(dyn Fn(&Path, Size) + Sync)) {
    let counted: Vec<Mutex<Counted>> =
        tops.iter().map(|_| Mutex::new(Counted { left: 1, ..Counted::default() })).collect();
    // Each comes with the place of the one it belongs to.
    let mut level: Vec<(usize, PathBuf)> =
        tops.iter().enumerate().map(|(top, path)| (top, path.to_path_buf())).collect();
    while !level.is_empty() {
        let inside = in_parallel(&level, |(top, folder)| {
            // An open folder can keep Windows from deleting it.
            if stop.load(Ordering::Relaxed) {
                return Vec::new();
            }
            let folders = read(folder, folder == tops[*top], &counted[*top], |size| {
                found(tops[*top], size);
            });
            folders.into_iter().map(|folder| (*top, folder)).collect()
        });
        level = inside.into_iter().flatten().collect();
    }
}

/// Adds what is directly in a folder, and returns the folders in it. Calls
/// `done` when that was the last one.
fn read(
    folder: &Path,
    is_top: bool,
    counted: &Mutex<Counted>,
    done: impl FnOnce(Size),
) -> Vec<PathBuf> {
    let mut inside = Vec::new();
    let mut size = Size::default();
    let mut shared = Vec::new();
    match fs::read_dir(folder) {
        Err(_) if is_top => return inside,
        Err(_) => size.at_least = true,
        Ok(entries) => {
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
                    inside.push(entry.path());
                } else if data.is_file() {
                    let bytes = system::bytes(&data);
                    match system::links(&entry, &data) {
                        Some((id, links)) if links > 1 => shared.push((id, bytes, links)),
                        _ => size.bytes += bytes,
                    }
                }
            }
        }
    }
    let mut counted = counted.lock().unwrap();
    counted.size.bytes += size.bytes;
    counted.size.at_least |= size.at_least;
    for (id, bytes, links) in shared {
        counted.shared.entry(id).or_insert((bytes, links)).1 -= 1;
    }
    counted.left = counted.left + inside.len() - 1;
    if counted.left == 0 {
        // Package managers link the same file into many projects. It only goes
        // when every link to it does.
        let shared = mem::take(&mut counted.shared);
        let ours = shared.values().filter(|(_, elsewhere)| *elsewhere == 0);
        let bytes = counted.size.bytes + ours.map(|it| it.0).sum::<u64>();
        done(Size { bytes, ..counted.size });
    }
    inside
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

    fn of_folder(folder: &Path) -> Option<Size> {
        let size = Mutex::new(None);
        of_folders(&[folder], &GO, &|_, found| *size.lock().unwrap() = Some(found));
        size.into_inner().unwrap()
    }

    fn size(folder: &Path) -> u64 {
        let size = of_folder(folder).unwrap();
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
    fn counts_the_same_with_many_threads() {
        let dir = tempfile::tempdir().unwrap();
        let folders = ["large", "small", "empty"].map(|name| dir.path().join(name));
        folders.iter().for_each(|folder| fs::create_dir(folder).unwrap());
        for n in 0..300 {
            // Wide and deep, so that the threads share the work.
            let folder = folders[0].join(format!("{}/{}/{}", n % 7, n % 30, "deep/".repeat(n % 9)));
            fs::create_dir_all(&folder).unwrap();
            fs::write(folder.join(n.to_string()), vec![1; BIG]).unwrap();
            // Both names in here, one of them far away.
            let again = folders[0].join(format!("again/{}", n % 40));
            fs::create_dir_all(&again).unwrap();
            fs::hard_link(folder.join(n.to_string()), again.join(n.to_string())).unwrap();
        }
        fs::write(folders[1].join("own"), vec![1; BIG]).unwrap();
        // In two of the folders, so neither gives it back.
        fs::write(folders[1].join("shared"), vec![1; BIG]).unwrap();
        fs::hard_link(folders[1].join("shared"), folders[0].join("0/shared")).unwrap();
        let tops = folders.each_ref().map(|folder| folder.as_path());
        for _ in 0..20 {
            let found = Mutex::new(HashMap::new());
            of_folders(&tops, &GO, &|folder, size| {
                assert!(found.lock().unwrap().insert(folder.to_owned(), size).is_none());
            });
            let found = found.into_inner().unwrap();
            let bytes = folders.each_ref().map(|folder| found[folder].bytes);
            let all = (300 * BIG) as u64;
            assert!((all..all + all / 4).contains(&bytes[0]), "{} is not {all}", bytes[0]);
            near(bytes[1], 1);
            near(bytes[2], 0);
        }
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
        assert_eq!(of_folder(&dir.path().join("gone")), None);
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let closed = dir.path().join("closed");
            fs::create_dir(&closed).unwrap();
            fs::set_permissions(&closed, fs::Permissions::from_mode(0o000)).unwrap();
            // The administrator may read it anyway.
            let readable = fs::read_dir(&closed).is_ok();
            assert_eq!(of_folder(dir.path()).unwrap().at_least, !readable);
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
