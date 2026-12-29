//! Leftovers: design notes and tokens.
//!
//! A soft, roomy list. Each project is a white card with round corners on a
//! cool grey ground, and each leftover is a row: a tile in the colour of its
//! type, its name and why it is there, and a pill with its status and age.
//! One strong yellow marks what is probably done: the banner on top, the
//! pills, the button that opens the commands. Everything else stays quiet, so
//! yellow always means "this can go". Colour never stands alone: status and
//! type are always words or shapes too.
//!
//! Onest sets all text, Spline Sans Mono only what a terminal would show:
//! paths and commands.
//!
//! What holds the window together, so that nobody has to think about it:
//!
//! - **One step.** Every margin, padding and gap is a `SPACE_…`. Things that
//!   belong together are 4 or 8 apart, parts of a card 12, cards 12 to 20.
//! - **One edge.** Cards, menus and buttons on the ground start at the gutter.
//!   Words do not: whether on the ground or in a card, they start at
//!   `Sizes::edge`, so the eye runs down one line.
//! - **Corners share a middle.** The corner of what is outside is the corner of
//!   what is inside plus the room between them: 8 in 12 in 16 with 4 around
//!   each, and 12 in 20 with 8 around.
//! - **Seven sizes of text.** What has the same rank has the same size: `SIZE_…`
//!   says what each is for. Nothing is smaller than 12.
//! - **Three heights.** Controls are 36 high, 32 in menus and narrow windows,
//!   and 28 inside another control or a row. Only the banner's is higher.
//! - **A shadow or a line, for a reason.** What lies on the ground has the one
//!   soft shadow. A button on a card has a line instead. Nothing else has a
//!   border, but for boxes to tick.
//! - **One sign, one meaning.** A cross closes or takes away. What failed has a
//!   red triangle, and what to know first a yellow one. Icons are 16 wide, or 20
//!   on a tile, drawn with one thickness and round ends.
//! - **What can be pressed looks like it.** The mouse becomes a hand over
//!   everything that does something, and over nothing else.
//!
//! A test in `ui/tests.rs` refuses distances, corners and text sizes that are not from here.

use gpui::{App, BoxShadow, Hsla, Pixels, Window, px, rgb, rgba};

use crate::appearance;

/// In 400, 500, 600 and 700. Headlines are the same in bold.
pub const TEXT: &str = "Leftovers Onest";
pub const CODE: &str = "Leftovers Spline Sans Mono";

pub const SIZE_SMALL: Pixels = px(12.);
pub const SIZE_BODY: Pixels = px(13.);
/// The name of a thing, and the button on the banner.
pub const SIZE_NAME: Pixels = px(14.);
/// Projects, and the parts of a sheet.
pub const SIZE_PROJECT: Pixels = px(16.);
/// What a screen says when it asks for nothing, and headlines in a narrow window.
pub const SIZE_TITLE: Pixels = px(20.);
/// The heading of a sheet.
pub const SIZE_SHEET: Pixels = px(24.);
/// Headlines and large numbers.
pub const SIZE_HEADLINE: Pixels = px(28.);
/// Line heights of the last four.
pub const LINE_PROJECT: Pixels = px(24.);
pub const LINE_TITLE: Pixels = px(26.);
pub const LINE_SHEET: Pixels = px(30.);
pub const LINE_HEADLINE: Pixels = px(34.);
pub const LINE: Pixels = px(18.);

/// Half a step, for lines of text that belong together.
pub const SPACE_2: Pixels = px(2.);
pub const SPACE_4: Pixels = px(4.);
pub const SPACE_8: Pixels = px(8.);
pub const SPACE_12: Pixels = px(12.);
pub const SPACE_16: Pixels = px(16.);
pub const SPACE_20: Pixels = px(20.);
pub const SPACE_24: Pixels = px(24.);

