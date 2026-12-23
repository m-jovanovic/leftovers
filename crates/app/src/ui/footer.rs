//! One line at the bottom, and above it what could not be read.

use gpui::{Context, Role, div, prelude::*, px};

use super::{
    MainView,
    controls::{Scroll, link, scrollbar},
    text::visible,
    theme::{SIZE_SMALL, Theme},
};
use crate::format::plural;

impl MainView {
    pub(super) fn footer(
        &mut self,
        theme: &Theme,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let grab = self.grab("warnings");
        let store = self.store.read(cx);
        // Without a list, they are in the middle of the window.
        let warnings = if store.groups.as_ref().is_some_and(|groups| !groups.is_empty()) {
            store.warnings.clone()
        } else {
            Vec::new()
        };
        let open = self.warnings_open && !warnings.is_empty();
        let gutter = theme.size.gutter;
        div()
            .flex_none()
            .border_t_1()
            .border_color(theme.line)
            .text_size(SIZE_SMALL)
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
                                .pt(px(10.))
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
                    .justify_between()
                    .gap(px(16.))
                    .px(gutter)
                    .py(px(6.))
                    .text_color(theme.ink_soft)
                    .child("Nothing is removed until you say so.")
                    .children((!warnings.is_empty()).then(|| {
                        let count = plural(warnings.len(), "thing", "things");
                        link(
                            "toggle-warnings",
                            format!("{count} could not be read"),
                            theme,
                            theme.shelf,
                        )
                        .aria_expanded(open)
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.warnings_open = !this.warnings_open;
                            cx.notify();
                        }))
                    })),
            )
    }
}
