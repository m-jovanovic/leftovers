//! Projects and what was left in them. Only the lines in view are drawn.

use std::collections::HashSet;

use gpui::{
    AnyElement, Context, FontWeight, Pixels, Role, SharedString, Window, div, list, prelude::*, px,
};

use super::{
    MainView,
    controls::{Scroll, link, scrollbar},
    text::visible,
    theme::{CODE, HEADING, SIZE_PROJECT, SIZE_SMALL, Theme},
};
use crate::{
    format::{plural, short_path},
    items::{Filter, Group, Item, Kind},
};

/// One line of the list; project and item by their place in `MainView::groups`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Line {
    /// Says that GitHub can be asked about merged pull requests.
    Hint,
    Heading {
        group: usize,
        key: String,
    },
    Row {
        group: usize,
        item: usize,
        id: String,
    },
    /// Room under a project.
    Gap {
        key: String,
    },
}

impl Line {
    /// The same line may be somewhere else after a scan.
    fn key(&self) -> (u8, &str) {
        match self {
            Self::Hint => (0, ""),
            Self::Heading { key, .. } => (1, key),
            Self::Row { id, .. } => (2, id),
            Self::Gap { key } => (3, key),
        }
    }

    /// Before it is drawn, most likely.
    fn height(&self) -> Pixels {
        match self {
            Self::Hint => px(28.),
            Self::Heading { .. } => HEADING_HEIGHT,
            Self::Row { .. } => px(53.),
            Self::Gap { .. } => GAP_HEIGHT,
        }
    }
}

const HEADING_HEIGHT: Pixels = px(43.);
const GAP_HEIGHT: Pixels = px(22.);

impl MainView {
    /// Brings the lines up to date. Lines that were there keep their place on screen.
    pub(super) fn update_lines(&mut self, cx: &mut Context<Self>) {
        let store = self.store.read(cx);
        let mut lines = Vec::new();
        let worktrees = store
            .groups
            .iter()
            .flatten()
            .flat_map(|group| &group.items)
            .any(|item| matches!(item.kind, Kind::Worktree(_)));
        let off = store
            .settings
            .as_ref()
            .is_some_and(|settings| !settings.github && !settings.roots.is_empty());
        if off
            && worktrees
            && store.query.is_empty()
            && store.filter == Filter::All
            && store.narrow.is_empty()
        {
            lines.push(Line::Hint);
        }
        for (at, group) in self.groups.iter().enumerate() {
            let key = group
                .path
                .as_ref()
                .map(|path| path.to_string_lossy().into_owned())
                .unwrap_or_default();
            lines.push(Line::Heading { group: at, key: key.clone() });
            lines.extend(group.items.iter().enumerate().map(|(item, it)| Line::Row {
                group: at,
                item,
                id: it.id.clone(),
            }));
            lines.push(Line::Gap { key });
        }

        let shown_for = (store.filter, store.narrow.clone(), store.query.clone());
        if shown_for == self.shown_for {
            let same = self
                .lines
                .iter()
                .zip(&lines)
                .take_while(|(old, new)| old.key() == new.key())
                .count();
            let rest = self.lines.len().min(lines.len()) - same;
            let after = self
                .lines
                .iter()
                .rev()
                .zip(lines.iter().rev())
                .take(rest)
                .take_while(|(old, new)| old.key() == new.key())
                .count();
            let new = lines[same..lines.len() - after].iter().map(Line::height).collect();
            self.list.splice(same, self.lines.len() - after - same, new);
            // Any row may have changed its height.
            self.list.state.remeasure();
        } else {
            // A new filter or search starts at the top, not somewhere in the middle.
            self.list.reset(lines.iter().map(Line::height).collect());
            self.shown_for = shown_for;
        }
        self.lines = lines;

        let ids: HashSet<&str> = self
            .groups
            .iter()
            .flat_map(|group| &group.items)
            .map(|item| item.id.as_str())
            .collect();
        if self.chosen.as_deref().is_none_or(|id| !ids.contains(id)) {
            self.chosen = self
                .groups
                .first()
                .and_then(|group| group.items.first())
                .map(|item| item.id.clone());
        }
    }

