//! The commands that clean up, before, while and after they run. They are
//! shown exactly as they will run, and only the button at the bottom runs them.

use std::{ops::Range, time::Duration};

use gpui::{
    Animation, AnimationExt, AnyElement, BoxShadow, ClickEvent, Context, Div, FontWeight, Hsla,
    Pixels, Role, SharedString, Toggled, Window, deferred, div, ease_out_quint, prelude::*, px,
    relative,
};
use leftovers::cleanup::Target;

use super::{
    MainView, art,
    assets::Icon,
    controls::{
        Scroll, busy_icon, code_words, icon, main_button, named, reveal, ring, scrollbar,
        soft_button,
    },
    result,
    text::visible,
    theme::{CODE, LINE, SIZE_LABEL, SIZE_PROJECT, SIZE_SMALL, Theme},
};
use crate::{
    format::{amount, join_words, plural},
    store::{Cleanup, PlannedRun},
};

/// As wide as the sheet gets, with the margin around it.
const WIDTH: f32 = 640.;
const MARGIN: f32 = 10.;
const TITLE: Pixels = px(24.);
const SIZE_NAME: Pixels = px(14.);
/// Of what lies in a card.
const INNER_ROUND: Pixels = px(12.);
const SHEET_ROUND: Pixels = px(22.);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Stage {
    Closed,
    /// Reading. Nothing has run.
    Review,
    Running,
    Finished,
}

impl Stage {
    fn of(cleanup: Option<&Cleanup>) -> Self {
        match cleanup {
            None => Self::Closed,
            Some(cleanup) if cleanup.running => Self::Running,
            Some(cleanup) if cleanup.plans.iter().any(|run| run.result.is_some()) => Self::Finished,
            Some(_) => Self::Review,
        }
    }
}

/// One thing in the list of commands, with what is drawn for it worked out.
struct Entry<'a> {
    at: usize,
    run: &'a PlannedRun,
    /// The numbers of its commands, counted over all that will run.
    numbers: Range<usize>,
    left_out: bool,
    current: bool,
}

impl MainView {
    /// Moves the keyboard along when the commands open, start, finish or close.
    pub(super) fn cleanup_changed(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let cleanup = self.store.read(cx).cleanup.as_ref();
        let (before, now) = (self.sheet.stage, Stage::of(cleanup));
        let current =
            cleanup.and_then(|cleanup| cleanup.plans.iter().position(|run| run.result.is_none()));
        self.sheet.stage = now;
        if now == Stage::Running
            && let Some(current) = current
        {
            self.sheet.scroll.scroll_to_item(current);
        }
        if before == now {
            return;
        }
        if before == Stage::Closed {
            self.sheet.back = window.focused(cx);
            self.sheet.scroll = gpui::ScrollHandle::new();
            self.sheet.left_out.clear();
        }
        match now {
            // Enter closes; it takes a deliberate move to get to the other button.
            Stage::Review => window.focus(&self.handle("cancel-cleanup", cx), cx),
            Stage::Running => window.focus(&self.sheet.focus, cx),
            Stage::Finished => {
                window.focus(&self.handle("cleanup-done", cx), cx);
                // What did not work comes first, then what the person got back.
                self.sheet.scroll = gpui::ScrollHandle::new();
            }
            Stage::Closed => {
                let back = self.sheet.back.take().unwrap_or_else(|| self.focus.clone());
                window.focus(&back, cx);
            }
        }
    }

    pub(super) fn close_cleanup(&mut self, cx: &mut Context<Self>) {
        if self.sheet.stage != Stage::Running {
            self.store.update(cx, |store, cx| store.close_cleanup(cx));
        }
    }

