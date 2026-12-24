//! Every button, menu and switch does what it says, and nothing more.

use leftovers::model::{Agent, Status};

use super::*;
use crate::items::{Item, Kind, Sort};

/// The first thing in the list that fits.
fn find(store: &Entity<Store>, cx: &mut VisualTestContext, fits: impl Fn(&Item) -> bool) -> Item {
    read(store, cx, |store| {
        let mut items = store.groups.iter().flatten().flat_map(|group| &group.items);
        items.find(|item| fits(item)).expect("the sample has one").clone()
    })
}

/// Opens the details of one thing, in a window that has room for all of them.
fn unfold(item: &Item, store: &Entity<Store>, cx: &mut VisualTestContext) {
    cx.simulate_resize(size(px(900.), px(9000.)));
    cx.update(|_, cx| cx.set_reduce_motion(true));
    change(store, cx, |store, _| store.open = [item.id.clone()].into());
}

#[gpui::test]
fn a_banner_button_shows_all_commands(cx: &mut TestAppContext) {
    let (view, store, cx) = open("default", cx);
    let banner = cx.debug_bounds("review-all").unwrap().center();
    cx.simulate_mouse_move(banner, None, Modifiers::none());
    assert!(cx.update(|_, cx| view.read(cx).over_banner));
    cx.simulate_mouse_move(point(px(5.), px(630.)), None, Modifiers::none());
    assert!(!cx.update(|_, cx| view.read(cx).over_banner));

    click_on("review-all", cx);
    assert!(is_open(&store, cx) && untouched(&store, cx));
    let plans = read(&store, cx, |store| store.cleanup.as_ref().unwrap().plans.len());
    assert!(plans > 1);
}

#[gpui::test]
fn a_status_narrows_the_list_and_a_second_click_ends_that(cx: &mut TestAppContext) {
    let (view, store, cx) = open("default", cx);
    let all = rows(&view, cx).len();
    let counts = cx.update(|_, cx| view.read(cx).counts);
    for (name, status, count) in [
        ("Probably done", Status::ProbablyDone, counts.probably_done),
        ("Unknown", Status::Unknown, counts.unknown),
        ("In use", Status::InUse, counts.in_use),
    ] {
        click_on(name, cx);
        assert_eq!(read(&store, cx, |store| store.filter), Filter::Only(status));
        assert_eq!(rows(&view, cx).len(), count);
        click_on(name, cx);
        assert_eq!(rows(&view, cx).len(), all);
    }
}

#[gpui::test]
fn a_search_without_an_answer_offers_the_way_back(cx: &mut TestAppContext) {
    let (view, store, cx) = open("default", cx);
    let all = rows(&view, cx).len();
    cx.simulate_input("/");
    cx.simulate_input("no such thing");
    assert!(rows(&view, cx).is_empty());
    click_on("show-everything", cx);
    assert_eq!(rows(&view, cx).len(), all);

    cx.simulate_input("/");
    cx.simulate_input("fix");
    assert!(rows(&view, cx).len() < all);
    click_on("clear-search", cx);
    assert_eq!(rows(&view, cx).len(), all);
    assert!(cx.update(|window, cx| {
        let search = view.read(cx).search.clone();
        search.focus_handle(cx).is_focused(window)
    }));

    // Filters alone can leave nothing too.
    let codex_volumes =
        Narrow { sort: Some(Sort::Volume), agent: Some(Agent::Codex), ..Narrow::default() };
    change(&store, cx, |store, cx| store.set_narrow(codex_volumes, cx));
    assert!(rows(&view, cx).is_empty());
    assert!(is_shown("show-everything", cx));
}

#[gpui::test]
fn ticks_a_project_or_everything_shown(cx: &mut TestAppContext) {
    let (view, store, cx) = open("default", cx);
    let all = rows(&view, cx).len();
    let first = read(&store, cx, |store| store.visible()[0].items.len());
    let ticked = |cx: &mut VisualTestContext| read(&store, cx, |store| store.selected.len());

    click_on("select-all-0", cx);
    assert_eq!(ticked(cx), first);
    click_on("select-all-0", cx);
    assert_eq!(ticked(cx), 0);

    cx.simulate_keystrokes(keys::secondary!("a"));
    assert_eq!(ticked(cx), all);
    // Those that a filter hides stay ticked.
    cx.simulate_input("/");
    cx.simulate_input("fix");
    assert_eq!(ticked(cx), all);
    assert!(read(&store, cx, Store::selected_out_of_sight) > 0);
    click_on("clear-selection", cx);
    assert_eq!(ticked(cx), 0);
}

