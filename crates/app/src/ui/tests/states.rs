//! What the window says when something went wrong or is missing, and the
//! settings.

use std::path::PathBuf;

use super::*;
use crate::{
    appearance::Appearance,
    settings::Settings,
    store::{Check, Update},
};

fn settings(store: &Entity<Store>, cx: &mut VisualTestContext) -> Settings {
    read(store, cx, |store| store.settings.clone()).expect("they can be read")
}

fn open_settings(cx: &mut VisualTestContext) {
    cx.simulate_keystrokes(keys::secondary!(","));
    cx.run_until_parked();
}

fn settings_are_open(view: &Entity<MainView>, cx: &mut VisualTestContext) -> bool {
    cx.update(|_, cx| view.read(cx).settings_open)
}

#[gpui::test]
fn problems_stand_above_the_list(cx: &mut TestAppContext) {
    let (view, store, cx) = open("default", cx);
    let before = rows(&view, cx);
    change(&store, cx, |store, _| {
        store.settings_error = Some("The disk is full.".into());
        store.scan_error = Some("git went missing.".into());
    });
    assert_eq!(rows(&view, cx), before, "the old list stays");
    click_on("dismiss-problem", cx);
    assert!(!is_shown("dismiss-problem", cx));
    assert!(is_shown("scan-problem-retry", cx));
    click_on("scan-problem-retry", cx);
    assert!(read(&store, cx, |store| store.scan_error.is_none()));
    assert!(!is_shown("scan-problem-retry", cx));
}

#[gpui::test]
fn what_could_not_be_read_can_be_looked_at(cx: &mut TestAppContext) {
    let (view, store, cx) = open("clean", cx);
    assert!(!is_shown("toggle-warnings", cx));
    change(&store, cx, |store, _| {
        store.warnings = (0..30).map(|at| format!("No permission for /private/{at}.")).collect();
        store.scanning = true;
    });
    let shown = |cx: &mut VisualTestContext| cx.update(|_, cx| view.read(cx).warnings_open);
    click_on("toggle-warnings", cx);
    assert!(shown(cx));
    press("escape", cx);
    assert!(!shown(cx));
    click_on("toggle-warnings", cx);
    click_on("toggle-warnings", cx);
    assert!(!shown(cx));
}

#[gpui::test]
fn an_empty_list_admits_what_it_could_not_read(cx: &mut TestAppContext) {
    let (view, store, cx) = open("empty", cx);
    change(&store, cx, |store, _| store.warnings = vec!["Docker did not answer.".into()]);
    assert!(cx.update(|_, cx| view.read(cx).summary.is_none()));
    assert!(!is_shown("toggle-warnings", cx), "they are in the middle of the window");
}

#[gpui::test]
fn the_first_run_asks_for_a_folder(cx: &mut TestAppContext) {
    let (view, store, cx) = open("empty", cx);
    let none = Settings { roots: Vec::new(), ..settings(&store, cx) };
    change(&store, cx, |store, _| store.settings = Some(none));

    click_on("add-first-folder", cx);
    assert!(cx.did_prompt_for_paths());
    let folder = PathBuf::from(if cfg!(windows) { r"C:\code" } else { "/code" });
    cx.simulate_path_prompt_response(|_| Some(vec![folder.clone()]));
    cx.run_until_parked();
    assert_eq!(settings(&store, cx).roots, [folder]);
    assert!(!is_shown("add-first-folder", cx));
    assert!(rows(&view, cx).is_empty());

    // Something runs already: the same question, above the list.
    let (view, _, cx) = open("first-run", cx);
    assert!(!rows(&view, cx).is_empty());
    click_on("add-first-folder", cx);
    assert!(cx.did_prompt_for_paths());
}

#[gpui::test]
fn a_missing_folder_is_added_below_the_list(cx: &mut TestAppContext) {
    let (_, store, cx) = open("default", cx);
    click_on("add-a-folder", cx);
    cx.simulate_path_prompt_response(|_| Some(vec!["/more".into()]));
    cx.run_until_parked();
    assert_eq!(settings(&store, cx).roots.last(), Some(&"/more".into()));

    // Not behind the commands.
    review_all(&store, cx);
    click_on("add-a-folder", cx);
    assert!(!cx.did_prompt_for_paths());
}

#[gpui::test]
fn no_folder_changes_nothing(cx: &mut TestAppContext) {
    let (_, store, cx) = open("default", cx);
    let before = settings(&store, cx);
    open_settings(cx);
    click_on("add-folder", cx);
    cx.simulate_path_prompt_response(|_| None);
    cx.run_until_parked();
    assert_eq!(settings(&store, cx), before);
    change(&store, cx, |store, _| store.settings_error = Some("The disk is full.".into()));
    // Shown in the panel, so closing the panel is having seen it.
    click_on("close-settings", cx);
    assert!(read(&store, cx, |store| store.settings_error.is_none()));
}

