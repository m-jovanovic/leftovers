//! The last results, kept so that the window has something to show at once.
//!
//! The file is small and read in one go, before the window opens:
//!
//! - Every text is in it once. A list says so many times "Clean, all pushed"
//!   and the same folder that most texts are a number of one or two bytes.
//! - Those texts are sorted, and each one only holds what differs from the one
//!   before, because paths start alike. Ids of Docker take half their length.
//! - Times count back from the scan, numbers take as many bytes as they need,
//!   and yes, no and a status are one or two bits.
//!
//! It starts with a checksum that also covers the shape of the data. A file
//! that is damaged or from a version with other fields counts as no file.

use std::{
    collections::HashMap,
    fs,
    io::Write,
    path::{Path, PathBuf},
    sync::Mutex,
};

use leftovers::{cleanup::Target, disk::Size, model::*};

use crate::{APP_ID, store::Sizes};

const FILE_NAME: &str = "last-scan";
/// Change it when the same fields are written in another way.
const FORMAT: u8 = 1;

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
    /// losing it in a crash costs nothing, and the checksum notices.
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
pub fn pack(report: &Report, sizes: &Sizes, done: &Vec<Target>) -> Vec<u8> {
    let mut report = report.clone();
    let origin = report.scanned_at;
    for process in report.projects.iter_mut().flat_map(|project| &mut project.processes) {
        process.command = String::new();
    }

    // Once to collect the texts, and again when each has its number.
    let mut first = Writer { origin, ..Writer::default() };
    report.write(&mut first);
    sizes.write(&mut first);
    done.write(&mut first);
    let mut texts: Vec<String> = first.numbers.into_keys().collect();
    texts.sort_unstable();
    let mut writer = Writer { origin, ..Writer::default() };
    writer.number(zigzag(origin));
    writer.texts(&texts);
    writer.numbers = texts.into_iter().zip(0..).collect();
    report.write(&mut writer);
    sizes.write(&mut writer);
    done.write(&mut writer);

    let mut packed = vec![0; 8];
    packed.extend((writer.bytes.len() as u32).to_le_bytes());
    packed.append(&mut writer.bytes);
    packed.append(&mut writer.bits);
    let sum = checksum(&packed[8..]);
    packed[..8].copy_from_slice(&sum.to_le_bytes());
    packed
}

pub fn unpack(packed: &[u8]) -> Option<Saved> {
    let (sum, rest) = packed.split_first_chunk::<8>()?;
    if checksum(rest) != u64::from_le_bytes(*sum) {
        return None;
    }
    let (length, rest) = rest.split_first_chunk::<4>()?;
    let (bytes, bits) = rest.split_at_checked(u32::from_le_bytes(*length) as usize)?;
    let mut reader = Reader { bytes, bits, ..Reader::default() };
    reader.origin = unzigzag(reader.number()?);
    reader.texts()?;
    Some(Saved {
        report: Stored::read(&mut reader)?,
        sizes: Stored::read(&mut reader)?,
        done: Stored::read(&mut reader)?,
    })
}

/// FNV-1a, over the shape of the data and then the data.
fn checksum(bytes: &[u8]) -> u64 {
    [FORMAT].iter().chain(SHAPE.as_bytes()).chain(bytes).fold(0xcbf2_9ce4_8422_2325, |sum, byte| {
        (sum ^ u64::from(*byte)).wrapping_mul(0x100_0000_01b3)
    })
}

#[derive(Default)]
struct Writer {
    origin: i64,
    bytes: Vec<u8>,
    bits: Vec<u8>,
    bit: usize,
    numbers: HashMap<String, u64>,
}

impl Writer {
    /// Seven bits to a byte, so small numbers take one.
    fn number(&mut self, mut number: u64) {
        while number >= 0x80 {
            self.bytes.push(number as u8 | 0x80);
            number >>= 7;
        }
        self.bytes.push(number as u8);
    }

