//! What must never go wrong in the window.

use gpui::{
    AppContext, Entity, KeyDownEvent, KeyUpEvent, Keystroke, Modifiers, MouseButton,
    MouseDownEvent, MouseUpEvent, TestAppContext, VisualTestContext, point, px, size,
};

use super::*;
use crate::{sample, store::Store};

mod commands;
mod controls;
mod states;

fn open<'a>(
    state: &str,
    cx: &'a mut TestAppContext,
) -> (Entity<MainView>, Entity<Store>, &'a mut VisualTestContext) {
    cx.update(init);
    let store = cx.new(|_| sample::store(state));
    let (view, cx) = cx.add_window_view({
        let store = store.clone();
        |window, cx| MainView::new(store, window, cx)
    });
    cx.simulate_resize(size(px(880.), px(640.)));
    cx.run_until_parked();
    (view, store, cx)
}

/// Down and up again, because buttons answer when a key is let go.
fn press(key: &str, cx: &mut VisualTestContext) {
    let keystroke = Keystroke { key: key.into(), ..Keystroke::default() };
    cx.simulate_event(KeyDownEvent {
        keystroke: keystroke.clone(),
        is_held: false,
        prefer_character_input: false,
    });
    cx.simulate_event(KeyUpEvent { keystroke });
    cx.run_until_parked();
}

fn click(name: &'static str, count: usize, cx: &mut VisualTestContext) {
    let position = cx.debug_bounds(name).expect("it is on screen").center();
    cx.simulate_event(MouseDownEvent {
        position,
        button: MouseButton::Left,
        modifiers: Modifiers::none(),
        click_count: count,
        first_mouse: false,
    });
    cx.simulate_event(MouseUpEvent {
        position,
        button: MouseButton::Left,
        modifiers: Modifiers::none(),
        click_count: count,
    });
}

/// The same with a name that is put together, once everything has settled.
#[track_caller]
fn click_on(name: &str, cx: &mut VisualTestContext) {
    cx.run_until_parked();
    let name: &'static str = name.to_owned().leak();
    assert!(cx.debug_bounds(name).is_some(), "{name} is not on screen");
    click(name, 1, cx);
    cx.run_until_parked();
}

fn is_shown(name: &'static str, cx: &mut VisualTestContext) -> bool {
    cx.run_until_parked();
    cx.debug_bounds(name).is_some()
}

fn clipboard(cx: &mut VisualTestContext) -> String {
    cx.read_from_clipboard().and_then(|item| item.text()).unwrap_or_default()
}

/// Changes the store like a scan or a setting does.
fn change(
    store: &Entity<Store>,
    cx: &mut VisualTestContext,
    how: impl FnOnce(&mut Store, &mut Context<Store>),
) {
    cx.update(|_, cx| {
        store.update(cx, |store, cx| {
            how(store, cx);
            cx.notify();
        });
    });
    cx.run_until_parked();
}

fn read<R>(store: &Entity<Store>, cx: &mut VisualTestContext, ask: impl FnOnce(&Store) -> R) -> R {
    cx.update(|_, cx| ask(store.read(cx)))
}

fn focused(name: &str, view: &Entity<MainView>, cx: &mut VisualTestContext) -> bool {
    cx.update(|window, cx| {
        view.read(cx).handles.get(name).is_some_and(|handle| handle.is_focused(window))
    })
}

fn review_all(store: &Entity<Store>, cx: &mut VisualTestContext) {
    change(store, cx, |store, cx| store.review(&store.all_done_targets(), cx));
}

/// The line at the top of the list, counted from its first one.
fn top(view: &Entity<MainView>, cx: &mut VisualTestContext) -> usize {
    cx.update(|_, cx| view.read(cx).list.state.logical_scroll_top().item_ix)
}

/// Whether nothing has run and nothing is running.
fn untouched(store: &Entity<Store>, cx: &mut VisualTestContext) -> bool {
    cx.update(|_, cx| {
        let store = store.read(cx);
        store.cleanup.as_ref().is_none_or(|cleanup| {
            !cleanup.running
                && cleanup.plans.iter().all(|run| run.done == 0 && run.result.is_none())
        })
    })
}

fn is_open(store: &Entity<Store>, cx: &mut VisualTestContext) -> bool {
    cx.update(|_, cx| store.read(cx).cleanup.is_some())
}

