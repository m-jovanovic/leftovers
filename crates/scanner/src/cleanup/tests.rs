use std::{cell::RefCell, fs, process::Stdio, sync::Mutex};

use super::*;
use crate::model::{Agent, Port, Project, PullRequest, SCHEMA_VERSION};

/// A path that is absolute here.
fn at(path: &str) -> PathBuf {
    PathBuf::from(if cfg!(windows) { format!("C:{path}") } else { path.into() })
}

pub(super) fn worktree(name: &str) -> Worktree {
    Worktree {
        path: at("/code").join(name),
        name: name.into(),
        branch: Some(name.into()),
        head: Some("1234567".into()),
        agent: Agent::Unknown,
        status: Status::ProbablyDone,
        reason: "Clean and pushed, idle 9 days".into(),
        last_activity_at: None,
        changed_files: Some(0),
        untracked_files: Some(0),
        unpushed_commits: Some(0),
        locked: false,
        lock_reason: None,
        folder_missing: false,
        merged_pr: None,
    }
}

fn merged(name: &str) -> Worktree {
    let pull_request = PullRequest {
        number: 12,
        title: "Fix".into(),
        url: "https://github.com/me/app/pull/12".into(),
        merged_at: 0,
    };
    Worktree {
        unpushed_commits: Some(2),
        reason: "Pull request #12 was merged 2 days ago".into(),
        merged_pr: Some(pull_request),
        ..worktree(name)
    }
}

fn process(pid: u32, inside: Option<&Worktree>) -> Process {
    Process {
        pid,
        name: "vite".into(),
        command: "vite".into(),
        cwd: at("/code/app"),
        worktree_path: inside.map(|worktree| worktree.path.clone()),
        agent: Agent::Unknown,
        status: Status::ProbablyDone,
        reason: "What started it has closed, running 3 days".into(),
        started_at: Some(1000),
        started_by: None,
        ports: Vec::new(),
        children: vec![
            Member { pid: pid + 1, started_at: Some(2000) },
            Member { pid: pid + 2, started_at: Some(2000) },
        ],
        memory_bytes: 0,
        folder_missing: false,
    }
}

fn container(letter: char, inside: Option<&Worktree>) -> Container {
    Container {
        id: letter.to_string().repeat(64),
        name: format!("app-{letter}"),
        image: "postgres".into(),
        status: Status::ProbablyDone,
        reason: "Stopped 3 days ago, Compose can recreate it".into(),
        agent: Agent::Unknown,
        running: false,
        removes_itself: false,
        created_at: None,
        changed_at: Some(5),
        folder: None,
        folder_missing: false,
        worktree_path: inside.map(|worktree| worktree.path.clone()),
        compose_project: None,
        ports: Vec::new(),
        volumes: Vec::new(),
    }
}

fn volume(name: &str) -> Volume {
    Volume {
        name: name.into(),
        status: Status::Unknown,
        reason: "No container uses it, but it may hold data".into(),
        agent: Agent::Unknown,
        created_at: None,
        anonymous: false,
        compose_project: None,
        used_by: Vec::new(),
    }
}

fn report(worktrees: Vec<Worktree>, processes: Vec<Process>, docker: Docker) -> Report {
    Report {
        schema_version: SCHEMA_VERSION,
        scanned_at: 0,
        duration_ms: 0,
        limits: Limits::default(),
        projects: vec![Project {
            path: at("/code/app"),
            name: "app".into(),
            worktrees,
            processes,
            docker,
        }],
        other: Docker::default(),
        warnings: Vec::new(),
    }
}

fn plan_for(worktree: &Worktree) -> Result<Plan, String> {
    let report = report(vec![worktree.clone()], Vec::new(), Docker::default());
    plan(&report, &Target::Worktree(worktree.path.clone()))
}

fn args(plan: &Plan) -> Vec<Vec<&str>> {
    plan.steps
        .iter()
        .map(|step| [&step.program].into_iter().chain(&step.args).map(String::as_str).collect())
        .collect()
}

#[track_caller]
fn refuses(worktree: Worktree, why: &str) {
    let error = plan_for(&worktree).unwrap_err();
    assert!(error.contains(why), "{error}");
}

#[test]
fn a_worktree_is_removed_without_force_and_keeps_its_branch() {
    let tree = worktree("fix");
    let plan = plan_for(&tree).unwrap();
    let (app, path) = (at("/code/app"), tree.path.to_str().unwrap());
    assert_eq!(plan.title, "Remove worktree fix");
    assert_eq!(args(&plan), [["git", "-C", app.to_str().unwrap(), "worktree", "remove", path]]);
    assert!(plan.warning.unwrap().contains(".env"));
    if cfg!(unix) {
        assert_eq!(plan.steps[0].shown(), "git -C /code/app worktree remove /code/fix");
    }

    let recent = "Clean and pushed, but idle only 2 days";
    let recent = Worktree { status: Status::Unknown, reason: recent.into(), ..tree };
    assert_eq!(plan_for(&recent).unwrap().steps, plan.steps);
}