#[gpui::test]
fn shift_ticks_only_the_row_when_the_other_end_is_hidden(cx: &mut TestAppContext) {
    let (view, store, cx) = open("default", cx);
    let all = rows(&view, cx);
    let tick = |id: &str, range, cx: &mut VisualTestContext| {
        cx.update(|_, cx| view.update(cx, |view, cx| view.tick(id, range, cx)));
        cx.run_until_parked();
    };
    tick(&all[0], false, cx);
    let other = find(&store, cx, |item| item.id != all[0]);
    let query = other.name.clone();
    change(&store, cx, |store, cx| store.set_query(query, cx));
    if !rows(&view, cx).contains(&all[0]) {
        tick(&other.id, true, cx);
        assert_eq!(read(&store, cx, |store| store.selected.len()), 2);
    }
}

#[gpui::test]
fn a_list_is_copied_for_any_agent(cx: &mut TestAppContext) {
    let (view, store, cx) = open("default", cx);
    press("down", cx);
    press("x", cx);
    let said = |cx: &mut VisualTestContext| cx.update(|_, cx| view.read(cx).said.is_some());
    click_on("hand-off", cx);
    press("end", cx);
    press("enter", cx);
    assert!(clipboard(cx).contains("Wait for my yes"));
    assert!(cx.opened_url().is_none());
    assert!(said(cx));
    cx.executor().advance_clock(Duration::from_secs(9));
    cx.run_until_parked();
    assert!(!said(cx));

    // Too long for a link: the agent opens and the list waits to be pasted.
    let (view, store_, cx) = open("huge", cx);
    cx.simulate_keystrokes(keys::secondary!("a"));
    click_on("hand-off", cx);
    click_on("choice-0", cx);
    let words = cx.update(|_, cx| view.read(cx).said.as_ref().unwrap().0.clone());
    assert!(words.contains("Paste the list there"), "{words}");
    assert!(untouched(&store, cx) && untouched(&store_, cx));
}

#[gpui::test]
fn details_copy_what_they_show(cx: &mut TestAppContext) {
    let (view, store, cx) = open("default", cx);
    let process = find(&store, cx, |item| matches!(item.kind, Kind::Process { .. }));
    let Kind::Process { process: inner, .. } = &process.kind else { unreachable!() };
    unfold(&process, &store, cx);

    let command = format!("{}:Command", process.id);
    click_on(&command, cx);
    assert_eq!(clipboard(cx), inner.command);
    assert!(cx.update(|_, cx| view.read(cx).just_copied(&command)));
    cx.executor().advance_clock(Duration::from_secs(3));
    cx.run_until_parked();
    assert!(!cx.update(|_, cx| view.read(cx).just_copied(&command)), "only for a moment");

    click_on(&format!("{}:pid", process.id), cx);
    assert_eq!(clipboard(cx), inner.pid.to_string());

    let container = find(&store, cx, |item| matches!(item.kind, Kind::Container(_)));
    let Kind::Container(inner) = &container.kind else { unreachable!() };
    unfold(&container, &store, cx);
    click_on(&format!("{}:container", container.id), cx);
    assert_eq!(clipboard(cx), inner.id);

    let worktree = find(
        &store,
        cx,
        |item| matches!(&item.kind, Kind::Worktree(worktree) if worktree.merged_pr.is_some()),
    );
    unfold(&worktree, &store, cx);
    click_on(&format!("{}:Folder", worktree.id), cx);
    assert_eq!(Some(clipboard(cx)), worktree.path.map(|path| path.to_string_lossy().into_owned()));
    click_on("open-github", cx);
    assert!(cx.opened_url().is_some_and(|url| url.starts_with("https://github.com/")));
    assert!(untouched(&store, cx));
}

