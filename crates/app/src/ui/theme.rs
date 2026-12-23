//! Leftovers: design notes and tokens.
//!
//! In a professional kitchen every container in the walk-in carries a printed
//! label: a solid colour band that says what to do with it, and a write-in
//! field with the date. That label is the one idea here. Each row starts with
//! one: the word in the band, the date and age written underneath. "Unknown"
//! is a blank label, because nobody wrote on it. The same yellow band marks
//! the words "probably done" in the opening sentence, so the sentence teaches
//! the label. Everything around the labels stays cold and quiet, like steel
//! shelving: blue-grey surfaces, hairlines, no cards, no shadows on the page.
//! Archivo sets the text, and its condensed bold cut, drawn for print, sets
//! the labels. Spline Sans Mono is only for what a terminal would show: paths,
//! ports, commands.

use gpui::{Hsla, Pixels, Window, WindowAppearance, px, rgb, rgba};

/// Archivo in 400, 500 and 600, with tabular figures.
pub const TEXT: &str = "Leftovers Archivo";
/// Slightly narrowed bold, for headings.
pub const HEADING: &str = "Leftovers Archivo Heading";
/// Condensed bold, for the band of a label.
pub const LABEL: &str = "Leftovers Archivo Label";
pub const CODE: &str = "Leftovers Spline Sans Mono";

pub const SIZE_LABEL: Pixels = px(11.);
pub const SIZE_SMALL: Pixels = px(12.);
pub const SIZE_BODY: Pixels = px(13.);
pub const SIZE_PROJECT: Pixels = px(15.);
pub const SIZE_TITLE: Pixels = px(19.);
pub const LINE: Pixels = px(18.);
pub const RADIUS: Pixels = px(3.);

/// Between an icon and the text after it: the icon's width and a gap.
pub const INDENT: Pixels = px(23.);

#[derive(Debug, Clone, Copy)]
pub struct Theme {
    pub steel: Hsla,
    pub shelf: Hsla,
    pub press: Hsla,
    pub field: Hsla,
    pub line: Hsla,
    pub edge: Hsla,

    pub ink: Hsla,
    pub ink_soft: Hsla,

    /// The band of a label and the text on it, then the write-in stock.
    pub done: Hsla,
    pub done_ink: Hsla,
    pub in_use: Hsla,
    pub in_use_ink: Hsla,
    /// The small square in the filter, without text on it.
    pub in_use_mark: Hsla,
    pub stock: Hsla,
    pub stock_ink: Hsla,
    pub stock_edge: Hsla,

    pub alarm: Hsla,
    pub alarm_ground: Hsla,

    /// Selected text.
    pub selection: Hsla,
    /// Over the window while a sheet is open.
    pub scrim: Hsla,

    pub size: Sizes,
}

/// Room for the content, by the width of the window.
#[derive(Debug, Clone, Copy)]
pub struct Sizes {
    pub width: Pixels,
    pub gutter: Pixels,
    pub gap: Pixels,
    pub label: Pixels,
    pub headline: Pixels,
    pub headline_line: Pixels,
}

impl Sizes {
    fn new(width: Pixels) -> Self {
        if width <= px(640.) {
            Self {
                width,
                gutter: px(14.),
                gap: px(12.),
                label: px(98.),
                headline: px(21.),
                headline_line: px(28.),
            }
        } else {
            Self {
                width,
                gutter: px(24.),
                gap: px(16.),
                label: px(104.),
                headline: px(25.),
                headline_line: px(32.),
            }
        }
    }

    /// Too narrow for the filters and the search side by side.
    pub fn stacked(&self) -> bool {
        self.width <= px(760.)
    }

    /// Too narrow for columns.
    pub fn narrow(&self) -> bool {
        self.width <= px(640.)
    }
}

impl Theme {
    pub fn of(window: &Window) -> Self {
        let dark = match forced() {
            Some(dark) => dark,
            None => matches!(
                window.appearance(),
                WindowAppearance::Dark | WindowAppearance::VibrantDark
            ),
        };
        let size = Sizes::new(window.viewport_size().width);
        if dark { Self::dark(size) } else { Self::light(size) }
    }

    fn light(size: Sizes) -> Self {
        Self {
            steel: rgb(0xdbe4e9).into(),
            shelf: rgb(0xf3f6f8).into(),
            press: rgb(0xe6edf0).into(),
            field: rgb(0xffffff).into(),
            line: rgb(0xc9d5db).into(),
            edge: rgb(0x6b7f8a).into(),
            ink: rgb(0x14242d).into(),
            ink_soft: rgb(0x435660).into(),
            done: rgb(0xffcb1f).into(),
            done_ink: rgb(0x14242d).into(),
            in_use: rgb(0x245f8f).into(),
            in_use_ink: rgb(0xffffff).into(),
            in_use_mark: rgb(0x245f8f).into(),
            stock: rgb(0xffffff).into(),
            stock_ink: rgb(0x2b3f49).into(),
            stock_edge: rgb(0xa9b9c2).into(),
            alarm: rgb(0xa3231b).into(),
            alarm_ground: rgb(0xf8dfdc).into(),
            selection: rgba(0x245f8f40).into(),
            scrim: rgba(0x0b151b73).into(),
            size,
        }
    }

    fn dark(size: Sizes) -> Self {
        Self {
            steel: rgb(0x2a3a44).into(),
            shelf: rgb(0x1c2830).into(),
            press: rgb(0x24333c).into(),
            field: rgb(0x1c2830).into(),
            line: rgb(0x35474f).into(),
            edge: rgb(0x8299a5).into(),
            ink: rgb(0xe9f0f3).into(),
            ink_soft: rgb(0xa9bbc5).into(),
            // Still paper, seen in less light.
            in_use: rgb(0x2f74ad).into(),
            in_use_mark: rgb(0x5b9fd6).into(),
            stock: rgb(0xc6d2d9).into(),
            stock_ink: rgb(0x22343e).into(),
            stock_edge: rgb(0x93a5af).into(),
            alarm: rgb(0xffaea6).into(),
            alarm_ground: rgb(0x4a2a2b).into(),
            selection: rgba(0x5b9fd660).into(),
            ..Self::light(size)
        }
    }
}

/// `LEFTOVERS_THEME=dark` or `light` in a debug build, for screenshots.
fn forced() -> Option<bool> {
    if !cfg!(debug_assertions) {
        return None;
    }
    match std::env::var("LEFTOVERS_THEME").ok()?.as_str() {
        "dark" => Some(true),
        "light" => Some(false),
        _ => None,
    }
}