#[test]
fn a_merged_worktree_goes_with_everything_abandoned_in_it() {
    let tree = merged("fix");
    let docker = Docker {
        containers: vec![
            Container { running: true, ..container('a', Some(&tree)) },
            container('b', Some(&tree)),
            // Maybe still needed, and it loses nothing with the folder.
            Container { status: Status::Unknown, ..container('c', Some(&tree)) },
            container('d', None),
        ],
        volumes: vec![volume("data")],
    };
    let report =
        report(vec![tree.clone()], vec![process(70, Some(&tree)), process(80, None)], docker);
    let plan = plan(&report, &Target::Worktree(tree.path.clone())).unwrap();
    let (app, path) = (at("/code/app"), tree.path.to_str().unwrap());
    let app = app.to_str().unwrap();
    let (a, b) = ("a".repeat(64), "b".repeat(64));
    let stop = match cfg!(windows) {
        true => vec!["taskkill", "/F", "/PID", "70", "/PID", "71", "/PID", "72"],
        false => vec!["kill", "70", "71", "72"],
    };
    let expected = [
        stop,
        vec!["docker", "stop", &a],
        vec!["docker", "rm", &a],
        vec!["docker", "rm", &b],
        vec!["git", "-C", app, "worktree", "remove", path],
        vec!["git", "-C", app, "branch", "-D", "fix"],
    ];
    assert_eq!(args(&plan), expected);
    assert!(plan.warning.unwrap().contains("pull request #12"));
}

#[test]
fn branches_that_others_need_stay() {
    for branch in ["main", "master", "develop", "refs/other/x", "-x", "@{-1}", "a\u{202e}b"] {
        let tree = Worktree { branch: Some(branch.into()), ..merged("fix") };
        assert_eq!(plan_for(&tree).unwrap().steps.len(), 1, "{branch}");
    }
    let detached = Worktree { branch: None, ..merged("fix") };
    assert_eq!(plan_for(&detached).unwrap().steps.len(), 1);
}

#[test]
fn a_worktree_that_could_lose_something_is_refused() {
    let tree = || worktree("fix");
    refuses(
        Worktree { status: Status::InUse, reason: "zsh is open in it".into(), ..tree() },
        "zsh",
    );
    refuses(Worktree { locked: true, ..tree() }, "locked");
    refuses(Worktree { changed_files: Some(1), ..tree() }, "could be lost");
    refuses(Worktree { untracked_files: Some(1), ..merged("fix") }, "could be lost");
    refuses(Worktree { changed_files: None, ..tree() }, "could be lost");
    refuses(Worktree { unpushed_commits: Some(1), ..tree() }, "could be lost");
    refuses(Worktree { unpushed_commits: None, ..tree() }, "could be lost");
    refuses(Worktree { head: None, ..tree() }, "could be lost");
    // Doubts that only the reason tells of.
    for reason in ["Has submodules, which are not checked", "1 commit left on no branch"] {
        let status = Status::Unknown;
        refuses(Worktree { status, reason: reason.into(), ..tree() }, reason);
        refuses(Worktree { status, reason: reason.into(), ..merged("fix") }, reason);
    }
    let elsewhere = plan(
        &report(vec![tree()], Vec::new(), Docker::default()),
        &Target::Worktree(at("/code/other")),
    );
    assert_eq!(elsewhere.unwrap_err(), NOT_FOUND);
}

#[test]
fn a_worktree_with_something_else_inside_is_refused() {
    let tree = |path: PathBuf| Worktree { path, ..worktree("fix") };
    refuses(tree(at("/code/app")), "main checkout");
    refuses(tree(at("/code")), "main checkout");
    refuses(tree(at("/code/app/../x")), "not complete");
    refuses(tree("fix".into()), "not complete");
    let outer = worktree("fix");
    let inner = Worktree { path: outer.path.join("ignored"), ..worktree("inner") };
    let refused = report(vec![outer.clone(), inner.clone()], Vec::new(), Docker::default());
    let error = plan(&refused, &Target::Worktree(outer.path.clone())).unwrap_err();
    assert!(error.starts_with("Another checkout"), "{error}");
    assert!(plan(&refused, &Target::Worktree(inner.path)).is_ok());

    // A repository of its own, ignored by git.
    let mut other = report(vec![outer.clone()], Vec::new(), Docker::default());
    other.projects.push(Project { path: outer.path.join("lib"), ..other.projects[0].clone() });
    other.projects[1].worktrees.clear();
    assert!(plan(&other, &Target::Worktree(outer.path)).is_err());
}

