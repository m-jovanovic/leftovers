//! Actions, the keys for them, and the menu bar that macOS shows.

use gpui::{App, KeyBinding, Menu, MenuItem, OsAction, SystemMenuType, actions};

use super::input;

/// Command on macOS, Ctrl everywhere else.
#[cfg(target_os = "macos")]
macro_rules! secondary {
    ($key:literal) => {
        concat!("cmd-", $key)
    };
}
#[cfg(not(target_os = "macos"))]
macro_rules! secondary {
    ($key:literal) => {
        concat!("ctrl-", $key)
    };
}
pub(super) use secondary;

actions!(
    leftovers,
    [
        /// Looks again.
        Scan,
        Find,
        About,
        OpenSettings,
        CloseWindow,
        Quit,
        /// Takes back the nearest thing: a panel, an open row, the search.
        Dismiss,
        FocusNext,
        FocusPrevious,
        Up,
        Down,
        First,
        Last,
        Left,
        Right,
        /// Selects the row with the focus.
        Tick,
        SelectShown,
    ]
);

pub fn init(cx: &mut App) {
    let window = Some("Leftovers");
    let not_typing = Some("Leftovers && !TextInput");
    cx.bind_keys([
        KeyBinding::new(secondary!("r"), Scan, window),
        KeyBinding::new(secondary!("f"), Find, window),
        KeyBinding::new("/", Find, not_typing),
        KeyBinding::new(secondary!(","), OpenSettings, window),
        KeyBinding::new(secondary!("w"), CloseWindow, window),
        KeyBinding::new(secondary!("q"), Quit, None),
        KeyBinding::new("escape", Dismiss, window),
        KeyBinding::new("tab", FocusNext, window),
        KeyBinding::new("shift-tab", FocusPrevious, window),
        KeyBinding::new("up", Up, window),
        KeyBinding::new("down", Down, window),
        KeyBinding::new("home", First, not_typing),
        KeyBinding::new("end", Last, not_typing),
        KeyBinding::new("left", Left, not_typing),
        KeyBinding::new("right", Right, not_typing),
        KeyBinding::new("x", Tick, not_typing),
        KeyBinding::new(secondary!("a"), SelectShown, not_typing),
    ]);
    input::bind_keys(cx);
    cx.on_action(|_: &Quit, cx| cx.quit());

    // Without an Edit menu, copy and paste do not work on macOS.
    cx.set_menus([
        Menu::new("Leftovers").items([
            MenuItem::action("About Leftovers", About),
            MenuItem::separator(),
            MenuItem::action("Settings…", OpenSettings),
            MenuItem::separator(),
            MenuItem::os_submenu("Services", SystemMenuType::Services),
            MenuItem::separator(),
            MenuItem::action("Quit Leftovers", Quit),
        ]),
        Menu::new("Edit").items([
            MenuItem::os_action("Undo", input::Undo, OsAction::Undo),
            MenuItem::os_action("Redo", input::Redo, OsAction::Redo),
            MenuItem::separator(),
            MenuItem::os_action("Cut", input::Cut, OsAction::Cut),
            MenuItem::os_action("Copy", input::Copy, OsAction::Copy),
            MenuItem::os_action("Paste", input::Paste, OsAction::Paste),
            MenuItem::os_action("Select All", input::SelectAll, OsAction::SelectAll),
            MenuItem::separator(),
            MenuItem::action("Find", Find),
        ]),
        Menu::new("View").items([MenuItem::action("Scan Again", Scan)]),
        Menu::new("Window").items([MenuItem::action("Close Window", CloseWindow)]),
    ]);
}