    /// The only way to run anything: a click on the button that says so.
    fn run_commands(&mut self, click: &ClickEvent, cx: &mut Context<Self>) {
        // The second click of a double click was meant for something else.
        if self.sheet.stage != Stage::Review || click.click_count() > 1 {
            return;
        }
        let left_out = std::mem::take(&mut self.sheet.left_out);
        self.store.update(cx, |store, cx| {
            let Some(cleanup) = &mut store.cleanup else { return };
            let mut at = 0..;
            cleanup.plans.retain(|_| at.next().is_some_and(|at| !left_out.contains(&at)));
            if !cleanup.plans.is_empty() {
                store.run_cleanup(cx);
            }
        });
    }

    pub(super) fn cleanup_sheet(
        &mut self,
        theme: &Theme,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let cleanup = self.store.read(cx).cleanup.clone()?;
        let stage = self.sheet.stage;
        let mut entries = Vec::new();
        let mut next = 0;
        let current = cleanup.plans.iter().position(|run| run.result.is_none());
        for (at, run) in cleanup.plans.iter().enumerate() {
            let left_out = stage == Stage::Review && self.sheet.left_out.contains(&at);
            let start = next;
            next += if left_out { 0 } else { run.plan.steps.len() };
            let current = stage == Stage::Running && current == Some(at);
            entries.push(Entry { at, run, numbers: start..next, left_out, current });
        }
        let commands = next;
        let (title, about) = words(stage, &entries, commands);

        let gutter = theme.size.gutter;
        let head = div()
            .flex_none()
            .px(gutter)
            .pt(px(22.))
            .pb(px(16.))
            .child(
                div()
                    .id("cleanup-title")
                    .role(Role::Heading)
                    .aria_level(2)
                    .aria_label(title.clone())
                    .font_weight(FontWeight::BOLD)
                    .text_size(if theme.size.narrow() { px(21.) } else { TITLE })
                    .line_height(px(if theme.size.narrow() { 27. } else { 30. }))
                    .child(title.clone()),
            )
            .child(
                div()
                    .id("cleanup-about")
                    .role(Role::Paragraph)
                    .aria_label(about.clone())
                    .mt(px(4.))
                    .max_w(px(500.))
                    .text_color(theme.ink_soft)
                    .child(about),
            );

        let wins = match stage {
            Stage::Finished => result::wins(&cleanup.freed()),
            _ => Vec::new(),
        };
        let mut parts: Vec<AnyElement> = Vec::new();
        if stage == Stage::Finished {
            // What did not work comes first, then what did.
            let (failed, went_well): (Vec<&Entry>, Vec<&Entry>) =
                entries.iter().partition(|entry| !matches!(entry.run.result, Some(Ok(()))));
            parts.extend(failed.iter().map(|entry| self.plan(entry, theme, cx)));
            if !wins.is_empty() {
                if !failed.is_empty() {
                    parts.push(part("What you got back", theme).into_any_element());
                }
                let cards = result::cards(&wins, theme);
                parts.push(
                    div()
                        .relative()
                        .px(gutter)
                        .pb(px(10.))
                        .child(cards)
                        // In front of what comes after it too.
                        .child(deferred(art::confetti(theme)))
                        .into_any_element(),
                );
            }
            if !went_well.is_empty() {
                parts.push(part("What ran", theme).into_any_element());
                parts.extend(went_well.iter().map(|entry| self.plan(entry, theme, cx)));
            }
        } else {
            parts.extend(entries.iter().map(|entry| self.plan(entry, theme, cx)));
        }
        let skipped = (!cleanup.skipped.is_empty()).then(|| skipped(&cleanup.skipped, theme));
        let content = div()
            .id("cleanup-scroll")
            .size_full()
            .overflow_y_scroll()
            .track_scroll(&self.sheet.scroll)
            .children(parts)
            .children(skipped)
            .child(div().h(px(10.)));
        let grab = self.grab("cleanup");
        let panel = div()
            .child(head)
            .child(div().relative().flex_1().min_h_0().child(content).child(scrollbar(
                Scroll::Area(self.sheet.scroll.clone()),
                grab,
                theme,
            )))
            .child(self.cleanup_buttons(&cleanup, commands, theme, cx));
        Some(self.sheet_over(title, WIDTH, panel, stage == Stage::Review, theme, cx))
    }