#[gpui::test]
fn settings_are_saved_as_they_are_made(cx: &mut TestAppContext) {
    let (view, store, cx) = open("default", cx);
    cx.simulate_resize(size(px(880.), px(1200.)));
    press("down", cx);
    open_settings(cx);
    assert!(settings_are_open(&view, cx));
    open_settings(cx);

    let worktrees = "A clean, pushed worktree nobody has touched for";
    let processes = "An abandoned process that has been running for";
    click_on(&format!("{worktrees}:1 week"), cx);
    assert_eq!(settings(&store, cx).worktree_idle_hours, 168);
    for (key, hours) in [("left", 72), ("up", 24), ("left", 24), ("right", 72), ("down", 168)] {
        press(key, cx);
        assert_eq!(settings(&store, cx).worktree_idle_hours, hours, "{key}");
    }
    click_on(&format!("{processes}:6 hours"), cx);
    assert_eq!(settings(&store, cx).process_age_hours, 6);

    let updates = settings(&store, cx).updates;
    click_on("updates", cx);
    assert_eq!(settings(&store, cx).updates, !updates);
    let github = settings(&store, cx).github;
    click_on("github", cx);
    assert_eq!(settings(&store, cx).github, !github);

    while !settings(&store, cx).roots.is_empty() {
        let before = settings(&store, cx).roots.len();
        click_on("stop-looking", cx);
        assert_eq!(settings(&store, cx).roots.len(), before - 1);
        assert!(focused("add-folder", &view, cx));
    }
    assert!(!is_shown("stop-looking", cx));
    press("escape", cx);
    assert!(!settings_are_open(&view, cx));
}

#[gpui::test]
fn light_and_dark_win_over_the_system(cx: &mut TestAppContext) {
    use Appearance::{Dark, Light, System};
    let (view, store, cx) = open("default", cx);
    let is_dark =
        |cx: &mut VisualTestContext| cx.update(|window, cx| Theme::of(window, cx).is_dark());
    assert_eq!(settings(&store, cx).appearance, System);
    let system = is_dark(cx);

    open_settings(cx);
    for (name, chosen, dark) in
        [("Dark", Dark, true), ("Light", Light, false), ("System", System, system)]
    {
        click_on(&format!("Light or dark:{name}"), cx);
        assert_eq!(settings(&store, cx).appearance, chosen);
        assert_eq!(is_dark(cx), dark, "{name}");
        assert!(settings_are_open(&view, cx));
    }

    // Settings that cannot be read change nothing.
    click_on("Light or dark:Dark", cx);
    change(&store, cx, |store, _| store.settings = None);
    assert!(is_dark(cx));
}

#[gpui::test]
fn a_click_beside_the_settings_closes_them(cx: &mut TestAppContext) {
    let (view, store, cx) = open("default", cx);
    let before = settings(&store, cx);
    open_settings(cx);
    cx.simulate_click(point(px(10.), px(300.)), Modifiers::none());
    cx.run_until_parked();
    assert!(!settings_are_open(&view, cx));
    assert_eq!(settings(&store, cx), before);
}

#[gpui::test]
fn settings_that_cannot_be_read_can_be_tried_again(cx: &mut TestAppContext) {
    let (_, store, cx) = open("default", cx);
    change(&store, cx, |store, _| {
        store.settings = None;
        store.settings_error = Some("Could not read settings.json.".into());
    });
    open_settings(cx);
    assert!(!is_shown("add-folder", cx));
    click_on("retry-settings", cx);
    assert!(is_shown("add-folder", cx));
}

#[gpui::test]
fn everything_has_details(cx: &mut TestAppContext) {
    for state in ["default", "github-off", "first-run"] {
        let (view, store, cx) = open(state, cx);
        cx.simulate_resize(size(px(1000.), px(30_000.)));
        let all = rows(&view, cx);
        change(&store, cx, |store, _| store.open = all.iter().cloned().collect());
        for id in &all {
            let name = format!("{id}:details").leak();
            assert!(cx.debug_bounds(name).is_some(), "{name}");
        }
    }
}

#[gpui::test]
fn details_unfold(cx: &mut TestAppContext) {
    let (view, _, cx) = open("default", cx);
    let first = rows(&view, cx)[0].clone();
    click_on(&format!("row-{first}"), cx);
    watch(cx);
    assert!(is_shown(format!("{first}:details").leak(), cx));
}