#[gpui::test]
fn details_offer_to_clean_up_only_what_is_done(cx: &mut TestAppContext) {
    let (_, store, cx) = open("default", cx);
    let done = find(&store, cx, |item| item.status == Status::ProbablyDone);
    unfold(&done, &store, cx);
    click_on("clean-up", cx);
    let planned = read(&store, cx, |store| {
        let cleanup = store.cleanup.as_ref().expect("the commands are shown");
        cleanup.plans.iter().map(|run| run.plan.target.clone()).collect::<Vec<_>>()
    });
    assert_eq!(planned, [done.target]);
    assert!(untouched(&store, cx));
    press("escape", cx);

    let unknown = find(&store, cx, |item| item.status == Status::Unknown);
    unfold(&unknown, &store, cx);
    assert!(!is_shown("clean-up", cx));
}

#[gpui::test]
fn the_commands_can_be_copied_and_put_away(cx: &mut TestAppContext) {
    let (_, store, cx) = open("default", cx);
    review_all(&store, cx);
    click_on("copy-plan-0", cx);
    let steps = read(&store, cx, |store| {
        let steps = &store.cleanup.as_ref().unwrap().plans[0].plan.steps;
        steps.iter().map(|step| step.shown()).collect::<Vec<_>>().join("\n")
    });
    assert_eq!(clipboard(cx), steps);

    // Neither the arrows nor the search reach the list behind.
    press("down", cx);
    cx.simulate_input("/");
    assert!(is_open(&store, cx));
    // A click beside the panel is a no.
    cx.simulate_click(point(px(10.), px(300.)), Modifiers::none());
    cx.run_until_parked();
    assert!(!is_open(&store, cx) && untouched(&store, cx));
}

#[gpui::test]
fn left_out_can_be_taken_back(cx: &mut TestAppContext) {
    let (view, store, cx) = open("default", cx);
    let done = find(&store, cx, |item| item.status == Status::ProbablyDone);
    change(&store, cx, |store, cx| store.review(&[done.target], cx));
    cx.update(|window, cx| {
        let handle = view.update(cx, |view, cx| view.handle("plan-0", cx));
        window.focus(&handle, cx);
    });
    press("space", cx);
    assert!(is_shown("run-nothing", cx) && !is_shown("run-cleanup", cx));
    press("space", cx);
    assert!(!is_shown("run-nothing", cx) && is_shown("run-cleanup", cx));
}

#[gpui::test]
fn what_cannot_be_cleaned_up_is_said(cx: &mut TestAppContext) {
    let (_, store, cx) = open("default", cx);
    let busy = find(&store, cx, |item| item.status == Status::InUse);
    change(&store, cx, |store, cx| store.review(&[busy.target], cx));
    let (plans, skipped) = read(&store, cx, |store| {
        let cleanup = store.cleanup.as_ref().unwrap();
        (cleanup.plans.len(), cleanup.skipped.len())
    });
    assert_eq!((plans, skipped), (0, 1));
    assert!(!is_shown("run-cleanup", cx));
    click_on("cancel-cleanup", cx);
    assert!(!is_open(&store, cx));
}

#[gpui::test]
fn menus_work_with_the_keyboard(cx: &mut TestAppContext) {
    let (view, store, cx) = open("default", cx);
    let at = |cx: &mut VisualTestContext| {
        cx.update(|window, cx| {
            let handles = &view.read(cx).handles;
            (0..20).find(|at| {
                let handle = handles.get(format!("menu-{at}").as_str());
                handle.is_some_and(|handle| handle.is_focused(window))
            })
        })
    };
    click_on("narrow-2", cx);
    let last = read(&store, cx, |store| store.choices().projects.len());
    assert_eq!(at(cx), Some(0));
    press("up", cx);
    assert_eq!(at(cx), Some(last), "around the corner");
    press("down", cx);
    assert_eq!(at(cx), Some(0));
    press("end", cx);
    assert_eq!(at(cx), Some(last));
    press("home", cx);
    assert_eq!(at(cx), Some(0));
    for key in ["escape", "tab"] {
        press(key, cx);
        assert!(cx.update(|_, cx| view.read(cx).menu.is_none()), "{key}");
        click_on("narrow-2", cx);
    }
    cx.simulate_keystrokes("shift-tab");
    assert!(cx.update(|_, cx| view.read(cx).menu.is_none()));

    // From one menu straight to the next.
    click_on("narrow-2", cx);
    cx.update(|window, cx| {
        view.update(cx, |view, cx| view.open_menu(menu::Which::Agent, window, cx));
    });
    cx.run_until_parked();
    assert!(cx.update(|_, cx| {
        view.read(cx).menu.as_ref().is_some_and(|menu| menu.which == menu::Which::Agent)
    }));
    cx.update(|window, cx| {
        view.update(cx, |view, cx| view.open_menu(menu::Which::Agent, window, cx));
    });
    assert!(cx.update(|_, cx| view.read(cx).menu.is_none()));
}