#[test]
fn many_plans_are_the_same_as_one_by_one() {
    let (tree, outer) = (merged("fix"), worktree("outer"));
    let inner = Worktree { path: outer.path.join("inner"), ..worktree("inner") };
    let docker = Docker {
        containers: vec![container('a', Some(&tree)), container('b', None)],
        volumes: vec![volume("data")],
    };
    let twice = Worktree { name: "second".into(), ..tree.clone() };
    let trees = vec![tree.clone(), outer.clone(), inner.clone(), twice];
    let report = report(trees, vec![process(70, Some(&tree)), process(80, None)], docker);
    let targets = [
        Target::Volume("data".into()),
        Target::Worktree(inner.path),
        Target::Worktree(tree.path),
        Target::Worktree(outer.path),
        Target::Worktree(at("/code/gone")),
        Target::Process { pid: 80, started_at: Some(1000) },
        Target::Process { pid: 81, started_at: Some(1000) },
        Target::Container("b".repeat(64)),
    ];
    let all = plans(&report, &targets.iter().collect::<Vec<_>>());
    let singly: Vec<_> = targets.iter().map(|target| plan(&report, target)).collect();
    assert_eq!(format!("{all:?}"), format!("{singly:?}"));
    let made: Vec<_> = all.iter().map(Result::is_ok).collect();
    assert_eq!(made, [true, true, true, false, false, true, false, true]);
    assert_eq!(all[2].as_ref().unwrap().title, "Remove worktree fix", "the first of two");
}

/// What `Known` says against a look at every pair, for checkouts that lie
/// inside each other, are listed twice, are gone or are spelled differently.
#[test]
fn a_worktree_is_only_alone_when_nothing_is_inside() {
    let mut seed = 7_u32;
    let mut any = |below: u32| {
        seed = seed.wrapping_mul(1_103_515_245).wrapping_add(12_345);
        (seed >> 16) % below
    };
    let (mut alone, mut around) = (0, 0);
    for _ in 0..400 {
        let mut tree = || {
            let names = (0..1 + any(4)).map(|_| ["a", "A", "ab", "\u{e9}"][any(4) as usize]);
            let path = names.fold(at("/code"), |path, name| path.join(name));
            Worktree { path, folder_missing: any(4) == 0, ..worktree("fix") }
        };
        let mut all = report(Vec::new(), Vec::new(), Docker::default());
        all.projects.push(Project { path: tree().path, ..all.projects[0].clone() });
        for project in &mut all.projects {
            project.worktrees = (0..3).map(|_| tree()).collect();
        }

        let known = Known::new(&all);
        let trees = || all.projects.iter().flat_map(|project| &project.worktrees);
        let present = trees().filter(|tree| !tree.folder_missing).map(|tree| &tree.path);
        let folders: Vec<_> =
            present.chain(all.projects.iter().map(|project| &project.path)).collect();
        for Worktree { path, .. } in trees() {
            // The same rule as in `check_surroundings`.
            let inside = folders.iter().any(|other| *other != path && contains(path, other));
            assert!(!(known.is_alone(path) && inside), "{path:?} in {folders:?}");
            alone += usize::from(known.is_alone(path));
            around += usize::from(inside);
        }
    }
    // Both happen often, or this says nothing.
    assert!(alone > 200 && around > 200, "{alone} and {around}");
}

#[test]
fn another_checkout_in_the_folder_is_never_missed() {
    let alone = |others: Vec<Worktree>| {
        let trees = [vec![worktree("fix")], others].concat();
        let all = report(trees, Vec::new(), Docker::default());
        Known::new(&all).is_alone(&at("/code/fix"))
    };
    let other = |path| Worktree { path: at(path), ..worktree("other") };
    assert!(alone(vec![]));
    assert!(alone(vec![other("/code/fix-2"), other("/code/fi"), other("/else/fix/deep")]));
    // Every one of these is left to the search through all of them.
    for path in ["/code/fix", "/code/fix/a", "/code/fix/a/b/c", "/code/FIX", "/Code/Fix/a"] {
        assert!(!alone(vec![other(path)]), "{path}");
        assert!(!alone(vec![Worktree { folder_missing: true, ..other(path) }]), "{path}");
    }
}

#[cfg(any(windows, target_os = "macos"))]
#[test]
fn another_spelling_is_the_same_folder() {
    let trees = |missing| {
        let upper = Worktree { path: at("/code/FIX"), folder_missing: missing, ..worktree("fix") };
        let reason = if missing { ONLY_LISTED.into() } else { upper.reason.clone() };
        report(vec![Worktree { reason, ..upper }, worktree("fix")], Vec::new(), Docker::default())
    };
    for missing in [false, true] {
        let error = plan(&trees(missing), &Target::Worktree(at("/code/FIX"))).unwrap_err();
        assert!(error.starts_with("Another checkout"), "{error}");
    }
}

#[test]
fn a_worktree_with_something_running_is_refused() {
    let tree = merged("fix");
    let target = Target::Worktree(tree.path.clone());
    let busy = Process { status: Status::InUse, ..process(70, Some(&tree)) };
    let error = plan(&report(vec![tree.clone()], vec![busy], Docker::default()), &target);
    assert!(error.unwrap_err().starts_with("vite runs in it"));
    for status in [Status::InUse, Status::Unknown] {
        let running = Container { status, running: true, ..container('a', Some(&tree)) };
        let docker = Docker { containers: vec![running], ..Docker::default() };
        let error = plan(&report(vec![tree.clone()], Vec::new(), docker), &target);
        assert_eq!(error.unwrap_err(), "Container app-a is running from it");
    }
}

