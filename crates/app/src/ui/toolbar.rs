//! Filters with their counts, and the search and the other tools.

use gpui::{
    Anchor, AnyElement, Context, Div, Role, Stateful, Toggled, Window, div, prelude::*, px,
};
use leftovers::model::Status;

use super::{
    MainView,
    assets::Icon,
    controls::{busy_icon, chip, icon, icon_chip, named, ring, segment, tip},
    keys::Find,
    menu::Which,
    theme::{CODE, RADIUS, SIZE_SMALL, Theme},
};
use crate::{
    format::plural,
    items::{Filter, status_label},
};

impl MainView {
    pub(super) fn toolbar(
        &mut self,
        theme: &Theme,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let size = theme.size;
        let narrow = size.narrow();
        let stacked = self.stacked(theme);
        let listed = self.searchable(cx);
        let segments = listed.then(|| self.segments(theme, cx));
        let searching = self.searching(theme, window, cx);
        let tight = searching && !stacked && !size.roomy();
        let menus = if listed { self.narrowing(tight, theme, cx) } else { Vec::new() };
        let field = self.search_field(theme, window, cx).filter(|_| searching);
        // On a narrow window the open field has a line of its own.
        let (below, field) = if narrow { (field, None) } else { (None, field) };
        let search = if searching { None } else { self.search_button(theme, cx) };

        let tools = div()
            .flex()
            .items_center()
            .justify_end()
            .min_w_0()
            .when(!stacked, |tools| tools.flex_1())
            .gap(px(if narrow { 6. } else { 8. }))
            .children(menus)
            .when(stacked, |tools| tools.child(div().flex_1()))
            .children(field.map(|field| field.flex_1().min_w(px(120.)).max_w(px(230.))))
            .children(search)
            .children(self.fold_all_button(theme, cx))
            .child(self.scan_button(theme, cx))
            .child(
                icon_chip("settings", "Settings", icon(Icon::Settings, theme.ink_soft), theme)
                    .when(narrow, |button| button.size(px(32.)))
                    .when(!self.sheet_open(cx), |button| button.tooltip(tip("Settings")))
                    .on_click(cx.listener(|this, _, window, cx| this.open_settings(window, cx))),
            );
        div()
            .flex()
            .flex_none()
            .gap(px(if stacked { 8. } else { 16. }))
            .px(size.gutter)
            .pb(px(6.))
            .when(stacked, |bar| bar.flex_col())
            .children(segments)
            .child(tools)
            .children(below)
    }

    /// Whether the filters have a line of their own. Long counts need the room.
    fn stacked(&self, theme: &Theme) -> bool {
        theme.size.stacked() || (self.counts.all >= 100 && !theme.size.roomy())
    }

    /// All, or only one status, with how many there are.
    fn segments(&self, theme: &Theme, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let narrow = theme.size.narrow();
        let chosen = self.store.read(cx).filter;
        let counts = self.counts;
        let segments = [
            (Filter::All, "All", counts.all),
            (
                Filter::Only(Status::ProbablyDone),
                status_label(Status::ProbablyDone),
                counts.probably_done,
            ),
            (Filter::Only(Status::Unknown), status_label(Status::Unknown), counts.unknown),
            (Filter::Only(Status::InUse), status_label(Status::InUse), counts.in_use),
        ]
        .map(|(filter, name, count)| {
            let on = filter == chosen;
            segment(name, format!("{name}, {}", plural(count, "item", "items")), on, theme)
                .aria_toggled(if on { Toggled::True } else { Toggled::False })
                .when(narrow, |part| part.h(px(28.)).px(px(10.)).text_size(SIZE_SMALL))
                .on_click(cx.listener(move |this, _, _, cx| {
                    let next = if on { Filter::All } else { filter };
                    this.store.update(cx, |store, cx| store.set_filter(next, cx));
                }))
                .child(name)
                .child(count.to_string())
                .gap(px(4.))
        });
        div()
            .id("filters")
            .role(Role::Group)
            .aria_label("Show")
            .flex()
            .flex_none()
            .self_start()
            .p(px(3.))
            .rounded(RADIUS)
            .bg(theme.chip)
            .shadow(theme.soft_shadow())
            .children(segments)
    }

    /// The menus. When it is `tight` beside the open search, only those that
    /// hold something back.
    fn narrowing(&mut self, tight: bool, theme: &Theme, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let narrow = theme.size.narrow();
        let stacked = self.stacked(theme);
        [Which::Sort, Which::Agent, Which::Project]
            .into_iter()
            .filter(|which| !tight || self.narrowed_to(*which, cx).1)
            .collect::<Vec<_>>()
            .into_iter()
            .map(|which| {
                let (words, on) = self.narrowed_to(which, cx);
                let corner = if stacked { Anchor::TopLeft } else { Anchor::TopRight };
                let menu = self.menu(which, corner, theme, cx);
                let open = menu.is_some();
                let ink = if on { theme.ground } else { theme.ink_soft };
                chip(("narrow", which as usize), words.clone(), on, theme)
                    .debug_selector(move || format!("narrow-{}", which as usize))
                    .aria_expanded(open)
                    // A long name does not push the others away.
                    .flex_shrink(1.)
                    .min_w(px(44.))
                    .when(open && !on, |pill| pill.bg(theme.chip_hover).text_color(theme.ink))
                    .when(narrow, |pill| {
                        pill.h(px(32.)).px(px(10.)).gap(px(3.)).text_size(SIZE_SMALL)
                    })
                    .on_click(
                        cx.listener(move |this, _, window, cx| this.open_menu(which, window, cx)),
                    )
                    .child(div().min_w_0().max_w(px(110.)).truncate().child(words))
                    .child(icon(Icon::Down, ink).mr(px(-3.)))
                    .children(menu)
                    .into_any_element()
            })
            .collect()
    }

