//! The banner: what can go, what that gives back, and the button that shows
//! the commands.

use gpui::{
    AnimationExt, AnyElement, Context, Div, FontWeight, Role, SpringAnimation, SpringConfig,
    Window, div, linear_color_stop, linear_gradient, point, prelude::*, px,
};

use super::{
    MainView,
    controls::{CHECKING, clean_up_button},
    shapes,
    theme::{RADIUS_CARD, Theme},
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
            // Without a list, the screen itself says it.
            _ if self.summary.is_none() => None,
            Some(instead) => {
                Some(calm(theme).px(px(20.)).py(px(16.)).flex().child(instead).into_any_element())
            }
            None => self.banner(theme, window, cx),
        };
        div()
            .flex_none()
            .px(size.gutter)
            .pt(px(if size.narrow() { 12. } else { 18. }))
            .children(banner.map(|banner| div().pb(px(14.)).child(banner)))
    }

    fn banner(&self, theme: &Theme, window: &Window, cx: &mut Context<Self>) -> Option<AnyElement> {
        let summary = self.summary.as_ref()?;
        let size = theme.size;
        let narrow = size.narrow();
        let low = f32::from(window.viewport_size().height) < LOW;
        let count = self.store.read(cx).all_done_targets().len();
        let done = count > 0;
        let headline = format!("{} probably done", summary.lead);
        let words = div()
            .flex_1()
            .min_w_0()
            .child(
                div()
                    .id("sentence")
                    .role(Role::Heading)
                    .aria_level(1)
                    .aria_label(headline.clone())
                    .font_weight(FontWeight::BOLD)
                    .map(|text| {
                        if done {
                            text.text_size(size.headline).line_height(size.headline_line)
                        } else {
                            text.text_size(px(18.)).line_height(px(24.))
                        }
                    })
                    .child(headline),
            )
            .child(
                div()
                    .id("summary")
                    .role(Role::Paragraph)
                    .aria_label(summary.detail.join(" "))
                    .mt(px(3.))
                    .font_weight(FontWeight::MEDIUM)
                    .children(summary.shown.iter().enumerate().take(if low { 1 } else { 2 }).map(
                        |(at, line)| {
                            // The second one is only there for who wants to know.
                            let (text, height) =
                                if at == 0 && !narrow { (14., 20.) } else { (12.5, 18.) };
                            div()
                                .text_size(px(text))
                                .line_height(px(height))
                                .opacity(if at == 0 { 0.85 } else { 0.72 })
                                .child(line.clone())
                        },
                    )),
            );
        if !done {
            // Nothing to do about it, so nothing asks for attention.
            return Some(calm(theme).px(px(20.)).py(px(14.)).child(words).into_any_element());
        }

        let label = match self.store.read(cx).checking_first() {
            true => CHECKING.into(),
            false => format!("Clean up {count}…"),
        };
        let button = clean_up_button("review-all", label, theme)
            .debug_selector(|| "review-all".into())
            .when(narrow, |button| button.h(px(36.)).px(px(16.)).rounded(px(12.)))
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
                        card.flex_col().items_start().gap(px(10.)).p(px(16.))
                    } else {
                        card.items_center().gap(px(24.)).px(px(22.)).py(px(if low {
                            14.
                        } else {
                            18.
                        }))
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

/// The banner when nothing asks to be done.
fn calm(theme: &Theme) -> Div {
    div().w_full().rounded(RADIUS_CARD).bg(theme.card).shadow(theme.soft_shadow())
}