    fn cleanup_buttons(
        &mut self,
        cleanup: &Cleanup,
        commands: usize,
        theme: &Theme,
        cx: &mut Context<Self>,
    ) -> Div {
        let bar = div()
            .relative()
            .flex()
            .flex_none()
            .items_center()
            .justify_end()
            .gap(px(8.))
            .min_h(px(68.))
            .px(theme.size.gutter)
            .py(px(14.))
            .rounded_b(SHEET_ROUND)
            .bg(theme.card)
            .shadow(art::lift(theme));
        match self.sheet.stage {
            Stage::Closed | Stage::Review => {
                let cancel = self.handle("cancel-cleanup", cx);
                let run = self.handle("run-cleanup", cx);
                let nothing = cleanup.plans.is_empty();
                bar.child(
                    soft_button("cancel-cleanup", if nothing { "Close" } else { "Cancel" }, theme)
                        .track_focus(&cancel)
                        .on_click(cx.listener(|this, _, _, cx| this.close_cleanup(cx))),
                )
                .children((!nothing).then(|| {
                    if commands == 0 {
                        return soft_button("run-nothing", "Nothing to run", theme)
                            .opacity(0.6)
                            .tab_stop(false)
                            .aria_description("Everything is left out");
                    }
                    let label = format!("Run {}", plural(commands, "command", "commands"));
                    main_button("run-cleanup", label, theme)
                        .debug_selector(|| "run-cleanup".into())
                        .track_focus(&run)
                        .on_click(cx.listener(|this, click, _, cx| this.run_commands(click, cx)))
                }))
            }
            Stage::Running => {
                let done = finished_steps(&cleanup.plans);
                let share = |done: usize| done as f32 / commands.max(1) as f32;
                let (from, to) = (share(done.saturating_sub(1)), share(done));
                let label = format!("Running command {} of {commands}", (done + 1).min(commands));
                bar.flex_col()
                    .items_start()
                    .justify_center()
                    .child(
                        div()
                            .w_full()
                            .flex()
                            .justify_between()
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(label.clone())
                            .child(
                                div()
                                    .text_color(theme.ink_soft)
                                    .child(format!("{:.0}%", to * 100.)),
                            ),
                    )
                    .child(
                        div()
                            .id("cleanup-progress")
                            .role(Role::ProgressIndicator)
                            .aria_label(label)
                            .aria_numeric_value(done as f64)
                            .aria_min_numeric_value(0.)
                            .aria_max_numeric_value(commands as f64)
                            .w_full()
                            .h(px(12.))
                            .p(px(3.))
                            .rounded_full()
                            .bg(art::track(theme))
                            .child(
                                div()
                                    .h_full()
                                    .min_w(px(6.))
                                    .rounded_full()
                                    .bg(theme.done)
                                    .with_animation(
                                        ("progress", done),
                                        Animation::new(Duration::from_millis(350))
                                            .with_easing(ease_out_quint()),
                                        move |bar, t| bar.w(relative(from + (to - from) * t)),
                                    ),
                            ),
                    )
            }
            Stage::Finished => {
                let done = self.handle("cleanup-done", cx);
                bar.child(
                    main_button("cleanup-done", "Done", theme)
                        .track_focus(&done)
                        .on_click(cx.listener(|this, _, _, cx| this.close_cleanup(cx))),
                )
            }
        }
    }