    /// Folds every project, or unfolds them once all of them are folded.
    fn fold_all_button(
        &self,
        theme: &Theme,
        cx: &mut Context<Self>,
    ) -> Option<impl IntoElement + use<>> {
        let store = self.store.read(cx);
        if !store.folds() || self.groups.len() < 2 {
            return None;
        }
        let fold = !self.groups.iter().all(|group| store.is_folded(group));
        let (label, shape) =
            if fold { ("Collapse all", Icon::Fold) } else { ("Expand all", Icon::Unfold) };
        Some(
            icon_chip("fold-all", label, icon(shape, theme.ink_soft), theme)
                .when(theme.size.narrow(), |button| button.size(px(32.)))
                .when(!self.sheet_open(cx), |button| button.tooltip(tip(label)))
                .on_click(cx.listener(move |this, _, window, cx| this.fold_all(fold, window, cx))),
        )
    }

    fn scan_button(&self, theme: &Theme, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let scanning = self.store.read(cx).scanning;
        let (label, shape) = if scanning {
            ("Scanning", busy_icon(theme.ink_soft, cx))
        } else {
            ("Scan again", icon(Icon::Refresh, theme.ink_soft))
        };
        icon_chip("scan", label, shape, theme)
            .when(theme.size.narrow(), |button| button.size(px(32.)))
            .when(!scanning && !self.sheet_open(cx), |button| button.tooltip(tip("Scan again")))
            .on_click(cx.listener(|this, _, _, cx| this.scan(cx)))
    }

    /// Whether the search is a field right now, and not only a button.
    pub(super) fn searching(&self, theme: &Theme, window: &Window, cx: &Context<Self>) -> bool {
        let search = self.search.read(cx);
        theme.size.roomy()
            || !search.text().is_empty()
            || search.focus_handle(cx).is_focused(window)
    }

    fn searchable(&self, cx: &Context<Self>) -> bool {
        self.store.read(cx).groups.as_ref().is_some_and(|groups| !groups.is_empty())
    }

    pub(super) fn search_button(
        &self,
        theme: &Theme,
        cx: &mut Context<Self>,
    ) -> Option<impl IntoElement + use<>> {
        self.searchable(cx).then(|| {
            icon_chip("open-search", "Search", icon(Icon::Search, theme.ink_soft), theme)
                .when(theme.size.narrow(), |button| button.size(px(32.)))
                .when(!self.sheet_open(cx), |button| button.tooltip(tip("Search")))
                .on_click(cx.listener(|this, _, window, cx| this.find(&Find, window, cx)))
        })
    }

    pub(super) fn search_field(
        &self,
        theme: &Theme,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Option<Stateful<Div>> {
        if !self.searchable(cx) {
            return None;
        }
        let chosen = self.store.read(cx).filter;
        let counts = self.counts;
        let query = self.search.read(cx).text().to_owned();
        let found = match chosen {
            Filter::All => counts.all,
            Filter::Only(Status::ProbablyDone) => counts.probably_done,
            Filter::Only(Status::Unknown) => counts.unknown,
            Filter::Only(Status::InUse) => counts.in_use,
        };
        let focused = self.search.focus_handle(cx).is_focused(window);
        let field = div()
            .id("search")
            .role(Role::Search)
            .aria_label(if query.is_empty() {
                "Search".to_owned()
            } else {
                format!("Search, {} found", plural(found, "item", "items"))
            })
            .flex()
            .items_center()
            .gap(px(7.))
            .h(px(36.))
            .pl(px(12.))
            .pr(px(9.))
            .rounded(RADIUS)
            .bg(theme.chip)
            .shadow(theme.soft_shadow())
            .when(focused, |field| {
                field.shadow(vec![
                    gpui::BoxShadow::new(px(0.), px(0.), theme.ink).spread_radius(px(2.)),
                ])
            })
            .child(icon(Icon::Search, theme.ink_soft))
            .child(self.search.clone())
            .child(if query.is_empty() {
                div()
                    .w(px(18.))
                    .text_center()
                    .rounded(px(5.))
                    .bg(theme.press)
                    .font_family(CODE)
                    .text_size(px(11.))
                    .line_height(px(18.))
                    .text_color(theme.ink_soft)
                    .child("/")
                    .into_any_element()
            } else {
                named("clear-search")
                    .role(Role::Button)
                    .aria_label("Clear search")
                    .tab_index(0)
                    .rounded_full()
                    .cursor_pointer()
                    .focus_visible(ring(theme, theme.field))
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.store.update(cx, |store, cx| store.set_query(String::new(), cx));
                        window.focus(&this.search.focus_handle(cx), cx);
                    }))
                    .child(icon(Icon::Close, theme.ink_soft))
                    .into_any_element()
            });
        Some(field)
    }
}

use gpui::Focusable;