#[test]
fn a_missing_folder_only_drops_the_record() {
    let gone = || Worktree {
        folder_missing: true,
        status: Status::Unknown,
        reason: ONLY_LISTED.into(),
        changed_files: None,
        untracked_files: None,
        unpushed_commits: None,
        ..worktree("gone")
    };
    let plan = plan_for(&gone()).unwrap();
    assert_eq!(plan.steps.len(), 1);
    assert_eq!(plan.steps[0].args[2..4], ["worktree", "remove"]);
    let warning = plan.warning.unwrap();
    assert!(warning.contains("moved or on a drive"), "{warning}");
    refuses(Worktree { locked: true, ..gone() }, "locked");
    let reason = "Folder is gone, with 1 commit on no branch";
    refuses(Worktree { reason: reason.into(), ..gone() }, reason);
}

#[test]
fn names_that_cannot_be_shown_are_refused() {
    for name in ["new\nline", "\u{202e}txt", "\u{1b}[2K"] {
        refuses(worktree(name), "cannot be shown");
    }
    #[cfg(target_os = "linux")]
    {
        use std::os::unix::ffi::OsStringExt;
        let odd = std::ffi::OsString::from_vec(b"/code/\xff".to_vec());
        refuses(Worktree { path: odd.into(), ..worktree("odd") }, "cannot be shown");
    }
}

fn plan_process(process: Process) -> Result<Plan, String> {
    let target = Target::Process { pid: process.pid, started_at: process.started_at };
    plan(&report(Vec::new(), vec![process], Docker::default()), &target)
}

#[test]
fn processes_are_named_one_by_one() {
    let plan = plan_process(process(70, None)).unwrap();
    assert_eq!(plan.title, "Stop vite");
    let expected = match cfg!(windows) {
        true => "taskkill /F /PID 70 /PID 71 /PID 72",
        false => "kill 70 71 72",
    };
    assert_eq!(plan.steps[0].shown(), expected);

    let refuse = |process: Process, why: &str| {
        let error = plan_process(process).unwrap_err();
        assert!(error.contains(why), "{error}");
    };
    refuse(Process { status: Status::InUse, ..process(70, None) }, "in use");
    refuse(Process { started_at: None, ..process(70, None) }, "when it started");
    // `kill 4294967295` would be `kill -1`: everything.
    for pid in [0, 1, u32::MAX, 1 << 31] {
        let child = Member { pid, started_at: Some(1) };
        refuse(Process { children: vec![child], ..process(70, None) }, "part of the system");
        refuse(Process { pid, children: Vec::new(), ..process(70, None) }, "part of the system");
    }
    let own = Member { pid: std::process::id(), started_at: Some(1) };
    refuse(Process { children: vec![own], ..process(70, None) }, "Leftovers itself");

    // The id alone is not enough.
    let report = report(Vec::new(), vec![process(70, None)], Docker::default());
    let later = Target::Process { pid: 70, started_at: Some(9000) };
    assert_eq!(super::plan(&report, &later).unwrap_err(), NOT_FOUND);
}

fn plan_docker(docker: &Docker, target: Target) -> Result<Plan, String> {
    plan(&report(Vec::new(), Vec::new(), docker.clone()), &target)
}

fn containers(containers: Vec<Container>) -> Docker {
    Docker { containers, volumes: Vec::new() }
}

#[test]
fn containers_and_volumes_are_removed_without_force() {
    let id = "a".repeat(64);
    let target = Target::Container(id.clone());
    let plan = plan_docker(&containers(vec![container('a', None)]), target.clone()).unwrap();
    assert_eq!(args(&plan), [["docker", "rm", &id]]);
    assert_eq!(plan.title, "Remove container app-a");

    let running = Container { running: true, ..container('a', None) };
    let plan = plan_docker(&containers(vec![running.clone()]), target.clone()).unwrap();
    assert_eq!(args(&plan), [["docker", "stop", &id], ["docker", "rm", &id]]);

    let used = Container { status: Status::InUse, ..running };
    assert!(plan_docker(&containers(vec![used]), target).is_err());
    let short = Container { id: "-f".into(), ..container('a', None) };
    assert!(plan_docker(&containers(vec![short]), Target::Container("-f".into())).is_err());

    let volumes = |volume: Volume| Docker { containers: Vec::new(), volumes: vec![volume] };
    let target = |name: &str| Target::Volume(name.into());
    let plan = plan_docker(&volumes(volume("data")), target("data")).unwrap();
    assert_eq!(args(&plan), [["docker", "volume", "rm", "data"]]);
    assert!(plan.warning.unwrap().contains("for good"));
    let used = Volume { used_by: vec!["db".into()], ..volume("data") };
    let error = plan_docker(&volumes(used), target("data")).unwrap_err();
    assert_eq!(error, "Container db uses it");
    assert!(plan_docker(&volumes(volume("-f")), target("-f")).is_err());
}