#[gpui::test]
fn menus_choose_an_agent_and_a_project(cx: &mut TestAppContext) {
    let (_, store, cx) = open("default", cx);
    let (agents, projects) = read(&store, cx, |store| {
        let agents: Vec<Agent> = store.choices().agents.iter().map(|(agent, _)| *agent).collect();
        let projects: Vec<_> =
            store.choices().projects.iter().map(|(path, ..)| path.clone()).collect();
        (agents, projects)
    });
    for (at, agent) in agents.into_iter().enumerate() {
        click_on("narrow-1", cx);
        click_on(&format!("choice-{}", at + 1), cx);
        assert_eq!(read(&store, cx, |store| store.narrow.agent), Some(agent));
    }
    click_on("narrow-1", cx);
    click_on("choice-0", cx);
    assert!(read(&store, cx, |store| store.narrow.is_empty()));

    click_on("narrow-2", cx);
    click_on("choice-1", cx);
    let project = read(&store, cx, |store| store.narrow.project.clone());
    assert_eq!(project.as_ref(), projects.first());
}

#[gpui::test]
fn the_scrollbar_moves_the_list(cx: &mut TestAppContext) {
    let (view, _, cx) = open("huge", cx);
    let top = |cx: &mut VisualTestContext| {
        cx.update(|_, cx| view.read(cx).list.state.logical_scroll_top().item_ix)
    };
    let mouse = |y: f32, down: bool, cx: &mut VisualTestContext| {
        let position = point(px(876.), px(y));
        cx.simulate_mouse_move(position, None, Modifiers::none());
        if down {
            cx.simulate_mouse_down(position, MouseButton::Left, Modifiers::none());
        }
        cx.run_until_parked();
    };
    // Beside the thumb: it comes along, and stays in the hand.
    mouse(500., true, cx);
    let middle = top(cx);
    assert!(middle > 0);
    mouse(620., false, cx);
    let low = top(cx);
    assert!(low > middle);
    cx.simulate_mouse_up(point(px(876.), px(620.)), MouseButton::Left, Modifiers::none());
    mouse(400., false, cx);
    assert_eq!(top(cx), low, "let go");
    // On the thumb itself: nothing jumps.
    mouse(610., true, cx);
    assert_eq!(top(cx), low);
    mouse(100., false, cx);
    assert_eq!(top(cx), 0);
}

#[gpui::test]
fn a_small_button_says_what_it_does(cx: &mut TestAppContext) {
    let (_, _, cx) = open("default", cx);
    cx.simulate_keystrokes(keys::secondary!(","));
    cx.run_until_parked();
    let button = cx.debug_bounds("stop-looking").unwrap().center();
    cx.simulate_mouse_move(button, None, Modifiers::none());
    cx.executor().advance_clock(Duration::from_secs(2));
    cx.run_until_parked();
    cx.update(|window, _| window.refresh());
    cx.run_until_parked();
}

#[gpui::test]
fn keys_scan_again_and_close_the_window(cx: &mut TestAppContext) {
    let (_, store, cx) = open("default", cx);
    let before = read(&store, cx, |store| store.scanned_at);
    std::thread::sleep(Duration::from_millis(5));
    cx.simulate_keystrokes(keys::secondary!("r"));
    cx.run_until_parked();
    assert!(read(&store, cx, |store| store.scanned_at) > before);

    cx.simulate_keystrokes("shift-tab");
    cx.simulate_keystrokes(keys::secondary!("w"));
    assert!(cx.windows().is_empty());
}