    fn flag(&mut self, on: bool) {
        if self.bit.is_multiple_of(8) {
            self.bits.push(0);
        }
        if let Some(last) = self.bits.last_mut() {
            *last |= u8::from(on) << (self.bit % 8);
        }
        self.bit += 1;
    }

    /// One of at most four.
    fn choice(&mut self, choice: u8) {
        self.flag(choice & 1 != 0);
        self.flag(choice & 2 != 0);
    }

    fn text(&mut self, text: &str) {
        let next = self.numbers.len() as u64;
        let number = match self.numbers.get(text) {
            Some(number) => *number,
            None => {
                self.numbers.insert(text.to_owned(), next);
                next
            }
        };
        self.number(number);
    }

    fn texts(&mut self, sorted: &[String]) {
        self.number(sorted.len() as u64);
        let mut before = "";
        for text in sorted {
            let same = text.bytes().zip(before.bytes()).take_while(|(a, b)| a == b).count();
            let rest = &text.as_bytes()[same..];
            self.number(same as u64);
            let halved = halve(rest);
            self.number((rest.len() as u64) << 1 | u64::from(halved.is_some()));
            self.bytes.extend(halved.as_deref().unwrap_or(rest));
            before = text;
        }
    }
}

/// Two digits to a byte, if it is all digits of a hash.
fn halve(text: &[u8]) -> Option<Vec<u8>> {
    let digit = |byte: u8| match byte {
        b'0'..=b'9' => Some(byte - b'0'),
        b'a'..=b'f' => Some(byte - b'a' + 10),
        _ => None,
    };
    let (pairs, []) = text.as_chunks::<2>() else { return None };
    pairs.iter().map(|[high, low]| Some(digit(*high)? << 4 | digit(*low)?)).collect()
}

/// `None` from any of these means that the file makes no sense.
#[derive(Default)]
struct Reader<'a> {
    origin: i64,
    bytes: &'a [u8],
    bits: &'a [u8],
    bit: usize,
    /// All texts in a row, and where each one ends.
    text: String,
    ends: Vec<usize>,
}

impl<'a> Reader<'a> {
    fn number(&mut self) -> Option<u64> {
        let mut number = 0;
        for shift in (0..64).step_by(7) {
            let (byte, rest) = self.bytes.split_first()?;
            self.bytes = rest;
            number |= u64::from(byte & 0x7f) << shift;
            if byte & 0x80 == 0 {
                return Some(number);
            }
        }
        None
    }

    fn take(&mut self, length: usize) -> Option<&'a [u8]> {
        let (taken, rest) = self.bytes.split_at_checked(length)?;
        self.bytes = rest;
        Some(taken)
    }

    fn flag(&mut self) -> Option<bool> {
        let byte = self.bits.get(self.bit / 8)?;
        let on = byte >> (self.bit % 8) & 1 == 1;
        self.bit += 1;
        Some(on)
    }

    fn choice(&mut self) -> Option<u8> {
        Some(u8::from(self.flag()?) | u8::from(self.flag()?) << 1)
    }

    fn text(&mut self) -> Option<&str> {
        let number = usize::try_from(self.number()?).ok()?;
        let start = if number == 0 { 0 } else { *self.ends.get(number - 1)? };
        self.text.get(start..*self.ends.get(number)?)
    }

    fn texts(&mut self) -> Option<()> {
        let mut all: Vec<u8> = Vec::with_capacity(self.bytes.len() * 2);
        let mut start = 0;
        for _ in 0..self.number()? {
            let same = usize::try_from(self.number()?).ok()?;
            let length = self.number()?;
            let (length, halved) = (usize::try_from(length >> 1).ok()?, length & 1 == 1);
            let end = all.len();
            if same > end - start {
                return None;
            }
            all.extend_from_within(start..start + same);
            if halved {
                let digit = |half: u8| b"0123456789abcdef"[usize::from(half)];
                let pairs = self.take(length / 2)?.iter();
                all.extend(pairs.flat_map(|byte| [digit(byte >> 4), digit(byte & 15)]));
            } else {
                all.extend(self.take(length)?);
            }
            start = end;
            self.ends.push(all.len());
        }
        self.text = String::from_utf8(all).ok()?;
        Some(())
    }
}