    pub(super) fn item(&self, group: usize, item: usize) -> Option<&Item> {
        self.groups.get(group)?.items.get(item)
    }

    pub(super) fn list(
        &mut self,
        theme: &Theme,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let sticky = self.sticky_heading(theme);
        let grab = self.grab("list");
        div()
            .id("projects")
            .role(Role::List)
            .aria_label("Leftovers by project")
            .relative()
            .size_full()
            .overflow_hidden()
            .child(list(self.list.state.clone(), cx.processor(Self::line)).size_full())
            .children(sticky)
            .child(scrollbar(Scroll::List(self.list.clone()), grab, theme))
    }

    fn line(&mut self, at: usize, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let theme = Theme::of(window);
        match self.lines.get(at).cloned() {
            Some(Line::Hint) => self.hint(&theme, cx).into_any_element(),
            Some(Line::Heading { group, .. }) => match self.groups.get(group) {
                Some(group) => {
                    let spoken = format!("{}, {}", visible(&group.name), contents(group));
                    heading(group, &theme)
                        .id(("project", at))
                        .role(Role::Heading)
                        .aria_level(2)
                        .aria_label(spoken)
                        .into_any_element()
                }
                None => div().into_any_element(),
            },
            Some(Line::Row { group, item, .. }) => self.row(group, item, &theme, window, cx),
            Some(Line::Gap { .. }) => div().h(GAP_HEIGHT).into_any_element(),
            None => div().into_any_element(),
        }
    }

    fn hint(&self, theme: &Theme, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        div()
            .flex()
            .flex_wrap()
            .gap_x(px(6.))
            .px(theme.size.gutter)
            .pt(px(10.))
            .text_size(SIZE_SMALL)
            .text_color(theme.ink_soft)
            .child("Some of these may be merged already.")
            .child(
                link("github-hint", "Check GitHub for merged pull requests", theme, theme.shelf)
                    .on_click(
                        cx.listener(|this, _, window, cx| this.open_github_setting(window, cx)),
                    ),
            )
    }

    /// The heading of the project at the top of the list stays there while
    /// its rows go by, until the next heading pushes it out.
    fn sticky_heading(&self, theme: &Theme) -> Option<impl IntoElement + use<>> {
        let top = self.list.state.logical_scroll_top();
        let heading_at = |line: &Line| matches!(line, Line::Heading { .. });
        let at = self.lines.get(..=top.item_ix)?.iter().rposition(heading_at)?;
        if at == top.item_ix && top.offset_in_item <= px(0.) {
            return None;
        }
        let Some(Line::Heading { group, .. }) = self.lines.get(at) else { return None };
        let next = self.lines.iter().skip(at + 1).position(heading_at).map(|after| at + 1 + after);
        let view = self.list.state.viewport_bounds();
        let pushed = next
            .and_then(|next| self.list.state.bounds_for_item(next))
            .map_or(px(0.), |bounds| (bounds.top() - view.top() - HEADING_HEIGHT).min(px(0.)));
        Some(heading(self.groups.get(*group)?, theme).absolute().left_0().right_0().top(pushed))
    }

    /// Moves the keyboard to a row and makes sure all of its first lines can be seen.
    pub(super) fn focus_row(&mut self, id: &str, window: &mut Window, cx: &mut Context<Self>) {
        let is_it = |line: &Line| matches!(line, Line::Row { id: other, .. } if other == id);
        let Some(at) = self.lines.iter().position(is_it) else { return };
        self.chosen = Some(id.to_owned());
        let handle = self.handle(SharedString::from(id.to_owned()), cx);
        window.focus(&handle, cx);

        let first = !self.lines.iter().take(at).any(|line| matches!(line, Line::Row { .. }));
        // Not under the heading that stays at the top.
        self.list.show(at, if first { Pixels::MAX } else { HEADING_HEIGHT });
        cx.notify();
    }

