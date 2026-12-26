//! Finds repositories without searching the whole disk. Only looks at the
//! file system; git itself is asked later.

use std::{
    collections::{HashMap, HashSet},
    fs::{self, File},
    io::{ErrorKind, Read},
    path::{Path, PathBuf},
    sync::Mutex,
};

use crate::{
    agents, in_parallel,
    paths::{contains, home, normalize},
};

/// How far below a chosen folder a repository may be.
const ROOT_DEPTH: usize = 5;
/// Codex uses `<id>/<repo>`, Cursor `<repo>/<id>`; one more to be safe.
const AGENT_DEPTH: usize = 3;
/// Folders looked at in one search before giving up.
const MAX_FOLDERS: usize = 25_000;

/// Dependencies and build output: large, and any repository inside is not
/// one the user works in.
const SKIPPED: &[&str] = &[
    "$RECYCLE.BIN",
    "DerivedData",
    "Pods",
    "System Volume Information",
    "__pycache__",
    "bower_components",
    "build",
    "dist",
    "node_modules",
    "out",
    "target",
    "vendor",
    "venv",
];

/// Folders whose repositories belong to the system, not to a project.
const SYSTEM: &[&str] =
    &["/opt/homebrew", "/usr/local/Homebrew", "/home/linuxbrew/.linuxbrew", "/etc"];

/// Directories that belong to some git repository: main checkouts, or linked
/// worktrees that lead to one. May name the same repository more than once.
#[derive(Debug)]
pub struct Discovery {
    pub repos: Vec<PathBuf>,
    pub warnings: Vec<String>,
}

/// Looks in the folders the user chose and in the agents' own worktree folders.
/// Leaves out the repositories in `known`, and adds the others to it.
pub fn find_repos(roots: &[PathBuf], known: &Mutex<HashSet<PathBuf>>) -> Discovery {
    find(roots, &agents::worktree_folders(), home().as_deref(), MAX_FOLDERS, known)
}

/// The same upwards from `dirs`, such as the folders of running processes.
pub fn repos_above(dirs: &[PathBuf], known: &Mutex<HashSet<PathBuf>>) -> Vec<PathBuf> {
    above(dirs, home().as_deref(), known)
}

fn above(dirs: &[PathBuf], home: Option<&Path>, known: &Mutex<HashSet<PathBuf>>) -> Vec<PathBuf> {
    one_for_each(Upwards { home, known: HashMap::new() }.whole(dirs), known)
}

/// A path for people to read, with the home folder written as `~`.
pub fn display_path(path: &Path) -> String {
    shorten(path, home().as_deref())
}

fn shorten(path: &Path, home: Option<&Path>) -> String {
    let Some(home) = home.filter(|home| home.parent().is_some() && contains(home, path)) else {
        return path.display().to_string();
    };
    let below = path.components().skip(home.components().count());
    Path::new("~")
        .join(below.collect::<PathBuf>())
        .display()
        .to_string()
        .trim_end_matches(['/', '\\'])
        .to_string()
}

fn find(
    roots: &[PathBuf],
    agent_folders: &[PathBuf],
    home: Option<&Path>,
    max_folders: usize,
    known: &Mutex<HashSet<PathBuf>>,
) -> Discovery {
    let show = |path: &Path| shorten(path, home);
    let mut warnings = Vec::new();
    let mut found = Vec::new();
    let mut upwards = Upwards { home, known: HashMap::new() };

    let mut starts: Vec<PathBuf> = Vec::new();
    for root in roots {
        let root = normalize(root);
        if starts.contains(&root) {
            continue;
        }
        match fs::read_dir(&root) {
            Ok(_) => {
                // The folder itself is looked at by the walk below.
                found.extend(root.parent().and_then(|parent| upwards.nearest(parent)));
                starts.push(root);
            }
            Err(error) => warnings.push(match error.kind() {
                ErrorKind::NotFound => format!("{} does not exist.", show(&root)),
                ErrorKind::NotADirectory => format!("{} is not a folder.", show(&root)),
                ErrorKind::PermissionDenied => {
                    format!("No permission to look inside {}.", show(&root))
                }
                _ => format!("Could not look inside {}: {error}.", show(&root)),
            }),
        }
    }

    let chosen = walk(&starts, ROOT_DEPTH, max_folders, home, |path| is_skipped(path, home));
    if chosen.unreadable > 0 {
        warnings.push(format!(
            "Could not look inside {} below the chosen folders.",
            count(chosen.unreadable)
        ));
    }
    let agent_folders: Vec<PathBuf> =
        agent_folders.iter().map(|folder| normalize(folder)).filter(|dir| dir.is_dir()).collect();
    // Worktrees here are named after any repository, so no name is skipped.
    let agents = walk(&agent_folders, AGENT_DEPTH, max_folders, home, |_| false);
    if agents.unreadable > 0 {
        warnings.push(format!(
            "Could not look inside {} in the agents' worktree folders.",
            count(agents.unreadable)
        ));
    }
    if chosen.stopped || agents.stopped {
        warnings.push(format!(
            "Stopped searching after {max_folders} folders, so some repositories may be missing. \
             Choose folders closer to your projects."
        ));
    }
    found.extend(chosen.found);
    found.extend(agents.found);

    let places: Vec<PathBuf> = agent_folders.into_iter().chain(starts).collect();
    warn_about_broken(&found, &places, &show, &mut warnings);

    Discovery { repos: one_for_each(found, known), warnings }
}

