//! The commands before, while and after they run, with more of them than fit
//! in the window.

use gpui::{ScrollDelta, ScrollEvent};

use super::*;
use crate::ui::cleanup::Part;

/// How many plans there are, all of them shown with their commands.
fn many(store: &Entity<Store>, cx: &mut VisualTestContext) -> usize {
    review_all(store, cx);
    let plans = read(store, cx, |store| store.cleanup.as_ref().unwrap().plans.len());
    assert!(plans > 30, "{plans}");
    plans
}

fn shows(name: String, cx: &mut VisualTestContext) -> bool {
    is_shown(name.leak(), cx)
}

/// Shift and Tab.
fn back(cx: &mut VisualTestContext) {
    cx.simulate_keystrokes("shift-tab");
    cx.run_until_parked();
}

fn scroll(by: f32, cx: &mut VisualTestContext) {
    let position = point(px(600.), px(300.));
    cx.simulate_event(ScrollEvent {
        position,
        delta: ScrollDelta::Pixels(point(px(0.), px(by))),
        ..Default::default()
    });
    cx.run_until_parked();
}

#[gpui::test]
fn only_plans_in_view_are_drawn(cx: &mut TestAppContext) {
    let (_, store, cx) = open("huge", cx);
    let plans = many(&store, cx);
    let drawn = |cx: &mut VisualTestContext| {
        (0..plans).filter(|at| shows(format!("copy-plan-{at}"), cx)).collect::<Vec<_>>()
    };
    let first = drawn(cx);
    assert!(first[0] == 0 && first.len() < 12, "{first:?}");
    // Rolls to the end, where every plan has been in view.
    let mut seen = first.len();
    for _ in 0..plans {
        scroll(-300., cx);
        let now = drawn(cx);
        assert!(now.len() < 12 && now.first().is_none_or(|at| *at <= seen), "{seen} {now:?}");
        seen = now.last().map_or(seen, |at| at + 1);
    }
    assert_eq!(seen, plans);
}

#[gpui::test]
fn all_are_drawn_when_there_are_not_many(cx: &mut TestAppContext) {
    let (view, store, cx) = open("huge", cx);
    let plans = many(&store, cx);
    assert!(plans >= 50, "{plans}");
    let keep = |plans, cx: &mut VisualTestContext| {
        change(&store, cx, |store, _| store.cleanup.as_mut().unwrap().plans.truncate(plans));
        (0..plans).filter(|at| shows(format!("copy-plan-{at}"), cx)).count()
    };
    // The room below them is a line too.
    assert!(keep(50, cx) < 12);
    assert_eq!(keep(49, cx), 49);
    // The window goes from one to the next by itself, there and back.
    press("tab", cx);
    for at in 0..49 {
        for name in [format!("plan-{at}"), format!("copy-plan-{at}")] {
            press("tab", cx);
            assert!(focused(&name, &view, cx), "{name}");
        }
    }
    press("tab", cx);
    assert!(focused("cancel-cleanup", &view, cx));
    back(cx);
    assert!(focused("copy-plan-48", &view, cx));
    // The running one comes into view, and the end begins at the top.
    let down =
        |cx: &mut VisualTestContext| cx.update(|_, cx| view.read(cx).sheet.scroll.offset().y);
    change(&store, cx, |store, _| {
        let cleanup = store.cleanup.as_mut().unwrap();
        cleanup.running = true;
        cleanup.plans[..40].iter_mut().for_each(|run| run.result = Some(Ok(())));
    });
    change(&store, cx, |_, _| {});
    assert!(down(cx) < px(-1000.));
    change(&store, cx, |store, _| {
        let cleanup = store.cleanup.as_mut().unwrap();
        cleanup.running = false;
        cleanup.plans.iter_mut().for_each(|run| run.result = Some(Ok(())));
        cleanup.plans.truncate(40);
    });
    assert_eq!(down(cx), px(0.));
}

