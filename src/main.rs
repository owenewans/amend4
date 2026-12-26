//! amend4, a Material desktop shell on Amane. The look and behaviour follow end4pC.

mod commands;
mod config;
mod i18n;
mod panels;
mod paths;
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

use amane::{App, IpcCall, Service, ipc_socket};

use config::Settings;
use shell::{background, bar, corners, desktop, dock, frame, lock, overlay, toasts};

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

fn start() {
    install_fonts();

    let settings = Settings::read();

    settings.apply();

    let scale = if settings.config.scale.is_finite() { settings.config.scale.clamp(0.5, 3.0) } else { 1.0 };

    drop(settings);

    let app = App::new()
        .font("Amend4 Sans")
        .scale_factor(scale)
        .window_per_monitor(background::view)
        .window_per_monitor(desktop::view)
        .window_per_monitor(desktop::load)
        .window_per_monitor(desktop::player)
        .window_per_monitor(desktop::forecast)
        .window_per_monitor(bar::view)
        .window_per_monitor(frame::far_edge)
        .window_per_monitor(frame::left_edge)
        .window_per_monitor(frame::right_edge)
        .window_per_monitor(dock::view)
        // panels open over the popups, since what the user asked for matters more
        .window_per_monitor(toasts::popups)
        .window_per_monitor(overlay::view)
        .window_per_monitor(toasts::osd)
        .window_per_monitor(corners::top_left)
        .window_per_monitor(corners::top_right)
        .window_per_monitor(corners::bottom_left)
        .window_per_monitor(corners::bottom_right)
        .lock(lock::view);

    commands::register(app).run();
}
