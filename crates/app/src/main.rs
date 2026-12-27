//! The Leftovers tray app.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod appearance;
#[cfg(test)]
mod fixtures;
mod format;
mod handoff;
mod items;
mod links;
mod merged;
mod quit;
mod sample;
mod saved;
mod settings;
mod single_instance;
mod store;
mod summary;
mod titlebar;
mod tray;
mod ui;
mod update;
mod window;

use gpui::{App, prelude::*};
use single_instance::Instance;
use store::{Order, Store};

/// Also the name of the folder with the settings since the first release, so
/// changing it would lose them.
pub const APP_ID: &str = "tech.milanjovanovic.leftovers";

/// What the tray and a second launch ask for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Request {
    /// Bring the window to the front, or open it.
    Open,
    /// The same, or close it if it is in front.
    Toggle,
    Refresh,
    /// Say which version this is, in the window.
    About,
    Quit,
}

pub type Requests = async_channel::Sender<Request>;

fn main() {
    // The install script asks before the old version closes, so that whatever
    // looks at a new program the first time has done so by then.
    if std::env::args().nth(1).as_deref() == Some("--version") {
        println!("Leftovers {}", update::THIS);
        return;
    }
    let sample = sample_state(std::env::args().skip(1));
    let (requests, incoming) = async_channel::unbounded();

    // A window with made-up data stands on its own, next to the real app.
    let instance = match &sample {
        Some(_) => None,
        None => match claim(&requests) {
            Ok(Some(instance)) => Some(instance),
            Ok(None) => return,
            Err(error) => {
                eprintln!("Cannot tell whether Leftovers is already running: {error}");
                None
            }
        },
    };

    let app = gpui_platform::application().with_assets(ui::Assets);
    // No Dock icon. Has to be said before `run`: GPUI starts as an app with one,
    // whatever Info.plist says. On Linux this would mean no windows at all.
    #[cfg(target_os = "macos")]
    let app = app.with_windowing(gpui::WindowingRequest::Headless);
    app.on_reopen(window::show);
    app.run(move |cx: &mut App| {
        cx.set_app_identity(APP_ID, "Leftovers");
        cx.on_system_notification_response(|_, cx| window::show(cx));
        ui::init(cx);

        let store = cx.new(|cx| match &sample {
            Some(state) => sample::store(state),
            None => Store::new(cx),
        });
        window::init(&store, cx);
        quit::init(&store, requests.clone(), cx);
        if sample.is_none() {
            tray::create(requests, cx);
        }

        cx.spawn(async move |cx| {
            while let Ok(request) = incoming.recv().await {
                cx.update(|cx| match request {
                    Request::Open => window::show(cx),
                    Request::Toggle => window::toggle(cx),
                    Request::Refresh => store.update(cx, |store, cx| store.scan(Order::Sort, cx)),
                    Request::About => {
                        window::show(cx);
                        store.update(cx, |store, cx| store.show_about(cx));
                    }
                    Request::Quit => cx.quit(),
                });
            }
        })
        .detach();
        window::show(cx);
    });
    quit::finish();
    drop(instance);
}

/// `None` if the app is running already. It has been asked to show itself.
fn claim(requests: &Requests) -> std::io::Result<Option<Instance>> {
    let requests = requests.clone();
    // Refused once the app is quitting, so that the second launch takes over.
    let show = move || requests.try_send(Request::Open).is_ok();
    single_instance::claim(&single_instance::folder()?, show)
}

/// `--sample` or `--sample=<state>`: a window with made-up data.
fn sample_state(arguments: impl IntoIterator<Item = String>) -> Option<String> {
    arguments.into_iter().find_map(|argument| {
        let rest = argument.strip_prefix("--sample")?;
        if rest.is_empty() {
            Some("default".to_owned())
        } else {
            rest.strip_prefix('=').map(str::to_owned)
        }
    })
}

#[cfg(test)]
mod tests {
    use super::sample_state;

    #[test]
    fn reads_the_sample_option() {
        let state = |arguments: &[&str]| sample_state(arguments.iter().map(|a| a.to_string()));
        assert_eq!(state(&[]), None);
        assert_eq!(state(&["-psn_0_12345", "--samples"]), None);
        assert_eq!(state(&["--sample"]).as_deref(), Some("default"));
        assert_eq!(state(&["--sample=empty"]).as_deref(), Some("empty"));
    }
}
