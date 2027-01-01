//! amend4, a Material desktop shell on Amane. The look and behaviour follow end4pC.

mod commands;
mod config;
mod entrance;
mod fit;
mod fonts;
mod i18n;
mod panels;
mod paths;
mod picture;
mod plugins;
mod restart;
mod services;
mod shell;
mod state;
mod theme;
mod ui;
mod windows;

use std::io::Read;
use std::net::Shutdown;
use std::os::unix::net::UnixStream;
use std::process::ExitCode;

use amane::{App, IpcCall, ipc_socket};

use config::Settings;
use plugins::scene;
use services::account::Account;
use services::clipboard::Clips;
use services::snapshots::Snapshots;
use services::sound::Bell;
use services::stats::Stats;
use services::todo::Todo;
use services::windows::Windows;
use shell::{arrange, ask, background, bar, bubble, capture, chooser, corners, desktop, dock, doubt, frame, level, lock, overlay, pick, toasts, typing};

/// Opens each view on every monitor, once it has something to show.
macro_rules! windows {
    ($app:expr, $($view:path),+ $(,)?) => {
        $app$(.window_per_monitor(|monitor| shell::keep(stringify!($view), $view, monitor)))+
    };
}

fn main() -> ExitCode {
    let mut words = std::env::args().skip(1);

    let command = words.next();

    // the portal of Hyprland runs a program that asks, and has no words for it
    if std::env::var_os("XDPH_WINDOW_SHARING_LIST").is_some() && command.as_deref().is_none_or(|word| word == "--allow-token") {
        return share();
    }

    let Some(command) = command else {
        if UnixStream::connect(ipc_socket()).is_ok() {
            eprintln!("amend4: the shell is already running, \"amend4 quit\" stops it");

            return ExitCode::FAILURE;
        }

        restart::remember();

        start();

        return ExitCode::SUCCESS;
    };

    match command.as_str() {
        "help" | "--help" | "-h" => {
            println!("{}", commands::help());

            ExitCode::SUCCESS
        }
        "version" | "--version" | "-V" => {
            println!("amend4 {}", services::updates::version());

            ExitCode::SUCCESS
        }
        "share" => share(),
        "greet" => greet(),
        "entrance" => entrance::run(&words.collect::<Vec<_>>()),
        "finger" => entrance::finger(&words.collect::<Vec<_>>()),
        "keyring" => entrance::keyring(&words.collect::<Vec<_>>()),
        _ => call(&command, &words.collect::<Vec<_>>()),
    }
}

/// Waits for the user, so it does not go over the socket, where the shell answers at once.
fn share() -> ExitCode {
    if services::portal::print_choice() { ExitCode::SUCCESS } else { ExitCode::FAILURE }
}

fn greet() -> ExitCode {
    if !services::greet::begin() {
        eprintln!("amend4: only greetd starts the login screen");

        return ExitCode::FAILURE;
    }

    restart::on_break_down();

    fonts::install();
    fonts::leave_out_broken();

    Settings::read().apply();

    services::locking::prepare();
    services::greet::welcome();

    let app = App::new().font("Amend4 Sans").scale_factor(config::scale()).lock(lock::view);

    windows!(app, background::view, lock::over).run();

    ExitCode::SUCCESS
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

fn start() {
    paths::find_flatpaks();

    restart::on_break_down();

    fonts::install();
    fonts::leave_out_broken();

    services::welcome::serve();

    Settings::read().apply();
    Settings::serve();

    services::describe_notifications();

    // looks at windows from the start on, so the switcher has pictures the first time it opens
    drop(Snapshots::read());
    drop(Windows::read());

    // both have work to do with every window closed
    drop(Clips::read());
    drop(Todo::read());
    drop(Stats::read());
    drop(Account::read());

    // before the first notification comes in
    drop(Bell::read());

    services::movie::serve();
    services::portal::serve();
    services::updates::serve();
    services::drives::serve();
    services::counting::serve();
    services::memory::serve();
    services::greet::serve();
    services::finger::serve();
    services::screensaver::serve();
    services::latch::serve();
    services::looks::serve();
    services::qt::serve();
    services::iconset::serve();
    services::usage::serve();

    services::locking::prepare();
    services::locking::watch();

    restart::lock_again();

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
        scene::behind,
        bar::view,
        frame::far_edge,
        frame::left_edge,
        frame::right_edge,
        dock::view,
        toasts::popups,
        typing::view,
        scene::front,
        overlay::view,
        level::view,
        bubble::view,
        arrange::view,
        capture::view,
        chooser::view,
        pick::view,
        ask::view,
        doubt::view,
        corners::top_left,
        corners::top_right,
        corners::bottom_left,
        corners::bottom_right,
        // over all of it, as the lock itself was
        lock::over,
    );

    commands::register(app).run();
}