/// One folder per repository is enough: git lists the other worktrees.
fn one_for_each(found: Vec<Checkout>, known: &Mutex<HashSet<PathBuf>>) -> Vec<PathBuf> {
    let mut known = known.lock().unwrap();
    let mut repos: Vec<PathBuf> = found
        .into_iter()
        .filter(|checkout| checkout.link != Link::RepoGone)
        .filter(|checkout| known.insert(checkout.common_dir.clone()))
        .map(|checkout| checkout.dir)
        .collect();
    repos.sort();
    repos
}

fn warn_about_broken(
    found: &[Checkout],
    places: &[PathBuf],
    show: &impl Fn(&Path) -> String,
    warnings: &mut Vec<String>,
) {
    let mut counted = HashSet::new();
    for place in places {
        let mut broken = |link: Link| {
            found
                .iter()
                .filter(|checkout| checkout.link == link && contains(place, &checkout.marker))
                .filter(|checkout| counted.insert(checkout.marker.clone()))
                .count()
        };
        let gone = broken(Link::RepoGone);
        let forgotten = broken(Link::Forgotten);
        if gone > 0 {
            let verb = if gone == 1 { "belongs" } else { "belong" };
            warnings.push(format!(
                "{} in {} {verb} to a repository that can no longer be found.",
                count(gone),
                show(place)
            ));
        }
        if forgotten > 0 {
            let (verb, their) = if forgotten == 1 { ("is", "its") } else { ("are", "their") };
            warnings.push(format!(
                "{} in {} {verb} no longer listed as a worktree by {their} repository.",
                count(forgotten),
                show(place)
            ));
        }
    }
}

fn count(folders: usize) -> String {
    if folders == 1 { "1 folder".into() } else { format!("{folders} folders") }
}

/// Whether a repository of its own is in this folder, not counting submodules.
pub(crate) fn is_repository(dir: &Path) -> bool {
    checkout_at(dir).is_some() || is_bare(dir)
}

pub(crate) fn is_skipped(path: &Path, home: Option<&Path>) -> bool {
    let Some(name) = path.file_name() else { return false };
    let name = name.to_string_lossy();
    name.starts_with('.')
        || SKIPPED.contains(&&*name)
        // Application data, on macOS and Windows.
        || (matches!(&*name, "Library" | "AppData") && path.parent() == home)
}

/// Whether tools fill this folder with downloaded repositories, which nobody
/// works in.
pub(crate) fn holds_dependencies(path: &Path) -> bool {
    let Some(name) = path.file_name().and_then(|name| name.to_str()) else { return false };
    SKIPPED.contains(&name)
        || matches!(name, ".build" | ".direnv" | ".nox" | ".terraform" | ".tox" | ".venv")
}