#[test]
fn a_container_that_removes_itself_takes_its_volumes_along() {
    let id = "a".repeat(64);
    let own = Container { removes_itself: true, running: true, ..container('a', None) };
    let target = Target::Container(id.clone());
    let plan = plan_docker(&containers(vec![own.clone()]), target.clone()).unwrap();
    // Nothing would be left to remove.
    assert_eq!(args(&plan), [["docker", "stop", &id]]);
    assert!(plan.warning.unwrap().contains("with its volumes that have no name"));

    let stopped = Container { running: false, ..own.clone() };
    let plan = plan_docker(&containers(vec![stopped]), target).unwrap();
    assert_eq!(args(&plan), [["docker", "rm", &id]]);
    assert!(plan.warning.unwrap().contains("Its volumes stay"));

    let tree = merged("fix");
    let docker = containers(vec![Container { worktree_path: Some(tree.path.clone()), ..own }]);
    let report = report(vec![tree.clone()], Vec::new(), docker);
    let error = super::plan(&report, &Target::Worktree(tree.path)).unwrap_err();
    assert!(error.contains("Remove the container first"), "{error}");
}

/// Runs a plan against made-up answers of Docker. Gives what it was told to
/// do, and how that ended.
fn run_docker(
    plan: &Plan,
    now: Docker,
    fail_at: usize,
) -> (Vec<String>, usize, Result<(), String>) {
    let told = RefCell::new(Vec::new());
    let finished = RefCell::new(0);
    let engine = Engine {
        look: &|_, _| docker::Found { other: now.clone(), ..docker::Found::default() },
        run: &|step| {
            told.borrow_mut().push(step.args[..step.args.len() - 1].join(" "));
            if told.borrow().len() == fail_at { Err("docker says no".into()) } else { Ok(()) }
        },
    };
    let result = run_with(plan, |count| *finished.borrow_mut() = count, &engine);
    (told.into_inner(), finished.into_inner(), result)
}

#[test]
fn containers_must_be_the_same_as_before() {
    let before = Container { running: true, ..container('a', None) };
    let docker = containers(vec![before.clone()]);
    let plan = plan_docker(&docker, Target::Container(before.id.clone())).unwrap();
    let steps = |steps: &[&str]| steps.iter().map(|step| step.to_string()).collect::<Vec<_>>();
    assert_eq!(run_docker(&plan, docker.clone(), 0), (steps(&["stop", "rm"]), 2, Ok(())));
    // The first failure ends it.
    let no = Err("docker says no".to_owned());
    assert_eq!(run_docker(&plan, docker.clone(), 1), (steps(&["stop"]), 0, no.clone()));
    assert_eq!(run_docker(&plan, docker, 2), (steps(&["stop", "rm"]), 1, no));

    let now = |now: Vec<Container>, why: &str| {
        let (told, _, result) = run_docker(&plan, containers(now), 0);
        assert!(told.is_empty());
        let error = result.unwrap_err();
        assert!(error.contains(why), "{error}");
    };
    now(Vec::new(), "not there any more");
    now(vec![Container { status: Status::InUse, ..before.clone() }], "in use now");
    now(vec![Container { changed_at: Some(9), ..before.clone() }], "has changed");
    now(vec![Container { running: false, ..before.clone() }], "has changed");
    // The same name on a new container.
    now(vec![Container { id: "b".repeat(64), ..before }], "not there any more");
}

#[test]
fn volumes_must_still_be_unused() {
    let volumes = |volume: Volume| Docker { containers: Vec::new(), volumes: vec![volume] };
    let plan = plan_docker(&volumes(volume("data")), Target::Volume("data".into())).unwrap();
    let (told, _, result) = run_docker(&plan, volumes(volume("data")), 0);
    assert_eq!((told, result), (vec!["volume rm".to_owned()], Ok(())));
    let used = Volume { used_by: vec!["db".into()], ..volume("data") };
    let (told, _, result) = run_docker(&plan, volumes(used), 0);
    assert_eq!((told.len(), result), (0, Err("Container db uses it".into())));

    // Another one with the same name, made since or in another engine.
    let other = Volume { created_at: Some(9), ..volume("data") };
    let (told, _, result) = run_docker(&plan, volumes(other), 0);
    assert!(told.is_empty() && result.unwrap_err().contains("not the same one"));

    let look = |_: &[Place], _: &Context| docker::Found {
        other: volumes(volume("data")),
        warnings: vec!["Some containers could not be read".into()],
        ..docker::Found::default()
    };
    let engine = Engine { look: &look, run: &|_| panic!("nothing may run") };
    let error = run_with(&plan, |_| (), &engine).unwrap_err();
    assert_eq!(error, "Some containers could not be read");
}