#[gpui::test]
fn tab_reaches_every_plan_in_its_order(cx: &mut TestAppContext) {
    let (view, store, cx) = open("huge", cx);
    let plans = many(&store, cx);
    press("tab", cx);
    assert!(focused("run-cleanup", &view, cx));
    for at in 0..plans {
        for name in [format!("plan-{at}"), format!("copy-plan-{at}")] {
            press("tab", cx);
            assert!(focused(&name, &view, cx), "{name}");
            let copy = cx.debug_bounds(format!("copy-plan-{at}").leak()).expect("it is drawn");
            assert!(copy.top() > px(80.) && copy.bottom() < px(570.), "{name} at {copy:?}");
        }
    }
    press("tab", cx);
    assert!(focused("cancel-cleanup", &view, cx));
    back(cx);
    assert!(focused(&format!("copy-plan-{}", plans - 1), &view, cx), "the way back");
}

#[gpui::test]
fn the_keyboard_stays_on_a_plan_that_scrolls_away(cx: &mut TestAppContext) {
    let (view, store, cx) = open("huge", cx);
    let plans = many(&store, cx);
    for _ in 0..4 {
        press("tab", cx);
    }
    assert!(focused("plan-1", &view, cx));
    scroll(-3000., cx);
    assert!(focused("plan-1", &view, cx));
    press("space", cx);
    assert!(cx.update(|_, cx| view.read(cx).sheet.left_out.contains(&1)));
    press("tab", cx);
    press("tab", cx);
    assert!(focused("plan-2", &view, cx), "goes on from there");

    // From the first one back, around the corner to the buttons.
    for _ in 0..4 {
        back(cx);
    }
    assert!(focused("plan-0", &view, cx));
    scroll(-3000., cx);
    back(cx);
    assert!(focused("run-cleanup", &view, cx));

    // A click beside the controls gives the keyboard to the sheet.
    scroll(1_000_000., cx);
    let copy = cx.debug_bounds("copy-plan-0").unwrap();
    cx.simulate_click(copy.bottom_left() + point(px(0.), px(12.)), Modifiers::none());
    cx.run_until_parked();
    assert!(cx.update(|window, cx| view.read(cx).sheet.focus.is_focused(window)));
    press("tab", cx);
    assert!(focused("plan-0", &view, cx));
    assert!(untouched(&store, cx) && plans > 2);
}

#[gpui::test]
fn the_running_command_stays_in_view(cx: &mut TestAppContext) {
    let (view, store, cx) = open("huge", cx);
    let plans = many(&store, cx);
    change(&store, cx, |store, _| store.cleanup.as_mut().unwrap().running = true);
    for at in [0, 1, 7, plans / 2, plans - 1] {
        change(&store, cx, |store, _| {
            for run in &mut store.cleanup.as_mut().unwrap().plans[..at] {
                run.result = Some(Ok(()));
            }
        });
        // As in the next frame, which knows its real height.
        change(&store, cx, |_, _| {});
        cx.update(|_, cx| {
            let list = &view.read(cx).sheet.list.state;
            let (card, view) = (list.bounds_for_item(at).unwrap(), list.viewport_bounds());
            assert!(card.top() >= view.top() && card.bottom() <= view.bottom(), "{at}: {card:?}");
        });
    }
}

#[gpui::test]
fn the_end_begins_with_what_failed(cx: &mut TestAppContext) {
    let (view, store, cx) = open("huge", cx);
    let plans = many(&store, cx);
    scroll(-3000., cx);
    let parts = |cx: &mut VisualTestContext| cx.update(|_, cx| view.read(cx).sheet.parts.clone());
    change(&store, cx, |store, _| {
        let cleanup = store.cleanup.as_mut().unwrap();
        cleanup.plans.iter_mut().for_each(|run| run.result = Some(Ok(())));
        cleanup.plans[5].result = Some(Err("It is needed".into()));
        cleanup.skipped =
            (0..40).map(|at| (format!("thing {at}"), "It is in use.".into())).collect();
    });
    let now = parts(cx);
    assert_eq!(
        now[..4],
        [Part::Plan(5), Part::GotBack { below: true }, Part::WhatRan, Part::Plan(0)]
    );
    assert_eq!(now.len(), plans + 2 + 40 + 1);
    let top = cx.update(|_, cx| view.read(cx).sheet.list.position().0);
    assert_eq!(top, px(0.));
    // What stays as it is stands below, down to the last one.
    cx.update(|window, cx| {
        view.read(cx).sheet.list.scroll_to(px(1_000_000.));
        window.refresh();
    });
    cx.run_until_parked();
    let last = cx.update(|_, cx| {
        let list = &view.read(cx).sheet.list.state;
        let bounds = list.bounds_for_item(now.len() - 1).expect("the end is in view");
        bounds.bottom() - list.viewport_bounds().bottom()
    });
    assert!(last <= px(1.), "{last:?}");

    // When nothing worked, there is nothing to celebrate.
    change(&store, cx, |store, _| {
        let cleanup = store.cleanup.as_mut().unwrap();
        cleanup.plans.iter_mut().for_each(|run| run.result = Some(Err("No".into())));
        cleanup.skipped.clear();
    });
    assert_eq!(parts(cx).len(), plans + 1);
    press("enter", cx);
    assert!(!is_open(&store, cx));
}

