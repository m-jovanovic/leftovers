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