#[test]
fn a_container_started_since_keeps_the_worktree() {
    let tree = worktree("fix");
    let plan = plan_for(&tree).unwrap();
    let started = Container { status: Status::InUse, running: true, ..container('a', Some(&tree)) };
    let (told, _, result) = run_docker(&plan, containers(vec![started]), 0);
    assert_eq!((told.len(), result), (0, Err("Container app-a is running from it".into())));
}

/// Stopping what runs in a worktree takes a while, and another container can
/// start in it meanwhile. Its processes are often hidden.
#[test]
fn a_container_started_while_others_stop_keeps_the_worktree() {
    let tree = worktree("fix");
    let running = |letter| Container { running: true, ..container(letter, Some(&tree)) };
    let docker = containers(vec![running('a')]);
    let report = report(vec![tree.clone()], Vec::new(), docker);
    let plan = super::plan(&report, &Target::Worktree(tree.path.clone())).unwrap();
    assert_eq!(plan.steps.len(), 3, "stop, rm and the worktree");
    let found = || docker::Found { other: containers(vec![running('b')]), ..Default::default() };
    let engine = Engine { look: &|_, _| found(), run: &|_| panic!("nothing may run") };
    let after = plan.check_worktree_after_stopping(&at("/code/app"), &tree, &engine);
    assert_eq!(after, Err("Container app-b is running from it".into()));
}

/// Whoever waits for a plan that panics still gets its turn.
#[test]
fn a_plan_that_panics_holds_up_nobody() {
    let docker = containers(vec![container('f', None)]);
    let plan = plan_docker(&docker, Target::Container("f".repeat(64))).unwrap();
    let plans = [(); 4].map(|()| plan.clone());
    let looks = Mutex::new(0);
    let run = |index: usize, done: &mut dyn FnMut(usize)| {
        let look = |_: &[Place], _: &Context| {
            let number = {
                let mut looks = looks.lock().unwrap();
                *looks += 1;
                *looks
            };
            assert!(number % 2 == 0, "oh no");
            docker::Found { other: docker.clone(), ..docker::Found::default() }
        };
        run_with(&plans[index], done, &Engine { look: &look, run: &|_| Ok(()) })
    };
    let mut ended = Vec::new();
    run_all(&plans, run, |_, event| {
        if let Event::Ended(result) = event {
            ended.push(result.is_ok());
        }
    });
    assert_eq!(ended, [false, true, false, true]);
}

#[test]
fn only_the_planned_commands_run() {
    let docker = containers(vec![container('a', None)]);
    let mut plan = plan_docker(&docker, Target::Container("a".repeat(64))).unwrap();
    plan.steps[0].args.insert(1, "-f".into());
    let (told, _, result) = run_docker(&plan, docker, 0);
    assert!(told.is_empty() && result.is_err());
}

/// Not a test of its own: others run it in a second process, and stop it. It
/// ends by itself if they do not.
#[test]
fn helper_sleeper() {
    if std::env::var_os("LEFTOVERS_TEST_SLEEPER").is_some() {
        thread::sleep(Duration::from_secs(60));
    }
}

fn sleeper() -> (std::process::Child, Member) {
    let child = Command::new(std::env::current_exe().unwrap())
        .args(["--exact", "cleanup::tests::helper_sleeper"])
        .env("LEFTOVERS_TEST_SLEEPER", "1")
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .spawn()
        .unwrap();
    let pid = child.id();
    let snapshot = processes::snapshot();
    let found = snapshot.processes.iter().find(|process| process.pid == pid).unwrap();
    (child, Member { pid, started_at: found.started_at })
}

#[test]
fn stops_real_processes_and_waits_for_them() {
    let (mut one, first) = sleeper();
    let (mut two, second) = sleeper();
    assert_eq!(presence(&[first, second]), Ok(Presence::There));

    // An id that now belongs to a later process.
    let earlier = Member { started_at: first.started_at.map(|at| at - 60_000), ..first };
    let action = |members: Vec<Member>| {
        let action = Action::StopProcess { name: "sleeper".into(), members: members.clone() };
        stop_processes("sleeper", &members, &action.step().unwrap(), PATIENCE)
    };
    assert_eq!(action(vec![earlier]), Ok(()));
    assert!(action(vec![second, earlier]).unwrap_err().contains("not running any more"));
    assert_eq!(presence(&[first, second]), Ok(Presence::There));

    assert_eq!(action(vec![first, second]), Ok(()));
    assert_eq!(presence(&[first, second]), Ok(Presence::Gone));
    assert!(!one.wait().unwrap().success() && !two.wait().unwrap().success());
}

