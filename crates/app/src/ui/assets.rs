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
    Chevron = "chevron",
    Close = "close",
    Container = "container",
    Copy = "copy",
    Down = "down",
    Process = "process",
    Refresh = "refresh",
    Search = "search",
    Settings = "settings",
    Volume = "volume",
    Warning = "warning",
    Worktree = "worktree",
}

impl AssetSource for Assets {
    fn load(&self, path: &str) -> Result<Option<Cow<'static, [u8]>>> {
        Ok(ICONS.iter().find(|(name, _)| *name == path).map(|(_, bytes)| Cow::Borrowed(*bytes)))
    }

    fn list(&self, path: &str) -> Result<Vec<SharedString>> {
        Ok(ICONS
            .iter()
            .filter(|(name, _)| name.starts_with(path))
            .map(|(name, _)| (*name).into())
            .collect())
    }
}

/// Static cuts of Archivo and Spline Sans Mono under the Open Font License,
/// beside their licences. Renamed so an installed copy never takes their place.
pub fn fonts() -> Vec<Cow<'static, [u8]>> {
    [
        include_bytes!("../../assets/fonts/Archivo-Regular.ttf").as_slice(),
        include_bytes!("../../assets/fonts/Archivo-Medium.ttf"),
        include_bytes!("../../assets/fonts/Archivo-SemiBold.ttf"),
        include_bytes!("../../assets/fonts/Archivo-Heading.ttf"),
        include_bytes!("../../assets/fonts/Archivo-Label.ttf"),
        include_bytes!("../../assets/fonts/SplineSansMono-Regular.ttf"),
        include_bytes!("../../assets/fonts/SplineSansMono-Medium.ttf"),
    ]
    .map(Cow::Borrowed)
    .to_vec()
}