    /// One thing to clean up, as a card: whether to, the commands, and what to
    /// know first.
    fn plan(&mut self, entry: &Entry, theme: &Theme, cx: &mut Context<Self>) -> AnyElement {
        let Entry { at, run, left_out, current, .. } = *entry;
        let title = visible(&run.plan.title);
        let review = self.sheet.stage == Stage::Review;
        let (shape, colors, over) = match run.plan.target {
            Target::Worktree(_) => (Icon::Worktree, theme.worktree, "Gone"),
            Target::Process { .. } => (Icon::Process, theme.process, "Stopped"),
            Target::Container(_) => (Icon::Container, theme.container, "Gone"),
            Target::Volume(_) => (Icon::Volume, theme.volume, "Gone"),
        };
        let mark = match &run.result {
            Some(Ok(())) => art::tick(at, theme),
            Some(Err(_)) => {
                art::tile(Icon::Close, [theme.alarm_ground, theme.alarm]).into_any_element()
            }
            None if current => art::tile_around(busy_icon(theme.done_ink, cx).size(px(18.)))
                .bg(theme.done)
                .into_any_element(),
            None => art::tile(shape, colors).into_any_element(),
        };
        let reason = self.reason_for(&run.plan.target, cx).filter(|_| run.result.is_none());

        let heading = div()
            .flex()
            .flex_1()
            .min_w_0()
            .items_center()
            .gap(px(12.))
            .children(review.then(|| tick_box(!left_out, theme)))
            .child(mark)
            .child(
                div()
                    .min_w_0()
                    .child(
                        div()
                            .text_size(SIZE_NAME)
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(title.clone()),
                    )
                    .children(reason.map(|reason| div().text_color(theme.ink_soft).child(reason))),
            );
        let heading = if review {
            let focus = self.handle(format!("plan-{at}"), cx);
            heading
                .id(("plan-choice", at))
                .role(Role::CheckBox)
                .aria_label(title.clone())
                .aria_toggled(if left_out { Toggled::False } else { Toggled::True })
                .track_focus(&focus)
                .relative()
                // Air inside the focus ring.
                .p(px(4.))
                .m(px(-4.))
                .rounded(INNER_ROUND)
                .focus_visible(ring(theme, theme.card))
                .on_click(cx.listener(move |this, _, _, cx| {
                    if !this.sheet.left_out.remove(&at) {
                        this.sheet.left_out.insert(at);
                    }
                    cx.notify();
                }))
                .child(reveal(
                    &focus,
                    Scroll::Area(self.sheet.scroll.clone()),
                    self.revealed.clone(),
                ))
                .into_any_element()
        } else {
            let state = match &run.result {
                Some(Ok(())) => "done",
                Some(Err(_)) => "did not finish",
                None if current => "running",
                None => "waiting",
            };
            heading
                .id(("plan-state", at))
                .role(Role::ListItem)
                .aria_label(format!("{title}, {state}"))
                .into_any_element()
        };

        let commands: Vec<String> = run.plan.steps.iter().map(|step| step.shown()).collect();
        let aside = match &run.result {
            Some(Ok(())) => Some(word(over, theme.worktree).into_any_element()),
            Some(Err(_)) => {
                Some(word("Not finished", [theme.alarm_ground, theme.alarm]).into_any_element())
            }
            None => review.then(|| {
                self.copy_commands(at, &title, commands.join("\n"), theme, cx).into_any_element()
            }),
        };

        let warning = run.plan.warning.as_ref().filter(|_| run.result.is_none()).map(|warning| {
            let warning = visible(warning);
            div()
                .id("warning")
                .role(Role::Note)
                .aria_label(warning.clone())
                .flex()
                .gap(px(8.))
                .mt(px(8.))
                .px(px(12.))
                .py(px(8.))
                .rounded(INNER_ROUND)
                .bg(theme.pill_done[0])
                .text_color(theme.pill_done[1])
                .font_weight(FontWeight::MEDIUM)
                .child(div().pt(px(1.)).child(icon(Icon::Warning, theme.pill_done[1])))
                .child(div().min_w_0().child(warning))
        });
        let failure = match &run.result {
            Some(Err(message)) => Some(self.failure(message, theme)),
            _ => None,
        };

        div()
            .px(theme.size.gutter)
            .pb(px(10.))
            .child(
                art::card(theme)
                    .p(px(if theme.size.narrow() { 12. } else { 14. }))
                    .when(current, |card| card.shadow(art::halo(theme)))
                    .when(left_out, |card| card.opacity(0.55))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .justify_between()
                            .gap(px(12.))
                            .child(heading)
                            .children(aside),
                    )
                    .children(failure)
                    .child(steps(entry, &commands, theme, cx))
                    .children(warning),
            )
            .into_any_element()
    }

    /// Why it is in the list, in the words of the list.
    fn reason_for(&self, target: &Target, cx: &Context<Self>) -> Option<String> {
        let store = self.store.read(cx);
        let mut items = store.groups.as_deref()?.iter().flat_map(|group| &group.items);
        // Good enough for a sentence; what runs goes by more than the number.
        let same = |other: &Target| match (other, target) {
            (Target::Process { pid, .. }, Target::Process { pid: wanted, .. }) => pid == wanted,
            _ => other == target,
        };
        let item = items.find(|item| same(&item.target))?;
        let room = store.sizes.get(&item.target).filter(|room| room.bytes >= 1 << 20);
        // A large one may be worth a second look.
        let room = room.map(|room| format!(", {}", amount(*room))).unwrap_or_default();
        Some(visible(&item.reason) + &room)
    }

    /// Quiet, because there is one for each thing and it is never the main point.
    fn copy_commands(
        &mut self,
        at: usize,
        title: &str,
        commands: String,
        theme: &Theme,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let name = SharedString::from(format!("copy-plan-{at}"));
        let copied = self.just_copied(&name);
        let focus = self.handle(name.clone(), cx);
        let (ink, press) = (theme.ink, theme.press);
        named(name.clone())
            .role(Role::Button)
            .aria_label(if copied {
                "Copied".into()
            } else {
                format!("Copy the commands for {title}")
            })
            .track_focus(&focus)
            .relative()
            .flex()
            .flex_none()
            .items_center()
            .gap(px(5.))
            .h(px(30.))
            .px(px(10.))
            .rounded(px(10.))
            .text_size(SIZE_SMALL)
            .text_color(if copied { theme.ink } else { theme.ink_soft })
            .hover(move |style| style.bg(press).text_color(ink))
            .focus_visible(ring(theme, theme.card))
            .on_click(
                cx.listener(move |this, _, _, cx| this.copy(name.clone(), commands.clone(), cx)),
            )
            .child(icon(if copied { Icon::Check } else { Icon::Copy }, theme.ink_soft))
            // The title needs the room more.
            .children((!theme.size.narrow()).then_some(if copied { "Copied" } else { "Copy" }))
            .child(reveal(&focus, Scroll::Area(self.sheet.scroll.clone()), self.revealed.clone()))
    }

    /// What git or Docker answered, in their own words.
    fn failure(&self, message: &str, theme: &Theme) -> impl IntoElement + use<> {
        div()
            .id("failure")
            .role(Role::Alert)
            .aria_label(visible(message))
            .mt(px(10.))
            .px(px(12.))
            .py(px(8.))
            .rounded(INNER_ROUND)
            .bg(theme.alarm_ground)
            .font_weight(FontWeight::MEDIUM)
            .text_color(theme.alarm)
            .children(
                message
                    .lines()
                    .filter(|line| !line.trim().is_empty())
                    .map(|line| div().child(visible(line))),
            )
    }

    /// Draws a panel along the right side, over everything else.
    pub(super) fn sheet_over(
        &mut self,
        title: impl Into<SharedString>,
        width: f32,
        panel: Div,
        click_beside_closes: bool,
        theme: &Theme,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let panel = panel
            .id("sheet")
            .role(Role::Dialog)
            .aria_label(title)
            .key_context("Sheet")
            .track_focus(&self.sheet.focus)
            .occlude()
            .relative()
            .flex()
            .flex_col()
            .flex_1()
            .min_w_0()
            .max_w(px(width - 2. * MARGIN))
            .m(px(MARGIN))
            .rounded(SHEET_ROUND)
            .bg(theme.ground)
            .shadow(vec![
                BoxShadow::new(px(0.), px(12.), gpui::black().opacity(0.28)).blur_radius(px(36.)),
            ])
            // Keys that mean something in the list mean nothing here.
            .on_action(|_: &super::keys::Down, _, _| {})
            .on_action(|_: &super::keys::Find, _, _| {})
            .with_animation(
                "arrive",
                Animation::new(std::time::Duration::from_millis(180)).with_easing(ease_out_quint()),
                |panel, t| panel.left(px(28. * (1. - t))).opacity(t),
            );
        div()
            .id("beside")
            .absolute()
            .inset_0()
            .occlude()
            .flex()
            .justify_end()
            .bg(theme.scrim)
            .when(click_beside_closes, |beside| {
                beside.on_click(cx.listener(|this, _, window, cx| {
                    if this.settings_open {
                        this.close_settings(window, cx)
                    } else {
                        this.close_cleanup(cx)
                    }
                }))
            })
            .child(panel)
            .into_any_element()
    }
}

