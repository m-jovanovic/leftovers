//! One thing left behind: its label, its name, and why it has that label.

use gpui::{
    AnyElement, Context, FontWeight, Role, SharedString, Transformation, Window, div, percentage,
    prelude::*, px,
};
use leftovers::model::Agent;

use super::{
    MainView,
    assets::Icon,
    controls::{icon, inner_ring, tip},
    keys::{Dismiss, Down, First, Last, Up},
    label,
    list::Step,
    text::visible,
    theme::{CODE, INDENT, SIZE_SMALL, Theme},
};
use crate::{
    format::{full_date, time_ago},
    items::{Item, Kind, agent_label, status_label},
};

impl MainView {
    pub(super) fn row(
        &mut self,
        group: usize,
        at: usize,
        theme: &Theme,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let Some(item) = self.item(group, at).cloned() else { return div().into_any_element() };
        let id = SharedString::from(item.id.clone());
        let store = self.store.read(cx);
        let (open, now) = (store.open.contains(&item.id), store.listed_at());
        let current = self.chosen.as_ref() == Some(&item.id);
        let focus = self.handle(id.clone(), cx).tab_stop(current);
        let details = open.then(|| self.details(&item, theme, window, cx));
        let size = theme.size;
        let press = theme.press;

        let exposed = is_exposed(&item);
        let port = item.ports.first().map(|port| {
            let more = item.ports.len() - 1;
            div()
                .flex()
                .when(!size.narrow(), |port| port.flex_col())
                .when(size.narrow(), |port| port.gap(px(6.)))
                .child(
                    div()
                        .flex()
                        .gap(px(7.))
                        .font_family(CODE)
                        .text_size(SIZE_SMALL)
                        .font_weight(FontWeight::MEDIUM)
                        .child(format!(":{port}"))
                        .when(more > 0, |port| {
                            port.child(div().text_color(theme.ink_soft).child(format!("+{more}")))
                        }),
                )
                .when(exposed, |port| {
                    port.child(
                        div().text_size(SIZE_SMALL).line_height(px(18.)).child("on your network"),
                    )
                })
        });
        let agent = (item.agent != Agent::Unknown)
            .then(|| div().text_color(theme.ink_soft).child(agent_label(item.agent)));

        let label = div()
            .id("label")
            .flex_none()
            .tooltip(tip(written(&item)))
            .child(label::status(item.status, item.at, now, theme));
        let main = div()
            .flex_1()
            .min_w_0()
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(7.))
                    .line_height(px(20.))
                    .whitespace_nowrap()
                    .child(icon(kind_icon(&item.kind), theme.ink_soft))
                    .child(
                        div()
                            .min_w_0()
                            .font_weight(FontWeight::SEMIBOLD)
                            .truncate()
                            .child(visible(&item.name)),
                    )
                    .children(beside_name(&item).map(|words| {
                        // Gives way before the name does.
                        div()
                            .min_w_0()
                            .flex_shrink(1000.)
                            .text_color(theme.ink_soft)
                            .truncate()
                            .child(words)
                    })),
            )
            .child(div().pl(INDENT).child(visible(&item.reason)));
        let chevron = icon(Icon::Chevron, theme.ink_soft)
            .mt(px(2.))
            .when(open, |icon| icon.with_transformation(Transformation::rotate(percentage(0.25))));

        let columns = div().flex().items_start().w_full().gap(size.gap).child(label).child(main);
        let (columns, under) = if size.narrow() {
            // Port and agent share a third line under the reason.
            let under = (port.is_some() || agent.is_some()).then(|| {
                div()
                    .flex()
                    .flex_wrap()
                    .gap_x(px(12.))
                    .pl(size.label + size.gap + INDENT)
                    .text_size(SIZE_SMALL)
                    .children(port)
                    .children(agent)
            });
            (columns.child(chevron), under)
        } else {
            let column = |width: f32| div().flex_none().w(px(width)).line_height(px(20.));
            (
                columns
                    .child(column(96.).children(port))
                    .child(column(82.).children(agent))
                    .child(chevron),
                None,
            )
        };

        let row = div()
            .id(id.clone())
            .role(Role::Button)
            .aria_label(spoken(&item, now, exposed))
            .aria_expanded(open)
            .track_focus(&focus)
            .w_full()
            .px(size.gutter)
            .py(px(7.))
            .hover(move |style| style.bg(press))
            .focus_visible(inner_ring(theme))
            .on_click(cx.listener({
                let id = item.id.clone();
                move |this, _, window, cx| {
                    if this.sheet_open(cx) {
                        return;
                    }
                    this.chosen = Some(id.clone());
                    let focus = this.handle(SharedString::from(id.clone()), cx);
                    window.focus(&focus, cx);
                    this.store.update(cx, |store, cx| store.toggle(&id, cx));
                    this.show_opened(id.clone(), window, cx);
                }
            }))
            .child(columns)
            .children(under)
            .relative()
            .child(super::details::in_view(&focus));

        let step = |step: Step| {
            let id = item.id.clone();
            move |this: &mut Self, window: &mut Window, cx: &mut Context<Self>| {
                this.step_row(&id, step, window, cx)
            }
        };
        let (up, down, first, last) =
            (step(Step::Up), step(Step::Down), step(Step::First), step(Step::Last));
        div()
            .id(SharedString::from(format!("{id}:line")))
            .role(Role::ListItem)
            .aria_label(visible(&item.name))
            .w_full()
            .border_b_1()
            .border_color(theme.line)
            .when(open, |line| line.bg(theme.press))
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
            .on_action(cx.listener({
                let id = item.id.clone();
                move |this, _: &Dismiss, window, cx| {
                    if open {
                        this.store.update(cx, |store, cx| store.toggle(&id, cx));
                        this.focus_row(&id, window, cx);
                    } else {
                        cx.propagate();
                    }
                }
            }))
            .child(row)
            .children(details)
            .into_any_element()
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

/// What the date on the label means.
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
