//! What the window shows when there is no list: before the first scan, while
//! it runs, when it finds nothing, and when nothing fits the filters.

use std::time::Duration;

use gpui::{
    Animation, AnimationExt, AnyElement, Context, Div, FontWeight, Role, SharedString, div,
    ease_out_quint, prelude::*, px,
};

use super::{
    MainView,
    art::{self, Scene},
    assets::Icon,
    controls::{icon, main_button, soft_button},
    text::visible,
    theme::{CODE, SIZE_SMALL, Theme},
};
use crate::{
    format::{plural, short_path},
    store::Store,
};

const FIRST_RUN: &str = "Which folder holds your projects?";
const FIRST_RUN_ABOUT: &str = "Leftovers looks through it for the worktrees, dev servers and open ports that coding agents leave behind.";

impl MainView {
    /// Takes the headline's place when the screens here say it instead.
    pub(super) fn instead_of_headline(
        &self,
        theme: &Theme,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let store = self.store.read(cx);
        if self.summary.is_none() {
            return Some(div().flex_1().into_any_element());
        }
        if !first_run(store) {
            return None;
        }
        // Something is running already, so the question stands above the list.
        let about = format!("{FIRST_RUN_ABOUT} What is running right now is already listed below.");
        let words = div()
            .flex()
            .flex_col()
            .items_start()
            .flex_1()
            .min_w_0()
            .child(headline(FIRST_RUN.into(), theme))
            .child(paragraph(about.into(), theme).mt(px(5.)).max_w(px(440.)))
            .child(self.add_first_folder(theme, cx).mt(px(12.)));
        if theme.size.narrow() {
            return Some(words.into_any_element());
        }
        const SCALE: f32 = 0.62;
        // The drawing has air around it of its own.
        let drawing = div().flex_none().ml(px(-28. * SCALE)).mr(px(-24. * SCALE)).child(fridge(
            Scene::Asking,
            SCALE,
            theme,
        ));
        Some(
            div()
                .flex()
                .flex_1()
                .min_w_0()
                .items_center()
                .gap(px(8.))
                .child(drawing)
                .child(words)
                .into_any_element(),
        )
    }

    fn add_first_folder(&self, theme: &Theme, cx: &mut Context<Self>) -> gpui::Stateful<Div> {
        main_button("add-first-folder", "Add a folder", theme).on_click(
            cx.listener(|this, _, _, cx| this.store.update(cx, |store, cx| store.add_folder(cx))),
        )
    }

    /// The whole space under the header, without a list.
    pub(super) fn empty_screen(&self, theme: &Theme, cx: &mut Context<Self>) -> AnyElement {
        let store = self.store.read(cx);
        let again = |id: &'static str, cx: &mut Context<Self>| {
            main_button(id, "Try again", theme)
                .on_click(cx.listener(|this, _, _, cx| this.scan(cx)))
        };
        if store.groups.as_ref().is_some_and(|groups| !groups.is_empty()) {
            let words: SharedString = if store.query.trim().is_empty() {
                "Nothing here fits these filters".into()
            } else {
                format!("Nothing here matches “{}”", visible(&store.query)).into()
            };
            let hidden = store.groups.iter().flatten().map(|group| group.items.len()).sum();
            let about = format!("{} hidden.", plural(hidden, "leftover is", "leftovers are"));
            let title = headline(words, theme);
            return screen(art::looked_for(theme), title, about.into(), theme)
                .child(
                    soft_button("show-everything", "Show everything", theme).mt(px(16.)).on_click(
                        cx.listener(|this, _, _, cx| this.store.update(cx, Store::show_everything)),
                    ),
                )
                .into_any_element();
        }
        if first_run(store) {
            let title = headline(FIRST_RUN.into(), theme);
            return screen(
                fridge_and_tiles(Scene::Asking, theme),
                title,
                FIRST_RUN_ABOUT.into(),
                theme,
            )
            .child(self.add_first_folder(theme, cx).mt(px(16.)))
            .into_any_element();
        }
        if store.groups.is_some() {
            let complete = store.warnings.is_empty();
            let (scene, title, about) = if complete {
                (
                    Scene::Clean,
                    "Nothing left behind",
                    "No linked worktrees, no running dev servers and no forgotten containers.",
                )
            } else {
                (
                    Scene::Ajar,
                    "Nothing found",
                    "Not everything could be read, so there may be more.",
                )
            };
            let title = headline(title.into(), theme);
            return screen(fridge(scene, 1., theme), title, about.into(), theme)
                .child(self.checked(complete, theme, cx))
                .into_any_element();
        }
        if let Some(error) = &store.scan_error {
            let title = headline("The scan did not finish".into(), theme);
            let about = visible(error).into();
            return screen(fridge(Scene::Unplugged, 1., theme), title, about, theme)
                .child(again("scan-first", cx).mt(px(16.)))
                .into_any_element();
        }
        screen(
            fridge_and_tiles(Scene::Peeking, theme),
            headline("Looking through your projects".into(), theme),
            "This takes a few seconds the first time.".into(),
            theme,
        )
        .into_any_element()
    }

    /// What was looked at, or what could not be.
    fn checked(&self, complete: bool, theme: &Theme, cx: &mut Context<Self>) -> Div {
        let store = self.store.read(cx);
        // A folder that could not be read was not checked, so then only the problems are listed.
        let title = if complete { "What was checked" } else { "What could not be read" };
        let row = |name: String, code: bool, result: &'static str| {
            div()
                .flex()
                .items_center()
                .gap(px(10.))
                .child(icon(Icon::Check, theme.worktree[1]))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .when(code, |name| name.font_family(CODE).text_size(SIZE_SMALL))
                        .child(name),
                )
                .child(div().flex_none().text_color(theme.ink_soft).child(result))
        };
        let lines: Vec<(String, Div)> = if complete {
            let roots = store.settings.iter().flat_map(|settings| &settings.roots);
            roots
                .map(|root| {
                    let root = visible(&short_path(root));
                    let spoken = format!("{root}, no linked worktrees");
                    (spoken, row(root, true, "No linked worktrees"))
                })
                .chain([(
                    "Running processes, no dev servers".to_owned(),
                    row("Running processes".into(), false, "No dev servers"),
                )])
                .collect()
        } else {
            let warnings = store.warnings.iter().map(|warning| visible(warning));
            warnings.map(|text| (text.clone(), div().child(text))).collect()
        };
        art::card(theme)
            .w_full()
            .max_w(px(460.))
            .text_left()
            .mt(px(20.))
            .px(px(18.))
            .pt(px(14.))
            .pb(px(8.))
            .child(
                div()
                    .id("checked")
                    .role(Role::Heading)
                    .aria_level(2)
                    .aria_label(title)
                    .pb(px(6.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(title),
            )
            .child(div().id("checks").role(Role::List).children(lines.into_iter().enumerate().map(
                |(at, (spoken, line))| {
                    div()
                        .id(at)
                        .role(Role::ListItem)
                        .aria_label(spoken)
                        .py(px(8.))
                        .border_t_1()
                        .border_color(theme.line)
                        .child(line)
                },
            )))
    }
}

