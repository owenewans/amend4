//! amend4, a Material desktop shell on Amane. The look and behaviour follow end4pC.

mod commands;
mod config;
mod i18n;
mod panels;
mod paths;
mod picture;
mod plugins;
mod services;
mod shell;
mod state;
mod theme;
mod ui;
mod windows;

use std::fs;
use std::io::Read;
use std::net::Shutdown;
use std::os::unix::net::UnixStream;
use std::process::ExitCode;

use amane::{App, IpcCall, ipc_socket};

use config::Settings;
use services::clipboard::Clips;
use services::snapshots::Snapshots;
use services::todo::Todo;
use shell::{arrange, background, bar, capture, corners, desktop, dock, frame, level, lock, overlay, toasts};

const FONTS: [(&str, &[u8]); 4] = [
    ("Amend4Sans.ttf", include_bytes!("../assets/fonts/Amend4Sans.ttf")),
    ("Amend4Clock.ttf", include_bytes!("../assets/fonts/Amend4Clock.ttf")),
    ("Amend4Symbols-Outline.ttf", include_bytes!("../assets/fonts/Amend4Symbols-Outline.ttf")),
    ("Amend4Symbols-Fill.ttf", include_bytes!("../assets/fonts/Amend4Symbols-Fill.ttf")),
];

fn main() -> ExitCode {
    let mut words = std::env::args().skip(1);

    let Some(command) = words.next() else {
        if UnixStream::connect(ipc_socket()).is_ok() {
            eprintln!("amend4: the shell is already running, \"amend4 quit\" stops it");

            return ExitCode::FAILURE;
        }

        start();

        return ExitCode::SUCCESS;
    };

    match command.as_str() {
        "help" | "--help" | "-h" => {
            println!("{}", commands::help());

            ExitCode::SUCCESS
        }
        "version" | "--version" | "-V" => {
            println!("amend4 {}", env!("CARGO_PKG_VERSION"));

            ExitCode::SUCCESS
        }
        _ => call(&command, &words.collect::<Vec<_>>()),
    }
}

fn call(command: &str, words: &[String]) -> ExitCode {
    if !commands::COMMANDS.iter().any(|known| known.name == command) {
        eprintln!("amend4: no command \"{command}\", see amend4 help");

        return ExitCode::FAILURE;
    }

    let Ok(mut stream) = UnixStream::connect(ipc_socket()) else {
        eprintln!("amend4: the shell is not running");

        return ExitCode::FAILURE;
    };

    let mut answer = String::new();

    let sent = IpcCall::new(command, words)
        .write(&mut stream)
        .and_then(|()| stream.shutdown(Shutdown::Write))
        .and_then(|()| stream.read_to_string(&mut answer));

    if let Err(error) = sent {
        eprintln!("amend4: {error}");

        return ExitCode::FAILURE;
    }

    println!("{}", answer.trim_end());

    if answer.starts_with("usage:") || answer.starts_with("no such") { ExitCode::FAILURE } else { ExitCode::SUCCESS }
}

/// Fontconfig only finds fonts in font folders, so ours are put into one.
fn install_fonts() {
    let folder = paths::fonts();

    for (name, bytes) in FONTS {
        let path = folder.join(name);

        if fs::read(&path).is_ok_and(|kept| kept == bytes) {
            continue;
        }

        if let Err(error) = fs::create_dir_all(&folder).and_then(|()| fs::write(&path, bytes)) {
            eprintln!("amend4: could not install {name}: {error}");
        }
    }
}

/// Opens each view on every monitor, once it has something to show.
macro_rules! windows {
    ($app:expr, $($view:path),+ $(,)?) => {
        $app$(.window_per_monitor(|monitor| shell::keep(stringify!($view), $view, monitor)))+
    };
}

fn start() {
    install_fonts();

    Settings::read().apply();
    Settings::serve();

    services::describe_notifications();

    // looks at windows from the start on, so the switcher has pictures the first time it opens
    drop(Snapshots::read());

    // both have work to do with every window closed
    drop(Clips::read());
    drop(Todo::read());

    services::movie::serve();

    let app = App::new().font("Amend4 Sans").scale_factor(config::scale()).lock(lock::view);

    // panels open over the popups, since what the user asked for matters more
    let app = windows!(
        app,
        // on the same layer the one that comes first is the lowest
        background::behind,
        background::view,
        desktop::view,
        desktop::load,
        desktop::player,
        desktop::forecast,
        bar::view,
        frame::far_edge,
        frame::left_edge,
        frame::right_edge,
        dock::view,
        toasts::popups,
        overlay::view,
        level::view,
        arrange::view,
        capture::view,
        corners::top_left,
        corners::top_right,
        corners::bottom_left,
        corners::bottom_right,
    );

    commands::register(app).run();
}