/// Of boxes to tick.
pub const RADIUS_MARK: Pixels = px(6.);
/// Of what is inside a control or a block.
pub const RADIUS_SMALL: Pixels = px(8.);
/// Of buttons, fields, tiles, rows, and blocks in a card.
pub const RADIUS: Pixels = px(12.);
/// Of cards and menus.
pub const RADIUS_CARD: Pixels = px(16.);
/// Of what floats over everything: sheets and the bar with what is selected.
pub const RADIUS_SHEET: Pixels = px(20.);

/// Icons in buttons and beside words.
pub const ICON: Pixels = px(16.);
/// Icons on a tile.
pub const ICON_TILE: Pixels = px(20.);

/// Heights of buttons and fields.
pub const CONTROL: Pixels = px(36.);
/// In menus and narrow windows.
pub const CONTROL_MIDDLE: Pixels = px(32.);
/// Inside another control, a block or a row.
pub const CONTROL_SMALL: Pixels = px(28.);
/// Around the icon of a small button.
pub const ICON_ROOM: Pixels = px(6.);
/// Above and below text beside a small button, which makes a line of it as high.
pub const LINE_ROOM: Pixels = px(5.);
/// The coloured square that says what something is.
pub const TILE: Pixels = px(40.);
/// Around the rows of a card.
pub const CARD_INSET: Pixels = SPACE_4;

#[derive(Debug, Clone, Copy)]
pub struct Theme {
    pub press: Hsla,
    pub field: Hsla,
    /// Around buttons on a card, and between lines of text.
    pub line: Hsla,
    /// Stronger: boxes to tick, switches, scrollbars, and under links.
    pub edge: Hsla,

    pub ink: Hsla,
    pub ink_soft: Hsla,

    /// Yellow, and the text on it.
    pub done: Hsla,
    pub done_ink: Hsla,
    /// The banner on top, from left to right.
    pub hero: [Hsla; 2],
    /// The pills: ground and text.
    pub pill_done: [Hsla; 2],
    pub pill_unknown: [Hsla; 2],
    pub pill_in_use: [Hsla; 2],

    /// The ground of the window.
    pub ground: Hsla,
    pub card: Hsla,
    /// A row that is selected.
    pub chosen: Hsla,
    /// Behind quiet buttons and filters.
    pub chip: Hsla,
    pub chip_hover: Hsla,
    /// The tiles: ground and icon.
    pub worktree: [Hsla; 2],
    pub process: [Hsla; 2],
    pub container: [Hsla; 2],
    pub volume: [Hsla; 2],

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
    /// Beside cards.
    pub gutter: Pixels,
    /// Inside cards.
    pub pad: Pixels,
    pub headline: Pixels,
    pub headline_line: Pixels,
}

impl Sizes {
    fn new(width: Pixels) -> Self {
        if width <= px(640.) {
            Self {
                width,
                gutter: SPACE_12,
                pad: SPACE_12,
                headline: SIZE_TITLE,
                headline_line: LINE_TITLE,
            }
        } else {
            Self {
                width,
                gutter: SPACE_20,
                pad: SPACE_16,
                headline: SIZE_HEADLINE,
                headline_line: LINE_HEADLINE,
            }
        }
    }

    /// Where words start, on the ground and in cards.
    pub fn edge(&self) -> Pixels {
        self.gutter + self.pad
    }

    /// Beside what is in a row, which has the inset of its card around it.
    pub fn row_pad(&self) -> Pixels {
        self.pad - CARD_INSET
    }

    /// Too narrow for the filters and the menus side by side.
    pub fn stacked(&self) -> bool {
        self.width <= px(800.)
    }

    /// Too narrow for columns.
    pub fn narrow(&self) -> bool {
        self.width <= px(640.)
    }

    /// Room for the search without folding it up.
    pub fn roomy(&self) -> bool {
        self.width >= px(1000.)
    }
}

impl Theme {
    pub fn of(window: &Window, cx: &App) -> Self {
        let dark = appearance::is_dark(window, cx);
        let size = Sizes::new(window.viewport_size().width);
        if dark { Self::dark(size) } else { Self::light(size) }
    }