fn first_run(store: &Store) -> bool {
    store.settings.as_ref().is_some_and(|settings| settings.roots.is_empty())
}

/// The fridge, doing what the scene says. Still when less motion was asked for.
fn fridge(scene: Scene, scale: f32, theme: &Theme) -> AnyElement {
    let theme = *theme;
    let draw = move |t: f32| art::fridge(scene, t, scale, &theme);
    let animation = match scene {
        // The door swings open once, the light goes on, and it stays like that.
        Scene::Clean => Animation::new(Duration::from_millis(1100)).with_easing(ease_out_quint()),
        // It starts half open, which is also how it stays without motion.
        Scene::Peeking => Animation::new(Duration::from_millis(3200))
            .repeat()
            .with_easing(|t| (t + 0.5) % 1.)
            .with_max_fps(30.),
        Scene::Asking | Scene::Ajar | Scene::Unplugged => return draw(1.).into_any_element(),
    };
    div()
        .w(px(art::FRIDGE.0 * scale))
        .h(px(art::FRIDGE.1 * scale))
        .with_animation("door", animation, move |place, t| place.child(draw(t)))
        .into_any_element()
}

/// With what it looks for around it: the four types.
fn fridge_and_tiles(scene: Scene, theme: &Theme) -> impl IntoElement + use<> {
    let tiles = [
        (Icon::Worktree, theme.worktree, 10., 26.),
        (Icon::Process, theme.process, -4., 104.),
        (Icon::Container, theme.container, 212., 12.),
        (Icon::Volume, theme.volume, 224., 96.),
    ];
    div().relative().child(fridge(scene, 1., theme)).children(tiles.map(
        |(shape, colors, left, top)| {
            art::tile(shape, colors).absolute().left(px(left)).top(px(top)).shadow(art::lift(theme))
        },
    ))
}

fn headline(words: SharedString, theme: &Theme) -> gpui::Stateful<Div> {
    div()
        .id("sentence")
        .role(Role::Heading)
        .aria_level(1)
        .aria_label(words.clone())
        .max_w_full()
        .font_weight(FontWeight::BOLD)
        .text_size(theme.size.headline)
        .line_height(theme.size.headline_line)
        .child(words)
}

fn paragraph(words: SharedString, theme: &Theme) -> gpui::Stateful<Div> {
    div()
        .id("summary")
        .role(Role::Paragraph)
        .aria_label(words.clone())
        .text_color(theme.ink_soft)
        .child(words)
}

/// A drawing, what is going on, and room for what to do about it.
fn screen(
    drawing: impl IntoElement,
    title: gpui::Stateful<Div>,
    about: SharedString,
    theme: &Theme,
) -> gpui::Stateful<Div> {
    div()
        .id("empty-screen")
        .size_full()
        .overflow_y_scroll()
        .flex()
        .flex_col()
        .items_center()
        .px(theme.size.gutter)
        .pb(px(24.))
        .text_center()
        // Pushes it to the middle, a bit above, and gives way when it is tight.
        .child(div().flex_1().max_h(px(90.)))
        .child(div().flex_none().child(drawing))
        .child(title.mt(px(12.)))
        .child(paragraph(about, theme).mt(px(4.)).max_w(px(460.)))
}