/// A repository here would swallow everything below it: dotfiles kept in the
/// home folder, or a system folder under version control.
fn is_ignored(dir: &Path, home: Option<&Path>) -> bool {
    dir.parent().is_none()
        || home == Some(dir)
        || (cfg!(unix) && SYSTEM.iter().any(|system| contains(Path::new(system), dir)))
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Link {
    Whole,
    /// The repository is there but has dropped this worktree.
    Forgotten,
    RepoGone,
}

#[derive(Debug, Clone)]
struct Checkout {
    /// Where to ask git about the repository.
    dir: PathBuf,
    /// The folder that led here. Differs from `dir` when `Forgotten`.
    marker: PathBuf,
    common_dir: PathBuf,
    link: Link,
}

impl Checkout {
    fn whole(dir: &Path, common_dir: &Path) -> Self {
        Self {
            dir: dir.to_path_buf(),
            marker: dir.to_path_buf(),
            common_dir: normalize(common_dir),
            link: Link::Whole,
        }
    }
}

/// Reads the `.git` in a folder, if it has one. Submodules do not count: they
/// are part of the repository around them.
fn checkout_at(dir: &Path) -> Option<Checkout> {
    let git = dir.join(".git");
    // Anything that exists but cannot be read is left for git to explain.
    let whole = |common_dir: &Path| Some(Checkout::whole(dir, common_dir));
    let kind = fs::metadata(&git).ok()?;
    if kind.is_dir() {
        return if may_exist(&git.join("HEAD")) { whole(&git) } else { None };
    }
    if !kind.is_file() {
        return None;
    }
    let Some(text) = read_short(&git) else { return whole(&git) };
    let target = dir.join(text.strip_prefix("gitdir:")?.trim());

    if may_exist(&target) {
        let common = target.join("commondir");
        if let Some(common) = read_short(&common) {
            return whole(&target.join(common.trim()));
        }
        let mut parts = target.components().map(|part| part.as_os_str());
        let submodule = parts.any(|part| part == ".git") && parts.any(|part| part == "modules");
        return if submodule { None } else { whole(&target) };
    }

    // `<repository>/worktrees/<name>`
    let common = target
        .parent()
        .filter(|parent| parent.ends_with("worktrees"))
        .and_then(Path::parent)
        .filter(|common| may_exist(&common.join("HEAD")))
        .map(normalize);
    let marker = dir.to_path_buf();
    Some(match common {
        Some(common_dir) => {
            let repo = match common_dir.parent() {
                Some(parent) if common_dir.ends_with(".git") => parent.to_path_buf(),
                _ => common_dir.clone(),
            };
            Checkout { dir: repo, marker, common_dir, link: Link::Forgotten }
        }
        None => Checkout { dir: marker.clone(), marker, common_dir: target, link: Link::RepoGone },
    })
}

fn may_exist(path: &Path) -> bool {
    path.try_exists().unwrap_or(true)
}

/// Git's pointer files hold one path, so a long one is something else. So is
/// a pipe, which would keep us waiting.
fn read_short(path: &Path) -> Option<String> {
    fs::metadata(path).ok().filter(fs::Metadata::is_file)?;
    let mut text = String::new();
    File::open(path).ok()?.take(64 * 1024).read_to_string(&mut text).ok()?;
    Some(text)
}

fn is_bare(dir: &Path) -> bool {
    dir.join("HEAD").is_file() && dir.join("objects").is_dir() && dir.join("refs").is_dir()
}

#[derive(Default)]
struct Walk {
    found: Vec<Checkout>,
    unreadable: usize,
    stopped: bool,
}

enum Look {
    Found(Checkout),
    Folders(Vec<PathBuf>),
    Unreadable,
}

/// Searches level by level, so that when the limit is hit, what is missing is
/// what lies deepest.
fn walk(
    starts: &[PathBuf],
    depth: usize,
    max_folders: usize,
    home: Option<&Path>,
    skip: impl Fn(&Path) -> bool + Sync,
) -> Walk {
    let mut walk = Walk::default();
    let mut left = max_folders;
    let mut level = starts.to_vec();
    for remaining in (0..=depth).rev() {
        if level.len() > left {
            level.truncate(left);
            walk.stopped = true;
        }
        left -= level.len();
        let looks = in_parallel(&level, |dir| look(dir, remaining > 0, home, &skip));
        level = Vec::new();
        for look in looks {
            match look {
                Look::Found(checkout) => walk.found.push(checkout),
                Look::Folders(folders) => level.extend(folders),
                Look::Unreadable => walk.unreadable += 1,
            }
        }
    }
    walk
}

fn look(dir: &Path, deeper: bool, home: Option<&Path>, skip: &impl Fn(&Path) -> bool) -> Look {
    if !is_ignored(dir, home) {
        if let Some(checkout) = checkout_at(dir) {
            return Look::Found(checkout);
        }
        if is_bare(dir) {
            return Look::Found(Checkout::whole(dir, dir));
        }
    }
    if !deeper {
        return Look::Folders(Vec::new());
    }
    let Ok(entries) = fs::read_dir(dir) else { return Look::Unreadable };
    let mut folders: Vec<PathBuf> = entries
        .flatten()
        // False for symlinks and junctions, which could lead in circles.
        .filter(|entry| entry.file_type().is_ok_and(|kind| kind.is_dir()))
        .map(|entry| entry.path())
        .filter(|path| !skip(path))
        .collect();
    folders.sort();
    Look::Folders(folders)
}

/// Finds the repository around a folder. Only ever tests for `.git`: listing
/// folders such as Documents makes macOS ask the user for permission.
struct Upwards<'a> {
    home: Option<&'a Path>,
    known: HashMap<PathBuf, Option<Checkout>>,
}

