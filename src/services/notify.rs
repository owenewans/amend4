//! Notifications of our own, with what their buttons do.

use std::path::Path;
use std::sync::{LazyLock, Mutex, PoisonError};
use std::time::Duration;

use amane::{Argument, Bus};

const NAME: &str = "org.freedesktop.Notifications";
const PATH: &str = "/org/freedesktop/Notifications";

/// Buttons are only remembered for this many notifications, the older ones are long read.
const REMEMBERED: usize = 32;

type Act = Box<dyn Fn() + Send>;

pub struct Note {
    from: String,
    title: String,
    body: String,
    icon: String,
    picture: Option<String>,
    actions: Vec<(&'static str, &'static str, Act)>,
    aloud: bool,
}

/// What the buttons of the last notifications do, by the number and the name of the button.
static BUTTONS: LazyLock<Mutex<Vec<(u32, &'static str, Act)>>> = LazyLock::new(|| {
    std::thread::spawn(listen);

    Mutex::default()
});

impl Note {
    pub fn new(title: &str, body: &str) -> Self {
        Self {
            from: String::from("amend4"),
            title: String::from(title),
            body: String::from(body),
            icon: String::new(),
            picture: None,
            actions: Vec::new(),
            aloud: false,
        }
    }

    pub fn from(mut self, name: &str) -> Self {
        self.from = String::from(name);

        self
    }

    /// It makes a sound like those of other programs. Most of ours only answer to something that
    /// was just done, so whoever did it is looking already.
    pub fn aloud(mut self) -> Self {
        self.aloud = true;

        self
    }

    /// The symbol that stands for the sender.
    pub fn symbol(mut self, symbol: &str) -> Self {
        self.icon = String::from(symbol);

        self
    }

    pub fn picture(mut self, path: &Path) -> Self {
        self.picture = Some(path.to_string_lossy().into_owned());

        self
    }

    /// A button. The one named "default" is a click on the notification itself.
    pub fn action(mut self, name: &'static str, label: &'static str, act: impl Fn() + Send + 'static) -> Self {
        self.actions.push((name, label, Box::new(act)));

        self
    }

    /// Sends it from a thread of its own, since the answer comes from this very program.
    pub fn send(self) {
        std::thread::spawn(move || {
            wait_for_server();

            let names = self.actions.iter().flat_map(|(name, label, _)| [String::from(*name), String::from(*label)]).collect();

            let picture = self.picture.map(|path| ("image-path", Argument::Text(path)));

            let hints = [("suppress-sound", Argument::Bool(!self.aloud))].into_iter().chain(picture);

            let mut buttons = BUTTONS.lock().unwrap_or_else(PoisonError::into_inner);

            let id = Bus::session().call(
                NAME,
                PATH,
                NAME,
                "Notify",
                &[
                    Argument::from(self.from.as_str()),
                    Argument::Unsigned(0),
                    Argument::from(self.icon.as_str()),
                    Argument::from(self.title.as_str()),
                    Argument::from(self.body.as_str()),
                    Argument::TextList(names),
                    Argument::Map(hints.map(|(name, hint)| (String::from(name), Argument::Variant(Box::new(hint)))).collect()),
                    Argument::Int(-1),
                ],
            );

            let id = id.number() as u32;

            buttons.extend(self.actions.into_iter().map(|(name, _, act)| (id, name, act)));

            let extra = buttons.len().saturating_sub(REMEMBERED);

            buttons.drain(..extra);
        });
    }
}

/// While the shell starts, nobody shows notifications yet.
fn wait_for_server() {
    const TIMES: u32 = 40;
    const REST: Duration = Duration::from_millis(250);

    for _ in 0..TIMES {
        if Bus::session().call("org.freedesktop.DBus", "/org/freedesktop/DBus", "org.freedesktop.DBus", "NameHasOwner", &[Argument::from(NAME)]).bool() {
            return;
        }

        std::thread::sleep(REST);
    }
}

fn listen() {
    for signal in Bus::session().signals(NAME, "ActionInvoked") {
        let [id, name] = signal.arguments() else {
            continue;
        };

        let mut buttons = BUTTONS.lock().unwrap_or_else(PoisonError::into_inner);

        let pressed = buttons.iter().position(|(known, button, _)| f64::from(*known) == id.number() && *button == name.text());

        if let Some(at) = pressed {
            let (_, _, act) = buttons.remove(at);

            drop(buttons);

            act();
        }
    }
}

/// Opens a file or folder in the program for it.
pub fn open(path: &Path) {
    super::start(&format!("xdg-open {}", super::quote(&path.to_string_lossy())));
}