    /// Once the details have been drawn and measured, scrolls them into view.
    pub(super) fn show_opened(&self, id: String, window: &mut Window, cx: &mut Context<Self>) {
        cx.on_next_frame(window, move |_, window, cx| {
            cx.on_next_frame(window, move |this, _, cx| {
                let is_it =
                    |line: &Line| matches!(line, Line::Row { id: other, .. } if *other == id);
                if let Some(at) = this.lines.iter().position(is_it) {
                    this.list.show(at, HEADING_HEIGHT);
                    cx.notify();
                }
            });
        });
    }

    /// From anywhere else, the down arrow goes to the list.
    pub(super) fn enter_list(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.sheet_open(cx) {
            return;
        }
        if let Some(id) = self.chosen.clone() {
            self.focus_row(&id, window, cx);
        }
    }

    /// `by` rows further, or to the first or last one.
    pub(super) fn step_row(
        &mut self,
        from: &str,
        step: Step,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let ids: Vec<&String> = self
            .lines
            .iter()
            .filter_map(|line| if let Line::Row { id, .. } = line { Some(id) } else { None })
            .collect();
        let Some(at) = ids.iter().position(|id| *id == from) else { return };
        let to = match step {
            Step::Up => at.saturating_sub(1),
            Step::Down => at + 1,
            Step::First => 0,
            Step::Last => ids.len() - 1,
        };
        if let Some(id) = ids.get(to).map(|id| (*id).clone()) {
            self.focus_row(&id, window, cx);
        }
    }
}

#[derive(Debug, Clone, Copy)]
pub enum Step {
    Up,
    Down,
    First,
    Last,
}

fn heading(group: &Group, theme: &Theme) -> gpui::Div {
    div()
        .flex()
        .items_center()
        .gap(px(10.))
        .w_full()
        .h(HEADING_HEIGHT)
        .pt(px(14.))
        .pb(px(8.))
        .px(theme.size.gutter)
        .bg(theme.shelf)
        .border_b_1()
        .border_color(theme.line)
        .whitespace_nowrap()
        .line_height(px(20.))
        .child(
            div()
                .min_w_0()
                .font_family(HEADING)
                .font_weight(FontWeight::BOLD)
                .text_size(SIZE_PROJECT)
                .truncate()
                .child(visible(&group.name)),
        )
        // The path gives way before the name does.
        .children(group.path.as_ref().filter(|_| theme.size.width > px(460.)).map(|path| {
            div()
                .min_w_0()
                .flex_shrink(1000.)
                .font_family(CODE)
                .text_size(SIZE_SMALL)
                .text_color(theme.ink_soft)
                .truncate()
                .child(visible(&short_path(path)))
        }))
        .child(
            div()
                .flex_none()
                .ml_auto()
                .text_size(SIZE_SMALL)
                .text_color(theme.ink_soft)
                .child(contents(group)),
        )
}

/// "2 worktrees, 1 process".
fn contents(group: &Group) -> String {
    let count =
        |test: fn(&Kind) -> bool| group.items.iter().filter(|item| test(&item.kind)).count();
    [
        (count(|kind| matches!(kind, Kind::Worktree(_))), "worktree", "worktrees"),
        (count(|kind| matches!(kind, Kind::Process { .. })), "process", "processes"),
        (count(|kind| matches!(kind, Kind::Container(_))), "container", "containers"),
        (count(|kind| matches!(kind, Kind::Volume(_))), "volume", "volumes"),
    ]
    .into_iter()
    .filter(|(count, ..)| *count > 0)
    .map(|(count, one, many)| plural(count, one, many))
    .collect::<Vec<_>>()
    .join(", ")
}
