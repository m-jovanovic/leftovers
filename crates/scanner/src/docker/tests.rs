use std::fs;

use tempfile::TempDir;

use super::*;
use crate::model::Limits;

const DAY: i64 = 24 * HOUR;
const NOW: i64 = 1_700_000_000_000;

fn ctx() -> Context {
    Context { now: NOW, limits: Limits::default(), github: false }
}

/// A project `app` with one worktree, on disk.
struct Disk {
    dir: TempDir,
    places: Vec<Place>,
}

impl Disk {
    fn new() -> Self {
        let dir = tempfile::tempdir().unwrap();
        let app = normalize(dir.path()).join("app");
        let worktree = app.join(".claude").join("worktrees").join("fix");
        fs::create_dir_all(&worktree).unwrap();
        fs::write(app.join("compose.yml"), "").unwrap();
        Self { places: vec![Place { project: app, worktrees: vec![worktree] }], dir }
    }

    fn app(&self) -> PathBuf {
        self.places[0].project.clone()
    }

    fn fix(&self) -> PathBuf {
        self.places[0].worktrees[0].clone()
    }

    fn outside(&self) -> PathBuf {
        normalize(self.dir.path())
    }

    fn one(&self, raw: RawContainer) -> Container {
        let mut found = self.assign(vec![raw], Vec::new());
        let docker = found.projects.remove(0);
        docker.containers.into_iter().chain(found.other.containers).next().unwrap()
    }

    fn assign(&self, containers: Vec<RawContainer>, volumes: Vec<RawVolume>) -> Found {
        let snapshot = Snapshot { containers, volumes, ..Snapshot::default() };
        assign(snapshot, &self.places, &ctx())
    }
}

fn container(name: &str, state: State) -> RawContainer {
    RawContainer {
        id: format!("id-{name}"),
        name: name.into(),
        state,
        created_at: Some(NOW - 10 * DAY),
        started_at: Some(NOW - 3 * DAY),
        finished_at: (state == State::Exited).then_some(NOW - 5 * DAY),
        ..RawContainer::default()
    }
}

fn compose(name: &str, state: State, folder: PathBuf) -> RawContainer {
    RawContainer {
        recipe: Some(vec![folder.join("compose.yml")]),
        folder: Some(folder),
        compose_project: Some("app".into()),
        ..container(name, state)
    }
}

fn volume(name: &str) -> RawVolume {
    RawVolume { name: name.into(), ..RawVolume::default() }
}

fn verdict(container: &Container) -> (Status, &str) {
    (container.status, container.reason.as_str())
}

#[test]
fn a_running_container_is_in_use() {
    let disk = Disk::new();
    let found = disk.one(compose("db", State::Running, disk.fix()));
    assert_eq!(verdict(&found), (Status::InUse, "Running for 3 days"));
    assert_eq!((found.agent, found.running), (Agent::ClaudeCode, true));
    assert_eq!(found.worktree_path, Some(disk.fix()));
    assert_eq!(found.changed_at, Some(NOW - 3 * DAY));
    let paused = disk.one(container("db", State::Paused));
    assert_eq!((paused.status, paused.running), (Status::InUse, true));
}

#[test]
fn only_what_compose_can_recreate_is_probably_done() {
    let disk = Disk::new();
    let done = disk.one(compose("db", State::Exited, disk.app()));
    let reason = "Stopped 5 days ago, Compose can recreate it";
    assert_eq!(verdict(&done), (Status::ProbablyDone, reason));
    assert_eq!((done.changed_at, done.worktree_path), (Some(NOW - 5 * DAY), None));

    let recent = RawContainer {
        finished_at: Some(NOW - 3 * DAY + 1),
        ..compose("db", State::Exited, disk.app())
    };
    let reason = "Stopped 2 days ago, Compose can recreate it";
    // 72 hours less a millisecond.
    assert_eq!(verdict(&disk.one(recent)), (Status::Unknown, reason));

    let by_hand = disk.one(container("db", State::Exited));
    let reason = "Stopped 5 days ago, and changes inside it would be lost";
    assert_eq!(verdict(&by_hand), (Status::Unknown, reason));

    let no_file = compose("db", State::Exited, disk.fix());
    let reason = "Stopped 5 days ago, but its Compose file is gone";
    assert_eq!(verdict(&disk.one(no_file)), (Status::Unknown, reason));

    let far = compose("db", State::Exited, disk.outside().join("gone").join("deeper"));
    assert_eq!(disk.one(far).status, Status::Unknown);

    let timeless = RawContainer { finished_at: None, ..compose("db", State::Exited, disk.app()) };
    assert_eq!(disk.one(timeless).status, Status::Unknown);
}