/// The labels a screen reader finds for this role, in its order, and what it
/// says about their places.
fn spoken(role: &str, cx: &mut VisualTestContext) -> Vec<(String, Option<u64>)> {
    cx.run_until_parked();
    let tree = cx.update(|window, _| window.debug_a11y_tree_json()).expect("it is asked for");
    let tree: serde_json::Value = serde_json::from_str(&tree).unwrap();
    fn add(
        name: &str,
        role: &str,
        nodes: &serde_json::Value,
        found: &mut Vec<(String, Option<u64>)>,
    ) {
        let aria = &nodes[name]["aria"];
        if aria["role"] == role {
            let label = aria["label"].as_str().unwrap_or_default().to_owned();
            found.push((label, aria["position_in_set"].as_u64()));
        }
        for child in nodes[name]["children"].as_array().into_iter().flatten() {
            add(child.as_str().unwrap(), role, nodes, found);
        }
    }
    let mut found = Vec::new();
    add(tree["root"].as_str().unwrap(), role, &tree["nodes"], &mut found);
    found
}

#[gpui::test]
fn a_screen_reader_finds_every_command(cx: &mut TestAppContext) {
    let (_, store, cx) = open("huge", cx);
    cx.simulate_accessibility_activation();
    many(&store, cx);
    // Few enough to draw all of them.
    change(&store, cx, |store, _| store.cleanup.as_mut().unwrap().plans.truncate(20));
    let (steps, warnings) = read(&store, cx, |store| {
        let plans = &store.cleanup.as_ref().unwrap().plans;
        let steps = plans.iter().flat_map(|run| &run.plan.steps).map(|step| step.shown());
        let warnings = plans.iter().filter(|run| run.plan.warning.is_some());
        (steps.collect::<Vec<_>>(), warnings.count())
    });
    let code = spoken("Code", cx);
    assert_eq!(code.len(), steps.len());
    for (at, ((spoken, _), step)) in code.iter().zip(&steps).enumerate() {
        assert_eq!(*spoken, format!("Command {}: {step}", at + 1));
    }
    assert!(warnings > 1);
    assert_eq!(spoken("Note", cx).len(), warnings);

    // At the end, what failed comes first, and the places say so.
    change(&store, cx, |store, _| {
        for (at, run) in store.cleanup.as_mut().unwrap().plans.iter_mut().enumerate() {
            run.result = Some(if at % 5 == 3 { Err(format!("No {at}")) } else { Ok(()) });
        }
    });
    let alerts: Vec<String> = spoken("Alert", cx).into_iter().map(|(label, _)| label).collect();
    assert_eq!(alerts, ["No 3", "No 8", "No 13", "No 18"]);
    let ended = spoken("ListItem", cx);
    let ended = ended
        .iter()
        .filter(|(label, _)| label.ends_with(", done") || label.ends_with(", did not finish"));
    let places: Vec<_> = ended.map(|(_, place)| place.unwrap()).collect();
    assert_eq!(places, (1..=20).collect::<Vec<_>>());
}