#[gpui::test]
fn enter_and_space_never_run_what_was_just_opened(cx: &mut TestAppContext) {
    let (view, store, cx) = open("default", cx);
    let all = cx.update(|_, cx| store.read(cx).counts().all);
    for key in ["enter", "space"] {
        review_all(&store, cx);
        assert!(focused("cancel-cleanup", &view, cx));
        press(key, cx);
        assert!(!is_open(&store, cx), "{key} is Cancel");
    }
    // A key that was held while the commands opened does not count either.
    review_all(&store, cx);
    cx.simulate_event(KeyUpEvent {
        keystroke: Keystroke { key: "enter".into(), ..Keystroke::default() },
    });
    assert!(is_open(&store, cx) && untouched(&store, cx));
    assert_eq!(cx.update(|_, cx| store.read(cx).counts().all), all);
}

#[gpui::test]
fn escape_closes_before_but_not_while_running(cx: &mut TestAppContext) {
    let (_, store, cx) = open("default", cx);
    review_all(&store, cx);
    press("escape", cx);
    assert!(!is_open(&store, cx));

    let (_, store, cx) = open("cleanup-running", cx);
    press("escape", cx);
    press("enter", cx);
    assert!(is_open(&store, cx));
}

#[gpui::test]
fn only_a_click_runs_and_only_what_is_ticked(cx: &mut TestAppContext) {
    let (view, store, cx) = open("default", cx);
    review_all(&store, cx);
    let plans = cx.update(|_, cx| store.read(cx).cleanup.as_ref().unwrap().plans.len());
    assert!(plans > 2);

    // Leaves out the first one with the keyboard.
    cx.update(|window, cx| {
        let handle = view.update(cx, |view, cx| view.handle("plan-0", cx));
        window.focus(&handle, cx);
    });
    cx.run_until_parked();
    press("space", cx);
    assert!(cx.update(|_, cx| view.read(cx).sheet.left_out.contains(&0)));
    let kept: Vec<_> = cx.update(|_, cx| {
        let cleanup = store.read(cx).cleanup.as_ref().unwrap();
        cleanup.plans[1..].iter().map(|run| run.plan.target.clone()).collect()
    });

    // The second half of a double click is not a yes.
    click("run-cleanup", 2, cx);
    assert!(untouched(&store, cx));

    click("run-cleanup", 1, cx);
    assert!(!untouched(&store, cx));
    let ran: Vec<_> = cx.update(|_, cx| {
        let cleanup = store.read(cx).cleanup.as_ref().unwrap();
        cleanup.plans.iter().map(|run| run.plan.target.clone()).collect()
    });
    assert_eq!(ran, kept);
}

#[gpui::test]
fn nothing_can_run_when_everything_is_left_out(cx: &mut TestAppContext) {
    let (view, store, cx) = open("default", cx);
    review_all(&store, cx);
    cx.update(|_, cx| {
        let plans = store.read(cx).cleanup.as_ref().unwrap().plans.len();
        view.update(cx, |view, cx| {
            view.sheet.left_out = (0..plans).collect();
            cx.notify();
        });
    });
    cx.run_until_parked();
    assert!(cx.debug_bounds("run-cleanup").is_none());
    assert!(untouched(&store, cx));
}

#[gpui::test]
fn tab_stays_inside_the_sheet_and_comes_back(cx: &mut TestAppContext) {
    let (view, store, cx) = open("default", cx);
    press("down", cx);
    let first = cx.update(|_, cx| view.read(cx).chosen.clone()).expect("there are rows");
    assert!(focused(&first, &view, cx));

    review_all(&store, cx);
    for key in ["tab"; 40] {
        press(key, cx);
        assert!(cx.update(|window, cx| {
            let sheet = view.read(cx).sheet.focus.clone();
            sheet.contains_focused(window, cx) && !sheet.is_focused(window)
        }));
    }
    press("escape", cx);
    assert!(focused(&first, &view, cx), "back where it was");
}

/// The ids of all rows, from the top.
fn rows(view: &Entity<MainView>, cx: &mut VisualTestContext) -> Vec<String> {
    cx.update(|_, cx| view.read(cx).lines.iter().filter_map(Line::id).cloned().collect())
}