trait Stored: Sized {
    fn write(&self, to: &mut Writer);
    fn read(from: &mut Reader) -> Option<Self>;
}

impl Stored for bool {
    fn write(&self, to: &mut Writer) {
        to.flag(*self);
    }

    fn read(from: &mut Reader) -> Option<Self> {
        from.flag()
    }
}

macro_rules! numbers {
    ($($kind:ty)*) => {$(
        impl Stored for $kind {
            fn write(&self, to: &mut Writer) {
                to.number(u64::from(*self));
            }

            fn read(from: &mut Reader) -> Option<Self> {
                from.number()?.try_into().ok()
            }
        }
    )*};
}
numbers!(u16 u32 u64);

/// Always a time.
impl Stored for i64 {
    fn write(&self, to: &mut Writer) {
        to.number(zigzag(to.origin.wrapping_sub(*self)));
    }

    fn read(from: &mut Reader) -> Option<Self> {
        Some(from.origin.wrapping_sub(unzigzag(from.number()?)))
    }
}

/// Small numbers stay small, also below zero.
fn zigzag(number: i64) -> u64 {
    (number << 1 ^ number >> 63) as u64
}

fn unzigzag(number: u64) -> i64 {
    (number >> 1) as i64 ^ -((number & 1) as i64)
}

impl Stored for String {
    fn write(&self, to: &mut Writer) {
        to.text(self);
    }

    fn read(from: &mut Reader) -> Option<Self> {
        from.text().map(str::to_owned)
    }
}

/// One that is not Unicode looks odd until the next scan is done.
impl Stored for PathBuf {
    fn write(&self, to: &mut Writer) {
        to.text(&Path::to_string_lossy(self));
    }

    fn read(from: &mut Reader) -> Option<Self> {
        from.text().map(Self::from)
    }
}

impl<T: Stored> Stored for Option<T> {
    fn write(&self, to: &mut Writer) {
        to.flag(self.is_some());
        if let Some(value) = self {
            value.write(to);
        }
    }

    fn read(from: &mut Reader) -> Option<Self> {
        if from.flag()? { T::read(from).map(Some) } else { Some(None) }
    }
}

impl<T: Stored> Stored for Vec<T> {
    fn write(&self, to: &mut Writer) {
        to.number(self.len() as u64);
        self.iter().for_each(|item| item.write(to));
    }

    fn read(from: &mut Reader) -> Option<Self> {
        (0..from.number()?).map(|_| T::read(from)).collect()
    }
}

impl Stored for Sizes {
    fn write(&self, to: &mut Writer) {
        to.number(self.len() as u64);
        for (target, size) in self {
            target.write(to);
            size.write(to);
        }
    }

    fn read(from: &mut Reader) -> Option<Self> {
        (0..from.number()?).map(|_| Some((Target::read(from)?, Size::read(from)?))).collect()
    }
}

impl Stored for Target {
    fn write(&self, to: &mut Writer) {
        match self {
            Self::Worktree(path) => {
                to.choice(0);
                path.write(to);
            }
            Self::Process { pid, started_at } => {
                to.choice(1);
                pid.write(to);
                started_at.write(to);
            }
            Self::Container(id) => {
                to.choice(2);
                id.write(to);
            }
            Self::Volume(name) => {
                to.choice(3);
                name.write(to);
            }
        }
    }

    fn read(from: &mut Reader) -> Option<Self> {
        Some(match from.choice()? {
            0 => Self::Worktree(Stored::read(from)?),
            1 => Self::Process { pid: Stored::read(from)?, started_at: Stored::read(from)? },
            2 => Self::Container(Stored::read(from)?),
            _ => Self::Volume(Stored::read(from)?),
        })
    }
}

