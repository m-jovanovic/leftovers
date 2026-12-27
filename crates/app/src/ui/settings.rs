//! How it looks, where to look, when something is probably done, and whether to
//! ask GitHub.

use gpui::{
    AnyElement, Context, Div, FocusHandle, FontWeight, Role, SharedString, Stateful, Window, div,
    prelude::*, px,
};

use super::{
    MainView, art,
    assets::Icon,
    controls::{
        Scroll, icon_button, named, reveal, ring, scrollbar, section_title, soft_button, tip,
    },
    keys::{Down, Left, Right, Up},
    text::visible,
    theme::{RADIUS, Theme},
};
use crate::{appearance::Appearance, format::hours, settings::Settings};

impl MainView {
    pub(super) fn open_settings(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.sheet_open(cx) {
            return;
        }
        self.sheet.back = window.focused(cx);
        self.sheet.scroll = gpui::ScrollHandle::new();
        self.settings_open = true;
        let close = self.handle("close-settings", cx);
        window.focus(&close, cx);
        cx.notify();
    }

    /// Straight to the switch, which says what it does.
    pub(super) fn open_github_setting(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.open_settings(window, cx);
        let switch = self.handle("github", cx);
        self.revealed.take();
        window.focus(&switch, cx);
    }

    pub(super) fn close_settings(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.settings_open = false;
        self.store.update(cx, |store, cx| {
            // It was shown in the panel.
            store.settings_error = None;
            cx.notify();
        });
        let back = self.sheet.back.take().unwrap_or_else(|| self.focus.clone());
        window.focus(&back, cx);
        cx.notify();
    }

    /// Keeps a control of the open sheet in view when it gets the focus.
    pub(super) fn reveal_in_sheet(&self, focus: &FocusHandle) -> AnyElement {
        reveal(focus, Scroll::Area(self.sheet.scroll.clone()), self.revealed.clone())
    }

    fn save(&mut self, change: impl FnOnce(&mut Settings), cx: &mut Context<Self>) {
        self.store.update(cx, |store, cx| {
            if let Some(mut settings) = store.settings.clone() {
                change(&mut settings);
                store.save(settings, cx);
            }
        });
    }