impl Upwards<'_> {
    /// Around each of `dirs`. One in a folder without a repository is not worth
    /// a warning.
    fn whole(&mut self, dirs: &[PathBuf]) -> Vec<Checkout> {
        let mut dirs: Vec<&PathBuf> = dirs.iter().collect();
        dirs.sort();
        dirs.dedup();
        dirs.into_iter()
            .filter_map(|dir| self.nearest(dir))
            .filter(|checkout| checkout.link == Link::Whole)
            .collect()
    }

    fn nearest(&mut self, dir: &Path) -> Option<Checkout> {
        let mut passed = Vec::new();
        let mut answer = None;
        for folder in dir.ancestors() {
            if let Some(known) = self.known.get(folder) {
                answer = known.clone();
                break;
            }
            passed.push(folder.to_path_buf());
            if is_ignored(folder, self.home) {
                break;
            }
            answer = checkout_at(folder);
            if answer.is_some() {
                break;
            }
        }
        for folder in passed {
            self.known.insert(folder, answer.clone());
        }
        answer
    }
}

#[cfg(test)]
mod tests {
    use std::slice;

    use super::*;

    struct Tree {
        _temp: tempfile::TempDir,
        base: PathBuf,
    }

    impl Tree {
        fn new() -> Self {
            let temp = tempfile::tempdir().unwrap();
            let base = normalize(temp.path());
            Self { _temp: temp, base }
        }

        /// Paths are written with `/` and split, so they suit Windows too.
        fn path(&self, path: &str) -> PathBuf {
            path.split('/').fold(self.base.clone(), |base, part| base.join(part))
        }

        fn folder(&self, path: &str) -> PathBuf {
            let path = self.path(path);
            fs::create_dir_all(&path).unwrap();
            path
        }

        fn bare(&self, path: &str) -> PathBuf {
            let dir = self.folder(path);
            fs::create_dir_all(dir.join("objects")).unwrap();
            fs::create_dir_all(dir.join("refs")).unwrap();
            fs::write(dir.join("HEAD"), "ref: refs/heads/main\n").unwrap();
            dir
        }

        fn repo(&self, path: &str) -> PathBuf {
            self.bare(&format!("{path}/.git"));
            self.path(path)
        }

        fn git_file(&self, path: &str, target: &Path) -> PathBuf {
            let dir = self.folder(path);
            fs::write(dir.join(".git"), format!("gitdir: {}\n", target.display())).unwrap();
            dir
        }

        fn worktree(&self, path: &str, git_dir: &str, name: &str) -> PathBuf {
            let entry = self.folder(&format!("{git_dir}/worktrees/{name}"));
            fs::write(entry.join("commondir"), "../..\n").unwrap();
            self.git_file(path, &entry)
        }

        fn roots(&self, roots: &[&str]) -> Discovery {
            let roots: Vec<_> = roots.iter().map(|root| self.path(root)).collect();
            find(&roots, &[], None, 1000, &Mutex::default())
        }
    }

    #[track_caller]
    fn assert_found(found: &Discovery, repos: &[&PathBuf]) {
        assert_eq!(found.repos.iter().collect::<Vec<_>>(), repos);
        assert_eq!(found.warnings, [] as [&str; 0]);
    }

    #[test]
    fn finds_repositories_below_a_root() {
        let tree = Tree::new();
        let api = tree.repo("code/api");
        let deep = tree.repo("code/a/b/c/d");
        tree.repo("code/1/2/3/4/5/too-deep");
        tree.repo("code/api/nested");
        for skipped in [".cache/x", "node_modules/x", "target/x", "vendor/x"] {
            tree.repo(&format!("code/{skipped}"));
        }
        tree.folder("code/empty/.git");
        assert_found(&tree.roots(&["code", "code"]), &[&deep, &api]);
    }