    pub fn is_dark(&self) -> bool {
        self.ground.l < 0.5
    }

    /// The only shadow: under cards and the controls that stand on the ground.
    pub fn soft_shadow(&self) -> Vec<BoxShadow> {
        let shadow = |y, blur, alpha| {
            let color = if self.is_dark() { gpui::black() } else { rgb(0x1a3542).into() };
            BoxShadow::new(px(0.), px(y), color.opacity(alpha)).blur_radius(px(blur))
        };
        if self.is_dark() {
            vec![shadow(1., 2., 0.4)]
        } else {
            vec![shadow(1., 2., 0.1), shadow(4., 14., 0.05)]
        }
    }

    fn light(size: Sizes) -> Self {
        Self {
            press: rgb(0xedf2f5).into(),
            field: rgb(0xffffff).into(),
            line: rgb(0xd3dde2).into(),
            edge: rgb(0x6f838e).into(),
            ink: rgb(0x14232b).into(),
            ink_soft: rgb(0x566974).into(),
            done: rgb(0xffcb1f).into(),
            done_ink: rgb(0x2a2000).into(),
            hero: [rgb(0xffd93f).into(), rgb(0xffb21c).into()],
            pill_done: [rgb(0xfff0b3).into(), rgb(0x5c4100).into()],
            pill_unknown: [rgb(0xe9eef1).into(), rgb(0x465963).into()],
            pill_in_use: [rgb(0xdcecfa).into(), rgb(0x195b91).into()],
            ground: rgb(0xeef2f4).into(),
            card: rgb(0xffffff).into(),
            chosen: rgb(0xfff6d6).into(),
            chip: rgb(0xffffff).into(),
            chip_hover: rgb(0xf7fafb).into(),
            worktree: [rgb(0xddf4e4).into(), rgb(0x1c7a45).into()],
            process: [rgb(0xffe6da).into(), rgb(0xb0441a).into()],
            container: [rgb(0xdcedfb).into(), rgb(0x1f69a6).into()],
            volume: [rgb(0xece5fb).into(), rgb(0x6b45b8).into()],
            alarm: rgb(0xa3231b).into(),
            alarm_ground: rgb(0xfbe3e0).into(),
            selection: rgba(0x245f8f40).into(),
            scrim: rgba(0x0b151b66).into(),
            size,
        }
    }

    fn dark(size: Sizes) -> Self {
        Self {
            press: rgb(0x27373f).into(),
            field: rgb(0x16222a).into(),
            line: rgb(0x3b4d57).into(),
            edge: rgb(0x8298a4).into(),
            ink: rgb(0xeef5f8).into(),
            ink_soft: rgb(0xa5b8c2).into(),
            pill_done: [rgb(0x57470f).into(), rgb(0xffe183).into()],
            pill_unknown: [rgb(0x2f3f47).into(), rgb(0xc3d2d9).into()],
            pill_in_use: [rgb(0x1d4364).into(), rgb(0xb9defc).into()],
            ground: rgb(0x121b20).into(),
            card: rgb(0x1d2a31).into(),
            chosen: rgb(0x383620).into(),
            chip: rgb(0x1d2a31).into(),
            chip_hover: rgb(0x27373f).into(),
            worktree: [rgb(0x1f4a35).into(), rgb(0x8fe0ad).into()],
            process: [rgb(0x573324).into(), rgb(0xffb692).into()],
            container: [rgb(0x1d4364).into(), rgb(0x9fd3ff).into()],
            volume: [rgb(0x40315f).into(), rgb(0xd0bcff).into()],
            alarm: rgb(0xffaea6).into(),
            alarm_ground: rgb(0x4a2a2b).into(),
            selection: rgba(0x5b9fd660).into(),
            scrim: rgba(0x04090caa).into(),
            ..Self::light(size)
        }
    }
}