/// Lists every field once, in the order they are written. A field that is
/// missing here, or has another type, does not compile, and any change to the
/// list changes `SHAPE`, so that an older file is not mistaken for a new one.
macro_rules! stored {
    (
        $(enum $choice:ident { $($variant:ident),* $(,)? })*
        $(struct $name:ident { $($field:ident: $kind:ty),* $(,)? })*
    ) => {
        const SHAPE: &str = stringify!(
            $($choice { $($variant)* })* $($name { $($field: $kind),* })*
        );
        $(impl Stored for $choice {
            fn write(&self, to: &mut Writer) {
                match self {
                    $(Self::$variant => to.choice(Self::$variant as u8),)*
                }
            }

            fn read(from: &mut Reader) -> Option<Self> {
                let choice = from.choice()?;
                [$(Self::$variant),*].into_iter().find(|one| *one as u8 == choice)
            }
        })*
        $(impl Stored for $name {
            fn write(&self, to: &mut Writer) {
                let Self { $($field),* } = self;
                $(<$kind as Stored>::write($field, to);)*
            }

            fn read(from: &mut Reader) -> Option<Self> {
                Some(Self { $($field: <$kind as Stored>::read(from)?),* })
            }
        })*
    };
}

stored! {
    enum Status { InUse, ProbablyDone, Unknown }
    enum Agent { ClaudeCode, Codex, Cursor, Unknown }

    struct Report {
        schema_version: u32,
        scanned_at: i64,
        duration_ms: u64,
        limits: Limits,
        projects: Vec<Project>,
        other: Docker,
        warnings: Vec<String>,
    }
    struct Limits { worktree_idle_hours: u32, process_age_hours: u32 }
    struct Project {
        path: PathBuf,
        name: String,
        worktrees: Vec<Worktree>,
        processes: Vec<Process>,
        docker: Docker,
    }
    struct Docker { containers: Vec<Container>, volumes: Vec<Volume> }
    struct Worktree {
        path: PathBuf,
        name: String,
        branch: Option<String>,
        head: Option<String>,
        agent: Agent,
        status: Status,
        reason: String,
        last_activity_at: Option<i64>,
        changed_files: Option<u32>,
        untracked_files: Option<u32>,
        unpushed_commits: Option<u32>,
        locked: bool,
        lock_reason: Option<String>,
        folder_missing: bool,
        merged_pr: Option<PullRequest>,
    }
    struct Process {
        pid: u32,
        name: String,
        command: String,
        cwd: PathBuf,
        worktree_path: Option<PathBuf>,
        agent: Agent,
        status: Status,
        reason: String,
        started_at: Option<i64>,
        started_by: Option<String>,
        ports: Vec<Port>,
        children: Vec<Member>,
        memory_bytes: u64,
        folder_missing: bool,
    }
    struct Port { port: u16, pid: u32, exposed: bool, connections: u32 }
    struct Member { pid: u32, started_at: Option<i64> }
    struct PullRequest { number: u64, title: String, url: String, merged_at: i64 }
    struct Container {
        id: String,
        name: String,
        image: String,
        status: Status,
        reason: String,
        agent: Agent,
        running: bool,
        removes_itself: bool,
        created_at: Option<i64>,
        changed_at: Option<i64>,
        folder: Option<PathBuf>,
        folder_missing: bool,
        worktree_path: Option<PathBuf>,
        compose_project: Option<String>,
        ports: Vec<u16>,
        volumes: Vec<String>,
    }
    struct Volume {
        name: String,
        status: Status,
        reason: String,
        agent: Agent,
        created_at: Option<i64>,
        anonymous: bool,
        compose_project: Option<String>,
        used_by: Vec<String>,
    }
    struct Size { bytes: u64, at_least: bool }
}

