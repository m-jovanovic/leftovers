//! Filters with their counts, and the search.

use gpui::{Anchor, Context, FontWeight, Role, Toggled, Window, div, prelude::*, px};
use leftovers::model::Status;

use super::{
    MainView,
    assets::Icon,
    controls::{button, icon, ring},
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
        let stacked = size.stacked();
        let review = self.review_button(theme, cx).filter(|_| stacked);
        let chosen = self.store.read(cx).filter;
        let counts = self.counts;

        let filters = [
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
            let ink = theme.ink;
            let mark = match filter {
                Filter::All => None,
                Filter::Only(Status::ProbablyDone) => Some((theme.done, theme.done)),
                Filter::Only(Status::InUse) => Some((theme.in_use_mark, theme.in_use_mark)),
                Filter::Only(Status::Unknown) => Some((theme.stock, theme.edge)),
            };
            div()
                .id(name)
                .role(Role::Button)
                .aria_label(format!("{name}, {}", plural(count, "item", "items")))
                .aria_toggled(if on { Toggled::True } else { Toggled::False })
                .tab_index(0)
                .relative()
                .flex()
                .items_center()
                .gap(px(if size.width <= px(460.) { 5. } else { 6. }))
                .h(px(36.))
                .whitespace_nowrap()
                .text_color(if on { theme.ink } else { theme.ink_soft })
                .when(size.width <= px(460.), |tab| tab.text_size(SIZE_SMALL))
                .hover(move |style| style.text_color(ink))
                .focus_visible(ring(theme, theme.steel))
                .on_click(cx.listener(move |this, _, _, cx| {
                    let next = if on { Filter::All } else { filter };
                    this.store.update(cx, |store, cx| store.set_filter(next, cx));
                }))
                .children(mark.map(|(fill, edge)| {
                    div().size(px(10.)).rounded(px(2.)).bg(fill).border_1().border_color(edge)
                }))
                .child(
                    // Room for the bold cut, so choosing a filter does not push the others along.
                    div()
                        .relative()
                        .child(div().invisible().font_weight(FontWeight::SEMIBOLD).child(name))
                        .child(
                            div()
                                .absolute()
                                .inset_0()
                                .when(on, |word| word.font_weight(FontWeight::SEMIBOLD))
                                .child(name),
                        ),
                )
                .child(div().text_color(theme.ink_soft).child(count.to_string()))
                .when(on, |tab| {
                    tab.child(
                        div().absolute().left_0().right_0().bottom_0().h(px(3.)).bg(theme.ink),
                    )
                })
        });

        let query = self.search.read(cx).text().to_owned();
        let found = match chosen {
            Filter::All => counts.all,
            Filter::Only(Status::ProbablyDone) => counts.probably_done,
            Filter::Only(Status::Unknown) => counts.unknown,
            Filter::Only(Status::InUse) => counts.in_use,
        };
        let focused = self.search.focus_handle(cx).is_focused(window);
        let search = div()
            .id("search")
            .role(Role::Search)
            .aria_label(if query.is_empty() {
                "Search".to_owned()
            } else {
                format!("Search, {} found", plural(found, "item", "items"))
            })
            .flex()
            .items_center()
            .gap(px(6.))
            .h(px(28.))
            .px(px(7.))
            .border_1()
            .border_color(if focused { theme.ink } else { theme.edge })
            .rounded(RADIUS)
            .bg(theme.field)
            .when(focused, |field| {
                field.shadow(vec![
                    gpui::BoxShadow::new(px(0.), px(0.), theme.ink).spread_radius(px(1.)),
                ])
            })
            .child(icon(Icon::Search, theme.ink_soft))
            .child(self.search.clone())
            .child(if query.is_empty() {
                div()
                    .px(px(5.))
                    .border_1()
                    .border_color(theme.line)
                    .rounded(px(2.))
                    .font_family(CODE)
                    .text_size(px(11.))
                    .line_height(px(16.))
                    .text_color(theme.ink_soft)
                    .child("/")
                    .into_any_element()
            } else {
                div()
                    .id("clear-search")
                    .role(Role::Button)
                    .aria_label("Clear search")
                    .tab_index(0)
                    .rounded(px(2.))
                    .focus_visible(ring(theme, theme.field))
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.store.update(cx, |store, cx| store.set_query(String::new(), cx));
                        window.focus(&this.search.focus_handle(cx), cx);
                    }))
                    .child(icon(Icon::Close, theme.ink_soft))
                    .into_any_element()
            });

        let narrowing = [Which::Sort, Which::Agent, Which::Project].map(|which| {
            let (words, on) = self.narrowed_to(which, cx);
            let menu = self.menu(which, Anchor::TopLeft, theme, cx);
            button(("narrow", which as usize), words, theme, theme.steel)
                .debug_selector(move || format!("narrow-{}", which as usize))
                .when(on, |button| button.border_color(theme.ink))
                .on_click(cx.listener(move |this, _, window, cx| this.open_menu(which, window, cx)))
                .child(icon(Icon::Down, theme.ink_soft))
                .children(menu)
        });

        let filters = div()
            .id("filters")
            .role(Role::Group)
            .aria_label("Show")
            .flex()
            .when(stacked, |row| row.justify_between().gap(px(8.)))
            .when(!stacked, |row| row.gap(px(22.)))
            .children(filters);

        div()
            .flex()
            .flex_none()
            .px(size.gutter)
            .bg(theme.steel)
            .border_b_1()
            .border_color(theme.line)
            .map(|bar| {
                if stacked {
                    let search = search.flex_1().min_w_0();
                    bar.flex_col()
                        .child(div().flex().gap(px(8.)).child(search).children(review))
                        .child(filters)
                } else {
                    bar.items_end()
                        .justify_between()
                        .gap(px(16.))
                        .child(filters)
                        .child(div().flex().gap(px(6.)).mb(px(8.)).children(narrowing))
                        .child(search.flex_none().w(px(220.)).mb(px(8.)))
                }
            })
    }
}

use gpui::Focusable;
