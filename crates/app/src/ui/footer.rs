//! One line at the bottom, and above it what could not be read.

use gpui::{Context, Role, div, prelude::*, px};

use super::{
    MainView,
    controls::{Scroll, link, scrollbar},
    text::visible,
    theme::{SIZE_LABEL, Theme},
};
use crate::{
    format::{plural, time_ago},
    store::Store,
    update::THIS,
};

impl MainView {
    pub(super) fn footer(
        &mut self,
        theme: &Theme,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let grab = self.grab("warnings");
        let store = self.store.read(cx);
        // Without a list, they are in the middle of the window.
        let listed = self.searchable(cx);
        let warnings = if listed { store.warnings.clone() } else { Vec::new() };
        let open = self.warnings_open && !warnings.is_empty();
        let gutter = theme.size.gutter;
        // There is no room for all of it.
        let narrow = theme.size.narrow();
        let when = store.scanned_at.filter(|_| warnings.is_empty() || !narrow);
        let when = when.map(|at| {
            let ago = time_ago(at, store.now);
            // The first list has no last scan.
            match (store.is_stale() && !store.filling, store.scanning) {
                (true, true) => format!("Checking, last scan {ago}"),
                (true, false) => format!("Last scan {ago}"),
                (false, true) => "Scanning".to_owned(),
                (false, false) => format!("Scanned {ago}"),
            }
        });
        div()
            .flex_none()
            .text_size(SIZE_LABEL)
            .when(open, |footer| {
                footer.child(
                    div()
                        .relative()
                        .child(
                            div()
                                .id("warnings")
                                .role(Role::List)
                                .aria_label("What could not be read")
                                .max_h(px(160.))
                                .overflow_y_scroll()
                                .track_scroll(&self.warnings_scroll)
                                .px(gutter)
                                .pt(px(4.))
                                .pb(px(4.))
                                .children(warnings.iter().enumerate().map(|(at, warning)| {
                                    let warning = visible(warning);
                                    div()
                                        .id(at)
                                        .role(Role::ListItem)
                                        .aria_label(warning.clone())
                                        .py(px(2.))
                                        .child(warning)
                                })),
                        )
                        .child(scrollbar(Scroll::Area(self.warnings_scroll.clone()), grab, theme)),
                )
            })
            .child(
                div()
                    .flex()
                    .gap(px(16.))
                    .px(gutter)
                    .pt(px(3.))
                    .pb(px(7.))
                    .text_color(theme.ink_soft)
                    .child(div().flex_1().when(warnings.is_empty() || !narrow, |place| {
                        place.child("Nothing is removed until you say so.")
                    }))
                    // For who misses a project. Without a list, there is a button for it.
                    .children(listed.then(|| {
                        link("add-a-folder", "Add a folder", theme, theme.ground).on_click(
                            cx.listener(|this, _, _, cx| {
                                if !this.sheet_open(cx) {
                                    this.store.update(cx, |store, cx| store.add_folder(cx));
                                }
                            }),
                        )
                    }))
                    .children((!warnings.is_empty()).then(|| {
                        let count = plural(warnings.len(), "thing", "things");
                        link(
                            "toggle-warnings",
                            format!("{count} could not be read"),
                            theme,
                            theme.ground,
                        )
                        .aria_expanded(open)
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.warnings_open = !this.warnings_open;
                            cx.notify();
                        }))
                    }))
                    .children(when)
                    .child(
                        link("about", THIS, theme, theme.ground)
                            .aria_label(format!("About Leftovers {THIS}"))
                            .on_click(cx.listener(|this, _, _, cx| {
                                if !this.sheet_open(cx) {
                                    this.store.update(cx, Store::show_about);
                                }
                            })),
                    ),
            )
    }
}