/// Every command on a line of its own, with its number. The number is what
/// tells a new command from one that goes on: a name with odd characters in it
/// can wrap, but it cannot get a number.
fn steps(
    entry: &Entry,
    commands: &[String],
    theme: &Theme,
    cx: &Context<MainView>,
) -> impl IntoElement + use<> {
    let failed = matches!(entry.run.result, Some(Err(_)));
    let ran = entry.run.result.is_some() || entry.current;
    div().relative().mt(px(10.)).py(px(3.)).rounded(INNER_ROUND).bg(theme.ground).children(
        commands.iter().enumerate().map(|(ix, command)| {
            let number = entry.numbers.start + ix + 1;
            let done = ran && ix < entry.run.done || matches!(entry.run.result, Some(Ok(())));
            let (mark, state) = if done {
                (icon(Icon::Check, theme.ink_soft).into_any_element(), ", done")
            } else if failed && ix == entry.run.done {
                (icon(Icon::Close, theme.alarm).into_any_element(), ", did not finish")
            } else if entry.current && ix == entry.run.done {
                (busy_icon(theme.ink, cx).into_any_element(), ", running")
            } else if entry.left_out {
                (div().into_any_element(), ", left out")
            } else {
                (div().child(number.to_string()).into_any_element(), "")
            };
            div()
                .id(ix)
                .role(Role::Code)
                .aria_label(format!("Command {number}: {}{state}", visible(command)))
                .flex()
                .items_start()
                .py(px(5.))
                .pr(px(12.))
                // Commands after one that failed never ran.
                .when(failed && ix > entry.run.done, |line| line.opacity(0.55))
                .child(
                    div()
                        .flex()
                        .flex_none()
                        .justify_center()
                        .items_center()
                        .w(px(34.))
                        .h(LINE)
                        .font_family(CODE)
                        .text_size(SIZE_LABEL)
                        .text_color(theme.ink_soft)
                        .child(mark),
                )
                .child(code_words(command).flex_1().min_w_0())
        }),
    )
}

