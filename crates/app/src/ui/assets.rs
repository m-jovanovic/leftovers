//! Icons and fonts, compiled into the app.

use std::borrow::Cow;

use gpui::{AssetSource, Result, SharedString};

pub struct Assets;

macro_rules! icons {
    ($($name:ident = $file:literal),* $(,)?) => {
        #[derive(Debug, Clone, Copy, PartialEq, Eq)]
        pub enum Icon { $($name),* }

        impl Icon {
            pub fn path(self) -> &'static str {
                match self { $(Icon::$name => concat!("icons/", $file, ".svg")),* }
            }
        }

        const ICONS: &[(&str, &[u8])] = &[$((
            concat!("icons/", $file, ".svg"),
            include_bytes!(concat!("../../assets/icons/", $file, ".svg")),
        )),*];
    };
}

icons! {
    Check = "check",
    Close = "close",
    Container = "container",
    Copy = "copy",
    Down = "down",
    Fold = "fold",
    Process = "process",
    Refresh = "refresh",
    Search = "search",
    Send = "send",
    Settings = "settings",
    Unfold = "unfold",
    Volume = "volume",
    Warning = "warning",
    Worktree = "worktree",
}

/// The app's own icon, in colour.
pub const LOGO: &str = "logo.png";

impl AssetSource for Assets {
    fn load(&self, path: &str) -> Result<Option<Cow<'static, [u8]>>> {
        if path == LOGO {
            return Ok(Some(Cow::Borrowed(include_bytes!("../../icons/128x128.png"))));
        }
        Ok(ICONS.iter().find(|(name, _)| *name == path).map(|(_, bytes)| Cow::Borrowed(*bytes)))
    }

    fn list(&self, _: &str) -> Result<Vec<SharedString>> {
        Ok(Vec::new())
    }
}

/// Static cuts under the Open Font License, beside their licences. Renamed so
/// an installed copy never takes their place.
pub fn fonts() -> Vec<Cow<'static, [u8]>> {
    [
        include_bytes!("../../assets/fonts/Onest-Regular.ttf").as_slice(),
        include_bytes!("../../assets/fonts/Onest-Medium.ttf"),
        include_bytes!("../../assets/fonts/Onest-SemiBold.ttf"),
        include_bytes!("../../assets/fonts/Onest-Bold.ttf"),
        include_bytes!("../../assets/fonts/SplineSansMono-Regular.ttf"),
    ]
    .map(Cow::Borrowed)
    .to_vec()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_icon_can_be_loaded() {
        assert!(ICONS.iter().all(|(path, _)| Assets.load(path).unwrap().is_some()));
        assert!(Assets.load(LOGO).unwrap().is_some());
        assert!(Assets.load("icons/none.svg").unwrap().is_none());
    }
}
