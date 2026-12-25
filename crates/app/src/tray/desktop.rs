//! macOS and Windows. Both deliver tray events through the thread's own event
//! loop, which GPUI runs.

use std::sync::Arc;

use tray_icon::{
    Icon, MouseButton, MouseButtonState, TrayIcon, TrayIconBuilder, TrayIconEvent,
    menu::{Menu, MenuEvent, MenuItem, PredefinedMenuItem},
};

use super::{ABOUT, OPEN, QUIT, REFRESH, icon};
use crate::{Request, Requests};

pub struct Tray {
    _icon: TrayIcon,
}

impl Tray {
    pub fn new(requests: Requests) -> Result<Self, Box<dyn std::error::Error>> {
        let open = MenuItem::new(OPEN, true, None);
        let refresh = MenuItem::new(REFRESH, true, None);
        let about = MenuItem::new(ABOUT, true, None);
        let quit = MenuItem::new(QUIT, true, None);
        let line = PredefinedMenuItem::separator();
        let menu = Menu::with_items(&[&open, &refresh, &line, &about, &quit])?;

        // Both handlers run while the system waits for an answer, so they only
        // pass the request on.
        let choices = [
            (open.id().clone(), Request::Open),
            (refresh.id().clone(), Request::Refresh),
            (about.id().clone(), Request::About),
            (quit.id().clone(), Request::Quit),
        ];
        let sender = requests.clone();
        MenuEvent::set_event_handler(Some(Arc::new(move |event: MenuEvent| {
            if let Some((_, request)) = choices.iter().find(|(id, _)| *id == event.id) {
                let _ = sender.try_send(*request);
            }
        })));
        TrayIconEvent::set_event_handler(Some(move |event| {
            if let TrayIconEvent::Click {
                button: MouseButton::Left,
                button_state: MouseButtonState::Up,
                ..
            } = event
            {
                let _ = requests.try_send(Request::Toggle);
            }
        }));

        let icon = with_icon(TrayIconBuilder::new())?
            .with_tooltip("Leftovers")
            .with_menu(Box::new(menu))
            .with_menu_on_left_click(false)
            .build()?;
        Ok(Self { _icon: icon })
    }

    pub fn is_visible(&self) -> bool {
        true
    }
}

/// The menu bar recolours a template; Windows shows the app's own icon.
fn with_icon(tray: TrayIconBuilder) -> Result<TrayIconBuilder, tray_icon::BadIcon> {
    let read = |png| {
        let image = icon(png);
        let (width, height) = image.dimensions();
        Icon::from_rgba(image.into_raw(), width, height)
    };
    #[cfg(target_os = "macos")]
    return Ok(tray.with_icon_templated(read(include_bytes!("../../icons/tray-template.png"))?));
    #[cfg(not(target_os = "macos"))]
    Ok(tray.with_icon(read(include_bytes!("../../icons/32x32.png"))?))
}