#[gpui::test]
fn arrows_walk_the_rows(cx: &mut TestAppContext) {
    let (view, store, cx) = open("huge", cx);
    cx.update(|_, cx| cx.set_reduce_motion(true));
    let rows = rows(&view, cx);
    press("down", cx);
    assert!(focused(&rows[0], &view, cx));
    press("down", cx);
    press("down", cx);
    assert!(focused(&rows[2], &view, cx));
    press("up", cx);
    assert!(focused(&rows[1], &view, cx));
    press("end", cx);
    let last = rows.last().expect("it is not empty");
    assert!(focused(last, &view, cx), "also one that was never drawn");
    press("home", cx);
    let first = &rows[0];
    assert!(focused(first, &view, cx));

    let is_open = |cx: &mut VisualTestContext| cx.update(|_, cx| store.read(cx).open.len() == 1);
    press("enter", cx);
    assert!(is_open(cx));
    press("tab", cx);
    assert!(!focused(first, &view, cx), "into the details");
    press("up", cx);
    assert!(focused(first, &view, cx) && is_open(cx), "back to their row");
    press("escape", cx);
    assert!(!is_open(cx) && focused(first, &view, cx));
}

#[gpui::test]
fn a_tile_selects_and_a_row_opens(cx: &mut TestAppContext) {
    let (view, store, cx) = open("default", cx);
    cx.update(|_, cx| cx.set_reduce_motion(true));
    let first = rows(&view, cx)[0].clone();
    let state = |cx: &mut VisualTestContext| {
        cx.update(|_, cx| (store.read(cx).selected.len(), store.read(cx).open.len()))
    };
    click_on(&format!("tile-{first}"), cx);
    assert_eq!(state(cx), (1, 0));
    click_on(&format!("row-{first}"), cx);
    assert_eq!(state(cx), (1, 1));
    assert!(untouched(&store, cx));
}

#[gpui::test]
fn what_is_gone_leaves_the_list(cx: &mut TestAppContext) {
    let (view, store, cx) = open("default", cx);
    let before = rows(&view, cx);
    cx.update(|_, cx| {
        store.update(cx, |store, cx| {
            let groups = store.groups.as_mut().expect("there is a list");
            groups[0].items.remove(1);
            groups.remove(1);
            // Works out again what is shown.
            store.set_query(String::new(), cx);
        });
    });
    let gone = |cx: &mut VisualTestContext| {
        cx.update(|_, cx| {
            let lines = view.read(cx).lines.iter();
            lines.filter(|line| matches!(line, Line::Gone(_))).count()
        })
    };
    cx.update(|_, cx| view.update(cx, |view, _| assert!(view.leaving.is_some())));
    let left = rows(&view, cx).len();
    assert_eq!(gone(cx), before.len() - left + 1, "with the heading of its project");
    cx.executor().advance_clock(Duration::from_secs(1));
    cx.update(|window, _| window.refresh());
    cx.run_until_parked();
    assert_eq!(gone(cx), 0);
    assert_eq!(rows(&view, cx).len(), left);
}

#[gpui::test]
fn a_new_width_keeps_the_place_in_the_list(cx: &mut TestAppContext) {
    let (view, _, cx) = open("huge", cx);
    let middle = rows(&view, cx)[120].clone();
    cx.update(|window, cx| view.update(cx, |view, cx| view.focus_row(&middle, window, cx)));
    cx.run_until_parked();
    let at = top(&view, cx);
    assert!(at > 0);
    for width in [420., 700., 1300., 1700., 880.] {
        cx.simulate_resize(size(px(width), px(640.)));
        cx.run_until_parked();
        assert_eq!(top(&view, cx), at);
    }
}

#[gpui::test]
fn slash_searches_and_escape_clears(cx: &mut TestAppContext) {
    let (view, store, cx) = open("default", cx);
    let query = |cx: &mut VisualTestContext| cx.update(|_, cx| store.read(cx).query.clone());
    cx.simulate_input("/");
    cx.simulate_input("claude/fix");
    assert_eq!(query(cx), "claude/fix");
    assert_eq!(cx.update(|_, cx| view.read(cx).counts.all), 1);
    press("escape", cx);
    assert_eq!(query(cx), "");
    assert_eq!(cx.update(|_, cx| view.read(cx).search.read(cx).text().to_owned()), "");
}

#[gpui::test]
fn github_stays_off_until_the_switch_is_pressed(cx: &mut TestAppContext) {
    let (view, store, cx) = open("github-off", cx);
    let on = |cx: &mut VisualTestContext| {
        cx.update(|_, cx| store.read(cx).settings.as_ref().is_some_and(|settings| settings.github))
    };
    cx.update(|window, cx| view.update(cx, |view, cx| view.open_github_setting(window, cx)));
    cx.run_until_parked();
    assert!(!on(cx), "the hint only leads to it");
    press("space", cx);
    assert!(on(cx));
}

