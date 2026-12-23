//! The kitchen label: what to do with it, and since when.

use gpui::{Div, FontWeight, div, prelude::*, px};
use leftovers::model::Status;

use super::theme::{LABEL, RADIUS, SIZE_LABEL, SIZE_SMALL, Theme};
use crate::{
    format::{short_age, short_date},
    items::status_label,
};

pub fn status(status: Status, at: Option<i64>, now: i64, theme: &Theme) -> Div {
    let (band, ink) = match status {
        Status::ProbablyDone => (theme.done, theme.done_ink),
        Status::InUse => (theme.in_use, theme.in_use_ink),
        Status::Unknown => (theme.stock, theme.done_ink),
    };
    let line = || {
        div()
            .flex()
            .justify_between()
            .h(px(19.))
            .line_height(px(19.))
            .px(px(7.))
            .whitespace_nowrap()
    };
    let written = match at {
        Some(at) => line()
            .child(short_date(at, now))
            .child(div().font_weight(FontWeight::SEMIBOLD).child(short_age(at, now))),
        None => line().child("No date"),
    };
    div()
        .relative()
        .flex_none()
        .w(theme.size.label)
        .h(px(38.))
        .rounded(RADIUS)
        .bg(theme.stock)
        .text_color(theme.stock_ink)
        .text_size(SIZE_LABEL)
        // The edge of the paper. The band is printed over it.
        .child(div().absolute().inset_0().rounded(RADIUS).border_1().border_color(theme.stock_edge))
        .child(
            line()
                .relative()
                .rounded_t(RADIUS)
                .bg(band)
                .text_color(ink)
                .font_family(LABEL)
                .font_weight(FontWeight::BOLD)
                .text_size(SIZE_SMALL)
                .when(status == Status::Unknown, |band| {
                    band.border_1().border_color(theme.stock_edge).px(px(6.)).line_height(px(17.))
                })
                .child(status_label(status)),
        )
        .child(written)
}

/// A label with nothing on it, while the first scan runs.
pub fn empty(theme: &Theme) -> Div {
    div()
        .flex_none()
        .w(theme.size.label)
        .h(px(38.))
        .rounded(RADIUS)
        .bg(theme.stock)
        .border_1()
        .border_color(theme.stock_edge)
}