    #[test]
    fn finds_bare_repositories() {
        let tree = Tree::new();
        let bare = tree.bare("code/app.git");
        tree.bare("code/web/.bare");
        let web = tree.git_file("code/web", Path::new("./.bare"));
        tree.worktree("code/web/main", "code/web/.bare", "main");
        assert_found(&tree.roots(&["code"]), &[&bare, &web]);
    }

    #[test]
    fn names_each_repository_once() {
        let tree = Tree::new();
        let app = tree.repo("code/app");
        tree.worktree("code/app-fix", "code/app/.git", "fix");
        assert_found(&tree.roots(&["code"]), &[&app]);
    }

    #[test]
    fn a_root_may_be_a_repository_or_sit_inside_one() {
        let tree = Tree::new();
        let app = tree.repo("app");
        tree.folder("app/src/lib");
        assert_found(&tree.roots(&["app"]), &[&app]);
        assert_found(&tree.roots(&["app/src/lib"]), &[&app]);
    }

    #[test]
    fn says_when_a_root_is_missing_or_not_a_folder() {
        let tree = Tree::new();
        fs::write(tree.path("file"), "").unwrap();
        let found = tree.roots(&["gone", "file"]);
        assert!(found.repos.is_empty());
        assert_eq!(found.warnings.len(), 2, "{:?}", found.warnings);
        assert!(found.warnings[0].ends_with("gone does not exist."));
        assert!(found.warnings[1].contains("file"));
    }

    #[test]
    fn stops_at_the_limit_and_says_so() {
        let tree = Tree::new();
        for n in 0..20 {
            tree.folder(&format!("code/{n:02}/deeper"));
        }
        let near = tree.repo("code/00-near");
        let found = find(&[tree.path("code")], &[], None, 10, &Mutex::default());
        assert_eq!(found.repos, [near]);
        assert_eq!(found.warnings.len(), 1);
        assert!(found.warnings[0].starts_with("Stopped searching after 10 folders"));
    }

    #[cfg(unix)]
    #[test]
    fn does_not_follow_symlinks() {
        let tree = Tree::new();
        tree.repo("elsewhere/app");
        let code = tree.folder("code");
        std::os::unix::fs::symlink(tree.path("elsewhere"), code.join("link")).unwrap();
        std::os::unix::fs::symlink(&code, code.join("loop")).unwrap();
        assert_found(&tree.roots(&["code"]), &[]);
    }

    #[cfg(unix)]
    #[test]
    fn does_not_wait_for_a_pipe() {
        let tree = Tree::new();
        let app = tree.git_file("code/app", Path::new("../elsewhere"));
        let pipe = tree.folder("code/elsewhere").join("commondir");
        assert!(std::process::Command::new("mkfifo").arg(pipe).status().unwrap().success());
        let (sender, receiver) = std::sync::mpsc::channel();
        std::thread::spawn(move || sender.send(tree.roots(&["code"])));
        let found = receiver.recv_timeout(std::time::Duration::from_secs(20)).expect("it hangs");
        assert_found(&found, &[&app]);
    }

    #[test]
    fn agent_folders_lead_to_their_repositories() {
        let tree = Tree::new();
        tree.repo("code/app");
        // A name that would be skipped below a chosen folder.
        let first = tree.worktree("codex/a1/target", "code/app/.git", "target");
        tree.worktree("codex/b2/app", "code/app/.git", "app");
        let folders = [tree.path("codex"), tree.path("cursor")];
        assert_found(&find(&[], &folders, None, 1000, &Mutex::default()), &[&first]);
    }

    #[test]
    fn broken_worktrees_get_one_warning_each_kind() {
        let tree = Tree::new();
        let app = tree.repo("code/app");
        for id in ["a", "b", "c"] {
            let gone = tree.path("deleted/.git/worktrees").join(id);
            tree.git_file(&format!("home/.codex/worktrees/{id}/old"), &gone);
        }
        tree.git_file("home/.codex/worktrees/d/app", &tree.path("code/app/.git/worktrees/pruned"));
        let home = tree.path("home");
        let codex = tree.path("home/.codex/worktrees");
        // Chosen as a root as well: still counted once.
        let found = find(
            slice::from_ref(&codex),
            slice::from_ref(&codex),
            Some(&home),
            1000,
            &Mutex::default(),
        );
        assert_eq!(found.repos, [app]);
        let place = Path::new("~").join(".codex").join("worktrees").display().to_string();
        assert_eq!(
            found.warnings,
            [
                format!("3 folders in {place} belong to a repository that can no longer be found."),
                format!("1 folder in {place} is no longer listed as a worktree by its repository."),
            ]
        );
    }

