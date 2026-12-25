//! The last results, kept so that the window has something to show at once.

use std::{fs, io::Write, path::PathBuf, sync::Mutex};

use leftovers::{cleanup::Target, disk::Size, model::Report};

use crate::{APP_ID, store::Sizes};

const FILE_NAME: &str = "last-scan";
/// Change it with any change to what is kept. Another number counts as no file.
const FORMAT: u32 = 2;

/// What is kept.
#[derive(Debug, Clone)]
pub struct Saved {
    pub report: Report,
    pub sizes: Sizes,
    /// What was probably done and could be cleaned up. Finding that out again
    /// takes longer than everything else here.
    pub done: Vec<Target>,
}

/// Where the results are kept.
pub struct SavedFile {
    dir: PathBuf,
    writing: Mutex<()>,
}

impl SavedFile {
    /// In the person's own folder for things that may be deleted at any time.
    pub fn of_this_user() -> Option<Self> {
        Some(Self::in_folder(dirs::cache_dir()?.join(APP_ID)))
    }

    fn in_folder(dir: PathBuf) -> Self {
        Self { dir, writing: Mutex::new(()) }
    }

    pub fn load(&self) -> Option<Saved> {
        unpack(&fs::read(self.dir.join(FILE_NAME)).ok()?)
    }

    /// Puts a new file in the place of the old one. Not flushed to the disk:
    /// losing it in a crash costs nothing, and half a file is not read.
    pub fn save(&self, packed: &[u8]) -> std::io::Result<()> {
        let _one_at_a_time = self.writing.lock();
        fs::create_dir_all(&self.dir)?;
        let temporary = self.dir.join(format!("{FILE_NAME}.tmp"));
        // Made anew, for the permissions.
        let _ = fs::remove_file(&temporary);
        let mut options = fs::OpenOptions::new();
        options.write(true).create_new(true);
        #[cfg(unix)]
        std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
        options.open(&temporary)?.write_all(packed)?;
        fs::rename(&temporary, self.dir.join(FILE_NAME))
    }
}

/// Everything but the command lines of processes, which may hold passwords.
pub fn pack(report: &Report, sizes: &Sizes, done: &[Target]) -> Vec<u8> {
    let mut report = report.clone();
    for process in report.projects.iter_mut().flat_map(|project| &mut project.processes) {
        process.command = String::new();
    }
    // A list, because in JSON only a text can be a key.
    let sizes: Vec<_> = sizes.iter().collect();
    serde_json::to_vec(&(FORMAT, report, sizes, done)).unwrap_or_default()
}

pub fn unpack(packed: &[u8]) -> Option<Saved> {
    type Kept = (u32, Report, Vec<(Target, Size)>, Vec<Target>);
    let (format, report, sizes, done): Kept = serde_json::from_slice(packed).ok()?;
    (format == FORMAT).then(|| Saved { report, sizes: sizes.into_iter().collect(), done })
}

#[cfg(test)]
mod tests {
    use leftovers::model::{Member, Status};

    use super::*;
    use crate::{fixtures::*, sample};

    fn example() -> (Report, Sizes, Vec<Target>) {
        let report = sample::report("default");
        let mut sizes = Sizes::new();
        for (at, project) in report.projects.iter().enumerate() {
            for worktree in &project.worktrees {
                let size = Size { bytes: 123_456_789 << at, at_least: at % 2 == 0 };
                sizes.insert(Target::Worktree(worktree.path.clone()), size);
            }
            for process in &project.processes {
                let target = Target::Process { pid: process.pid, started_at: process.started_at };
                sizes.insert(target, Size::default());
            }
        }
        sizes.insert(Target::Container("ab".repeat(32)), Size::default());
        sizes.insert(Target::Volume("Größe-数据".into()), Size::default());
        let done = sizes.keys().cloned().collect();
        (report, sizes, done)
    }

    fn json(report: &Report) -> serde_json::Value {
        serde_json::to_value(report).unwrap()
    }

    #[test]
    fn reads_back_everything_but_command_lines() {
        let (mut report, sizes, done) = example();
        let mut odd = process(1, Status::Unknown);
        odd.command = "vite --token=hunter2".into();
        // Later than the scan, and as far away as it gets.
        odd.started_at = Some(report.scanned_at + 5);
        odd.children = vec![Member { pid: u32::MAX, started_at: Some(i64::MIN) }];
        odd.memory_bytes = u64::MAX;
        report.projects[0].processes.push(odd);
        let packed = pack(&report, &sizes, &done);
        assert!(!packed.windows(7).any(|part| part == b"hunter2"), "commands may hold secrets");

        let read = unpack(&packed).unwrap();
        for process in report.projects.iter_mut().flat_map(|project| &mut project.processes) {
            process.command.clear();
        }
        assert_eq!(json(&read.report), json(&report));
        assert_eq!((read.sizes, read.done), (sizes, done));
    }

    #[test]
    fn half_a_file_or_another_format_is_no_file() {
        let (report, sizes, done) = example();
        let packed = pack(&report, &sizes, &done);
        for length in 0..packed.len() {
            assert!(unpack(&packed[..length]).is_none(), "cut at {length}");
        }
        assert!(unpack(&packed).is_some());
        let mut other = packed;
        other[1] = b'9';
        assert!(unpack(&other).is_none());
    }

    #[test]
    fn replaces_the_file() {
        let dir = tempfile::tempdir().unwrap();
        let file = SavedFile::in_folder(dir.path().join("cache"));
        assert!(file.load().is_none());
        let (mut report, sizes, done) = example();
        for at in [1, 2] {
            report.scanned_at = at;
            file.save(&pack(&report, &sizes, &done)).unwrap();
            assert_eq!(file.load().unwrap().report.scanned_at, at);
        }
        assert_eq!(fs::read_dir(&file.dir).unwrap().count(), 1, "no temporary file is left");
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = file.dir.join(FILE_NAME).metadata().unwrap().permissions().mode();
            assert_eq!(mode & 0o777, 0o600, "only for the person themselves");
        }
    }
}