/// What became of it.
fn word(word: &'static str, [ground, ink]: [Hsla; 2]) -> Div {
    div()
        .flex_none()
        .px(px(11.))
        .py(px(4.))
        .rounded_full()
        .bg(ground)
        .text_color(ink)
        .font_weight(FontWeight::SEMIBOLD)
        .whitespace_nowrap()
        .child(word)
}

fn part(title: &'static str, theme: &Theme) -> impl IntoElement + use<> {
    div()
        .id(title)
        .role(Role::Heading)
        .aria_level(3)
        .aria_label(title)
        .px(theme.size.gutter + px(6.))
        .pt(px(10.))
        .pb(px(8.))
        .font_weight(FontWeight::BOLD)
        .text_size(SIZE_PROJECT)
        .line_height(px(22.))
        .child(title)
}

fn tick_box(on: bool, theme: &Theme) -> Div {
    let [ground, ink] = art::marked(theme);
    div()
        .flex()
        .flex_none()
        .items_center()
        .justify_center()
        .size(px(22.))
        .border_2()
        .rounded(px(8.))
        .map(|tick| {
            if on {
                tick.bg(ground).border_color(ground).child(icon(Icon::Check, ink).size(px(14.)))
            } else {
                tick.border_color(theme.edge)
            }
        })
}

