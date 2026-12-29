//! The banner: what can go, what that gives back, and the button that shows
//! the commands.

use gpui::{
    AnimationExt, AnyElement, Context, Div, FontWeight, Role, SharedString, SpringAnimation,
    SpringConfig, Window, div, linear_color_stop, linear_gradient, point, prelude::*, px,
};

use super::{
    MainView, art,
    controls::{CHECKING, clean_up_button},
    empty::{headline, paragraph},
    shapes,
    theme::{
        CONTROL, LINE, LINE_TITLE, RADIUS_CARD, SIZE_NAME, SIZE_SMALL, SIZE_TITLE, SPACE_4,
        SPACE_12, SPACE_16, SPACE_24, Theme,
    },
};
use crate::format::plural;

/// The circles take their time.
const DRIFT: SpringConfig = SpringConfig::new(60., 14., 1.);
/// Less than this leaves too little room for the list.
const LOW: f32 = 600.;

impl MainView {
    pub(super) fn header(
        &mut self,
        theme: &Theme,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let size = theme.size;
        let banner = match self.instead_of_headline(theme, cx) {
            Some(instead) => Some(calm(theme).flex().child(instead).into_any_element()),
            None => self.banner(theme, window, cx),
        };
        div()
            .flex_none()
            .px(size.gutter)
            .pt(size.gutter)
            .children(banner.map(|banner| div().pb(size.pad).child(banner)))
    }

    fn banner(&self, theme: &Theme, window: &Window, cx: &mut Context<Self>) -> Option<AnyElement> {
        let filling = self.store.read(cx).filling;
        let Some(summary) = &self.summary else {
            let about = "Everything shows up below as soon as it is found.";
            return self.nothing_yet(cx).then(|| looking(about.into(), theme));
        };
        let size = theme.size;
        let narrow = size.narrow();
        let low = f32::from(window.viewport_size().height) < LOW;
        let count = self.store.read(cx).all_done_targets().len();
        let done = count > 0;
        if filling && !done {
            // Too early to say that nothing is.
            return Some(looking(summary.detail.join(" ").into(), theme));
        }
        let so_far = if filling { " so far" } else { "" };
        let sentence = format!("{} probably done{so_far}", summary.lead);
        let words = div()
            .flex_1()
            .min_w_0()
            .child(
                headline(sentence.into(), theme)
                    .when(!done, |text| text.text_size(SIZE_TITLE).line_height(LINE_TITLE)),
            )
            .child(
                div()
                    .id("summary")
                    .role(Role::Paragraph)
                    .aria_label(summary.detail.join(" "))
                    .mt(SPACE_4)
                    .font_weight(FontWeight::MEDIUM)
                    .children(summary.shown.iter().enumerate().take(if low { 1 } else { 2 }).map(
                        |(at, line)| {
                            // The second one is only there for who wants to know.
                            let (text, height) = if at == 0 && !narrow {
                                (SIZE_NAME, px(20.))
                            } else {
                                (SIZE_SMALL, LINE)
                            };
                            div()
                                .text_size(text)
                                .line_height(height)
                                .opacity(if at == 0 { 0.85 } else { 0.72 })
                                .child(line.clone())
                        },
                    )),
            );
        if !done {
            // Nothing to do about it, so nothing asks for attention.
            return Some(calm(theme).child(words).into_any_element());
        }

        let label = match self.store.read(cx).checking_first() {
            true => CHECKING.into(),
            false => format!("Clean up {count}…"),
        };
        let button = clean_up_button("review-all", label, theme)
            .when(narrow, |button| button.h(CONTROL).px(SPACE_16))
            .aria_description(format!(
                "Shows the commands that clean up {}",
                plural(count, "leftover", "leftovers")
            ))
            .on_click(cx.listener(|this, _, _, cx| {
                if this.sheet_open(cx) {
                    return;
                }
                this.store.update(cx, |store, cx| {
                    let targets = store.all_done_targets();
                    store.review(&targets, cx);
                });
            }));
        let over = self.over_banner && !self.sheet_open(cx);
        let light = gpui::white().opacity(0.18);
        let circles = div().absolute().inset_0().with_spring(
            "drift",
            SpringAnimation::new(DRIFT).to(if over { 1. } else { 0. }),
            move |circles, at: f32| {
                let circle = |x: f32, y: f32, radius: f32| {
                    shapes::circle(point(px(x), px(y)), px(radius), RADIUS_CARD, light)
                        .absolute()
                        .inset_0()
                };
                circles.child(circle(225. + 16. * at, -15. + 7. * at, 105.)).child(circle(
                    45. - 5. * at,
                    111. - 10. * at,
                    75.,
                ))
            },
        );
        let [from, to] = theme.hero;
        Some(
            div()
                .id("banner")
                .relative()
                .flex()
                .map(|card| {
                    if narrow {
                        card.flex_col().items_start().gap(SPACE_12).p(size.pad)
                    } else {
                        card.items_center().gap(SPACE_24).px(size.pad).py(if low {
                            SPACE_12
                        } else {
                            SPACE_16
                        })
                    }
                })
                .rounded(RADIUS_CARD)
                .bg(linear_gradient(105., linear_color_stop(from, 0.), linear_color_stop(to, 1.)))
                .text_color(theme.done_ink)
                .on_hover(cx.listener(|this, over: &bool, _, cx| {
                    this.over_banner = *over;
                    cx.notify();
                }))
                .child(circles)
                .child(words.when(narrow, |words| words.w_full()))
                .child(button)
                .into_any_element(),
        )
    }
}

/// The banner while the first list fills in.
fn looking(about: SharedString, theme: &Theme) -> AnyElement {
    let title = headline("Looking through your projects".into(), theme);
    let title = title.text_size(SIZE_TITLE).line_height(LINE_TITLE);
    let about = paragraph(about, theme).mt(SPACE_4);
    calm(theme).child(title).child(about).into_any_element()
}

/// The banner when nothing asks to be done.
fn calm(theme: &Theme) -> Div {
    art::card(theme).w_full().p(theme.size.pad)
}
