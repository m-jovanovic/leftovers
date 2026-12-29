//! Between the filters and the footer: problems, then the list or what is
//! there instead of one.

use gpui::{Context, FontWeight, Role, Window, div, prelude::*};

use super::{
    MainView,
    controls::{button, notice},
    empty::first_run,
    list::to_come,
    text::visible,
    theme::{RADIUS_CARD, SPACE_8, SPACE_12, SPACE_24, Theme},
};

impl MainView {
    pub(super) fn body(
        &mut self,
        theme: &Theme,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let problems = self.problems(theme, cx);
        let content = if !self.lines.is_empty() {
            self.list(theme, cx).into_any_element()
        } else if self.nothing_yet(cx) {
            to_come(theme, cx).into_any_element()
        } else {
            self.empty_screen(theme, cx)
        };
        div()
            .flex()
            .flex_col()
            .flex_1()
            .min_h_0()
            .children(
                problems.into_iter().map(|problem| {
                    div().flex_none().px(theme.size.gutter).pb(SPACE_8).child(problem)
                }),
            )
            .child(
                div()
                    .relative()
                    .flex_1()
                    .min_h_0()
                    .child(content)
                    .children(self.selection_bar(theme, window, cx)),
            )
    }

    fn problems(&self, theme: &Theme, cx: &mut Context<Self>) -> Vec<impl IntoElement + use<>> {
        let store = self.store.read(cx);
        let mut problems = Vec::new();
        if let Some(error) = store.settings_error.as_ref().filter(|_| !self.settings_open) {
            problems.push(
                problem("settings-problem", None, error, theme).child(
                    button("dismiss-problem", "Dismiss", theme.alarm, theme, theme.alarm_ground)
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.store.update(cx, |store, cx| {
                                store.settings_error = None;
                                cx.notify();
                            });
                        })),
                ),
            );
        }
        // Without a list, the headline says it.
        if let Some(error) =
            store.scan_error.as_ref().filter(|_| store.groups.is_some() || first_run(store))
        {
            let lead = store
                .groups
                .is_some()
                .then_some("The last scan did not finish, so this list may be out of date.");
            problems.push(
                problem("scan-problem", lead, error, theme).child(
                    button(
                        "scan-problem-retry",
                        "Try again",
                        theme.alarm,
                        theme,
                        theme.alarm_ground,
                    )
                    .on_click(cx.listener(|this, _, _, cx| this.scan(cx))),
                ),
            );
        }
        problems
    }
}

fn problem(
    id: &'static str,
    lead: Option<&'static str>,
    error: &str,
    theme: &Theme,
) -> gpui::Stateful<gpui::Div> {
    let error = visible(error);
    notice([theme.alarm_ground, theme.alarm])
        .id(id)
        .role(Role::Alert)
        .aria_label([lead.unwrap_or_default(), &error].join(" ").trim().to_owned())
        .flex()
        .items_center()
        .justify_between()
        .gap(SPACE_24)
        .px(theme.size.pad)
        .py(SPACE_12)
        .rounded(RADIUS_CARD)
        .child(
            div()
                .flex_1()
                .min_w_0()
                .children(lead.map(|lead| div().font_weight(FontWeight::SEMIBOLD).child(lead)))
                .child(error),
        )
}
