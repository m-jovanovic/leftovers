//! Between the filters and the footer: problems, then the list or what is
//! there instead of one.

use gpui::{Context, FontWeight, Role, SharedString, div, prelude::*, px, relative};

use super::{
    MainView,
    assets::Icon,
    controls::{button, icon},
    label,
    text::visible,
    theme::{CODE, HEADING, SIZE_PROJECT, SIZE_SMALL, Theme},
};
use crate::format::short_path;

impl MainView {
    pub(super) fn body(
        &mut self,
        theme: &Theme,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let problems = self.problems(theme, cx);
        let store = self.store.read(cx);
        let content = if !self.lines.is_empty() {
            self.list(theme, cx).into_any_element()
        } else if store.groups.as_ref().is_some_and(|groups| !groups.is_empty()) {
            self.no_match(theme, cx).into_any_element()
        } else if store.groups.is_some() {
            self.nothing_found(theme, cx).into_any_element()
        } else if store.scan_error.is_none() {
            waiting(theme).into_any_element()
        } else {
            div().into_any_element()
        };
        div().flex().flex_col().flex_1().min_h_0().children(problems).child(
            div()
                .relative()
                .flex_1()
                .min_h_0()
                .child(content)
                .children(self.selection_bar(theme, cx)),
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
        let first_run = store.settings.as_ref().is_some_and(|settings| settings.roots.is_empty());
        if let Some(error) =
            store.scan_error.as_ref().filter(|_| store.groups.is_some() || first_run)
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

    fn no_match(&self, theme: &Theme, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let query = &self.store.read(cx).query;
        let words: SharedString = if query.trim().is_empty() {
            "Nothing here fits these filters.".into()
        } else {
            format!("Nothing here matches “{}”.", visible(query)).into()
        };
        div()
            .flex()
            .flex_col()
            .items_start()
            .gap(px(12.))
            .px(theme.size.gutter)
            .py(px(28.))
            .child(
                div()
                    .id("no-match")
                    .role(Role::Paragraph)
                    .aria_label(words.clone())
                    .max_w_full()
                    .child(words),
            )
            .child(button("show-everything", "Show everything", theme, theme.shelf).on_click(
                cx.listener(|this, _, _, cx| {
                    this.store.update(cx, crate::store::Store::show_everything)
                }),
            ))
    }

    fn nothing_found(&self, theme: &Theme, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let store = self.store.read(cx);
        // A folder that could not be read was not checked, so then only the problems are listed.
        let complete = store.warnings.is_empty();
        let title = if complete { "What was checked" } else { "What could not be read" };
        let checked = |name: String, code: bool, result: &'static str| {
            div()
                .flex()
                .items_center()
                .gap(px(10.))
                .child(icon(Icon::Check, theme.ink))
                .child(
                    div()
                        .min_w_0()
                        .when(code, |name| name.font_family(CODE).text_size(SIZE_SMALL))
                        .child(name),
                )
                .child(div().flex_none().ml_auto().text_color(theme.ink_soft).child(result))
        };
        let lines: Vec<(String, gpui::Div)> = if complete {
            let roots = store.settings.iter().flat_map(|settings| &settings.roots);
            roots
                .map(|root| {
                    let root = visible(&short_path(root));
                    (
                        format!("{root}, no linked worktrees"),
                        checked(root, true, "No linked worktrees"),
                    )
                })
                .chain([(
                    "Running processes, no dev servers".to_owned(),
                    checked("Running processes".into(), false, "No dev servers"),
                )])
                .collect()
        } else {
            store
                .warnings
                .iter()
                .map(|warning| visible(warning))
                .map(|text| (text.clone(), div().child(text)))
                .collect()
        };
        div()
            .id("nothing-found")
            .size_full()
            .overflow_y_scroll()
            .px(theme.size.gutter)
            .pt(px(14.))
            .pb(px(22.))
            .child(
                div()
                    .id("checked")
                    .role(Role::Heading)
                    .aria_level(2)
                    .aria_label(title)
                    .mb(px(8.))
                    .font_family(HEADING)
                    .font_weight(FontWeight::BOLD)
                    .text_size(SIZE_PROJECT)
                    .line_height(px(20.))
                    .child(title),
            )
            .child(
                div().id("checks").role(Role::List).border_b_1().border_color(theme.line).children(
                    lines.into_iter().enumerate().map(|(at, (spoken, line))| {
                        div()
                            .id(at)
                            .role(Role::ListItem)
                            .aria_label(spoken)
                            .py(px(10.))
                            .border_t_1()
                            .border_color(theme.line)
                            .child(line)
                    }),
                ),
            )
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
        .border_color(theme.shelf)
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

/// Blank labels, waiting to be written on.
fn waiting(theme: &Theme) -> impl IntoElement + use<> {
    let bar = |share| div().h(px(9.)).w(relative(share)).bg(theme.line);
    div().px(theme.size.gutter).py(px(20.)).children([0.46, 0.62, 0.38, 0.54, 0.30].map(|share| {
        div()
            .flex()
            .gap(theme.size.gap)
            .py(px(7.))
            .border_t_1()
            .border_color(theme.line)
            .child(label::empty(theme))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .flex_1()
                    .pt(px(4.))
                    .gap(px(11.))
                    .child(bar(share * 0.6))
                    .child(bar(share)),
            )
    }))
}
