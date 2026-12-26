//! Between the filters and the footer: problems, then the list or what is
//! there instead of one.

use gpui::{Context, FontWeight, Role, Window, div, prelude::*, px};

use super::{
    MainView, controls::button, empty::first_run, list::to_come, text::visible, theme::Theme,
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
        div().flex().flex_col().flex_1().min_h_0().children(problems).child(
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
                    button("dismiss-problem", "Dismiss", theme, theme.alarm_ground)
                        .border_color(theme.alarm)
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
                    button("scan-problem-retry", "Try again", theme, theme.alarm_ground)
                        .border_color(theme.alarm)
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
    div()
        .id(id)
        .role(Role::Alert)
        .aria_label([lead.unwrap_or_default(), &error].join(" ").trim().to_owned())
        .flex()
        .flex_none()
        .items_center()
        .justify_between()
        .gap(px(24.))
        .px(theme.size.gutter)
        .py(px(12.))
        .border_b_1()
        .border_color(theme.card)
        .bg(theme.alarm_ground)
        .text_color(theme.alarm)
        .child(
            div()
                .flex_1()
                .min_w_0()
                .children(lead.map(|lead| div().font_weight(FontWeight::SEMIBOLD).child(lead)))
                .child(error),
        )
}