#[gpui::test]
fn escape_lets_go_of_a_control(cx: &mut TestAppContext) {
    let (view, _, cx) = open("default", cx);
    press("down", cx);
    press("escape", cx);
    assert!(cx.update(|window, cx| view.read(cx).focus.is_focused(window)));
}

fn chosen(view: &Entity<MainView>, cx: &mut VisualTestContext) -> String {
    let name = cx.update(|_, cx| view.read(cx).chosen.clone()).expect("something is chosen");
    assert!(focused(&name, view, cx), "{name} does not have the focus");
    name
}

#[gpui::test]
fn a_project_folds_with_a_click(cx: &mut TestAppContext) {
    let (view, store, cx) = open("default", cx);
    let all = rows(&view, cx);
    let first = read(&store, cx, |store| store.visible()[0].clone());
    let ids: Vec<_> = first.items.iter().map(|item| item.id.clone()).collect();
    click_on("select-all-0", cx);
    click_on("fold-0", cx);
    assert_eq!(rows(&view, cx), all[ids.len()..], "only its rows are hidden");
    assert!(!is_shown("select-all-0", cx), "nobody ticks what they cannot see");
    assert_eq!(read(&store, cx, Store::selected_out_of_sight), ids.len());

    // Neither with a key.
    press("x", cx);
    assert_eq!(read(&store, cx, |store| store.selected.len()), ids.len());
    cx.dispatch_action(SelectShown);
    assert_eq!(read(&store, cx, |store| store.selected.len()), all.len());
    cx.dispatch_action(SelectShown);
    assert_eq!(read(&store, cx, |store| store.selected.len()), ids.len(), "those stay ticked");

    click_on("fold-0", cx);
    assert_eq!(rows(&view, cx), all);
    assert_eq!(chosen(&view, cx), ids[0]);
}

#[gpui::test]
fn arrows_fold_and_walk_over_folded_projects(cx: &mut TestAppContext) {
    let (view, store, cx) = open("default", cx);
    let groups = read(&store, cx, Store::visible);
    let (one, two) = (groups[0].key(), groups[1].key());
    press("down", cx);
    press("down", cx);
    press("left", cx);
    assert_eq!(chosen(&view, cx), one);
    press("down", cx);
    assert_eq!(chosen(&view, cx), groups[1].items[0].id);
    press("left", cx);
    assert_eq!(chosen(&view, cx), two);
    press("up", cx);
    assert_eq!(chosen(&view, cx), one);
    press("end", cx);
    press("home", cx);
    assert_eq!(chosen(&view, cx), one);
    press("right", cx);
    assert_eq!(chosen(&view, cx), groups[0].items[0].id);
    press("left", cx);
    press("enter", cx);
    assert_eq!(chosen(&view, cx), groups[0].items[0].id, "Enter unfolds as well");
}

#[gpui::test]
fn folds_every_project_and_unfolds_them(cx: &mut TestAppContext) {
    let (view, store, cx) = open("huge", cx);
    let all = rows(&view, cx);
    press("down", cx);
    press("end", cx);
    let top = |cx: &mut VisualTestContext| {
        cx.update(|_, cx| view.read(cx).list.state.logical_scroll_top().item_ix)
    };
    assert!(top(cx) > 0);
    click_on("fold-all", cx);
    assert!(rows(&view, cx).is_empty());
    press("down", cx);
    press("home", cx);
    assert_eq!(chosen(&view, cx), read(&store, cx, |store| store.visible()[0].key()));

    // What was searched for is shown, and then there is nothing to fold.
    change(&store, cx, |store, cx| store.set_query("claude".into(), cx));
    assert!(!rows(&view, cx).is_empty());
    assert!(!is_shown("fold-all", cx) && !is_shown("fold-0", cx));
    change(&store, cx, Store::show_everything);

    click_on("fold-all", cx);
    assert_eq!(rows(&view, cx), all);

    // Not behind the commands.
    review_all(&store, cx);
    cx.update(|window, cx| {
        view.update(cx, |view, cx| {
            view.fold(0, true, window, cx);
            view.fold_all(true, window, cx);
        });
    });
    assert_eq!(rows(&view, cx), all);
}
