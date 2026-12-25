//! Linux: a StatusNotifierItem, spoken directly over D-Bus.

use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
};

use ksni::{
    Icon, MenuItem, OfflineReason, ToolTip,
    blocking::{Handle, TrayMethods},
    menu::StandardItem,
};

use super::{ABOUT, OPEN, QUIT, REFRESH, icon};
use crate::{APP_ID, Request, Requests};

pub struct Tray {
    handle: Handle<Item>,
    /// Some desktops, such as plain GNOME, have no place for tray icons. An
    /// extension can add or remove it at any time.
    has_place: Arc<AtomicBool>,
}

impl Tray {
    pub fn new(requests: Requests) -> Result<Self, ksni::Error> {
        let has_place = Arc::new(AtomicBool::new(true));
        let item = Item { requests, has_place: Arc::clone(&has_place) };
        // Without a place for it yet, the icon waits for one.
        let handle = item.assume_sni_available(true).spawn()?;
        Ok(Self { handle, has_place })
    }

    pub fn is_visible(&self) -> bool {
        self.has_place.load(Ordering::Relaxed) && !self.handle.is_closed()
    }
}

struct Item {
    requests: Requests,
    has_place: Arc<AtomicBool>,
}

impl Item {
    fn choice(label: &str, request: Request) -> MenuItem<Self> {
        StandardItem {
            label: label.into(),
            activate: Box::new(move |item: &mut Self| item.ask(request)),
            ..Default::default()
        }
        .into()
    }

    fn ask(&self, request: Request) {
        let _ = self.requests.try_send(request);
    }
}

impl ksni::Tray for Item {
    fn id(&self) -> String {
        APP_ID.into()
    }

    fn title(&self) -> String {
        "Leftovers".into()
    }

    fn tool_tip(&self) -> ToolTip {
        ToolTip { title: "Leftovers".into(), ..Default::default() }
    }

    fn icon_pixmap(&self) -> Vec<Icon> {
        let pictures: [&[u8]; 2] =
            [include_bytes!("../../icons/32x32.png"), include_bytes!("../../icons/128x128.png")];
        pictures
            .map(|png| {
                let image = icon(png);
                let (width, height) = (image.width() as i32, image.height() as i32);
                let argb = image.pixels().flat_map(|p| [p.0[3], p.0[0], p.0[1], p.0[2]]);
                Icon { width, height, data: argb.collect() }
            })
            .into()
    }

    /// A left click, on the desktops that report it. Others open the menu.
    fn activate(&mut self, _x: i32, _y: i32) {
        self.ask(Request::Toggle);
    }

    fn menu(&self) -> Vec<MenuItem<Self>> {
        vec![
            Self::choice(OPEN, Request::Open),
            Self::choice(REFRESH, Request::Refresh),
            MenuItem::Separator,
            Self::choice(ABOUT, Request::About),
            Self::choice(QUIT, Request::Quit),
        ]
    }

    fn watcher_online(&self) {
        self.has_place.store(true, Ordering::Relaxed);
    }

    fn watcher_offline(&self, _: OfflineReason) -> bool {
        self.has_place.store(false, Ordering::Relaxed);
        true
    }
}

#[cfg(test)]
mod tests {
    use ksni::Tray as _;

    use super::*;

    #[test]
    fn knows_whether_the_desktop_shows_it() {
        let (requests, _) = async_channel::unbounded();
        let has_place = Arc::new(AtomicBool::new(true));
        let item = Item { requests, has_place: Arc::clone(&has_place) };
        assert!(item.watcher_offline(OfflineReason::No), "it waits for a place");
        assert!(!has_place.load(Ordering::Relaxed));
        item.watcher_online();
        assert!(has_place.load(Ordering::Relaxed));
    }
}