#[gpui::test]
fn a_scan_keeps_what_is_at_the_top(cx: &mut TestAppContext) {
    let (view, store, cx) = open("huge", cx);
    let all = rows(&view, cx);
    cx.update(|window, cx| view.update(cx, |view, cx| view.focus_row(&all[150], window, cx)));
    cx.run_until_parked();
    let top = |cx: &mut VisualTestContext| {
        cx.update(|_, cx| {
            let view = view.read(cx);
            view.lines[view.list.state.logical_scroll_top().item_ix].key().1.to_owned()
        })
    };
    let before = top(cx);
    change(&store, cx, |store, cx| {
        store.groups.as_mut().unwrap().remove(0);
        // Works out again what is shown.
        store.set_query(String::new(), cx);
    });
    assert_eq!(top(cx), before);
}

#[gpui::test]
fn the_window_is_whole_while_the_first_list_fills_in(cx: &mut TestAppContext) {
    let (_, _, cx) = open("loading", cx);
    for shown in ["to-come", "All", "open-search", "scan", "settings", "add-a-folder"] {
        assert!(is_shown(shown, cx), "{shown}");
    }
    assert!(!is_shown("scan-first", cx) && !is_shown("review-all", cx));

    let (view, store, cx) = open("filling", cx);
    let more = |cx: &mut VisualTestContext| {
        let is_more = |line: &list::Line| matches!(line, list::Line::More);
        cx.update(|_, cx| view.read(cx).lines.iter().any(is_more))
    };
    assert!(more(cx) && !is_shown("to-come", cx));
    assert!(is_shown("review-all", cx));
    change(&store, cx, |store, _| (store.filling, store.scanning) = (false, false));
    assert!(!more(cx));
}

/// Draws a few seconds, picture by picture.
fn watch(cx: &mut VisualTestContext) {
    for _ in 0..80 {
        cx.executor().advance_clock(Duration::from_millis(50));
        cx.update(|window, _| window.refresh());
        cx.run_until_parked();
    }
}

#[gpui::test]
fn draws_a_few_seconds_of_each_drawing(cx: &mut TestAppContext) {
    for state in ["empty", "loading", "filling", "cleanup-done", "error"] {
        let (_, _, cx) = open(state, cx);
        watch(cx);
    }
}

#[gpui::test]
fn a_command_that_failed_is_the_only_one(cx: &mut TestAppContext) {
    let (_, store, cx) = open("default", cx);
    review_all(&store, cx);
    let single = read(&store, cx, |store| {
        let plans = &store.cleanup.as_ref().unwrap().plans;
        plans.iter().position(|run| run.plan.steps.len() == 1).expect("one has a single command")
    });
    change(&store, cx, |store, _| {
        let plans = &mut store.cleanup.as_mut().unwrap().plans;
        let run = plans.swap_remove(single);
        plans.clear();
        plans.push(run);
    });
    assert!(is_shown("run-cleanup", cx));
    change(&store, cx, |store, _| {
        store.cleanup.as_mut().unwrap().plans[0].result = Some(Err("It is needed".into()));
    });
    assert!(!is_shown("run-cleanup", cx));
}

#[gpui::test]
fn several_plans_run_at_the_same_time(cx: &mut TestAppContext) {
    let (_, store, cx) = open("cleanup-running", cx);
    let one = read(&store, cx, |store| store.cleanup.clone().unwrap());
    assert_eq!(cleanup::now_running(&one, 9), "Running command 5 of 9");
    change(&store, cx, |store, _| {
        store.cleanup.as_mut().unwrap().current.insert(4);
    });
    let two = read(&store, cx, |store| store.cleanup.clone().unwrap());
    assert_eq!(cleanup::now_running(&two, 9), "Running 2 commands, 4 of 9 done");
    // The later one ends first, and this is still the fifth.
    change(&store, cx, |store, _| {
        let cleanup = store.cleanup.as_mut().unwrap();
        cleanup.current.remove(&4);
        cleanup.plans[4].result = Some(Ok(()));
    });
    let one = read(&store, cx, |store| store.cleanup.clone().unwrap());
    assert_eq!(cleanup::now_running(&one, 9), "Running command 5 of 9");
}

#[gpui::test]
fn a_search_counts_within_a_status(cx: &mut TestAppContext) {
    let (view, _, cx) = open("default", cx);
    let of = |counts: Counts| [counts.probably_done, counts.unknown, counts.in_use];
    for (at, name) in ["Probably done", "Unknown", "In use"].into_iter().enumerate() {
        click_on(name, cx);
        cx.simulate_input("/");
        cx.simulate_input("e");
        cx.run_until_parked();
        let (counts, shown) = cx.update(|_, cx| {
            let view = view.read(cx);
            (view.counts, view.lines.iter().filter_map(list::Line::id).count())
        });
        assert!(shown > 0, "{name}");
        assert_eq!(shown, of(counts)[at], "{name}");
        click_on("clear-search", cx);
        click_on(name, cx);
    }
}