fn skipped(skipped: &[(String, String)], theme: &Theme) -> impl IntoElement + use<> {
    div().child(part("These stay as they are", theme)).child(
        art::card(theme).mx(theme.size.gutter).px(px(16.)).py(px(6.)).children(
            skipped.iter().enumerate().map(|(at, (name, why))| {
                let (name, why) = (visible(name), visible(why));
                div()
                    .id(("skipped", at))
                    .role(Role::Paragraph)
                    .aria_label(format!("{name}: {why}"))
                    .py(px(8.))
                    .child(div().font_weight(FontWeight::SEMIBOLD).child(name))
                    .child(div().text_color(theme.ink_soft).child(why))
            }),
        ),
    )
}

fn finished_steps(plans: &[PlannedRun]) -> usize {
    plans.iter().map(|run| if run.result.is_some() { run.plan.steps.len() } else { run.done }).sum()
}

/// The heading and the sentence under it.
fn words(stage: Stage, entries: &[Entry], commands: usize) -> (String, String) {
    let chosen = || entries.iter().filter(|entry| !entry.left_out);
    let targets: Vec<&Target> = chosen().map(|entry| &entry.run.plan.target).collect();
    match stage {
        Stage::Closed | Stage::Review if entries.is_empty() => {
            ("Nothing here can be cleaned up".into(), "Nothing has been changed.".into())
        }
        Stage::Closed | Stage::Review if targets.is_empty() => {
            ("Everything is left out".into(), "Tick what you want to clean up.".into())
        }
        Stage::Closed | Stage::Review => {
            let these = if commands == 1 {
                "This is the exact command."
            } else {
                "These are the exact commands, in order."
            };
            (
                in_words(&targets, ["Remove", "stop", "delete"]),
                format!(
                    "Nothing has run yet. {these} Right before each one runs, Leftovers checks that nothing changed."
                ),
            )
        }
        Stage::Running => (
            in_words(&targets, ["Removing", "stopping", "deleting"]),
            "This can take a moment.".into(),
        ),
        Stage::Finished => {
            let went_well: Vec<&Target> = entries
                .iter()
                .filter(|entry| matches!(entry.run.result, Some(Ok(()))))
                .map(|entry| &entry.run.plan.target)
                .collect();
            let not = entries.len() - went_well.len();
            let title = match not {
                _ if went_well.is_empty() => "Nothing was cleaned up".into(),
                0 => "All cleaned up".into(),
                _ => format!("{} did not go through", plural(not, "thing", "things")),
            };
            let about = match not {
                0 => "Everything went through. This is what you got back.".to_owned(),
                1 if entries.len() == 1 => {
                    "The command did not go through. Its own words are below.".to_owned()
                }
                _ if went_well.is_empty() => {
                    "Not one of them went through. The reason is under each.".to_owned()
                }
                _ => format!(
                    "The reason is under {}. The rest went fine.",
                    if not == 1 { "it" } else { "each" }
                ),
            };
            (title, about)
        }
    }
}

