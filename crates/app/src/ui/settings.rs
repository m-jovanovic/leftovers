//! Where to look, when something is probably done, and whether to ask GitHub.

use gpui::{
    Context, Div, FontWeight, Role, SharedString, Stateful, Toggled, Window, div, prelude::*, px,
};

use super::{
    MainView,
    assets::Icon,
    controls::{Scroll, button, icon_button, link, reveal, ring, scrollbar},
    keys::{Down, Left, Right, Up},
    text::visible,
    theme::{HEADING, RADIUS, SIZE_PROJECT, SIZE_TITLE, Theme},
};
use crate::{format::hours, settings::Settings};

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

    fn save(&mut self, change: impl FnOnce(&mut Settings), cx: &mut Context<Self>) {
        self.store.update(cx, |store, cx| {
            if let Some(mut settings) = store.settings.clone() {
                change(&mut settings);
                store.save(settings, cx);
            }
        });
    }

    pub(super) fn settings_sheet(
        &mut self,
        theme: &Theme,
        cx: &mut Context<Self>,
    ) -> gpui::AnyElement {
        let store = self.store.read(cx);
        let settings = store.settings.clone();
        let error = store.settings_error.clone();
        let close = self.handle("close-settings", cx);
        let mut sections: Vec<Div> = Vec::new();
        match settings {
            None => sections.push(div().flex().child(
                // The file is read again with every scan.
                button("retry-settings", "Try again", theme, theme.shelf).on_click(cx.listener(
                    |this, _, _, cx| this.store.update(cx, |store, cx| store.load_settings(cx)),
                )),
            )),
            Some(settings) => {
                sections.push(self.folders(&settings, theme, cx));
                sections.push(self.limits(&settings, theme, cx));
                sections.push(self.github(&settings, theme, cx));
                sections.push(
                    div().text_color(theme.ink_soft).child(
                        "Changes are saved as you make them. They only affect what is listed; nothing on your disk changes.",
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
                    .gap(px(28.))
                    .px(gutter)
                    .pt(px(10.))
                    .pb(px(24.))
                    .children(error.map(|error| {
                        let error = visible(&error);
                        div()
                            .id("settings-error")
                            .role(Role::Alert)
                            .aria_label(error.clone())
                            .px(px(10.))
                            .py(px(8.))
                            .rounded(RADIUS)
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
                            .font_family(HEADING)
                            .font_weight(FontWeight::BOLD)
                            .text_size(SIZE_TITLE)
                            .line_height(px(28.))
                            .child("Settings"),
                    )
                    .child(
                        icon_button(
                            "close-settings",
                            "Close settings",
                            Icon::Close,
                            theme,
                            theme.shelf,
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
                    .child(content)
                    .child(scrollbar(Scroll::Area(self.sheet.scroll.clone()), grab, theme)),
            );
        self.sheet_over("Settings", 420., panel, true, theme, cx)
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
                    .justify_between()
                    .gap(px(16.))
                    .py(px(8.))
                    .border_t_1()
                    .border_color(theme.line)
                    .child(super::controls::code_path(&root.to_string_lossy()).min_w_0().flex_1())
                    .child(
                        link("stop-looking", "Stop looking here", theme, theme.shelf)
                            .aria_label(format!("Stop looking in {shown}"))
                            .track_focus(&focus)
                            .relative()
                            .on_click(cx.listener(move |this, _, window, cx| {
                                // The button goes away with its row, so the focus moves on first.
                                window.focus(&add, cx);
                                this.save(
                                    |settings| settings.roots.retain(|root| *root != path),
                                    cx,
                                );
                            }))
                            .child(reveal(
                                &focus,
                                Scroll::Area(self.sheet.scroll.clone()),
                                self.revealed.clone(),
                            )),
                    )
            })
            .collect();
        section("Folders to look in", theme)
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
                    .mb(px(12.))
                    .border_b_1()
                    .border_color(theme.line)
                    .children(folders)
                    .into_any_element()
            })
            .child(
                div().flex().child(
                    button("add-folder", "Add a folder", theme, theme.shelf)
                        .track_focus(&add)
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.store.update(cx, |store, cx| store.add_folder(cx));
                        }))
                        .child(reveal(
                            &add,
                            Scroll::Area(self.sheet.scroll.clone()),
                            self.revealed.clone(),
                        )),
                ),
            )
    }

    fn limits(&mut self, settings: &Settings, theme: &Theme, cx: &mut Context<Self>) -> Div {
        section("When something is probably done", theme)
            .child(self.choices(
                "A clean, pushed worktree nobody has touched for",
                &[24, 72, 168, 336, 720],
                settings.worktree_idle_hours,
                |settings, hours| settings.worktree_idle_hours = hours,
                theme,
                cx,
            ))
            .child(div().h(px(16.)))
            .child(self.choices(
                "An abandoned process that has been running for",
                &[6, 24, 72, 168],
                settings.process_age_hours,
                |settings, hours| settings.process_age_hours = hours,
                theme,
                cx,
            ))
    }

    fn choices(
        &mut self,
        legend: &'static str,
        usual: &[u32],
        chosen: u32,
        set: fn(&mut Settings, u32),
        theme: &Theme,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        // The usual choices, plus whatever is stored if it is not one of them.
        let mut all = usual.to_vec();
        all.push(chosen);
        all.sort_unstable();
        all.dedup();
        let at = all.iter().position(|hours| *hours == chosen).unwrap_or(0);
        let handles: Vec<_> =
            all.iter().map(|hours| self.handle(format!("{legend}:{hours}"), cx)).collect();
        let choose = {
            let (all, handles) = (all.clone(), handles.clone());
            move |this: &mut Self, to: usize, window: &mut Window, cx: &mut Context<Self>| {
                if let (Some(hours), Some(handle)) = (all.get(to), handles.get(to)) {
                    window.focus(handle, cx);
                    if *hours != chosen {
                        this.save(|settings| set(settings, *hours), cx);
                    }
                }
            }
        };
        let (before, after) = (at.saturating_sub(1), (at + 1).min(all.len() - 1));
        let options: Vec<_> = all
            .iter()
            .zip(&handles)
            .enumerate()
            .map(|(ix, (hours_, handle))| {
                let on = *hours_ == chosen;
                let (press, choose) = (theme.press, choose.clone());
                div()
                    .id(SharedString::from(format!("{legend}:{hours_}")))
                    .role(Role::RadioButton)
                    .aria_label(hours(*hours_))
                    .aria_toggled(if on { Toggled::True } else { Toggled::False })
                    .aria_position_in_set(ix + 1)
                    .aria_size_of_set(all.len())
                    // One stop for Tab; the arrow keys choose.
                    .track_focus(&handle.clone().tab_stop(on))
                    .relative()
                    .px(px(10.))
                    .py(px(4.))
                    .border_1()
                    .border_color(theme.edge)
                    .rounded(RADIUS)
                    .map(|option| {
                        if on {
                            option
                                .border_color(theme.ink)
                                .bg(theme.ink)
                                .text_color(theme.shelf)
                                .font_weight(FontWeight::MEDIUM)
                        } else {
                            option.hover(move |style| style.bg(press))
                        }
                    })
                    .focus_visible(ring(theme, theme.shelf))
                    .on_click(cx.listener(move |this, _, window, cx| choose(this, ix, window, cx)))
                    .child(hours(*hours_))
                    .child(reveal(
                        handle,
                        Scroll::Area(self.sheet.scroll.clone()),
                        self.revealed.clone(),
                    ))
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
            .child(div().mb(px(7.)).child(legend))
            .child(div().flex().flex_wrap().gap(px(6.)).children(options))
    }

    fn github(&mut self, settings: &Settings, theme: &Theme, cx: &mut Context<Self>) -> Div {
        const LABEL: &str = "Check GitHub for merged pull requests";
        const ABOUT: &str = "Uses your own gh sign-in, every 15 minutes while Leftovers is in the tray. \
            It is the only time Leftovers uses the network.";
        let on = settings.github;
        let focus = self.handle("github", cx);
        section("GitHub", theme)
            .child(
                div()
                    .id("github")
                    .role(Role::Switch)
                    .aria_label(LABEL)
                    .aria_description(ABOUT)
                    .aria_toggled(if on { Toggled::True } else { Toggled::False })
                    .track_focus(&focus)
                    .relative()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap(px(16.))
                    .rounded(px(2.))
                    .focus_visible(ring(theme, theme.shelf))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.save(|settings| settings.github = !on, cx)
                    }))
                    .child(div().min_w_0().child(LABEL))
                    .child(
                        div()
                            .flex()
                            .flex_none()
                            .w(px(38.))
                            .h(px(22.))
                            .p(px(3.))
                            .border_1()
                            .rounded(RADIUS)
                            .map(|track| {
                                if on {
                                    track.justify_end().border_color(theme.ink).bg(theme.ink)
                                } else {
                                    track.border_color(theme.edge)
                                }
                            })
                            .child(div().size(px(14.)).rounded(px(1.5)).bg(if on {
                                theme.shelf
                            } else {
                                theme.edge
                            })),
                    )
                    .child(reveal(
                        &focus,
                        Scroll::Area(self.sheet.scroll.clone()),
                        self.revealed.clone(),
                    )),
            )
            .child(div().mt(px(6.)).pr(px(54.)).text_color(theme.ink_soft).child(ABOUT))
    }
}

fn section(title: &'static str, theme: &Theme) -> Div {
    div().child(
        div()
            .id(title)
            .role(Role::Heading)
            .aria_level(3)
            .aria_label(title)
            .mb(px(8.))
            .font_family(HEADING)
            .font_weight(FontWeight::BOLD)
            .text_size(SIZE_PROJECT)
            .line_height(px(20.))
            .text_color(theme.ink)
            .child(title),
    )
}