/// Each has a plan of its own, and both run at the same time.
#[cfg(unix)]
#[test]
fn a_program_and_the_one_that_started_it_can_stop_together() {
    use std::io::{BufRead, BufReader};

    let mut parent = Command::new("sh")
        .args(["-c", "sleep 60 & echo $!; wait"])
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let mut line = String::new();
    BufReader::new(parent.stdout.take().unwrap()).read_line(&mut line).unwrap();
    let snapshot = processes::snapshot();
    let members = [parent.id(), line.trim().parse().unwrap()].map(|pid| {
        let found = snapshot.processes.iter().find(|process| process.pid == pid).unwrap();
        Member { pid, started_at: found.started_at }
    });
    thread::scope(|scope| {
        for member in &members {
            scope.spawn(move || {
                let step = Step::new("kill", vec![member.pid.to_string()]).unwrap();
                assert_eq!(stop_processes("it", &[*member], &step, PATIENCE), Ok(()));
            });
        }
    });
    assert_eq!(presence(&members), Ok(Presence::Gone));
    parent.wait().unwrap();
}

#[test]
fn an_abandoned_program_must_be_the_same_as_before() {
    let place = Place { project: at("/code/app"), worktrees: Vec::new() };
    let raw = |pid: u32, parent: u32, args: &[&str]| processes::RawProcess {
        pid,
        parent_pid: Some(parent),
        name: args[0].into(),
        args: args.iter().map(|arg| (*arg).to_owned()).collect(),
        cwd: Some(place.project.clone()),
        started_at: Some(1000),
        sockets_known: true,
        service: Some(false),
        ..Default::default()
    };
    let ctx = Context { now: 5 * 24 * 60 * 60 * 1000, limits: Limits::default(), github: false };
    let server = || raw(10, 1, &["node", "server.js"]);
    let snapshot =
        |processes| Snapshot { processes, counts_connections: true, ..Snapshot::default() };
    let before = snapshot(vec![server()]);
    let row = processes::rows(&before, std::slice::from_ref(&place), &ctx).remove(0).remove(0);
    let plan = Plan {
        actions: vec![stop(&row).unwrap()],
        places: vec![place.clone()].into(),
        ..Plan::example(
            Target::Process { pid: 10, started_at: Some(1000) },
            String::new(),
            Vec::new(),
            None,
        )
    };
    let check = |now: Snapshot| plan.check_processes(&now, &ctx);
    assert_eq!(check(before), Ok(()));
    let name = &row.name;
    let gone = check(Snapshot::default()).unwrap_err();
    assert_eq!(gone, format!("{name} is not running any more"));
    let grown = snapshot(vec![server(), raw(11, 10, &["node", "worker.js"])]);
    let grown = check(grown).unwrap_err();
    assert_eq!(grown, format!("{name} has started or ended other processes since"));
    let own = Snapshot { scanner_ancestors: vec![10], ..snapshot(vec![server()]) };
    assert_eq!(check(own).unwrap_err(), gone);

    // Also when the plan was made while they were already a part of it.
    let refused = |child: processes::RawProcess, scanner_ancestors: Vec<u32>| {
        let now = Snapshot { scanner_ancestors, ..snapshot(vec![server(), child]) };
        let row = processes::rows(&now, std::slice::from_ref(&place), &ctx).remove(0).remove(0);
        assert_eq!(row.children.len(), 1);
        let plan = Plan { actions: vec![stop(&row).unwrap()], ..plan.clone() };
        plan.check_processes(&now, &ctx).unwrap_err()
    };
    let port = Port { port: 3000, pid: 11, exposed: false, connections: 0 };
    let shell = processes::RawProcess { ports: vec![port], ..raw(11, 10, &["bash"]) };
    assert_eq!(refused(shell, Vec::new()), "It includes an agent, an editor or a shell");
    let worker = raw(11, 10, &["node", "worker.js"]);
    assert_eq!(refused(worker, vec![11]), "Leftovers itself was started by it");
}

#[test]
fn leftovers_does_not_delete_its_own_folder() {
    let own = normalize(&std::env::current_dir().unwrap());
    assert_eq!(check_own_folders(&own).unwrap_err(), "Leftovers itself is running in it");
    assert_eq!(check_own_folders(&own.join("elsewhere")), Ok(()));
}

#[test]
fn a_missing_program_is_named() {
    let step = Step::new("leftovers-no-such-program", Vec::new()).unwrap();
    let error = execute(&step, None).unwrap_err();
    assert_eq!(error, "leftovers-no-such-program was not found on this computer");
}

