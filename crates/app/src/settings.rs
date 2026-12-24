//! The app's own settings file.

use std::{
    collections::{BTreeSet, HashSet},
    fs::{self, File},
    io::{ErrorKind, Write},
    path::{Path, PathBuf},
};

use serde::{Deserialize, Serialize};

/// The same folder as the first release used, so that nobody loses settings.
const FOLDER: &str = "tech.milanjovanovic.leftovers";
const FILE_NAME: &str = "settings.json";
const MAX_HOURS: u32 = 24 * 365;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Settings {
    /// Folders to search for repositories.
    pub roots: Vec<PathBuf>,
    pub worktree_idle_hours: u32,
    pub process_age_hours: u32,
    /// Ask GitHub about merged pull requests, through `gh`.
    pub github: bool,
    /// Ask GitHub once a day whether there is a newer Leftovers.
    pub updates: bool,
    /// Projects that only show their name, by `Group::key`.
    pub folded: BTreeSet<String>,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            roots: Vec::new(),
            worktree_idle_hours: 72,
            process_age_hours: 24,
            github: false,
            updates: true,
            folded: BTreeSet::new(),
        }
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

/// Where the settings are kept.
#[derive(Debug, Clone)]
pub struct SettingsFile {
    dir: PathBuf,
}

impl SettingsFile {
    /// The file in the person's own config folder.
    pub fn of_this_user() -> Result<Self, String> {
        let config = dirs::config_dir().ok_or("Could not find the folder for settings.")?;
        Ok(Self::in_folder(config.join(FOLDER)))
    }

    pub fn in_folder(dir: PathBuf) -> Self {
        Self { dir }
    }

    /// Defaults when nothing was saved yet. A damaged file is reported once
    /// and kept under another name; after that the defaults apply.
    pub fn load(&self) -> Result<Settings, String> {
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

    /// Returns what was saved, without duplicate folders.
    pub fn save(&self, settings: Settings) -> Result<Settings, String> {
        let settings = settings.check()?;
        write_atomically(&self.dir, &settings)
            .map_err(|error| format!("Could not save the settings: {error}."))?;
        Ok(settings)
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

    fn file() -> (tempfile::TempDir, SettingsFile) {
        let dir = tempfile::tempdir().unwrap();
        // A folder that does not exist yet, as on first launch.
        let file = SettingsFile::in_folder(dir.path().join("config"));
        (dir, file)
    }

    fn root() -> &'static str {
        if cfg!(windows) { r"C:\code" } else { "/code" }
    }

    #[test]
    fn defaults_when_nothing_was_saved() {
        let (_dir, file) = file();
        assert_eq!(
            serde_json::to_value(file.load().unwrap()).unwrap(),
            json!({ "roots": [], "worktreeIdleHours": 72, "processAgeHours": 24, "github": false, "updates": true, "folded": [] })
        );
        assert!(!file.dir.exists(), "reading must not create anything");
    }

    #[test]
    fn reads_the_file_of_the_first_release() {
        let (_dir, file) = file();
        fs::create_dir_all(&file.dir).unwrap();
        let old = json!({ "roots": [root()], "worktreeIdleHours": 24, "processAgeHours": 6 });
        fs::write(file.dir.join(FILE_NAME), old.to_string()).unwrap();
        assert_eq!(
            file.load().unwrap(),
            Settings {
                roots: vec![root().into()],
                worktree_idle_hours: 24,
                process_age_hours: 6,
                ..Settings::default()
            }
        );
        assert!(
            SettingsFile::of_this_user().unwrap().dir.ends_with("tech.milanjovanovic.leftovers")
        );
    }

    #[test]
    fn saves_and_loads() {
        let (_dir, file) = file();
        for hours in [5, 6] {
            let saved = file
                .save(Settings {
                    roots: vec![root().into(), root().into()],
                    worktree_idle_hours: hours,
                    process_age_hours: 7,
                    github: true,
                    updates: false,
                    folded: [root().to_owned()].into(),
                })
                .unwrap();
            assert_eq!(saved.roots, [PathBuf::from(root())], "duplicates are dropped");
            assert_eq!(saved.worktree_idle_hours, hours);
            assert_eq!(file.load().unwrap(), saved);
        }
        assert_eq!(fs::read_dir(&file.dir).unwrap().count(), 1, "no temporary file is left");
    }

    #[test]
    fn refuses_bad_values_and_keeps_the_old_file() {
        let (_dir, file) = file();
        let good = Settings { roots: vec![root().into()], ..Settings::default() };
        file.save(good.clone()).unwrap();
        for bad in [
            Settings { roots: vec!["code".into()], ..good.clone() },
            Settings { roots: vec!["".into()], ..good.clone() },
            Settings { worktree_idle_hours: 0, ..good.clone() },
            Settings { process_age_hours: 24 * 365 + 1, ..good.clone() },
        ] {
            assert!(file.save(bad.clone()).is_err(), "{bad:?} was accepted");
            assert_eq!(file.load().unwrap(), good);
        }
    }

    #[test]
    fn keeps_damaged_files() {
        let (_dir, file) = file();
        fs::create_dir_all(&file.dir).unwrap();
        for (content, backup) in [
            ("{ not json", "settings.json.bak"),
            (r#"{"processAgeHours":0}"#, "settings.json.bak2"),
            (r#"{"processAgeHours":-1}"#, "settings.json.bak3"),
            (r#"{"processAgeHours":"soon"}"#, "settings.json.bak4"),
            (r#""nonsense""#, "settings.json.bak5"),
        ] {
            fs::write(file.dir.join(FILE_NAME), content).unwrap();
            let error = file.load().unwrap_err();
            assert!(error.contains(backup), "{error}");
            assert_eq!(fs::read_to_string(file.dir.join(backup)).unwrap(), content);
            assert_eq!(file.load().unwrap(), Settings::default());
        }
    }

    #[test]
    fn says_what_it_could_not_read_or_save() {
        let (dir, file) = file();
        fs::create_dir_all(file.dir.join(FILE_NAME)).unwrap();
        assert!(file.load().unwrap_err().starts_with("Could not read "));
        let blocked = SettingsFile::in_folder(dir.path().join("file").join("config"));
        fs::write(dir.path().join("file"), "").unwrap();
        let error = blocked.save(Settings::default()).unwrap_err();
        assert!(error.starts_with("Could not save the settings: "), "{error}");
    }
}
