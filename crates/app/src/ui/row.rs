//! One thing left behind: a tile in the colour of its type, its name and why
//! it is there, and a pill with its status and age.

use std::time::Duration;

use gpui::{
    AnimationExt, AnyElement, Context, Div, FontWeight, Hsla, Pixels, Role, SharedString,
    SpringAnimation, SpringConfig, Toggled, Transformation, Window, div, prelude::*, px, size,
};
use leftovers::model::{Agent, Status};

use super::{
    MainView,
    assets::Icon,
    controls::{icon, inner_ring, tip},
    keys::{Dismiss, Down, First, Last, Left, Up},
    list::{CARD_INSET, Step},
    motion::{ease_out, progress, settling},
    shapes::Unfold,
    text::visible,
    theme::{SIZE_BODY, SIZE_LABEL, SIZE_SMALL, Theme},
};
use crate::{
    format::{full_date, short_age, time_ago},
    items::{Item, Kind, agent_label, status_label},
};

pub(super) const TILE: Pixels = px(38.);
/// Of a row inside its card.
const ROUND: Pixels = px(14.);

/// Quick, and a little too far before it comes to rest.
const POP: SpringConfig = SpringConfig::new(620., 24., 1.);

pub(super) fn height(theme: &Theme) -> Pixels {
    // Port and agent have a line of their own when there is no room beside.
    if theme.size.narrow() { px(76.) } else { px(56.) }
}

/// Whether the rows above and below are selected too, so all look like one.
#[derive(Debug, Clone, Copy, Default)]
pub(super) struct Joined {
    pub above: bool,
    pub below: bool,
}

impl MainView {
    /// The row at `place` in the list, counted from the first one on screen.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn row(
        &mut self,
        group: usize,
        at: usize,
        place: usize,
        joined: Joined,
        theme: &Theme,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let Some(item) = self.item(group, at).cloned() else { return div().into_any_element() };
        let id = SharedString::from(item.id.clone());
        let store = self.store.read(cx);
        let (open, now) = (store.open.contains(&item.id), store.listed_at());
        let selected = store.selected.contains(&item.id);
        let current = self.chosen.as_ref() == Some(&item.id);
        let focus = self.handle(id.clone(), cx).tab_stop(current);
        let ring = focus.is_focused(window) && window.last_input_was_keyboard();
        let hovered = self.hovered.as_ref() == Some(&item.id)
            && window.is_window_hovered()
            && !self.sheet_open(cx);
        let details = self.panel(&item, open, theme, window, cx);

        let ground = if selected {
            Some(theme.chosen)
        } else if hovered || ring || open {
            Some(theme.chip_hover)
        } else {
            None
        };
        let tile = tile(&item, selected, hovered || ring, theme).on_click(cx.listener({
            let id = item.id.clone();
            move |this, event: &gpui::ClickEvent, window, cx| {
                // Not a click on the row under it.
                cx.stop_propagation();
                if this.sheet_open(cx) {
                    return;
                }
                this.chosen = Some(id.clone());
                let focus = this.handle(SharedString::from(id.clone()), cx);
                window.focus(&focus, cx);
                this.tick(&id, event.modifiers().shift, cx);
            }
        }));
        let row = div()
            .id(id.clone())
            .role(Role::Button)
            .aria_label(spoken(&item, now, is_exposed(&item)))
            .aria_expanded(open)
            .debug_selector({
                let id = item.id.clone();
                move || format!("row-{id}")
            })
            .track_focus(&focus)
            .relative()
            .flex()
            .items_center()
            .gap(px(if theme.size.narrow() { 11. } else { 13. }))
            .h(height(theme))
            .px(px(11.))
            .rounded(ROUND)
            .when(selected && joined.above, |row| row.rounded_t(px(0.)))
            .when(selected && joined.below && details.is_none(), |row| row.rounded_b(px(0.)))
            .when_some(ground, |row, ground| row.bg(ground))
            .focus_visible(inner_ring(theme))
            .on_click(cx.listener({
                let id = item.id.clone();
                move |this, _, window, cx| this.open_row(&id, window, cx)
            }))
            .child(tile)
            .map(|row| face(row, &item, now, true, theme))
            .child(super::details::in_view(&focus));