    pub(super) fn settings_sheet(&mut self, theme: &Theme, cx: &mut Context<Self>) -> AnyElement {
        let store = self.store.read(cx);
        let settings = store.settings.clone();
        let error = store.settings_error.clone();
        let close = self.handle("close-settings", cx);
        let mut sections: Vec<Div> = Vec::new();
        match settings {
            None => sections.push(
                div().flex().child(
                    // The file is read again with every scan.
                    soft_button("retry-settings", "Try again", theme)
                        .on_click(cx.listener(|this, _, _, cx| this.scan(cx))),
                ),
            ),
            Some(settings) => {
                sections.push(self.appearance(&settings, theme, cx));
                sections.push(self.folders(&settings, theme, cx));
                sections.push(self.limits(&settings, theme, cx));
                sections.push(self.network(&settings, theme, cx));
                sections.push(
                    div().px(px(6.)).text_color(theme.ink_soft).child(
                        "Changes are saved as you make them. None of them removes anything.",
                    ),
                );
            }
        }

        let gutter = theme.size.gutter;
        let content = div()
            .id("settings-scroll")
            .flex_1()
            .min_h_0()
            .overflow_y_scroll()
            .track_scroll(&self.sheet.scroll)
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(20.))
                    .px(gutter)
                    .pt(px(4.))
                    .pb(px(16.))
                    .children(error.map(|error| {
                        let error = visible(&error);
                        div()
                            .id("settings-error")
                            .role(Role::Alert)
                            .aria_label(error.clone())
                            .px(px(14.))
                            .py(px(10.))
                            .rounded(px(14.))
                            .bg(theme.alarm_ground)
                            .text_color(theme.alarm)
                            .child(error)
                    }))
                    .children(sections),
            );
        let grab = self.grab("settings");
        let panel = div()
            .child(
                div()
                    .flex()
                    .flex_none()
                    .items_center()
                    .justify_between()
                    .px(gutter)
                    .pt(px(18.))
                    .pb(px(10.))
                    .child(
                        div()
                            .font_weight(FontWeight::BOLD)
                            .text_size(px(23.))
                            .line_height(px(30.))
                            .child("Settings"),
                    )
                    .child(
                        icon_button(
                            "close-settings",
                            "Close settings",
                            Icon::Close,
                            theme,
                            theme.ground,
                        )
                        .track_focus(&close)
                        .mr(px(-6.))
                        .on_click(
                            cx.listener(|this, _, window, cx| this.close_settings(window, cx)),
                        ),
                    ),
            )
            .child(
                div()
                    .relative()
                    .flex()
                    .flex_col()
                    .flex_1()
                    .min_h_0()
                    // Clear of the round corners.
                    .mb(px(10.))
                    .child(content)
                    .child(scrollbar(Scroll::Area(self.sheet.scroll.clone()), grab, theme)),
            );
        self.sheet_over("Settings", 480., panel, true, theme, cx)
    }

    fn folders(&mut self, settings: &Settings, theme: &Theme, cx: &mut Context<Self>) -> Div {
        let add = self.handle("add-folder", cx);
        let folders: Vec<_> = settings
            .roots
            .iter()
            .enumerate()
            .map(|(at, root)| {
                let shown = visible(&root.to_string_lossy());
                let focus = self.handle(format!("remove-root:{shown}"), cx);
                let (path, add) = (root.clone(), add.clone());
                div()
                    .id(("root", at))
                    .role(Role::ListItem)
                    .aria_label(shown.clone())
                    .flex()
                    .items_start()
                    .gap(px(8.))
                    .pl(px(12.))
                    .pr(px(4.))
                    .py(px(4.))
                    .rounded(RADIUS)
                    .bg(theme.ground)
                    .child(
                        super::controls::code_path(&root.to_string_lossy())
                            .py(px(5.))
                            .min_w_0()
                            .flex_1(),
                    )
                    .child(
                        icon_button(
                            "stop-looking",
                            "Stop looking here",
                            Icon::Close,
                            theme,
                            theme.ground,
                        )
                        .aria_label(format!("Stop looking in {shown}"))
                        .rounded(px(9.))
                        .track_focus(&focus)
                        .relative()
                        .tooltip(tip("Stop looking here"))
                        .on_click(cx.listener(move |this, _, window, cx| {
                            // The button goes away with its row, so the focus moves on first.
                            window.focus(&add, cx);
                            this.save(|settings| settings.roots.retain(|root| *root != path), cx);
                        }))
                        .child(self.reveal_in_sheet(&focus)),
                    )
            })
            .collect();
        section(
            "Folders to look in",
            theme,
            div()
                .child(if folders.is_empty() {
                    div()
                        .mb(px(12.))
                        .text_color(theme.ink_soft)
                        .child("None yet, so only running processes and containers are listed.")
                        .into_any_element()
                } else {
                    div()
                        .id("roots")
                        .role(Role::List)
                        .aria_label("Folders to look in")
                        .flex()
                        .flex_col()
                        .gap(px(6.))
                        .mb(px(12.))
                        .children(folders)
                        .into_any_element()
                })
                .child(
                    div().flex().child(
                        soft_button("add-folder", "Add a folder", theme)
                            .track_focus(&add)
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.store.update(cx, |store, cx| store.add_folder(cx));
                            }))
                            .child(self.reveal_in_sheet(&add)),
                    ),
                ),
        )
    }

    fn appearance(&mut self, settings: &Settings, theme: &Theme, cx: &mut Context<Self>) -> Div {
        section(
            "Appearance",
            theme,
            self.choices(
                "Light or dark",
                vec![
                    (Appearance::System, "System".into()),
                    (Appearance::Light, "Light".into()),
                    (Appearance::Dark, "Dark".into()),
                ],
                settings.appearance,
                |settings, appearance| settings.appearance = appearance,
                theme,
                cx,
            ),
        )
    }

    fn limits(&mut self, settings: &Settings, theme: &Theme, cx: &mut Context<Self>) -> Div {
        section(
            "When something is probably done",
            theme,
            div()
                .child(self.choices(
                    "A clean, pushed worktree nobody has touched for",
                    times(&[24, 72, 168, 336, 720], settings.worktree_idle_hours),
                    settings.worktree_idle_hours,
                    |settings, hours| settings.worktree_idle_hours = hours,
                    theme,
                    cx,
                ))
                .child(div().h(px(16.)))
                .child(self.choices(
                    "An abandoned process that has been running for",
                    times(&[6, 24, 72, 168], settings.process_age_hours),
                    settings.process_age_hours,
                    |settings, hours| settings.process_age_hours = hours,
                    theme,
                    cx,
                )),
        )
    }

    fn choices<T: Copy + PartialEq + 'static>(
        &mut self,
        legend: &'static str,
        all: Vec<(T, SharedString)>,
        chosen: T,
        set: fn(&mut Settings, T),
        theme: &Theme,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let at = all.iter().position(|(value, _)| *value == chosen).unwrap_or(0);
        let handles: Vec<_> =
            all.iter().map(|(_, label)| self.handle(format!("{legend}:{label}"), cx)).collect();
        let choose = {
            let (all, handles) = (all.clone(), handles.clone());
            move |this: &mut Self, to: usize, window: &mut Window, cx: &mut Context<Self>| {
                let value = all[to].0;
                window.focus(&handles[to], cx);
                if value != chosen {
                    this.save(|settings| set(settings, value), cx);
                }
            }
        };
        let (before, after) = (at.saturating_sub(1), (at + 1).min(all.len() - 1));
        let options: Vec<_> = all
            .iter()
            .zip(&handles)
            .enumerate()
            .map(|(ix, ((value, label), handle))| {
                let on = *value == chosen;
                let (press, choose) = (theme.press, choose.clone());
                named(SharedString::from(format!("{legend}:{label}")))
                    .role(Role::RadioButton)
                    .aria_label(label.clone())
                    .aria_toggled(on.into())
                    .aria_position_in_set(ix + 1)
                    .aria_size_of_set(all.len())
                    // One stop for Tab; the arrow keys choose.
                    .track_focus(&handle.clone().tab_stop(on))
                    .relative()
                    .px(px(13.))
                    .py(px(7.))
                    .rounded(RADIUS)
                    .bg(theme.ground)
                    .font_weight(FontWeight::MEDIUM)
                    .map(|option| {
                        if on {
                            option
                                .bg(theme.ink)
                                .text_color(theme.card)
                                .font_weight(FontWeight::SEMIBOLD)
                        } else {
                            option.hover(move |style| style.bg(press))
                        }
                    })
                    .focus_visible(ring(theme, theme.card))
                    .on_click(cx.listener(move |this, _, window, cx| choose(this, ix, window, cx)))
                    .child(label.clone())
                    .child(self.reveal_in_sheet(handle))
            })
            .collect();
        let step = |to: usize| {
            let choose = choose.clone();
            move |this: &mut Self, window: &mut Window, cx: &mut Context<Self>| {
                choose(this, to, window, cx)
            }
        };
        let (left, up, right, down) = (step(before), step(before), step(after), step(after));
        div()
            .id(legend)
            .role(Role::RadioGroup)
            .aria_label(legend)
            .on_action(cx.listener(move |this, _: &Left, window, cx| left(this, window, cx)))
            .on_action(cx.listener(move |this, _: &Up, window, cx| up(this, window, cx)))
            .on_action(cx.listener(move |this, _: &Right, window, cx| right(this, window, cx)))
            .on_action(cx.listener(move |this, _: &Down, window, cx| down(this, window, cx)))
            .child(div().mb(px(9.)).font_weight(FontWeight::MEDIUM).child(legend))
            .child(div().flex().flex_wrap().gap(px(6.)).children(options))
    }

    fn network(&mut self, settings: &Settings, theme: &Theme, cx: &mut Context<Self>) -> Div {
        let updates = self.switch(
            "updates",
            "Check for new versions of Leftovers",
            "Once a day, without an account. Nothing is installed until you press the button.",
            settings.updates,
            |settings, on| settings.updates = on,
            theme,
            cx,
        );
        let github = self.switch(
            "github",
            "Check for merged pull requests",
            "Uses your own gh sign-in, every 15 minutes while Leftovers is in the tray.",
            settings.github,
            |settings, on| settings.github = on,
            theme,
            cx,
        );
        let both = div().flex().flex_col().gap(px(18.)).child(updates).child(github).child(
            div()
                .text_color(theme.ink_soft)
                .child("With both off, Leftovers never uses the network."),
        );
        section("GitHub", theme, both)
    }

    #[allow(clippy::too_many_arguments)]
    fn switch(
        &mut self,
        id: &'static str,
        label: &'static str,
        about: &'static str,
        on: bool,
        set: fn(&mut Settings, bool),
        theme: &Theme,
        cx: &mut Context<Self>,
    ) -> Div {
        let [ground, knob] = art::marked(theme);
        let focus = self.handle(id, cx);
        div()
            .child(
                named(id)
                    .role(Role::Switch)
                    .aria_label(label)
                    .aria_description(about)
                    .aria_toggled(on.into())
                    .track_focus(&focus)
                    .relative()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap(px(16.))
                    .p(px(6.))
                    .m(px(-6.))
                    .rounded(RADIUS)
                    .focus_visible(ring(theme, theme.card))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.save(|settings| set(settings, !on), cx)
                    }))
                    .child(div().min_w_0().font_weight(FontWeight::SEMIBOLD).child(label))
                    .child(
                        div()
                            .flex()
                            .flex_none()
                            .w(px(46.))
                            .h(px(28.))
                            .p(px(4.))
                            .border_1()
                            .rounded_full()
                            .map(|track| {
                                if on {
                                    track.justify_end().border_color(ground).bg(ground)
                                } else {
                                    track.border_color(theme.edge).bg(theme.ground)
                                }
                            })
                            .child(div().size(px(18.)).rounded_full().bg(if on {
                                knob
                            } else {
                                theme.edge
                            })),
                    )
                    .child(self.reveal_in_sheet(&focus)),
            )
            .child(div().mt(px(8.)).pr(px(54.)).text_color(theme.ink_soft).child(about))
    }
}

/// The usual choices, plus whatever is stored if it is not one of them.
fn times(usual: &[u32], stored: u32) -> Vec<(u32, SharedString)> {
    let mut all = usual.to_vec();
    all.push(stored);
    all.sort_unstable();
    all.dedup();
    all.into_iter().map(|time| (time, hours(time).into())).collect()
}

/// A heading, and a card for what belongs to it.
fn section(title: &'static str, theme: &Theme, content: impl IntoElement) -> Div {
    div()
        .child(section_title(title).px(px(6.)).mb(px(7.)))
        .child(art::card(theme).p(px(16.)).child(content))
}