/// "Remove 4 worktrees and 1 container, stop 3 processes and delete 2 volumes",
/// with the verbs given for each of the three.
fn in_words(targets: &[&Target], [remove, stop, delete]: [&str; 3]) -> String {
    let count = |test: fn(&Target) -> bool| targets.iter().filter(|target| test(target)).count();
    let some = |count: usize, one: &str, many: &str| {
        // Keeps the number and its word on one line.
        (count > 0).then(|| plural(count, one, many).replace(' ', "\u{a0}"))
    };
    let worktrees = some(count(|t| matches!(t, Target::Worktree(_))), "worktree", "worktrees");
    let containers = some(count(|t| matches!(t, Target::Container(_))), "container", "containers");
    let processes = some(count(|t| matches!(t, Target::Process { .. })), "process", "processes");
    let volumes = some(count(|t| matches!(t, Target::Volume(_))), "volume", "volumes");

    let removed: Vec<String> = worktrees.into_iter().chain(containers).collect();
    let parts: Vec<String> = [
        (!removed.is_empty()).then(|| format!("{remove} {}", removed.join(" and "))),
        processes.map(|processes| format!("{stop} {processes}")),
        volumes.map(|volumes| format!("{delete} {volumes}")),
    ]
    .into_iter()
    .flatten()
    .collect();
    let sentence = join_words(&parts);
    let mut letters = sentence.chars();
    letters.next().map_or_else(String::new, |first| first.to_uppercase().chain(letters).collect())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sample;
    use gpui::{AppContext, TestAppContext};

    /// The title, the sentence and the numbers once `failing` plans have failed.
    fn finished(failing: &[usize], cx: &mut TestAppContext) -> (String, String, Vec<String>) {
        let store = cx.new(|cx| sample::store("cleanup-done", cx));
        store.update(cx, |store, _| {
            let cleanup = store.cleanup.as_mut().unwrap();
            for (at, run) in cleanup.plans.iter_mut().enumerate() {
                run.result = Some(match failing.contains(&at) {
                    true => Err("No.".into()),
                    false => Ok(()),
                });
            }
            let entry =
                |(at, run)| Entry { at, run, numbers: 0..1, left_out: false, current: false };
            let entries: Vec<Entry> = cleanup.plans.iter().enumerate().map(entry).collect();
            let (title, about) = words(Stage::of(Some(cleanup)), &entries, entries.len());
            let wins = result::wins(&cleanup.freed());
            (title, about, wins.iter().map(result::Win::spoken).collect())
        })
    }

    #[gpui::test]
    fn celebrates_only_what_worked(cx: &mut TestAppContext) {
        let (title, _, all) = finished(&[], cx);
        assert_eq!(title, "All cleaned up");
        assert!(all.contains(&"4 worktrees gone".to_owned()), "{all:?}");
        assert!(all.contains(&"3 containers gone".to_owned()), "{all:?}");

        // The second plan removes a container.
        let (title, about, some) = finished(&[1], cx);
        assert_eq!(title, "1 thing did not go through", "said first");
        assert_eq!(about, "The reason is under it. The rest went fine.");
        assert!(some.contains(&"2 containers gone".to_owned()), "{some:?}");

        let (title, _, none) = finished(&(0..20).collect::<Vec<_>>(), cx);
        assert_eq!(title, "Nothing was cleaned up");
        assert!(none.is_empty(), "{none:?}");
    }

    #[test]
    fn says_what_will_happen() {
        let worktree = Target::Worktree("/a".into());
        let process = Target::Process { pid: 1, started_at: None };
        let volume = Target::Volume("v".into());
        let verbs = ["Remove", "stop", "delete"];
        assert_eq!(
            in_words(&[&worktree, &worktree, &process], verbs),
            "Remove 2\u{a0}worktrees and stop 1\u{a0}process"
        );
        assert_eq!(in_words(&[&process], verbs), "Stop 1\u{a0}process");
        assert_eq!(
            in_words(&[&worktree, &Target::Container("c".into()), &process, &volume], verbs),
            "Remove 1\u{a0}worktree and 1\u{a0}container, stop 1\u{a0}process and delete 1\u{a0}volume"
        );
    }
}
