use std::any::TypeId;
use std::thread;

use amane::{Lock, Watch};
use zbus::blocking::{Connection, MessageIterator};
use zbus::fdo::RequestNameFlags;
use zbus::message::Type;

use super::greet;

const NAME: &str = "org.gnome.ScreenSaver";
const PATH: &str = "/org/gnome/ScreenSaver";

pub fn serve() {
    if greet::active() {
        return;
    }

    thread::spawn(|| {
        if let Err(error) = tell() {
            eprintln!("amend4: programs are not told of the lock: {error}");
        }
    });
}

fn tell() -> zbus::Result<()> {
    let news = Watch::new([TypeId::of::<Lock>()]);

    let connection = Connection::session()?;
    let calls = MessageIterator::from(&connection);

    connection.request_name_with_flags(NAME, RequestNameFlags::ReplaceExisting | RequestNameFlags::AllowReplacement | RequestNameFlags::DoNotQueue)?;

    {
        let connection = connection.clone();

        thread::spawn(move || answer(&connection, calls));
    }

    let mut told = false;

    loop {
        let now = Lock::active();

        if now != told {
            connection.emit_signal(None::<&str>, PATH, NAME, "ActiveChanged", &(now,))?;

            told = now;
        }

        news.wait(None);
    }
}

fn answer(connection: &Connection, calls: MessageIterator) {
    for call in calls.flatten().filter(|call| call.message_type() == Type::MethodCall) {
        let header = call.header();

        let _ = match header.member().map(|name| name.as_str()) {
            Some("GetActive") => connection.reply(&header, &(Lock::active(),)),
            Some("Lock") => {
                super::password::lock();

                connection.reply(&header, &())
            }
            _ => connection.reply_error(&header, "org.freedesktop.DBus.Error.UnknownMethod", &"No such method"),
        };
    }
}