/// One that ends early must not pop again when enough others have ended.
#[gpui::test]
fn each_plan_ends_at_its_own_time(cx: &mut TestAppContext) {
    let (view, store, cx) = open("huge", cx);
    let plans = many(&store, cx);
    let ended = |cx: &mut VisualTestContext| cx.update(|_, cx| view.read(cx).sheet.ended.clone());
    change(&store, cx, |store, _| store.cleanup.as_mut().unwrap().running = true);
    assert_eq!(ended(cx), vec![None; plans]);
    let mut times = Vec::new();
    for at in [7, 2, 40] {
        cx.executor().advance_clock(std::time::Duration::from_secs(1));
        times.push((at, cx.executor().now()));
        change(&store, cx, |store, _| {
            store.cleanup.as_mut().unwrap().plans[at].result = Some(Ok(()));
        });
        let ended = ended(cx);
        assert!(times.iter().all(|(at, time)| ended[*at] == Some(*time)));
        assert_eq!(ended.iter().flatten().count(), times.len());
    }
}

/// What is left out far down the list, and nothing else, does not run.
#[gpui::test]
fn what_was_left_out_after_scrolling_does_not_run(cx: &mut TestAppContext) {
    let (_, store, cx) = open("huge", cx);
    let plans = many(&store, cx);
    let targets = |store: &Store| -> Vec<_> {
        let cleanup = store.cleanup.as_ref().unwrap();
        cleanup.plans.iter().map(|run| run.plan.target.clone()).collect()
    };
    let mut wanted = read(&store, cx, targets);
    let mut left_out = Vec::new();
    for _ in 0..4 {
        scroll(-900., cx);
        // Wholly in view, so that the click does not land on the bar below.
        let in_view = |at| {
            let copy = cx.debug_bounds(format!("copy-plan-{at}").leak())?;
            (copy.top() > px(110.) && copy.bottom() < px(540.)).then_some((at, copy))
        };
        let (at, copy) = (0..plans).find_map(in_view).unwrap();
        // The title is on the same line.
        cx.simulate_click(copy.center() - point(px(200.), px(0.)), Modifiers::none());
        cx.run_until_parked();
        left_out.push(at);
    }
    // Back in view, it is still the same one.
    scroll(1_000_000., cx);
    cx.simulate_resize(size(px(420.), px(500.)));
    left_out.dedup();
    assert_eq!(left_out.len(), 4);
    for at in left_out.iter().rev() {
        wanted.remove(*at);
    }
    click_on("run-cleanup", cx);
    assert_eq!(read(&store, cx, targets), wanted);
}

#[gpui::test]
fn resizing_while_it_runs_keeps_the_right_plans(cx: &mut TestAppContext) {
    let (view, store, cx) = open("huge", cx);
    let plans = many(&store, cx);
    change(&store, cx, |store, _| store.cleanup.as_mut().unwrap().running = true);
    for (step, width) in [420., 1400., 360., 880.].into_iter().enumerate() {
        let current = (step + 1) * plans / 5;
        change(&store, cx, |store, _| {
            for (at, run) in store.cleanup.as_mut().unwrap().plans[..current].iter_mut().enumerate()
            {
                run.result = Some(if at % 3 == 0 { Err("It is needed".into()) } else { Ok(()) });
            }
        });
        cx.simulate_resize(size(px(width), px(500.)));
        change(&store, cx, |_, _| {});
        cx.update(|_, cx| {
            let list = &view.read(cx).sheet.list.state;
            let (card, view) = (list.bounds_for_item(current), list.viewport_bounds());
            let card = card.expect("it is drawn");
            assert!(card.top() >= view.top() && card.top() < view.bottom(), "{width}: {card:?}");
        });
    }
    // Everything ends, with failures in the middle, while the window is small.
    change(&store, cx, |store, _| {
        let cleanup = store.cleanup.as_mut().unwrap();
        cleanup.running = false;
        let left = cleanup.plans.iter_mut().filter(|run| run.result.is_none());
        left.for_each(|run| run.result = Some(Ok(())));
    });
    let parts = cx.update(|_, cx| view.read(cx).sheet.parts.clone());
    let shown = |part: &Part| match part {
        Part::Plan(at) => Some(*at),
        _ => None,
    };
    let shown: Vec<usize> = parts.iter().filter_map(shown).collect();
    let results = read(&store, cx, |store| {
        let plans = &store.cleanup.as_ref().unwrap().plans;
        plans.iter().map(|run| run.result == Some(Ok(()))).collect::<Vec<_>>()
    });
    assert!(shown.is_sorted_by_key(|at| (results[*at], *at)), "{shown:?}");
    assert_eq!(shown.len(), plans);
}