#[cfg(test)]
mod tests {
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
        let plain = json(&report).to_string().len();
        assert!(packed.len() * 3 < plain, "{} of {plain}", packed.len());
    }

    #[test]
    fn notices_every_kind_of_damage() {
        let (report, sizes, done) = example();
        let packed = pack(&report, &sizes, &done);
        for length in 0..packed.len() {
            assert!(unpack(&packed[..length]).is_none(), "cut at {length}");
        }
        for at in 0..packed.len() {
            let mut damaged = packed.clone();
            damaged[at] ^= 0x10;
            assert!(unpack(&damaged).is_none(), "changed at {at}");
            // Also when the checksum agrees, it must not panic.
            let sum = checksum(&damaged[8..]);
            damaged[..8].copy_from_slice(&sum.to_le_bytes());
            let _ = unpack(&damaged);
        }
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

    /// What it takes on a busy machine:
    /// `cargo test --release -p leftovers-app busy_machine -- --ignored --nocapture`
    #[test]
    #[ignore = "measures, checks nothing"]
    fn busy_machine() {
        let hash = |seed: u64| {
            let part = |n| checksum(format!("{seed} {n}").as_bytes());
            (0..4).map(|n| format!("{:016x}", part(n))).collect::<String>()
        };
        let mut sizes = Sizes::new();
        let mut projects = Vec::new();
        for p in 0..30 {
            let folder = format!(r"C:\Users\sam\source\repos\work\{}-service", &hash(p)[..6]);
            let worktrees = (0..10).map(|w| {
                let seed = p * 100 + w;
                let name = format!("fix-{}-{}", &hash(seed)[..5], &hash(seed)[6..11]);
                let path = PathBuf::from(format!(r"{folder}\.claude\worktrees\{name}"));
                let size = Size { bytes: checksum(name.as_bytes()) >> 35, at_least: false };
                sizes.insert(Target::Worktree(path.clone()), size);
                Worktree {
                    path,
                    branch: Some(format!("worktree-{name}")),
                    head: Some(hash(seed)[..7].into()),
                    reason: format!("Clean, all pushed, idle {w} days"),
                    last_activity_at: Some(now() - (checksum(name.as_bytes()) >> 32) as i64),
                    ..worktree(&name, Status::ProbablyDone)
                }
            });
            let worktrees: Vec<_> = worktrees.collect();
            let processes = (0..2).map(|n| Process {
                cwd: folder.clone().into(),
                command: format!(r"node {folder}\node_modules\vite\bin\vite.js --port 5173"),
                ..process((p * 4 + n) as u32, Status::Unknown)
            });
            let processes = processes.collect();
            projects.push(Project { path: folder.into(), ..project("web", worktrees, processes) });
        }
        let mut report = report(projects);
        for n in 0..700 {
            let mut one = volume(&hash(n + 9000), Status::ProbablyDone);
            one.anonymous = true;
            sizes.insert(
                Target::Volume(one.name.clone()),
                Size { bytes: hash(n).len() as u64 * n * 90_001, at_least: false },
            );
            report.other.volumes.push(one);
        }
        for n in 0..100 {
            let mut one = container(&hash(n + 90_000), Status::Unknown);
            one.volumes = vec![report.other.volumes[n as usize].name.clone()];
            report.other.containers.push(one);
        }
        let fastest = |work: &dyn Fn()| {
            let time = || {
                let start = std::time::Instant::now();
                work();
                start.elapsed()
            };
            (0..50).map(|_| time()).min().unwrap()
        };
        let done = sizes.keys().cloned().collect();
        let packed = pack(&report, &sizes, &done);
        let text = json(&report).to_string();
        println!("packed: {} bytes, JSON without sizes: {} bytes", packed.len(), text.len());
        println!("pack {:?}", fastest(&|| drop(pack(&report, &sizes, &done))));
        println!("unpack {:?}", fastest(&|| drop(unpack(&packed))));
        println!(
            "parse JSON {:?}",
            fastest(&|| drop(serde_json::from_str::<serde_json::Value>(&text)))
        );
        println!("group {:?}", fastest(&|| drop(crate::items::group_report(&report))));
        let plan = |target: &Target| drop(leftovers::cleanup::plan(&report, target));
        println!("plans {:?}", fastest(&|| sizes.keys().for_each(plan)));
    }
}