#[gpui::test]
fn a_narrow_window_still_shows_everything(cx: &mut TestAppContext) {
    let (view, store, cx) = open("default", cx);
    let first = rows(&view, cx)[0].clone();
    change(&store, cx, |store, _| store.open = [first.clone()].into());
    for width in [420., 700., 1200.] {
        cx.simulate_resize(size(px(width), px(640.)));
        cx.run_until_parked();
        let row = cx.debug_bounds(format!("row-{first}").leak()).unwrap();
        assert!(row.left() >= px(0.) && row.right() <= px(width), "{row:?}");
    }
}

/// Keys that reach the window while the commands are open change nothing.
#[gpui::test]
fn the_commands_keep_the_rest_quiet(cx: &mut TestAppContext) {
    let (view, store, cx) = open("default", cx);
    let first = rows(&view, cx)[0].clone();
    review_all(&store, cx);
    let before = read(&store, cx, |store| store.scanned_at);
    cx.dispatch_action(Scan);
    cx.dispatch_action(SelectShown);
    cx.dispatch_action(Find);
    cx.update(|window, cx| {
        view.update(cx, |view, cx| {
            view.enter_list(window, cx);
            view.open_row(&first, window, cx);
        });
    });
    cx.run_until_parked();
    let (scanned, ticked, open) =
        read(&store, cx, |store| (store.scanned_at, store.selected.len(), store.open.len()));
    assert_eq!((scanned, ticked, open), (before, 0, 0));
    assert!(is_open(&store, cx) && untouched(&store, cx));
}

#[gpui::test]
fn a_newer_version_is_offered_and_can_wait(cx: &mut TestAppContext) {
    let (_, store, cx) = open("default", cx);
    let offer = Update {
        version: "999.0.0".into(),
        command: Some("install it".into()),
        running: false,
        error: None,
    };
    let show = |update: Update, cx: &mut VisualTestContext| {
        change(&store, cx, |store, _| store.update = Some(update));
    };
    show(offer.clone(), cx);
    assert!(!is_shown("download-update", cx), "one button is enough");
    click_on("skip-update", cx);
    assert!(!is_shown("update", cx));

    // The sample cannot install anything, so it comes back with a reason.
    show(offer.clone(), cx);
    click_on("update", cx);
    let update = read(&store, cx, |store| store.update.clone()).unwrap();
    assert!(!update.running && update.error.is_some());
    assert!(is_shown("update", cx), "to try again");
    assert!(is_shown("download-update", cx), "for when that does not help");

    show(Update { running: true, ..offer.clone() }, cx);
    for button in ["update", "download-update", "skip-update"] {
        assert!(!is_shown(button, cx), "{button}");
    }

    // Installed in another way, so the page has it.
    show(Update { command: None, ..offer }, cx);
    assert!(!is_shown("update", cx));
    click_on("download-update", cx);
    assert!(cx.opened_url().is_some_and(|url| url.ends_with("/releases/latest")));
    assert!(untouched(&store, cx));
}

#[gpui::test]
fn the_version_opens_a_panel_of_its_own(cx: &mut TestAppContext) {
    let (view, store, cx) = open("default", cx);
    let about = |cx: &mut VisualTestContext| cx.update(|_, cx| view.read(cx).about_open);
    click_on("about", cx);
    assert!(about(cx) && focused("close-about", &view, cx));
    click_on("changes", cx);
    let page = cx.opened_url().unwrap();
    assert!(page.ends_with(&format!("/releases/tag/v{}", crate::update::THIS)), "{page}");
    // The sample has nobody to ask, and says so.
    assert!(!is_shown("checked", cx));
    click_on("check-updates", cx);
    let said = read(&store, cx, |store| store.check.clone());
    assert_eq!(said, Some(Check::Failed("Nobody to ask.".into())));
    change(&store, cx, |store, _| store.settings.as_mut().unwrap().updates = false);
    assert!(!is_shown("check-updates", cx), "nobody is asked with the switch off");
    click_on("close-about", cx);
    assert!(!about(cx));

    // Beside it, or Escape.
    click_on("about", cx);
    let corner = point(px(5.), px(5.));
    cx.simulate_click(corner, Modifiers::none());
    cx.run_until_parked();
    assert!(!about(cx));

    // From the tray, it takes the place of the settings, but not of commands.
    open_settings(cx);
    cx.update(|_, cx| store.update(cx, Store::show_about));
    cx.run_until_parked();
    assert!(about(cx) && !settings_are_open(&view, cx));
    press("escape", cx);
    assert!(!about(cx));
    review_all(&store, cx);
    cx.update(|_, cx| store.update(cx, Store::show_about));
    cx.run_until_parked();
    assert!(!about(cx) && is_open(&store, cx));
}
