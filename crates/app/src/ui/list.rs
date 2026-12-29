//! Projects, each with a card of rows for what was left in them. The cards
//! are drawn line by line, so only the rows in view cost anything.

use std::{
    collections::HashSet,
    f32::consts::FRAC_PI_2,
    time::{Duration, Instant},
};

use gpui::{
    Animation, AnimationExt, AnyElement, App, Context, FontWeight, Hsla, ListOffset, Pixels, Role,
    SharedString, Transformation, Window, div, linear_color_stop, linear_gradient, list,
    prelude::*, px, radians,
};

use leftovers::model::Status;

use super::{
    MainView,
    assets::Icon,
    controls::{Scroll, busy_icon, icon, link, quiet, ring, scrollbar},
    keys::{Down, First, Last, Right, Up},
    motion::{ease_out, progress},
    row::{self, Joined},
    text::visible,
    theme::{
        CARD_INSET, LINE_PROJECT, RADIUS, RADIUS_CARD, RADIUS_SMALL, SIZE_BODY, SIZE_PROJECT,
        SIZE_SMALL, SPACE_4, SPACE_8, SPACE_12, TILE, Theme,
    },
};
use crate::{
    format::{amount, short_path},
    items::{Filter, Group, Item, Kind, Sort, counted},
    store::{Room, Sizes},
};

/// One line of the list; projects and items by their place in `MainView::groups`.
#[derive(Debug, Clone)]
pub enum Line {
    /// Says that GitHub can be asked about merged pull requests.
    Hint,
    Heading {
        group: usize,
        key: String,
        /// Its rows are not in the list.
        folded: bool,
    },
    Row {
        group: usize,
        item: usize,
        id: String,
    },
    /// What was just cleaned up, while the list closes over it.
    Gone(Gone),
    /// More is on its way.
    More,
    /// Room under the last card, so that nothing floats over it for good.
    Room {
        selecting: bool,
    },
}

#[derive(Debug, Clone)]
pub enum Gone {
    Heading(String),
    Row(Box<Item>),
}

impl Line {
    /// The same line may be somewhere else after a scan.
    pub(super) fn key(&self) -> (u8, &str) {
        match self {
            Self::Hint => (0, ""),
            Self::Heading { key, .. } => (1, key),
            Self::Row { id, .. } => (2, id),
            Self::Gone(Gone::Heading(name)) => (3, name),
            Self::Gone(Gone::Row(item)) => (4, &item.id),
            Self::Room { .. } => (5, ""),
            Self::More => (6, ""),
        }
    }

    /// Before it is drawn, most likely.
    fn height(&self, theme: &Theme) -> Pixels {
        match self {
            Self::Hint => px(28.),
            Self::Heading { .. } | Self::Gone(Gone::Heading(_)) => HEADING_HEIGHT,
            Self::Row { .. } | Self::Gone(Gone::Row(_)) => row::height(theme),
            Self::More => px(40.),
            Self::Room { selecting: false } => SPACE_8,
            Self::Room { selecting: true } => UNDER_BAR,
        }
    }

    pub(super) fn id(&self) -> Option<&String> {
        if let Self::Row { id, .. } = self { Some(id) } else { None }
    }

    /// What the arrow keys stop at: rows, and projects that hide theirs.
    fn stop(&self) -> Option<&String> {
        match self {
            Self::Heading { key, folded: true, .. } => Some(key),
            _ => self.id(),
        }
    }

    fn in_card(&self) -> bool {
        matches!(self, Self::Row { .. } | Self::Gone(Gone::Row(_)))
    }
}

pub(super) const HEADING_HEIGHT: Pixels = px(44.);
/// Under a card, where its shadow falls.
const UNDER_CARD: Pixels = SPACE_8;

/// What the bar with the selected things covers, and some room above it.
const UNDER_BAR: Pixels = px(76.);

/// The list closes over what was cleaned up.
const CLOSE_UP: Duration = Duration::from_millis(300);

/// The arrow of a project turns.
const TURN: Duration = Duration::from_millis(160);

const STILL_LOOKING: &str = "Still looking…";

/// How long the rows to come take to fade and come back.
const BREATH: Duration = Duration::from_millis(1600);

