//! What the app remembers: one small JSON file in the user's config folder.

use std::{
    collections::HashSet,
    fs::{self, File},
    io::{ErrorKind, Write},
    path::{Path, PathBuf},
    sync::Mutex,
};

use serde::{Deserialize, Serialize};

const FILE_NAME: &str = "settings.json";
const MAX_HOURS: u32 = 24 * 365;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Settings {
    /// Folders to search for repositories.
    pub roots: Vec<PathBuf>,
    pub worktree_idle_hours: u32,
    pub process_age_hours: u32,
}

impl Default for Settings {
    fn default() -> Self {
        Self { roots: Vec::new(), worktree_idle_hours: 72, process_age_hours: 24 }
    }
}

impl Settings {
    fn check(mut self) -> Result<Self, String> {
        for root in &self.roots {
            if !root.is_absolute() {
                return Err(format!("\"{}\" is not a full folder path.", root.display()));
            }
        }
        let mut seen = HashSet::new();
        self.roots.retain(|root| seen.insert(root.clone()));

        for (label, hours) in [
            ("The idle time for worktrees", self.worktree_idle_hours),
            ("The running time for processes", self.process_age_hours),
        ] {
            if !(1..=MAX_HOURS).contains(&hours) {
                return Err(format!("{label} must be between 1 hour and 365 days."));
            }
        }
        Ok(self)
    }
}

/// Reads and writes the settings file, one caller at a time.
pub struct Store {
    dir: PathBuf,
    lock: Mutex<()>,
}

impl Store {
    pub fn new(dir: PathBuf) -> Self {
        Self { dir, lock: Mutex::new(()) }
    }

    /// Defaults when nothing was saved yet. A damaged file is reported once
    /// and kept under another name; after that the defaults apply.
    pub fn load(&self) -> Result<Settings, String> {
        let _guard = self.lock();
        let path = self.dir.join(FILE_NAME);
        let bytes = match fs::read(&path) {
            Ok(bytes) => bytes,
            Err(error) if error.kind() == ErrorKind::NotFound => return Ok(Settings::default()),
            Err(error) => return Err(format!("Could not read {}: {error}.", path.display())),
        };

        let problem = match serde_json::from_slice::<Settings>(&bytes) {
            Ok(settings) => match settings.check() {
                Ok(settings) => return Ok(settings),
                Err(problem) => problem,
            },
            Err(error) => format!("It is not valid: {error}."),
        };
        let backup = free_backup_path(&path);
        fs::rename(&path, &backup).map_err(|error| {
            format!("The settings file {} is damaged. {problem} ({error})", path.display())
        })?;
        Err(format!(
            "The settings file was damaged, so the defaults apply now. {problem} The old file is kept as {}.",
            backup.display()
        ))
    }

    /// Takes the page's value as it came, so that a wrong type gets a plain
    /// message too.
    pub fn save(&self, value: serde_json::Value) -> Result<Settings, String> {
        let settings = serde_json::from_value::<Settings>(value)
            .map_err(|error| format!("These settings are not valid: {error}."))?
            .check()?;
        let _guard = self.lock();
        write_atomically(&self.dir, &settings)
            .map_err(|error| format!("Could not save the settings: {error}."))?;
        Ok(settings)
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, ()> {
        self.lock.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
    }
}

/// Writes a new file and moves it into place, so a crash never leaves half a file.
fn write_atomically(dir: &Path, settings: &Settings) -> std::io::Result<()> {
    fs::create_dir_all(dir)?;
    let temporary = dir.join(format!("{FILE_NAME}.tmp"));
    let mut file = File::create(&temporary)?;
    file.write_all(&serde_json::to_vec_pretty(settings)?)?;
    file.sync_all()?;
    drop(file);
    fs::rename(&temporary, dir.join(FILE_NAME))
}

/// `settings.json.bak`, or a numbered one so that no earlier copy is lost.
fn free_backup_path(path: &Path) -> PathBuf {
    let first = path.with_extension("json.bak");
    std::iter::once(first.clone())
        .chain((2..100).map(|n| path.with_extension(format!("json.bak{n}"))))
        .find(|candidate| !candidate.exists())
        .unwrap_or(first)
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    fn store() -> (tempfile::TempDir, Store) {
        let dir = tempfile::tempdir().unwrap();
        // A folder that does not exist yet, as on first launch.
        let store = Store::new(dir.path().join("config"));
        (dir, store)
    }

    fn root() -> &'static str {
        if cfg!(windows) { r"C:\code" } else { "/code" }
    }

    #[test]
    fn defaults_when_nothing_was_saved() {
        let (_dir, store) = store();
        let settings = store.load().unwrap();
        assert_eq!(
            serde_json::to_value(settings).unwrap(),
            json!({ "roots": [], "worktreeIdleHours": 72, "processAgeHours": 24 })
        );
        assert!(!store.dir.exists(), "reading must not create anything");
    }

    #[test]
    fn saves_and_loads() {
        let (_dir, store) = store();
        for hours in [5, 6] {
            let value = json!({ "roots": [root(), root()], "worktreeIdleHours": hours, "processAgeHours": 7 });
            let saved = store.save(value).unwrap();
            assert_eq!(saved.roots, [PathBuf::from(root())], "duplicates are dropped");
            assert_eq!(saved.worktree_idle_hours, hours);
            assert_eq!(store.load().unwrap(), saved);
        }
        assert_eq!(fs::read_dir(&store.dir).unwrap().count(), 1, "no temporary file is left");
    }

    #[test]
    fn refuses_bad_values_and_keeps_the_old_file() {
        let (_dir, store) = store();
        let good = store.save(json!({ "roots": [root()] })).unwrap();
        for bad in [
            json!({ "roots": ["code"] }),
            json!({ "roots": [""] }),
            json!({ "worktreeIdleHours": 0 }),
            json!({ "processAgeHours": 24 * 365 + 1 }),
            json!({ "processAgeHours": -1 }),
            json!({ "processAgeHours": "soon" }),
            json!("nonsense"),
        ] {
            assert!(store.save(bad.clone()).is_err(), "{bad} was accepted");
            assert_eq!(store.load().unwrap(), good);
        }
    }

    #[test]
    fn keeps_damaged_files() {
        let (_dir, store) = store();
        fs::create_dir_all(&store.dir).unwrap();
        for (content, backup) in [
            ("{ not json", "settings.json.bak"),
            (r#"{"processAgeHours":0}"#, "settings.json.bak2"),
        ] {
            fs::write(store.dir.join(FILE_NAME), content).unwrap();
            let error = store.load().unwrap_err();
            assert!(error.contains(backup), "{error}");
            assert_eq!(fs::read_to_string(store.dir.join(backup)).unwrap(), content);
            assert_eq!(store.load().unwrap(), Settings::default());
        }
    }
}