#[gpui::test]
fn draws_every_state_at_every_size(cx: &mut TestAppContext) {
    for state in sample::STATES {
        let (_, _, cx) = open(state, cx);
        for (width, height) in [(420., 480.), (700., 480.), (1600., 1000.)] {
            cx.simulate_resize(size(px(width), px(height)));
            cx.run_until_parked();
            cx.simulate_mouse_move(point(px(200.), px(300.)), None, Modifiers::none());
            press("tab", cx);
        }
    }
}

#[gpui::test]
fn a_menu_narrows_the_list(cx: &mut TestAppContext) {
    let (view, store, cx) = open("default", cx);
    let menu = |cx: &mut VisualTestContext| cx.update(|_, cx| view.read(cx).menu.is_some());
    click_on("narrow-0", cx);
    assert!(menu(cx));
    // A second click on the button only closes it.
    click_on("narrow-0", cx);
    assert!(!menu(cx));

    let all = cx.update(|_, cx| store.read(cx).counts().all);
    click_on("narrow-0", cx);
    press("down", cx);
    press("enter", cx);
    assert!(!menu(cx));
    let (narrow, count) = cx.update(|_, cx| {
        let store = store.read(cx);
        (store.narrow.clone(), store.counts().all)
    });
    assert_eq!(narrow.sort, Some(crate::items::Sort::Worktree));
    assert!(count > 0 && count < all);
    press("escape", cx);
    assert!(cx.update(|_, cx| store.read(cx).narrow.is_empty()));
}

#[gpui::test]
fn ticked_rows_are_reviewed_and_handed_off(cx: &mut TestAppContext) {
    let (view, store, cx) = open("default", cx);
    // The bar comes up from behind the last line, which has buttons too.
    cx.update(|_, cx| cx.set_reduce_motion(true));
    let ids: Vec<String> = cx.update(|_, cx| {
        let groups = store.read(cx).visible();
        groups.iter().flat_map(|group| &group.items).map(|item| item.id.clone()).collect()
    });
    let ticked = |cx: &mut VisualTestContext| cx.update(|_, cx| store.read(cx).selected.len());
    press("down", cx);
    press("x", cx);
    assert_eq!(ticked(cx), 1);
    cx.update(|_, cx| view.update(cx, |view, cx| view.tick(&ids[2], true, cx)));
    cx.run_until_parked();
    assert_eq!(ticked(cx), 3, "with everything in between");

    click_on("hand-off", cx);
    click_on("choice-0", cx);
    assert!(cx.opened_url().is_some_and(|url| url.starts_with("claude://code/new?q=")));
    let copied = cx.read_from_clipboard().and_then(|item| item.text()).unwrap();
    assert!(copied.contains("\n3. ") && !copied.contains("\n4. "));
    assert!(untouched(&store, cx));

    click_on("clean-up-selected", cx);
    assert!(is_open(&store, cx) && untouched(&store, cx), "shown, not run");
    press("escape", cx);
    press("escape", cx);
    assert_eq!(ticked(cx), 0);
}

/// Every distance, corner and text size comes from `theme.rs`, so that what belongs
/// together stays the same everywhere.
#[test]
fn distances_and_sizes_come_from_the_theme() {
    const SETS: [&str; 25] = [
        "p",
        "px",
        "py",
        "pt",
        "pb",
        "pl",
        "pr",
        "m",
        "mx",
        "my",
        "mt",
        "mb",
        "ml",
        "mr",
        "gap",
        "gap_x",
        "gap_y",
        "rounded",
        "rounded_t",
        "rounded_b",
        "rounded_l",
        "rounded_r",
        "border",
        "scroll_m",
        "text_size",
    ];
    let folder = concat!(env!("CARGO_MANIFEST_DIR"), "/src/ui");
    let mut own = Vec::new();
    for file in std::fs::read_dir(folder).unwrap() {
        let path = file.unwrap().path();
        if path.is_dir() || path.file_name().is_some_and(|name| name == "tests.rs") {
            continue;
        }
        let code = std::fs::read_to_string(&path).unwrap();
        for set in SETS {
            for (at, found) in code.match_indices(&format!(".{set}(px(")) {
                let value = &code[at + found.len()..];
                // Something worked out, such as half a height, is not a distance of its own.
                // Nothing at all is always fine.
                let value = &value[..value.find(')').unwrap_or_default()];
                if value.parse::<f32>().is_ok_and(|value| value != 0.) {
                    let line = code[..at].lines().count();
                    own.push(format!("{}:{line}: {}{value})", path.display(), &found[1..]));
                }
            }
        }
    }
    assert!(own.is_empty(), "use SPACE_…, RADIUS_… or SIZE_… from theme.rs:\n{}", own.join("\n"));
}