    #[test]
    fn processes_lead_to_the_repository_around_them() {
        let tree = Tree::new();
        let app = tree.repo("home/code/app");
        tree.bare("home/code/app/.git/modules/lib");
        let lib = tree.git_file("home/code/app/lib", &tree.path("home/code/app/.git/modules/lib"));
        let dirs = [
            app.clone(),
            lib,
            tree.folder("home/code/app/web/src"),
            tree.folder("home/code"),
            tree.path("home/code/app/deleted/folder"),
        ];
        let known = Mutex::default();
        assert_eq!(above(&dirs, None, &known), [app]);
        // Whoever comes second leaves it out.
        assert_found(&find(&[tree.path("home")], &[], None, 1000, &known), &[]);
        assert!(above(&dirs, None, &known).is_empty());
    }

    #[test]
    fn a_repository_in_the_home_folder_is_ignored() {
        let tree = Tree::new();
        let home = tree.repo("home");
        let notes = tree.folder("home/notes");
        let app = tree.repo("home/code/app");
        tree.repo("home/Library/cache");
        assert!(above(&[home.clone(), notes], Some(&home), &Mutex::default()).is_empty());
        let found = find(slice::from_ref(&home), &[], Some(&home), 1000, &Mutex::default());
        assert_found(&found, &[&app]);
    }

    #[cfg(unix)]
    #[test]
    fn system_folders_are_ignored() {
        assert!(is_ignored(Path::new("/"), None));
        assert!(is_ignored(Path::new("/opt/homebrew/var/db"), None));
        assert!(!is_ignored(Path::new("/opt/homebrewed"), None));
    }

    #[test]
    fn shortens_the_home_folder() {
        let home = Some(Path::new("/home/me"));
        assert_eq!(shorten(Path::new("/home/me"), home), "~");
        assert_eq!(shorten(Path::new("/home/meg/x"), home), "/home/meg/x");
        let code = Path::new("~").join("code").display().to_string();
        assert_eq!(shorten(Path::new("/home/me/code"), home), code);
    }

    #[test]
    fn a_forgotten_worktree_leads_to_its_bare_repository() {
        let tree = Tree::new();
        let app = tree.bare("elsewhere/app.git");
        let pruned = tree.path("elsewhere/app.git/worktrees/pruned");
        let codex = tree.path("codex");
        tree.git_file("codex/a/app", &pruned);
        assert_eq!(find(&[], &[codex], None, 1000, &Mutex::default()).repos, [app]);
    }

    #[cfg(unix)]
    #[test]
    fn says_when_a_folder_is_closed() {
        use std::os::unix::fs::PermissionsExt;

        let tree = Tree::new();
        let closed = ["code/closed", "codex/closed", "root"].map(|path| tree.folder(path));
        let set = |mode| {
            for folder in &closed {
                fs::set_permissions(folder, fs::Permissions::from_mode(mode)).unwrap();
            }
        };
        set(0o000);
        // The administrator may read it anyway.
        let readable = fs::read_dir(&closed[0]).is_ok();
        let roots = [tree.path("code"), tree.path("root")];
        let found = find(&roots, &[tree.path("codex")], None, 1000, &Mutex::default());
        set(0o700);
        let expected = [
            format!("No permission to look inside {}.", closed[2].display()),
            "Could not look inside 1 folder below the chosen folders.".into(),
            "Could not look inside 1 folder in the agents' worktree folders.".into(),
        ];
        assert_eq!(found.warnings, if readable { &[][..] } else { &expected });
    }

    #[cfg(unix)]
    #[test]
    fn a_pipe_is_not_a_repository() {
        let tree = Tree::new();
        let pipe = tree.folder("code/app").join(".git");
        assert!(std::process::Command::new("mkfifo").arg(pipe).status().unwrap().success());
        assert_found(&tree.roots(&["code"]), &[]);
    }
}
