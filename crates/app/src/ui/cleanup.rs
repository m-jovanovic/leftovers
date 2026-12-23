//! The commands that clean up, before, while and after they run. They are
//! shown exactly as they will run, and only the button at the bottom runs them.

use std::ops::Range;

use gpui::{
    Animation, AnimationExt, AnyElement, ClickEvent, Context, Div, FontWeight, Role, SharedString,
    Toggled, Window, div, ease_out_quint, prelude::*, px, relative,
};
use leftovers::cleanup::Target;

use super::{
    MainView,
    assets::Icon,
    controls::{
        Scroll, busy_icon, button, code_words, icon, reveal, ring, scrollbar, strong_button,
    },
    text::visible,
    theme::{CODE, HEADING, LINE, RADIUS, SIZE_LABEL, SIZE_PROJECT, SIZE_SMALL, SIZE_TITLE, Theme},
};
use crate::{
    format::{join_words, plural},
    store::{Cleanup, PlannedRun},
};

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
                // What needs reading comes into view by itself.
                let failed = |run: &PlannedRun| matches!(run.result, Some(Err(_)));
                let cleanup = self.store.read(cx).cleanup.as_ref();
                let failed = cleanup.and_then(|cleanup| cleanup.plans.iter().position(failed));
                self.sheet.scroll.scroll_to_item(failed.unwrap_or(0));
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
            .pt(px(20.))
            .pb(px(16.))
            .bg(theme.steel)
            .border_b_1()
            .border_color(theme.line)
            .child(
                div()
                    .id("cleanup-title")
                    .role(Role::Heading)
                    .aria_level(2)
                    .aria_label(title.clone())
                    .font_family(HEADING)
                    .font_weight(FontWeight::BOLD)
                    .text_size(SIZE_TITLE)
                    .line_height(px(26.))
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

        let entries: Vec<AnyElement> =
            entries.iter().map(|entry| self.plan(entry, theme, cx)).collect();
        let skipped = (!cleanup.skipped.is_empty()).then(|| skipped(&cleanup.skipped, theme));
        let content = div()
            .id("cleanup-scroll")
            .size_full()
            .overflow_y_scroll()
            .track_scroll(&self.sheet.scroll)
            .children(entries)
            .children(skipped);
        let grab = self.grab("cleanup");
        let panel = div()
            .child(head)
            .child(div().relative().flex_1().min_h_0().child(content).child(scrollbar(
                Scroll::Area(self.sheet.scroll.clone()),
                grab,
                theme,
            )))
            .child(self.cleanup_buttons(&cleanup, commands, theme, cx));
        Some(self.sheet_over(title, 620., panel, stage == Stage::Review, theme, cx))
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
            .min_h(px(53.))
            .px(theme.size.gutter)
            .py(px(12.))
            .bg(theme.steel)
            .border_t_1()
            .border_color(theme.line);
        match self.sheet.stage {
            Stage::Closed | Stage::Review => {
                let cancel = self.handle("cancel-cleanup", cx);
                let run = self.handle("run-cleanup", cx);
                let nothing = cleanup.plans.is_empty();
                bar.child(
                    button(
                        "cancel-cleanup",
                        if nothing { "Close" } else { "Cancel" },
                        theme,
                        theme.steel,
                    )
                    .track_focus(&cancel)
                    .on_click(cx.listener(|this, _, _, cx| this.close_cleanup(cx))),
                )
                .children((!nothing).then(|| {
                    if commands == 0 {
                        return button("run-nothing", "Nothing to run", theme, theme.steel)
                            .opacity(0.6)
                            .tab_stop(false)
                            .aria_description("Everything is left out");
                    }
                    let label = format!("Run {}", plural(commands, "command", "commands"));
                    strong_button("run-cleanup", label, theme, theme.steel)
                        .debug_selector(|| "run-cleanup".into())
                        .track_focus(&run)
                        .on_click(cx.listener(|this, click, _, cx| this.run_commands(click, cx)))
                }))
            }
            Stage::Running => {
                let done = finished_steps(&cleanup.plans);
                let share = done as f32 / commands.max(1) as f32;
                let label = format!("Running command {} of {commands}", (done + 1).min(commands));
                bar.justify_start().child(busy_icon(theme.ink_soft, cx)).child(label.clone()).child(
                    div()
                        .id("cleanup-progress")
                        .role(Role::ProgressIndicator)
                        .aria_label(label)
                        .aria_numeric_value(done as f64)
                        .aria_min_numeric_value(0.)
                        .aria_max_numeric_value(commands as f64)
                        .absolute()
                        .top(px(-1.))
                        .left_0()
                        .h(px(3.))
                        .w(relative(share))
                        .bg(theme.ink),
                )
            }
            Stage::Finished => {
                let done = self.handle("cleanup-done", cx);
                bar.child(
                    strong_button("cleanup-done", "Done", theme, theme.steel)
                        .track_focus(&done)
                        .on_click(cx.listener(|this, _, _, cx| this.close_cleanup(cx))),
                )
            }
        }
    }

    /// One thing to clean up: whether to, the commands, and what to know first.
    fn plan(&mut self, entry: &Entry, theme: &Theme, cx: &mut Context<Self>) -> AnyElement {
        let Entry { at, run, left_out, current, .. } = *entry;
        let title = visible(&run.plan.title);
        let review = self.sheet.stage == Stage::Review;

        let mark =
            |shape, color| div().flex_none().size(px(18.)).p(px(1.)).child(icon(shape, color));
        let heading = |mark: Div| {
            div()
                .flex()
                .flex_1()
                .min_w_0()
                .items_start()
                .gap(px(10.))
                .child(mark)
                .child(div().min_w_0().font_weight(FontWeight::SEMIBOLD).child(title.clone()))
        };
        let heading = if review {
            let focus = self.handle(format!("plan-{at}"), cx);
            heading(tick_box(!left_out, theme))
                .id(("plan-choice", at))
                .role(Role::CheckBox)
                .aria_label(title.clone())
                .aria_toggled(if left_out { Toggled::False } else { Toggled::True })
                .track_focus(&focus)
                .relative()
                .rounded(px(2.))
                .focus_visible(ring(theme, theme.shelf))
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
            let (mark, state) = match &run.result {
                Some(Ok(())) => (mark(Icon::Check, theme.ink), "done"),
                Some(Err(_)) => (mark(Icon::Close, theme.alarm), "did not finish"),
                None if current => (
                    div().flex_none().size(px(18.)).p(px(1.)).child(busy_icon(theme.ink, cx)),
                    "running",
                ),
                None => (div().flex_none().size(px(18.)), "waiting"),
            };
            heading(mark)
                .id(("plan-state", at))
                .role(Role::ListItem)
                .aria_label(format!("{title}, {state}"))
                .into_any_element()
        };

        let commands: Vec<String> = run.plan.steps.iter().map(|step| step.shown()).collect();
        let copy = review.then(|| self.copy_commands(at, &title, commands.join("\n"), theme, cx));

        let warning = run.plan.warning.as_ref().filter(|_| run.result.is_none()).map(|warning| {
            let warning = visible(warning);
            div()
                .id("warning")
                .role(Role::Note)
                .aria_label(warning.clone())
                .flex()
                .gap(px(7.))
                .mt(px(8.))
                .child(div().pt(px(1.)).child(icon(Icon::Warning, theme.ink_soft)))
                .child(div().min_w_0().child(warning))
        });
        let failure = match &run.result {
            Some(Err(message)) => Some(self.failure(message, theme)),
            _ => None,
        };

        div()
            .px(theme.size.gutter)
            .py(px(16.))
            .border_b_1()
            .border_color(theme.line)
            .child(
                div()
                    .flex()
                    .items_start()
                    .justify_between()
                    .gap(px(12.))
                    .child(heading)
                    .children(copy),
            )
            .child(
                div()
                    .pl(px(28.))
                    .when(left_out, |body| body.opacity(0.55))
                    .child(steps(entry, &commands, theme, cx))
                    .children(warning)
                    .children(failure),
            )
            .into_any_element()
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
        div()
            .id(name.clone())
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
            .h(px(24.))
            .px(px(7.))
            .mt(px(-3.))
            .mr(px(-7.))
            .rounded(RADIUS)
            .text_size(SIZE_SMALL)
            .text_color(if copied { theme.ink } else { theme.ink_soft })
            .hover(move |style| style.bg(press).text_color(ink))
            .focus_visible(ring(theme, theme.shelf))
            .on_click(
                cx.listener(move |this, _, _, cx| this.copy(name.clone(), commands.clone(), cx)),
            )
            .child(icon(if copied { Icon::Check } else { Icon::Copy }, theme.ink_soft))
            .child(if copied { "Copied" } else { "Copy" })
            .child(reveal(&focus, Scroll::Area(self.sheet.scroll.clone()), self.revealed.clone()))
    }

    /// What git or Docker answered, in their own words.
    fn failure(&self, message: &str, theme: &Theme) -> impl IntoElement + use<> {
        div()
            .id("failure")
            .role(Role::Alert)
            .aria_label(visible(message))
            .mt(px(8.))
            .px(px(10.))
            .py(px(8.))
            .rounded(RADIUS)
            .bg(theme.alarm_ground)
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
            .h_full()
            .w_full()
            .max_w(px(width))
            .bg(theme.shelf)
            .when(theme.size.width > px(width), |panel| panel.border_l_1().border_color(theme.edge))
            // Keys that mean something in the list mean nothing here.
            .on_action(|_: &super::keys::Down, _, _| {})
            .on_action(|_: &super::keys::Find, _, _| {})
            .with_animation(
                "arrive",
                Animation::new(std::time::Duration::from_millis(180)).with_easing(ease_out_quint()),
                |panel, t| panel.left(px(32. * (1. - t))).opacity(t),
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
    div().mt(px(8.)).border_1().border_color(theme.line).rounded(RADIUS).bg(theme.field).children(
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
                .py(px(7.))
                .pr(px(10.))
                .when(ix > 0, |line| line.border_t_1().border_color(theme.line))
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

fn tick_box(on: bool, theme: &Theme) -> Div {
    div()
        .flex()
        .flex_none()
        .items_center()
        .justify_center()
        .size(px(18.))
        .border_1()
        .rounded(RADIUS)
        .map(|tick| {
            if on {
                tick.bg(theme.ink)
                    .border_color(theme.ink)
                    .child(icon(Icon::Check, theme.shelf).size(px(12.)))
            } else {
                tick.border_color(theme.edge)
            }
        })
}

fn skipped(skipped: &[(String, String)], theme: &Theme) -> impl IntoElement + use<> {
    div()
        .px(theme.size.gutter)
        .py(px(16.))
        .child(
            div()
                .id("skipped")
                .role(Role::Heading)
                .aria_level(3)
                .aria_label("These stay as they are")
                .mb(px(6.))
                .font_family(HEADING)
                .font_weight(FontWeight::BOLD)
                .text_size(SIZE_PROJECT)
                .line_height(px(20.))
                .child("These stay as they are"),
        )
        .children(skipped.iter().enumerate().map(|(at, (name, why))| {
            let (name, why) = (visible(name), visible(why));
            div()
                .id(("skipped", at))
                .role(Role::Paragraph)
                .aria_label(format!("{name}: {why}"))
                .py(px(4.))
                .child(div().font_weight(FontWeight::MEDIUM).child(name))
                .child(div().text_color(theme.ink_soft).child(why))
        }))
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
            let title = if went_well.is_empty() {
                "Nothing was cleaned up".into()
            } else {
                in_words(&went_well, ["Removed", "stopped", "deleted"])
            };
            let about = match not {
                0 => "Everything went through.".to_owned(),
                1 if entries.len() == 1 => {
                    "The command did not go through. Its own words are below.".to_owned()
                }
                _ => format!(
                    "{} did not go through. The reason is under it.",
                    plural(not, "thing", "things")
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
