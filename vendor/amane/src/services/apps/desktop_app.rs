use std::path::{Path, PathBuf};

use crate::spawn;

#[derive(Debug, Clone, PartialEq)]
pub struct DesktopApp {
    pub(crate) id: String,
    pub(crate) class: Option<String>,
    pub(crate) name: String,
    pub(crate) exec: String,
    pub(crate) terminal: bool,
    pub(crate) icon: Option<String>,
    pub(crate) icon_path: Option<PathBuf>,
    pub(crate) description: Option<String>,
    pub(crate) words: Vec<String>,
}

impl DesktopApp {
    // the name of its file without the .desktop, which most windows carry as their app id
    pub fn id(&self) -> &str {
        // only once, as there is an org.telegram.desktop.desktop
        self.id.strip_suffix(".desktop").unwrap_or(&self.id)
    }

    // the app id of its windows, when it says that it is another one
    pub fn class(&self) -> Option<&str> {
        self.class.as_deref()
    }

    pub fn name(&self) -> &str {
        &self.name
    }

    // the command line, without the %f style placeholders
    pub fn exec(&self) -> &str {
        &self.exec
    }

    // whether it is a program for the console, which has no window of its own
    pub fn terminal(&self) -> bool {
        self.terminal
    }

    // the icon's name in the icon theme, like "firefox"
    pub fn icon(&self) -> Option<&str> {
        self.icon.as_deref()
    }

    // the image file for the icon, a png when the theme has one
    pub fn icon_path(&self) -> Option<&Path> {
        self.icon_path.as_deref()
    }

    // the entry's Comment, or its GenericName like "Web Browser" when it has none
    pub fn description(&self) -> Option<&str> {
        self.description.as_deref()
    }

    pub fn words(&self) -> &[String] {
        &self.words
    }

    // starts the program and moves on without waiting for it
    pub fn launch(&self) {
        spawn(&self.exec);
    }
}