        let settled = ease_out(settling(self.arrived, place, window, cx));
        let step = |step: Step| {
            let id = item.id.clone();
            move |this: &mut Self, window: &mut Window, cx: &mut Context<Self>| {
                this.step_from(&id, step, window, cx)
            }
        };
        let (up, down, first, last) =
            (step(Step::Up), step(Step::Down), step(Step::First), step(Step::Last));
        div()
            .id(SharedString::from(format!("{id}:line")))
            .role(Role::ListItem)
            .aria_label(visible(&item.name))
            .relative()
            .when(settled < 1., |line| line.opacity(settled).top(px(12. * (1. - settled))))
            .cursor_pointer()
            .on_hover(cx.listener({
                let id = item.id.clone();
                move |this, over: &bool, _, cx| {
                    let is_this = this.hovered.as_ref() == Some(&id);
                    if *over && !is_this {
                        this.hovered = Some(id.clone());
                        cx.notify();
                    } else if !*over && is_this {
                        this.hovered = None;
                        cx.notify();
                    }
                }
            }))
            .on_action(cx.listener({
                let (id, focus) = (item.id.clone(), focus.clone());
                move |this, _: &Up, window, cx| {
                    // From inside the details, first back to their own row.
                    if focus.is_focused(window) {
                        up(this, window, cx)
                    } else {
                        this.focus_row(&id, window, cx)
                    }
                }
            }))
            .on_action(cx.listener(move |this, _: &Down, window, cx| down(this, window, cx)))
            .on_action(cx.listener(move |this, _: &First, window, cx| first(this, window, cx)))
            .on_action(cx.listener(move |this, _: &Last, window, cx| last(this, window, cx)))
            .on_action(
                cx.listener(move |this, _: &Left, window, cx| this.fold(group, true, window, cx)),
            )
            .on_action(cx.listener({
                let id = item.id.clone();
                move |this, _: &Dismiss, window, cx| {
                    if open {
                        this.open_row(&id, window, cx);
                    } else {
                        cx.propagate();
                    }
                }
            }))
            .child(row)
            .children(details)
            .into_any_element()
    }

    /// The details under their row, also while they fold up again.
    fn panel(
        &mut self,
        item: &Item,
        open: bool,
        theme: &Theme,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let since = self.unfolding.as_ref().filter(|(id, _)| *id == item.id).map(|(_, at)| *at);
        let along = ease_out(progress(since, UNFOLD, window, cx));
        let share = if open { along } else { 1. - along };
        if share <= 0. {
            return None;
        }
        let details = div()
            .id(SharedString::from(format!("{}:details", item.id)))
            .role(Role::Group)
            .aria_label(format!("About {}", visible(&item.name)))
            .cursor_default()
            .opacity(share)
            // Under the words, not under the tile.
            .when(!theme.size.narrow(), |panel| panel.pl(px(46.)))
            .child(self.details(item, theme, window, cx));
        if share >= 1. {
            return Some(details.into_any_element());
        }
        let width = theme.size.width - (theme.size.gutter + CARD_INSET) * 2.;
        Some(Unfold { child: details.into_any_element(), width, share }.into_any_element())
    }

    /// Opens the details under the row, or puts them away.
    pub(super) fn open_row(&mut self, id: &str, window: &mut Window, cx: &mut Context<Self>) {
        if self.sheet_open(cx) {
            return;
        }
        self.chosen = Some(id.to_owned());
        let focus = self.handle(SharedString::from(id.to_owned()), cx);
        window.focus(&focus, cx);
        self.unfolding = Some((id.to_owned(), cx.background_executor().now()));
        self.store.update(cx, |store, cx| store.toggle(id, cx));
        if self.store.read(cx).open.contains(id) {
            self.show_opened(id.to_owned(), window, cx);
        }
    }
}