#[test]
fn a_deleted_folder_is_told_from_one_that_cannot_be_seen() {
    let disk = Disk::new();
    let gone = disk.fix().with_file_name("gone");
    let deleted = disk.one(compose("db", State::Running, gone.clone()));
    let reason = "Its folder was deleted, still running";
    assert_eq!(verdict(&deleted), (Status::ProbablyDone, reason));
    assert!(deleted.folder_missing);
    assert_eq!(deleted.agent, Agent::ClaudeCode);

    for (state, doing) in [
        (State::Created, "never started"),
        (State::Paused, "paused"),
        (State::Restarting, "keeps restarting"),
    ] {
        let found = disk.one(compose("db", state, gone.clone()));
        let reason = format!("Its folder was deleted, {doing}");
        assert_eq!(verdict(&found), (Status::ProbablyDone, reason.as_str()));
    }

    // The Compose file was in a folder of the deleted worktree.
    let below = disk.one(compose("db", State::Exited, gone.join("backend")));
    let reason = "Its folder was deleted, stopped 5 days ago";
    assert_eq!(verdict(&below), (Status::ProbablyDone, reason));

    // Outside of any project, only the folder itself is proof.
    let outside = disk.one(compose("db", State::Running, disk.outside().join("x")));
    assert_eq!(outside.status, Status::ProbablyDone);
    let outside = disk.one(compose("db", State::Running, disk.outside().join("x").join("y")));
    assert_eq!((outside.status, outside.folder_missing), (Status::InUse, false));

    // A path inside the container that Compose was run in.
    if cfg!(unix) {
        for inside in ["/leftovers-no-such-app", "/usr/src/leftovers-no-such-app"] {
            let running = disk.one(compose("db", State::Running, inside.into()));
            assert_eq!((running.status, running.folder_missing), (Status::InUse, false));
        }
    }

    assert!(holds_drives(Path::new("/Volumes")) && holds_drives(Path::new("/media/me")));
    assert!(!holds_drives(Path::new("/home/me")));
}

#[cfg(unix)]
#[test]
fn a_link_that_leads_nowhere_is_not_a_deleted_folder() {
    let disk = Disk::new();
    let link = disk.app().join("link");
    std::os::unix::fs::symlink("/no/such/drive", &link).unwrap();
    assert_eq!(disk.one(compose("db", State::Running, link)).status, Status::InUse);
}

#[test]
fn bind_mounts_say_where_a_container_belongs() {
    let disk = Disk::new();
    let bound = |binds: Vec<PathBuf>, state| RawContainer { binds, ..container("web", state) };

    let app_and_fix = vec![disk.outside(), disk.app(), disk.fix().join("src"), disk.fix()];
    let found = disk.one(bound(app_and_fix, State::Running));
    assert_eq!((found.folder, found.worktree_path), (Some(disk.fix()), Some(disk.fix())));

    let file = disk.one(bound(vec![disk.app().join("compose.yml")], State::Running));
    assert_eq!(file.folder, Some(disk.app()));

    let elsewhere = disk.one(bound(vec![disk.outside()], State::Running));
    assert_eq!((elsewhere.folder, elsewhere.folder_missing), (None, false));

    // Build output comes and goes.
    let dist = disk.one(bound(vec![disk.app().join("dist")], State::Running));
    assert_eq!((dist.status, dist.folder_missing), (Status::InUse, false));

    let gone = disk.fix().with_file_name("gone").join("src");
    let gone = disk.one(bound(vec![gone], State::Running));
    assert_eq!((gone.status, gone.folder_missing), (Status::ProbablyDone, true));
}

#[test]
fn odd_states_and_managed_containers_are_unknown() {
    let disk = Disk::new();
    let gone = disk.fix().with_file_name("gone");
    for state in [State::Removing, State::Dead, State::Unclear] {
        let found = disk.one(compose("db", state, gone.clone()));
        assert_eq!(found.status, Status::Unknown, "{state:?}");
    }
    let created = disk.one(compose("db", State::Created, disk.app()));
    assert_eq!(verdict(&created), (Status::Unknown, "Made 10 days ago and never started"));
    let restarting = disk.one(compose("db", State::Restarting, disk.app()));
    assert_eq!(verdict(&restarting), (Status::Unknown, "Keeps restarting"));
    let managed =
        RawContainer { manager: Some("Kubernetes"), ..compose("etcd", State::Running, gone) };
    let reason = "Managed by Kubernetes, running for 3 days";
    assert_eq!(verdict(&disk.one(managed)), (Status::Unknown, reason));
    for (state, reason) in [
        (State::Exited, "Managed by Kubernetes, stopped 5 days ago"),
        (State::Created, "Managed by Kubernetes"),
    ] {
        let managed = RawContainer { manager: Some("Kubernetes"), ..container("etcd", state) };
        assert_eq!(verdict(&disk.one(managed)), (Status::Unknown, reason));
    }
    let timeless = RawContainer { created_at: None, ..container("db", State::Created) };
    assert_eq!(verdict(&disk.one(timeless)), (Status::Unknown, "Never started"));
}