/// Git's own checks come last, in case something changed after all of ours.
#[test]
fn says_what_git_left_behind() {
    let dir = tempfile::tempdir().unwrap();
    let root = normalize(dir.path());
    let app = root.join("app");
    fs::create_dir(&app).unwrap();
    let git = |args: &[&str]| {
        let mut command = Command::new("git");
        command.current_dir(&app).args(["-c", "user.name=Test", "-c", "commit.gpgsign=false"]);
        command.args(["-c", "user.email=test@example.invalid"]).args(args);
        assert!(command.output().unwrap().status.success(), "{args:?}");
    };
    git(&["init", "-q", "-b", "main"]);
    git(&["commit", "-q", "--allow-empty", "-m", "First"]);
    git(&["worktree", "add", "-q", "-b", "fix", "../fix"]);
    let fix = Worktree { path: root.join("fix"), ..worktree("fix") };
    let action = Action::RemoveWorktree { project: app.clone(), worktree: fix.clone() };
    let remove = || remove_worktree(&app, &fix, &action.step().unwrap());

    // The person's own preference must not hide anything from git.
    git(&["config", "status.showUntrackedFiles", "no"]);
    fs::write(fix.path.join("new.txt"), "").unwrap();
    let error = remove().unwrap_err();
    assert!(error.starts_with("The worktree was not removed: git says"), "{error}");
    assert!(fix.path.join("new.txt").exists());
    fs::remove_file(fix.path.join("new.txt")).unwrap();

    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::write(app.join(".git").join("info").join("exclude"), "closed\n").unwrap();
        let closed = fix.path.join("closed");
        fs::create_dir(&closed).unwrap();
        fs::write(closed.join("file"), "").unwrap();
        fs::set_permissions(&closed, fs::Permissions::from_mode(0o500)).unwrap();
        let result = remove();
        // The administrator may delete it anyway.
        if closed.exists() {
            fs::set_permissions(&closed, fs::Permissions::from_mode(0o700)).unwrap();
            let error = result.unwrap_err();
            assert!(error.starts_with("Git removed the worktree but could not"), "{error}");
        }
    }
}

/// It gets time to finish, but not for ever.
#[cfg(unix)]
#[test]
fn a_program_that_will_not_stop_is_reported() {
    let mut child = Command::new("sh")
        .args(["-c", "trap '' TERM; echo ready; read line"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let mut ready = [0; 6];
    std::io::Read::read_exact(child.stdout.as_mut().unwrap(), &mut ready).unwrap();
    let pid = child.id();
    let snapshot = processes::snapshot();
    let found = snapshot.processes.iter().find(|process| process.pid == pid).unwrap();
    let members = vec![Member { pid, started_at: found.started_at }];
    let stop = |program: &str| {
        let step = Step::new(program, vec![pid.to_string()]).unwrap();
        stop_processes("api", &members, &step, Duration::from_secs(2)).unwrap_err()
    };
    assert_eq!(stop("kill"), "api is still running 2 seconds later");
    assert!(stop("false").starts_with("api could not be stopped. false failed"));
    child.kill().unwrap();
    child.wait().unwrap();
}

/// With a look that never sees the volume "odd". The first one has begun when
/// the others ask, so they share the next one.
#[test]
fn a_volume_that_cannot_be_read_stops_only_its_own_plan() {
    let shared = DockerLook::new(1);
    let asked = Mutex::new(Vec::new());
    let look = |volumes: &[String]| {
        asked.lock().unwrap().push(volumes.len());
        if volumes == ["first"] {
            shared.await_asking(3);
        }
        let odd = volumes.iter().any(|volume| volume == "odd");
        let mut snapshot = docker::Snapshot::default();
        snapshot.warnings.extend(odd.then(|| "It could not be read".to_owned()));
        snapshot
    };
    thread::scope(|scope| {
        let first = scope.spawn(|| look_at_docker(&shared, &["first".into()], look));
        shared.await_asking(1);
        let good = scope.spawn(|| look_at_docker(&shared, &["good".into()], look));
        let odd = scope.spawn(|| look_at_docker(&shared, &["odd".into()], look));
        assert!(first.join().unwrap().warnings.is_empty());
        assert!(good.join().unwrap().warnings.is_empty());
        assert_eq!(odd.join().unwrap().warnings, ["It could not be read"]);
    });
    // Together first, and then each on its own.
    assert_eq!(asked.into_inner().unwrap(), [1, 2, 1, 1]);
}

#[test]
fn worktrees_of_one_repository_go_one_by_one() {
    let plans = ["/code/app", "/code/app", "/code/other"].map(|project| {
        let mut plan = plan_for(&worktree("fix")).unwrap();
        for action in &mut plan.actions {
            if let Action::RemoveWorktree { project: of, .. } = action {
                *of = at(project);
            }
        }
        plan
    });
    let running = Mutex::new(Vec::new());
    let seen = Mutex::new(Vec::new());
    let run = |index: usize, _: &mut dyn FnMut(usize)| {
        running.lock().unwrap().push(index);
        for _ in 0..30 {
            let mut now = running.lock().unwrap().clone();
            now.sort_unstable();
            seen.lock().unwrap().push(now);
            thread::sleep(Duration::from_millis(10));
        }
        running.lock().unwrap().retain(|other| *other != index);
        Ok(())
    };
    run_all(&plans, run, |_, _| ());
    let seen = seen.into_inner().unwrap();
    assert!(!seen.iter().any(|now| now.starts_with(&[0, 1])), "{seen:?}");
    let two = thread::available_parallelism().is_ok_and(|cores| cores.get() > 1);
    assert_eq!(seen.contains(&vec![0, 2]), two, "{seen:?}");
}