/// How long the details take to open.
pub(super) const UNFOLD: Duration = Duration::from_millis(200);

/// A row that was just cleaned up. Nobody can press it.
pub(super) fn leaving(item: &Item, now: i64, theme: &Theme) -> Div {
    let row = div()
        .flex()
        .items_center()
        .gap(px(13.))
        .h(height(theme))
        .px(px(11.))
        .child(tile(item, false, false, theme));
    face(row, item, now, false, theme)
}

/// The icon of the type, which is a check box as soon as the mouse is near.
fn tile(item: &Item, selected: bool, near: bool, theme: &Theme) -> gpui::Stateful<Div> {
    let [ground, ink] = kind_colors(&item.kind, theme);
    let shape = kind_icon(&item.kind);
    let (tick_ground, tick) = tick_colors(theme);
    div()
        .id("tile")
        .role(Role::CheckBox)
        .aria_label(format!("Select {}", visible(&item.name)))
        .aria_toggled(if selected { Toggled::True } else { Toggled::False })
        .debug_selector({
            let id = item.id.clone();
            move || format!("tile-{id}")
        })
        .relative()
        .flex_none()
        .size(TILE)
        .flex()
        .items_center()
        .justify_center()
        .rounded(px(12.))
        .bg(ground)
        .active(|style| style.top(px(1.)))
        .when(!selected, |tile| {
            tile.child(if near {
                // What a click would do.
                div()
                    .size(px(19.))
                    .rounded(px(6.))
                    .bg(theme.field)
                    .border_2()
                    .border_color(ink)
                    .into_any_element()
            } else {
                icon(shape, ink).size(px(19.)).into_any_element()
            })
        })
        .child(div().absolute().flex().items_center().justify_center().bg(tick_ground).with_spring(
            "pop",
            SpringAnimation::new(POP).to(if selected { 1. } else { 0. }),
            move |mark, pop: f32| {
                // Grows from the middle until it is the tile.
                let side = TILE * pop.clamp(0., 1.08);
                let shown = if selected { pop * 3. } else { pop }.clamp(0., 1.);
                mark.size(side)
                    .top((TILE - side) / 2.)
                    .left((TILE - side) / 2.)
                    .rounded(px(12.) * pop.clamp(0., 1.))
                    .opacity(shown)
                    .child(
                        icon(Icon::Check, tick).size(px(20.)).with_transformation(
                            Transformation::scale(size(pop.max(0.), pop.max(0.))),
                        ),
                    )
            },
        ))
}