#[test]
fn volumes_follow_the_containers_that_mount_them() {
    let disk = Disk::new();
    let with = |raw: RawContainer, volumes: &[&str]| RawContainer {
        volumes: volumes.iter().map(|name| (*name).to_owned()).collect(),
        ..raw
    };
    let containers = vec![
        with(compose("db", State::Exited, disk.app()), &["data", "both", "far"]),
        with(compose("web", State::Running, disk.fix()), &["both"]),
        with(container("stray", State::Exited), &["far"]),
    ];
    let of_app = |name| RawVolume { compose_project: Some("app".into()), ..volume(name) };
    let random =
        |name, age| RawVolume { anonymous: true, created_at: Some(NOW - age), ..volume(name) };
    let ageless = RawVolume { anonymous: true, ..volume("2f2f") };
    let volumes = vec![
        volume("data"),
        volume("both"),
        volume("far"),
        of_app("cache"),
        random("0f0f", 3 * DAY),
        random("1f1f", 3 * DAY - 1),
        ageless,
    ];
    let found = disk.assign(containers, volumes);

    let show = |volumes: &[Volume]| {
        volumes
            .iter()
            .map(|volume| format!("{} {:?}: {}", volume.name, volume.status, volume.reason))
            .collect::<Vec<_>>()
    };
    assert_eq!(
        show(&found.projects[0].volumes),
        [
            "cache Unknown: No container uses it, but it may hold data",
            "data Unknown: Used by db, not running",
            "both InUse: Used by web and 1 more, running",
        ]
    );
    assert_eq!(
        show(&found.other.volumes),
        [
            "0f0f ProbablyDone: Unused and unnamed, made 3 days ago",
            "1f1f Unknown: Unused and unnamed, but only made 2 days ago",
            "2f2f Unknown: Unused and unnamed, but its age is not known",
            "far Unknown: Used by db and 1 more, not running",
        ]
    );
    assert_eq!(found.projects[0].volumes[2].used_by, ["web", "db"]);
}

#[test]
fn an_unread_container_may_use_any_volume() {
    let snapshot = Snapshot {
        volumes: vec![RawVolume { anonymous: true, ..volume("0f0f") }],
        containers_missed: true,
        ..Snapshot::default()
    };
    let found = assign(snapshot, &[], &ctx());
    assert_eq!(found.other.volumes[0].status, Status::Unknown);
}

#[test]
fn puts_what_can_go_first() {
    let disk = Disk::new();
    let found = disk.assign(
        vec![
            compose("b-running", State::Running, disk.app()),
            compose("c-created", State::Created, disk.app()),
            compose("d-done", State::Exited, disk.app()),
            compose("a-running", State::Running, disk.app()),
        ],
        Vec::new(),
    );
    let names: Vec<_> = found.projects[0].containers.iter().map(|c| c.name.as_str()).collect();
    assert_eq!(names, ["d-done", "c-created", "a-running", "b-running"]);
}

#[test]
fn durations_read_well() {
    for (ms, text) in [
        (0, "less than a minute"),
        (HOUR / 60, "1 minute"),
        (HOUR / 2, "30 minutes"),
        (HOUR, "1 hour"),
        (2 * DAY, "2 days"),
    ] {
        assert_eq!(duration(ms), text);
    }
}

#[test]
fn knows_where_agents_keep_their_worktrees() {
    let below =
        |parts: &[&str]| parts.iter().fold(PathBuf::from("/home/me"), |dir, it| dir.join(it));
    assert!(is_agent_worktree(&below(&["app", ".claude", "worktrees", "fix"])));
    assert!(!is_agent_worktree(&below(&["app", ".claude", "worktrees", "fix", "src"])));
    assert!(is_agent_worktree(&below(&[".codex", "worktrees", "a1", "app"])));
    assert!(!is_agent_worktree(&below(&[".codex", "worktrees", "a1", "app", "src"])));
    assert!(!is_agent_worktree(&below(&["app"])));
}

/// A file where a folder should be says nothing about what was deleted.
#[cfg(unix)]
#[test]
fn a_file_in_the_way_is_not_a_deleted_folder() {
    let disk = Disk::new();
    let found = disk.one(compose("db", State::Exited, disk.app().join("compose.yml").join("x")));
    let reason = "Stopped 5 days ago, but its folder cannot be seen from here";
    assert_eq!(verdict(&found), (Status::Unknown, reason));
}