/// Rows that are gone, while they go.
pub struct Leaving {
    start: Instant,
    /// What was before each of them, and what they were.
    gone: Vec<(Option<(u8, String)>, Gone)>,
}

/// In place of the list before there is anything in it: projects and rows
/// without words.
pub(super) fn to_come(theme: &Theme, cx: &App) -> impl IntoElement + use<> {
    let theme = *theme;
    let ghost = theme.ink_soft.opacity(0.18);
    let bar = |width: f32, height: f32| {
        div().flex_none().w(px(width)).h(px(height)).rounded(px(height / 2.)).bg(ghost)
    };
    let row = |(name, reason): (f32, f32)| {
        div()
            .flex()
            .items_center()
            .gap(SPACE_12)
            .h(row::height(&theme))
            .px(theme.size.row_pad())
            .child(div().flex_none().size(TILE).rounded(RADIUS).bg(ghost))
            .child(
                div().flex().flex_col().gap(SPACE_8).child(bar(name, 10.)).child(bar(reason, 8.)),
            )
    };
    let project = |name: f32, rows: &[(f32, f32)]| {
        div()
            .child(
                div()
                    .flex()
                    .items_center()
                    .h(HEADING_HEIGHT)
                    .px(theme.size.edge())
                    .child(bar(name, 12.)),
            )
            .child(
                div().px(theme.size.gutter).pb(UNDER_CARD).child(
                    div()
                        .p(CARD_INSET)
                        .rounded(RADIUS_CARD)
                        .bg(theme.card)
                        .shadow(theme.soft_shadow())
                        .children(rows.iter().copied().map(row)),
                ),
            )
    };
    let rows = div()
        .child(project(120., &[(190., 260.), (140., 210.), (220., 180.)]))
        .child(project(90., &[(160., 230.), (200., 170.)]))
        .child(project(140., &[(150., 240.), (180., 200.)]));
    let place = div().id("to-come").debug_selector(|| "to-come".into()).size_full();
    let place = place.overflow_hidden();
    if cx.reduce_motion() {
        return place.child(rows).into_any_element();
    }
    let breath = Animation::new(BREATH).repeat().with_max_fps(30.);
    let rows = rows.with_animation("breath", breath, |rows, t| {
        rows.opacity(0.75 + 0.25 * (t * std::f32::consts::TAU).cos())
    });
    place.child(rows).into_any_element()
}

impl MainView {
    /// Brings the lines up to date. What is at the top of the window stays there.
    pub(super) fn update_lines(&mut self, theme: &Theme, cx: &mut Context<Self>) {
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
            let folded = store.is_folded(group);
            lines.push(Line::Heading { group: at, key: group.key(), folded });
            if folded {
                continue;
            }
            lines.extend(group.items.iter().enumerate().map(|(item, it)| Line::Row {
                group: at,
                item,
                id: it.id.clone(),
            }));
        }
        if !lines.is_empty() {
            if store.filling {
                lines.push(Line::More);
            }
            lines.push(Line::Room { selecting: !store.selected.is_empty() });
        }

        for (before, gone) in self.leaving.iter().flat_map(|leaving| &leaving.gone) {
            let at = match before {
                None => Some(0),
                Some((sort, key)) => {
                    lines.iter().position(|line| line.key() == (*sort, key)).map(|at| at + 1)
                }
            };
            if let Some(at) = at {
                lines.insert(at, Line::Gone(gone.clone()));
            }
        }

        let shown_for = (store.filter, store.narrow.clone(), store.query.clone());
        if shown_for == self.shown_for {
            let top = self.list.state.logical_scroll_top();
            let stays = self.find_again(top, &lines);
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
            let new = lines[same..lines.len() - after].iter().map(|line| line.height(theme));
            self.list.splice(same, self.lines.len() - after - same, new.collect());
            if let Some(stays) = stays {
                self.list.state.scroll_to(stays);
            }
            // Any line may have changed its height.
            self.list.state.remeasure();
        } else {
            // A new filter or search starts at the top, not somewhere in the middle.
            self.list.reset(lines.iter().map(|line| line.height(theme)).collect());
            self.shown_for = shown_for;
        }
        self.lines = lines;