/// Everything of a row but its tile.
fn face<T: ParentElement>(row: T, item: &Item, now: i64, alive: bool, theme: &Theme) -> T {
    let layout = theme.size;
    let narrow = layout.narrow();
    let name = visible(&item.name);
    let beside = beside_name(item);
    let reason = visible(short_reason(item));
    let full = match &beside {
        Some(more) => format!("{name}, {more}. {reason}"),
        None => format!("{name}. {reason}"),
    };
    // One that surely fits says nothing new.
    let long = full.chars().count() > if narrow { 24 } else { 52 };
    let port = item.ports.first().map(|port| {
        let more = item.ports.len() - 1;
        let ports: Vec<String> = item.ports.iter().map(|port| format!(":{port}")).collect();
        div()
            .id("port")
            .flex_none()
            .px(px(8.))
            .h(px(22.))
            .line_height(px(22.))
            .rounded(px(8.))
            .bg(theme.pill_unknown[0])
            .text_color(theme.pill_unknown[1])
            .text_size(if narrow { SIZE_SMALL } else { SIZE_BODY })
            .font_weight(FontWeight::SEMIBOLD)
            .when(alive && more > 0, |chip| chip.tooltip(tip(ports.join(" "))))
            .child(if more > 0 { format!(":{port} +{more}") } else { format!(":{port}") })
    });
    let soft = |words: &'static str| {
        div()
            .flex_none()
            .text_size(SIZE_SMALL)
            .text_color(theme.ink_soft)
            .whitespace_nowrap()
            .child(words)
    };
    let exposed = is_exposed(item).then(|| soft("on your network"));
    let agent = (item.agent != Agent::Unknown).then(|| agent_label(item.agent));

    let words = div()
        .id("words")
        .flex_1()
        .min_w_0()
        .when(alive && long, |words| words.tooltip(tip(full)))
        .child(
            div()
                .flex()
                .items_baseline()
                .gap(px(7.))
                .line_height(px(20.))
                .whitespace_nowrap()
                .child(
                    div()
                        .min_w_0()
                        .text_size(px(14.))
                        .font_weight(FontWeight::SEMIBOLD)
                        .truncate()
                        .child(name),
                )
                .children(beside.map(|words| {
                    // Gives way before the name does.
                    div()
                        .min_w_0()
                        .flex_shrink(1000.)
                        .text_size(SIZE_SMALL)
                        .text_color(theme.ink_soft)
                        .truncate()
                        .child(words)
                }))
                .when(narrow, |line| {
                    line.child(div().ml_auto().child(pill(item, now, alive, theme)))
                }),
        )
        .child(div().text_color(theme.ink_soft).truncate().child(reason));
    if narrow {
        let some = port.is_some() || agent.is_some();
        return row.child(words.when(some, |words| {
            words.child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .h(px(22.))
                    .mt(px(1.))
                    .children(port)
                    .children(agent.map(soft))
                    .children(exposed),
            )
        }));
    }
    let port = (port.is_some()).then(|| {
        div()
            .flex_none()
            .flex()
            .items_center()
            .gap(px(8.))
            // One over the other when it is getting tight.
            .when(layout.stacked(), |ports| ports.flex_col().items_end().gap(px(0.)))
            .children(exposed)
            .children(port)
    });
    row.child(words)
        .children(port)
        .child(
            div()
                .flex_none()
                .w(px(84.))
                .text_color(theme.ink_soft)
                .font_weight(FontWeight::MEDIUM)
                .children(agent),
        )
        .child(pill(item, now, alive, theme))
}

fn pill(item: &Item, now: i64, alive: bool, theme: &Theme) -> impl IntoElement + use<> {
    let narrow = theme.size.narrow();
    let [ground, ink] = match item.status {
        Status::ProbablyDone => theme.pill_done,
        Status::Unknown => theme.pill_unknown,
        Status::InUse => theme.pill_in_use,
    };
    div()
        .id("pill")
        .flex_none()
        .flex()
        .items_center()
        .justify_between()
        .gap(px(8.))
        .map(|pill| {
            if narrow {
                pill.h(px(22.)).px(px(9.)).text_size(SIZE_LABEL)
            } else {
                pill.h(px(28.)).w(px(142.)).px(px(11.)).text_size(px(12.5))
            }
        })
        .rounded_full()
        .bg(ground)
        .text_color(ink)
        .font_weight(FontWeight::SEMIBOLD)
        .whitespace_nowrap()
        .when(alive, |pill| pill.tooltip(tip(written(item))))
        .child(status_label(item.status))
        .children(
            item.at.map(|at| {
                div().font_weight(FontWeight::MEDIUM).opacity(0.8).child(short_age(at, now))
            }),
        )
}

/// The tile of a selected row, and its tick.
fn tick_colors(theme: &Theme) -> (Hsla, Hsla) {
    if theme.is_dark() { (theme.done, theme.done_ink) } else { (theme.ink, theme.done) }
}

fn kind_colors(kind: &Kind, theme: &Theme) -> [Hsla; 2] {
    match kind {
        Kind::Worktree(_) => theme.worktree,
        Kind::Process { .. } => theme.process,
        Kind::Container(_) => theme.container,
        Kind::Volume(_) => theme.volume,
    }
}

pub(super) fn kind_icon(kind: &Kind) -> Icon {
    match kind {
        Kind::Worktree(_) => Icon::Worktree,
        Kind::Process { .. } => Icon::Process,
        Kind::Container(_) => Icon::Container,
        Kind::Volume(_) => Icon::Volume,
    }
}

fn is_exposed(item: &Item) -> bool {
    matches!(&item.kind, Kind::Process { process, .. } if process.ports.iter().any(|port| port.exposed))
}

/// The few soft words after the name.
fn beside_name(item: &Item) -> Option<String> {
    match &item.kind {
        Kind::Worktree(worktree) => worktree.branch.is_none().then(|| "no branch".into()),
        Kind::Process { inside, .. } => {
            inside.as_ref().map(|inside| format!("in {}", visible(inside)))
        }
        Kind::Container(container) => Some(visible(&container.image)),
        // One without a name of its own says so in its reason.
        Kind::Volume(_) => None,
    }
}

/// Without the age at its end, which the pill shows already. The
/// details and what is spoken keep all of it.
fn short_reason(item: &Item) -> &str {
    let reason = item.reason.as_str();
    let age = |rest: &str| {
        let mut words = rest.split(' ');
        let count = words.next().is_some_and(|count| count.parse::<u32>().is_ok());
        let unit = words.next().is_some_and(|unit| {
            ["minute", "hour", "day", "year"].contains(&unit.trim_end_matches('s'))
        });
        count && unit && words.next().is_none()
    };
    [", idle ", ", running "]
        .into_iter()
        .filter(|_| item.at.is_some())
        .find_map(|link| reason.rsplit_once(link).filter(|(_, rest)| age(rest)))
        .map_or(reason, |(rest, _)| rest)
}

/// What the age on the pill counts from.
fn date_means(item: &Item) -> &'static str {
    match &item.kind {
        Kind::Worktree(_) => "Last changed",
        Kind::Process { .. } => "Started",
        Kind::Container(container) if container.running => "Started",
        Kind::Container(_) => "Stopped",
        Kind::Volume(_) => "Created",
    }
}

fn written(item: &Item) -> String {
    match item.at {
        Some(at) => format!("{} {}", date_means(item), full_date(at)),
        None => "The date could not be read".into(),
    }
}

fn spoken(item: &Item, now: i64, exposed: bool) -> String {
    let kind = match &item.kind {
        Kind::Worktree(_) => "worktree",
        Kind::Process { .. } => "process",
        Kind::Container(_) => "container",
        Kind::Volume(_) => "volume",
    };
    let ports: Vec<String> = item.ports.iter().map(ToString::to_string).collect();
    [
        status_label(item.status).to_owned(),
        format!("{kind} {}", visible(&item.name)),
        beside_name(item).unwrap_or_default(),
        visible(&item.reason),
        if ports.is_empty() { String::new() } else { format!("port {}", ports.join(", ")) },
        if exposed { "open to your network".into() } else { String::new() },
        agent_label(item.agent).to_owned(),
        item.at
            .map(|at| format!("{} {}", date_means(item).to_lowercase(), time_ago(at, now)))
            .unwrap_or_default(),
    ]
    .into_iter()
    .filter(|part| !part.is_empty())
    .collect::<Vec<_>>()
    .join(", ")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        fixtures::{project, report, worktree},
        items::group_report,
    };

    #[test]
    fn a_reason_does_not_repeat_the_age() {
        let mut found = worktree("a", Status::Unknown);
        found.last_activity_at = Some(1);
        let mut item = group_report(&report(vec![project("p", vec![found], vec![])]))
            .remove(0)
            .items
            .remove(0);
        for (reason, short) in [
            ("4 uncommitted files, idle 9 days", "4 uncommitted files"),
            ("Nothing is connected, running 1 hour", "Nothing is connected"),
            ("Made by Compose, stopped 9 days ago", "Made by Compose, stopped 9 days ago"),
            ("Clean, idle 9 days, and locked", "Clean, idle 9 days, and locked"),
            ("Idle 9 days", "Idle 9 days"),
        ] {
            item.reason = reason.into();
            assert_eq!(short_reason(&item), short);
        }
        item.at = None;
        item.reason = "4 uncommitted files, idle 9 days".into();
        assert_eq!(short_reason(&item), item.reason);
    }
}