        let mut stops = self.lines.iter().filter_map(Line::stop);
        if self.chosen.as_ref().is_none_or(|chosen| !stops.any(|stop| stop == chosen)) {
            self.chosen = self.lines.iter().find_map(Line::stop).cloned();
        }
    }

    /// Where the line at the top of the list is among the new ones. If it is
    /// gone, the next one that is still there.
    fn find_again(&self, top: ListOffset, lines: &[Line]) -> Option<ListOffset> {
        if top.item_ix == 0 {
            // At the very top, new things may push the rest down.
            return None;
        }
        self.lines.iter().enumerate().skip(top.item_ix).find_map(|(at, old)| {
            let item_ix = lines.iter().position(|new| new.key() == old.key())?;
            let offset_in_item = if at == top.item_ix { top.offset_in_item } else { px(0.) };
            Some(ListOffset { item_ix, offset_in_item })
        })
    }

    /// Before the lines change after a scan: notes what is going, so that it
    /// can be seen to go.
    pub(super) fn note_leaving(&mut self, cx: &mut Context<Self>) {
        let store = self.store.read(cx);
        // A process whose start is read a little differently is still the same one.
        fn stem(item: &Item) -> &str {
            match item.kind {
                Kind::Process { .. } => item.id.rsplit_once(':').map_or(&item.id, |(stem, _)| stem),
                _ => &item.id,
            }
        }
        let left: HashSet<&str> =
            store.groups.iter().flatten().flat_map(|group| &group.items).map(stem).collect();
        let stays = |item: &Item| left.contains(stem(item));
        let mut before: Option<(u8, String)> = None;
        let mut gone = Vec::new();
        for line in &self.lines {
            let going = match line {
                Line::Heading { group, .. } => self
                    .groups
                    .get(*group)
                    .filter(|group| !group.items.iter().any(stays))
                    .map(|group| Gone::Heading(visible(&group.name))),
                Line::Row { group, item, .. } => {
                    let item = self.item(*group, *item).filter(|item| !stays(item));
                    item.map(|item| Gone::Row(Box::new(item.clone())))
                }
                _ => None,
            };
            let last = match going {
                Some(going) => {
                    gone.push((before.take(), going.clone()));
                    Line::Gone(going)
                }
                None => line.clone(),
            };
            let (sort, key) = last.key();
            before = Some((sort, key.to_owned()));
        }
        // Few enough to follow with the eye.
        let some = (1..=60).contains(&gone.len()) && !cx.reduce_motion();
        let start = cx.background_executor().now();
        self.leaving = some.then_some(Leaving { start, gone });
    }

    /// Once the list has closed over what is gone, forgets it.
    pub(super) fn finish_leaving(
        &mut self,
        theme: &Theme,
        window: &Window,
        cx: &mut Context<Self>,
    ) {
        if self.leaving.is_some() && self.closed_up(window, cx) >= 1. {
            self.leaving = None;
            self.update_lines(theme, cx);
        }
    }

    fn closed_up(&self, window: &Window, cx: &Context<Self>) -> f32 {
        let start = self.leaving.as_ref().map(|leaving| leaving.start);
        progress(start, CLOSE_UP, window, cx)
    }

    pub(super) fn item(&self, group: usize, item: usize) -> Option<&Item> {
        self.groups.get(group)?.items.get(item)
    }

    pub(super) fn list(
        &mut self,
        theme: &Theme,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        // The list cannot be asked while it draws its lines.
        self.top_line = self.list.state.logical_scroll_top().item_ix;
        let sticky = self.sticky_heading(theme, cx);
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
            // What goes on below fades out instead of being cut off.
            .child(fade(theme.ground, false).absolute().bottom_0().left_0().right_0().h(px(18.)))
            .child(scrollbar(Scroll::List(self.list.clone()), grab, theme))
    }

    fn line(&mut self, at: usize, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let theme = Theme::of(window, cx);
        match self.lines.get(at).cloned() {
            Some(Line::Hint) => self.hint(&theme, cx).into_any_element(),
            Some(Line::Heading { group, key, folded }) => {
                let since = self.turning.as_ref().filter(|(it, _)| *it == key).map(|(_, at)| *at);
                let along = ease_out(progress(since, TURN, window, cx));
                let turned = if folded { along } else { 1. - along };
                self.heading(group, ("project", at), Some(turned), &theme, cx)
            }
            Some(Line::Row { group, item, .. }) => {
                let above = self.lines.iter().take(at).skip(self.top_line);
                let place = above.filter(|line| line.id().is_some()).count();
                let joined = self.joined(at, cx);
                let row = self.row(group, item, place, joined, &theme, window, cx);
                self.in_card(at, row, &theme).into_any_element()
            }
            Some(Line::Gone(gone)) => {
                let along = self.closed_up(window, cx);
                let (row, height) = match &gone {
                    Gone::Heading(name) => {
                        let name = div()
                            .px(theme.size.edge())
                            .pt(SPACE_12)
                            .font_weight(FontWeight::BOLD)
                            .text_size(SIZE_PROJECT)
                            .child(name.clone());
                        (name.into_any_element(), HEADING_HEIGHT)
                    }
                    Gone::Row(item) => {
                        let now = self.store.read(cx).listed_at();
                        let row = row::leaving(item, now, &theme)
                            .relative()
                            .left(px(28.) * ease_out(along))
                            .into_any_element();
                        let mut height = row::height(&theme);
                        let (first, last) = self.ends_card(at);
                        height += if first { CARD_INSET } else { px(0.) };
                        height += if last { CARD_INSET + UNDER_CARD } else { px(0.) };
                        (row, height)
                    }
                };
                let fading = div().opacity((1. - along * 1.6).max(0.)).child(row);
                let inside = match gone {
                    Gone::Heading(_) => fading.into_any_element(),
                    Gone::Row(_) => {
                        self.in_card(at, fading.into_any_element(), &theme).into_any_element()
                    }
                };
                // First it fades, then the others close the gap.
                let closing = ((along - 0.25) / 0.75).clamp(0., 1.);
                let left = 1. - closing * closing * (3. - 2. * closing);
                div().h(height * left).overflow_hidden().child(inside).into_any_element()
            }
            Some(line @ Line::More) => div()
                .id("more")
                .role(Role::Status)
                .aria_label(STILL_LOOKING)
                .flex()
                .items_center()
                .gap(SPACE_8)
                .h(line.height(&theme))
                .px(theme.size.edge())
                .text_color(theme.ink_soft)
                .child(busy_icon(theme.ink_soft, cx))
                .child(STILL_LOOKING)
                .into_any_element(),
            Some(line @ Line::Room { .. }) => div().h(line.height(&theme)).into_any_element(),
            None => div().into_any_element(),
        }
    }

    /// Whether a row is the first and the last one of its card.
    fn ends_card(&self, at: usize) -> (bool, bool) {
        let in_card = |line: Option<&Line>| line.is_some_and(Line::in_card);
        let above = at.checked_sub(1).and_then(|above| self.lines.get(above));
        (!in_card(above), !in_card(self.lines.get(at + 1)))
    }

    /// Whether the rows around this one are selected as well.
    fn joined(&self, at: usize, cx: &Context<Self>) -> Joined {
        let store = self.store.read(cx);
        let id = |at: Option<usize>| at.and_then(|at| self.lines.get(at)).and_then(Line::id);
        let selected = |id: Option<&String>| id.is_some_and(|id| store.selected.contains(id));
        let (above, below) = (id(at.checked_sub(1)), id(Some(at + 1)));
        Joined {
            // Not across the details of the one above.
            above: selected(above) && !above.is_some_and(|id| store.open.contains(id)),
            below: selected(below),
        }
    }

    /// A row on its piece of the card. The piece is cut out of a longer card,
    /// so the round corners and the shadow only show at both ends.
    fn in_card(&self, at: usize, row: AnyElement, theme: &Theme) -> impl IntoElement + use<> {
        let (first, last) = self.ends_card(at);
        let beyond = px(-40.);
        div()
            .relative()
            .w_full()
            .overflow_hidden()
            .px(theme.size.gutter)
            .when(last, |line| line.pb(UNDER_CARD))
            .child(
                div()
                    .absolute()
                    .left(theme.size.gutter)
                    .right(theme.size.gutter)
                    .top(if first { px(0.) } else { beyond })
                    .bottom(if last { UNDER_CARD } else { beyond })
                    .rounded(RADIUS_CARD)
                    .bg(theme.card)
                    .shadow(theme.soft_shadow()),
            )
            .child(
                div()
                    .relative()
                    .px(CARD_INSET)
                    .when(first, |rows| rows.pt(CARD_INSET))
                    .when(last, |rows| rows.pb(CARD_INSET))
                    .child(row),
            )
    }

    fn hint(&self, theme: &Theme, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        div()
            .flex()
            .flex_wrap()
            .gap_x(SPACE_8)
            .px(theme.size.edge())
            .pt(SPACE_8)
            .text_size(SIZE_SMALL)
            .text_color(theme.ink_soft)
            .child("Some of these may be merged already.")
            .child(
                link("github-hint", "Check GitHub for merged pull requests", theme, theme.ground)
                    .on_click(
                        cx.listener(|this, _, window, cx| this.open_github_setting(window, cx)),
                    ),
            )
    }

    /// The heading of the project at the top of the list stays there while
    /// its rows go by, until the next heading pushes it out.
    fn sticky_heading(
        &mut self,
        theme: &Theme,
        cx: &mut Context<Self>,
    ) -> Option<impl IntoElement + use<>> {
        let top = self.list.state.logical_scroll_top();
        let heading_at = |line: &Line| matches!(line, Line::Heading { .. });
        let at = self.lines.get(..=top.item_ix)?.iter().rposition(heading_at)?;
        if at == top.item_ix && top.offset_in_item <= px(0.) {
            return None;
        }
        let Some(Line::Heading { group, .. }) = self.lines.get(at) else { return None };
        let group = *group;
        let next = self.lines.iter().skip(at + 1).position(heading_at).map(|after| at + 1 + after);
        let view = self.list.state.viewport_bounds();
        let pushed = next
            .and_then(|next| self.list.state.bounds_for_item(next))
            .map_or(px(0.), |bounds| (bounds.top() - view.top() - HEADING_HEIGHT).min(px(0.)));
        Some(
            div()
                .id("sticky")
                .occlude()
                .absolute()
                .left_0()
                .right_0()
                .top(pushed)
                .bg(theme.ground)
                .child(self.heading(group, ("sticky", at), None, theme, cx))
                .child(
                    fade(theme.ground, true)
                        .absolute()
                        .top(HEADING_HEIGHT)
                        .left_0()
                        .right_0()
                        .h(px(14.)),
                ),
        )
    }

    /// `turned` says how far the arrow has gone from open to folded. The copy at
    /// the top has none: it is always open, and only seen, not spoken.
    fn heading(
        &mut self,
        at: usize,
        id: (&'static str, usize),
        turned: Option<f32>,
        theme: &Theme,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let Some(group) = self.groups.get(at).cloned() else { return div().into_any_element() };
        let store = self.store.read(cx);
        let (folds, folded) = (store.folds(), store.is_folded(&group));
        let selected = group.items.iter().filter(|item| store.selected.contains(&item.id)).count();
        let done = done_in(&group, &store.sizes);
        let name = visible(&group.name);
        let mut label = format!("{name}, {}", contents(&group));
        if folded {
            for more in done.iter().cloned().chain((selected > 0).then(|| chosen(selected))) {
                label.push_str(&format!(", {more}"));
            }
        }

        let (chip, ink) = (theme.chip, theme.ink);
        let title = div()
            .id("title")
            .flex()
            .items_baseline()
            .gap(SPACE_8)
            .min_w_0()
            .px(SPACE_8)
            .rounded(RADIUS_SMALL)
            .when(folds, |title| {
                let arrow = icon(Icon::Down, theme.ink_soft).with_transformation(
                    Transformation::rotate(radians(-FRAC_PI_2 * turned.unwrap_or_default())),
                );
                title
                    .debug_selector(move || format!("fold-{at}"))
                    .cursor_pointer()
                    .hover(move |style| style.bg(chip).text_color(ink))
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.fold(at, !folded, window, cx);
                    }))
                    // On the line of the name.
                    .child(div().flex_none().mr(-SPACE_4).relative().bottom(px(4.)).child(arrow))
            })
            .when(folds && turned.is_some(), |title| {
                title.role(Role::Button).aria_label(label.clone()).aria_expanded(!folded)
            })
            .child(
                div()
                    .min_w_0()
                    .font_weight(FontWeight::BOLD)
                    .text_size(SIZE_PROJECT)
                    .truncate()
                    .child(name.clone()),
            )
            // The path gives way before the name does.
            .children(group.path.as_ref().map(|path| {
                div()
                    .min_w_0()
                    .flex_shrink(1000.)
                    .text_size(SIZE_BODY)
                    .text_color(theme.ink_soft)
                    .truncate()
                    .child(visible(&short_path(path)))
            }));
        let heading = div()
            .id(id)
            .when(turned.is_some(), |heading| {
                heading.role(Role::Heading).aria_level(2).aria_label(label)
            })
            .flex()
            .items_baseline()
            .gap(SPACE_8)
            .w_full()
            .h(HEADING_HEIGHT)
            .pt(SPACE_12)
            // The name has room around it for the mouse.
            .pl(theme.size.edge() - SPACE_8)
            .pr(theme.size.edge())
            .whitespace_nowrap()
            .line_height(LINE_PROJECT);
        if !folded {
            let words = if selected == group.items.len() { "Select none" } else { "Select all" };
            let select = quiet(("select-all", at), words, theme)
                .aria_label(format!("{words} in {name}"))
                .on_click(cx.listener(move |this, _, _, cx| {
                    if !this.sheet_open(cx) {
                        this.tick_shown(Some(at), cx);
                    }
                }));
            return heading
                .child(title)
                .child(div().flex_none().ml_auto().pl(SPACE_8).text_size(SIZE_SMALL).child(select))
                .into_any_element();
        }

        let key = group.key();
        let focus = self
            .handle(SharedString::from(key.clone()), cx)
            .tab_stop(self.chosen.as_ref() == Some(&key));
        let step = |step: Step| {
            let key = key.clone();
            move |this: &mut Self, window: &mut Window, cx: &mut Context<Self>| {
                this.step_from(&key, step, window, cx)
            }
        };
        let (up, down, first, last) =
            (step(Step::Up), step(Step::Down), step(Step::First), step(Step::Last));
        let pill = |[ground, ink]: [Hsla; 2], words: String| {
            div()
                .flex_none()
                .px(SPACE_8)
                .line_height(px(22.))
                .rounded_full()
                .bg(ground)
                .text_color(ink)
                .font_weight(FontWeight::MEDIUM)
                .child(words)
        };
        let inside = div()
            .flex()
            .flex_none()
            .items_baseline()
            .gap(SPACE_8)
            .ml_auto()
            .text_size(SIZE_SMALL)
            .when(!theme.size.narrow() || (done.is_none() && selected == 0), |inside| {
                inside.child(div().text_color(theme.ink_soft).child(contents(&group)))
            })
            .children(done.map(|words| pill(theme.pill_done, words)))
            .when(selected > 0, |inside| {
                inside.child(pill([theme.ink, theme.ground], chosen(selected)))
            });
        heading
            .on_action(cx.listener(move |this, _: &Up, window, cx| up(this, window, cx)))
            .on_action(cx.listener(move |this, _: &Down, window, cx| down(this, window, cx)))
            .on_action(cx.listener(move |this, _: &First, window, cx| first(this, window, cx)))
            .on_action(cx.listener(move |this, _: &Last, window, cx| last(this, window, cx)))
            .on_action(
                cx.listener(move |this, _: &Right, window, cx| this.fold(at, false, window, cx)),
            )
            .child(
                title
                    .track_focus(&focus)
                    .focus_visible(ring(theme, theme.ground))
                    .flex_1()
                    .child(inside),
            )
            .into_any_element()
    }

    /// Folds a project or unfolds it, and takes the keyboard along.
    pub(super) fn fold(
        &mut self,
        at: usize,
        fold: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(group) = self.groups.get(at).filter(|_| !self.sheet_open(cx)).cloned() else {
            return;
        };
        if !self.store.read(cx).folds() {
            return;
        }
        let key = group.key();
        self.turning = Some((key.clone(), cx.background_executor().now()));
        self.store.update(cx, |store, cx| store.fold(key.clone(), fold, cx));
        self.update_lines(&Theme::of(window, cx), cx);
        let to = if fold { Some(&key) } else { group.items.first().map(|item| &item.id) };
        if let Some(to) = to {
            self.focus_row(to, window, cx);
        }
    }

    /// The project at the top of the window stays there.
    pub(super) fn fold_all(&mut self, fold: bool, window: &mut Window, cx: &mut Context<Self>) {
        if self.sheet_open(cx) {
            return;
        }
        let top = self.list.state.logical_scroll_top().item_ix;
        let project = self.lines.iter().take(top + 1).rev().find_map(|line| match line {
            Line::Heading { key, .. } if top > 0 => Some(key.clone()),
            _ => None,
        });
        self.turning = None;
        self.store.update(cx, |store, cx| store.fold_all(fold, cx));
        self.update_lines(&Theme::of(window, cx), cx);
        let line = project.and_then(|project| {
            self.lines.iter().position(|line| line.key() == (1, project.as_str()))
        });
        if let Some(item_ix) = line {
            self.list.state.scroll_to(ListOffset { item_ix, offset_in_item: px(0.) });
        }
    }

    /// How much of the list the bar at the bottom covers.
    fn floating(&self, cx: &Context<Self>) -> Pixels {
        if self.store.read(cx).selected.is_empty() { px(0.) } else { UNDER_BAR }
    }

    /// Which line an item or a folded project is on.
    fn place(&self, id: &str) -> Option<usize> {
        self.lines.iter().position(|line| line.stop().is_some_and(|other| other == id))
    }

    /// Moves the keyboard to a row or a folded project and makes sure it can be seen.
    pub(super) fn focus_row(&mut self, id: &str, window: &mut Window, cx: &mut Context<Self>) {
        let Some(at) = self.place(id) else { return };
        self.chosen = Some(id.to_owned());
        let handle = self.handle(SharedString::from(id.to_owned()), cx);
        window.focus(&handle, cx);

        let first = !self.lines.iter().take(at).any(|line| line.stop().is_some());
        // Not under the heading that stays at the top.
        let over = self.floating(cx);
        self.list.show(at, if first { Pixels::MAX } else { HEADING_HEIGHT }, over);
        cx.notify();
    }

    /// Once the details have unfolded, scrolls them into view.
    pub(super) fn show_opened(&self, id: String, window: &mut Window, cx: &mut Context<Self>) {
        let wait = if cx.reduce_motion() { Duration::ZERO } else { row::UNFOLD };
        cx.spawn_in(window, async move |this, cx| {
            cx.background_executor().timer(wait + Duration::from_millis(30)).await;
            // The window may have closed.
            let _ = this.update(cx, |this, cx| {
                if let Some(at) = this.place(&id).filter(|_| this.store.read(cx).open.contains(&id))
                {
                    this.list.show(at, HEADING_HEIGHT, this.floating(cx));
                    cx.notify();
                }
            });
        })
        .detach();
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

    /// One further up or down, or to the first or last one.
    pub(super) fn step_from(
        &mut self,
        from: &str,
        step: Step,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(at) = self.place(from) else { return };
        let to = match step {
            Step::Up => self.lines[..at].iter().rev().find_map(Line::stop),
            Step::Down => self.lines[at + 1..].iter().find_map(Line::stop),
            Step::First => self.lines.iter().find_map(Line::stop),
            Step::Last => self.lines.iter().rev().find_map(Line::stop),
        };
        if let Some(id) = to.cloned() {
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

/// From the colour of the ground to nothing, or the other way around.
fn fade(ground: Hsla, down: bool) -> gpui::Div {
    let (solid, none) = (linear_color_stop(ground, 0.), linear_color_stop(ground.opacity(0.), 1.));
    div().bg(linear_gradient(if down { 180. } else { 0. }, solid, none))
}

fn chosen(count: usize) -> String {
    format!("{count} selected")
}

/// "2 probably done, 1.2 GB", or nothing if there are none.
fn done_in(group: &Group, sizes: &Sizes) -> Option<String> {
    let mut room = Room::default();
    let mut count = 0;
    for item in group.items.iter().filter(|item| item.status == Status::ProbablyDone) {
        room.add(item, sizes);
        count += 1;
    }
    let room = room.parts(false).first().map(|(size, _)| format!(", {}", amount(*size)));
    (count > 0).then(|| format!("{count} probably done{}", room.unwrap_or_default()))
}

/// "2 worktrees, 1 process", for a folded project and who cannot see the rows.
fn contents(group: &Group) -> String {
    let count = |sort| group.items.iter().filter(|item| item.kind.sort() == sort).count();
    counted(Sort::ALL.map(|sort| (count(sort), sort))).join(", ")
}
