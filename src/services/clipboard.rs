//! What has been copied: text, files and pictures, also after a restart.
//!
//! On Wayland a copied text lives in the program it was copied from, and is gone with it. So this
//! listens to every copy, keeps it on disk, and offers the last one itself as soon as nobody else
//! does. It speaks `ext-data-control`, or the older protocol of wlroots.

use std::collections::BTreeSet;
use std::fs;
use std::io::{PipeReader, Read, Write};
use std::os::fd::{AsFd, AsRawFd};
use std::os::unix::fs::DirBuilderExt;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use amane::Service;
use serde::{Deserialize, Serialize};
use wayland_client::globals::{GlobalListContents, registry_queue_init};
use wayland_client::protocol::{wl_registry, wl_seat};
use wayland_client::{Connection, Dispatch, EventQueue, Proxy, QueueHandle, event_created_child};
use wayland_protocols::ext::data_control::v1::client::{
    ext_data_control_device_v1::{self, ExtDataControlDeviceV1},
    ext_data_control_manager_v1::ExtDataControlManagerV1,
    ext_data_control_offer_v1::{self, ExtDataControlOfferV1},
    ext_data_control_source_v1::{self, ExtDataControlSourceV1},
};
use wayland_protocols_wlr::data_control::v1::client::{
    zwlr_data_control_device_v1::{self, ZwlrDataControlDeviceV1},
    zwlr_data_control_manager_v1::ZwlrDataControlManagerV1,
    zwlr_data_control_offer_v1::{self, ZwlrDataControlOfferV1},
    zwlr_data_control_source_v1::{self, ZwlrDataControlSourceV1},
};

use crate::config::{Clipboard, write_atomically};
use crate::paths;
use crate::services::held::shared;

/// Marks what this shell offers itself.
const MARK: &str = "application/x-amend4";

/// Password managers ask not to be remembered with this.
const SECRET: &str = "x-kde-passwordManagerHint";

const TEXT: [&str; 5] = ["text/plain;charset=utf-8", "UTF8_STRING", "text/plain", "STRING", "TEXT"];
const PICTURES: [(&str, &str); 2] = [("image/png", "png"), ("image/jpeg", "jpg")];
const FILES: &str = "text/uri-list";
const GNOME_FILES: &str = "x-special/gnome-copied-files";

/// More than this is not worth keeping.
const LONGEST_TEXT: u64 = 1024 * 1024;
const LARGEST_PICTURE: u64 = 48 * 1024 * 1024;

/// All the pictures together may take this much of the disk, unless everything is kept.
const PICTURES_IN_ALL: u64 = 256 * 1024 * 1024;

// kept apart, since the settings must not be waited for while the list is held
static REMEMBER: AtomicBool = AtomicBool::new(true);
static MOST: AtomicUsize = AtomicUsize::new(200);

/// How often something else was put on the clipboard.
static TURNS: AtomicU64 = AtomicU64::new(0);

/// Whether the list has changed since it was written down.
static CHANGED: (Mutex<bool>, Condvar) = (Mutex::new(false), Condvar::new());

/// Held while a picture is on the disk and not in the list yet, or it would be taken for one that
/// is left over.
static PICTURES_HELD: Mutex<()> = Mutex::new(());

fn hold<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

pub fn set(settings: &Clipboard) {
    REMEMBER.store(settings.remember, Ordering::Relaxed);
    MOST.store(if settings.most == 0 { usize::MAX } else { settings.most as usize }, Ordering::Relaxed);

    if !settings.remember {
        let _ = fs::remove_file(index());
    }
}

/// One thing that was copied.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Clip {
    pub id: u64,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub text: String,
    /// The same as addresses, when files were copied.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub files: String,
    /// The name of the file a copied picture is kept in.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub picture: String,
    pub pinned: bool,
}

impl Clip {
    pub fn path(&self) -> Option<PathBuf> {
        (!self.picture.is_empty()).then(|| folder().join(&self.picture))
    }

    fn is_same(&self, other: &Self) -> bool {
        self.text == other.text && self.files == other.files && self.picture == other.picture
    }

    fn types(&self) -> Vec<String> {
        let mut types: Vec<&str> = Vec::new();

        if !self.text.is_empty() {
            types.extend(TEXT);
        }

        if !self.files.is_empty() {
            types.extend([FILES, GNOME_FILES]);
        }

        if let Some((name, _)) = PICTURES.iter().find(|(_, end)| self.picture.ends_with(end)) {
            types.push(name);
        }

        types.push(MARK);

        types.into_iter().map(String::from).collect()
    }

    /// What a program gets that asks for one of the types.
    fn content(&self, wanted: &str) -> Vec<u8> {
        match wanted {
            FILES => self.files.clone().into_bytes(),
            GNOME_FILES => format!("copy\n{}", self.files.trim_end().replace("\r\n", "\n")).into_bytes(),
            _ if TEXT.contains(&wanted) => self.text.clone().into_bytes(),
            _ if wanted.starts_with("image/") => self.path().and_then(|path| fs::read(path).ok()).unwrap_or_default(),
            _ => Vec::new(),
        }
    }
}

/// Everything that was copied, the latest first.
pub struct Clips {
    pub list: Vec<Clip>,
    /// Goes up with every change of the list.
    pub turn: u64,
    next: u64,
    /// Whether the compositor lets this listen at all.
    pub works: bool,
}

fn folder() -> PathBuf {
    paths::state("clipboard")
}

fn index() -> PathBuf {
    folder().join("index.json")
}

shared!(Clips);

impl Service for Clips {
    fn new() -> Self {
        // passwords end up in here sooner or later
        if let Err(error) = fs::DirBuilder::new().recursive(true).mode(0o700).create(folder()) {
            eprintln!("amend4: could not make the folder for the clipboard: {error}");
        }

        let list: Vec<Clip> = if REMEMBER.load(Ordering::Relaxed) {
            serde_json::from_str(&fs::read_to_string(index()).unwrap_or_default()).unwrap_or_default()
        } else {
            Vec::new()
        };

        Self::of(list)
    }

    fn listen() {
        std::thread::spawn(write_down);

        if let Err(problem) = serve() {
            eprintln!("amend4: the clipboard cannot be watched: {problem}");

            Self::write().works = false;
        }
    }
}

impl Clips {
    pub fn of(list: Vec<Clip>) -> Self {
        let next = list.iter().map(|clip| clip.id).max().unwrap_or(0) + 1;

        Self { list, turn: 0, next, works: true }
    }

    /// Puts something at the top. What was copied before only moves there.
    fn add(&mut self, mut clip: Clip) -> Clip {
        match self.list.iter().position(|known| known.is_same(&clip)) {
            Some(index) => clip = self.list.remove(index),
            None => {
                clip.id = self.next;

                self.next += 1;
            }
        }

        self.list.insert(0, clip.clone());

        self.trim();
        self.save();

        clip
    }

    /// Lets go of the oldest that nobody pinned.
    fn trim(&mut self) {
        let most = MOST.load(Ordering::Relaxed);

        if most == usize::MAX {
            return;
        }

        let (mut count, mut room) = (0, PICTURES_IN_ALL);

        self.list.retain(|clip| {
            if clip.pinned {
                return true;
            }

            let size = clip.path().and_then(|path| fs::metadata(path).ok()).map_or(0, |data| data.len());

            count += 1;

            // the last picture stays, however large it is
            let fits = count <= most && (count == 1 || size <= room);

            room = room.saturating_sub(size);

            fits
        });
    }

    /// Has the list written down. Nobody who holds it waits for the disk, and least of all somebody
    /// who has picked something and pastes it right away.
    fn save(&mut self) {
        self.turn += 1;

        *hold(&CHANGED.0) = true;

        CHANGED.1.notify_one();
    }

    pub fn copy_text(text: &str) {
        if !text.is_empty() {
            let clip = Self::write().add(Clip { text: String::from(text), ..Default::default() });

            offer(clip);
        }
    }

    /// Copies a PNG or JPEG file as a picture.
    pub fn copy_picture(path: &Path) {
        let held = hold(&PICTURES_HELD);

        let clip = fs::read(path)
            .and_then(|bytes| keep(&bytes))
            .map(|picture| Self::write().add(Clip { picture, ..Default::default() }));

        drop(held);

        match clip {
            Ok(clip) => offer(clip),
            Err(error) => eprintln!("amend4: could not copy {}: {error}", path.display()),
        }
    }

    /// Copies something again.
    pub fn pick(id: u64) {
        let mut clips = Self::write();

        if let Some(clip) = clips.list.iter().find(|clip| clip.id == id).cloned() {
            let clip = clips.add(clip);

            drop(clips);

            offer(clip);
        }
    }

    pub fn pin(id: u64) {
        let mut clips = Self::write();

        for clip in clips.list.iter_mut().filter(|clip| clip.id == id) {
            clip.pinned = !clip.pinned;
        }

        clips.save();
    }

    pub fn remove(id: u64) {
        let mut clips = Self::write();

        let first = clips.list.first().is_some_and(|clip| clip.id == id);

        clips.list.retain(|clip| clip.id != id);

        clips.save();

        drop(clips);

        // what is gone from the list cannot be pasted either
        if first {
            clear();
        }
    }

    /// Forgets everything that is not pinned.
    pub fn forget() {
        let mut clips = Self::write();

        clips.list.retain(|clip| clip.pinned);

        clips.save();

        drop(clips);

        clear();
    }

    /// Offers the last thing again, for when nobody else offers anything.
    ///
    /// Some programs take away what they offered before they offer something new, and that must not
    /// be replaced by something old.
    fn restore(turn: u64) {
        const MOMENT: Duration = Duration::from_millis(120);

        std::thread::sleep(MOMENT);

        let remote = hold(&REMOTE);

        if TURNS.load(Ordering::Relaxed) != turn {
            return;
        }

        let last = Self::read().list.first().cloned();

        if let Some(clip) = last {
            offer_to(remote.as_ref(), clip);
        }
    }
}

/// Keeps what is on the disk like the list, for as long as the shell runs.
fn write_down() {
    sweep();

    loop {
        let mut changed = hold(&CHANGED.0);

        while !*changed {
            changed = CHANGED.1.wait(changed).unwrap_or_else(PoisonError::into_inner);
        }

        *changed = false;

        drop(changed);

        // read as briefly as possible, since whatever is copied meanwhile waits for it
        let list = Clips::read().list.clone();

        if REMEMBER.load(Ordering::Relaxed) {
            let text = serde_json::to_string(&list).expect("clips are plain data");

            if let Err(error) = write_atomically(&index(), &text) {
                eprintln!("amend4: could not keep the clipboard: {error}");
            }
        }

        // that may have been turned off while it was written
        if !REMEMBER.load(Ordering::Relaxed) {
            let _ = fs::remove_file(index());
        }

        sweep();
    }
}

/// Deletes the pictures nothing refers to any more.
fn sweep() {
    let held = hold(&PICTURES_HELD);

    let used: BTreeSet<String> = Clips::read().list.iter().map(|clip| clip.picture.clone()).collect();

    for entry in fs::read_dir(folder()).into_iter().flatten().flatten() {
        let name = entry.file_name().to_string_lossy().into_owned();

        // only what this put here itself
        let ours = name.starts_with(PICTURE) && PICTURES.iter().any(|(_, end)| name.ends_with(end));

        if ours && !used.contains(&name) {
            let _ = fs::remove_file(entry.path());
        }
    }

    drop(held);
}

const PICTURE: &str = "picture-";

/// Writes a picture to its own file, named after what is in it, and says how that is called.
fn keep(bytes: &[u8]) -> std::io::Result<String> {
    let end = if bytes.starts_with(&[0xff, 0xd8]) { "jpg" } else { "png" };

    let mark = bytes.iter().fold(0xcbf2_9ce4_8422_2325_u64, |mark, byte| (mark ^ u64::from(*byte)).wrapping_mul(0x0100_0000_01b3));

    let name = format!("{PICTURE}{mark:016x}.{end}");
    let path = folder().join(&name);

    if !path.exists() {
        let temporary = path.with_extension("tmp");

        fs::write(&temporary, bytes)?;
        fs::rename(&temporary, &path)?;
    }

    Ok(name)
}

/// What another program offers.
enum Offer {
    Ext(ExtDataControlOfferV1),
    Wlr(ZwlrDataControlOfferV1),
}

impl Offer {
    /// The other end of what the program writes for this type.
    fn read(&self, kind: &str, wire: &Connection) -> std::io::Result<PipeReader> {
        let (reader, writer) = std::io::pipe()?;

        match self {
            Offer::Ext(offer) => offer.receive(String::from(kind), writer.as_fd()),
            Offer::Wlr(offer) => offer.receive(String::from(kind), writer.as_fd()),
        }

        wire.flush().map_err(std::io::Error::other)?;

        Ok(reader)
    }

    fn destroy(&self) {
        match self {
            Offer::Ext(offer) => offer.destroy(),
            Offer::Wlr(offer) => offer.destroy(),
        }
    }
}

type Types = Mutex<Vec<String>>;

/// The way to the compositor. Requests can come from any thread.
enum Way {
    Ext(ExtDataControlManagerV1, ExtDataControlDeviceV1),
    Wlr(ZwlrDataControlManagerV1, ZwlrDataControlDeviceV1),
}

struct Remote {
    wire: Connection,
    queue: QueueHandle<Watch>,
    way: Way,
}

static REMOTE: Mutex<Option<Remote>> = Mutex::new(None);

/// Offers something to every program that wants to paste.
fn offer(clip: Clip) {
    offer_to(hold(&REMOTE).as_ref(), clip);
}

fn offer_to(remote: Option<&Remote>, clip: Clip) {
    let Some(remote) = remote else {
        return with_wl_copy(&clip);
    };

    let types = clip.types();
    let clip = Arc::new(clip);

    match &remote.way {
        Way::Ext(manager, device) => {
            let source = manager.create_data_source(&remote.queue, clip);

            types.into_iter().for_each(|kind| source.offer(kind));

            device.set_selection(Some(&source));
        }
        Way::Wlr(manager, device) => {
            let source = manager.create_data_source(&remote.queue, clip);

            types.into_iter().for_each(|kind| source.offer(kind));

            device.set_selection(Some(&source));
        }
    }

    let _ = remote.wire.flush();
}

/// For compositors that let nobody else at the clipboard.
fn with_wl_copy(clip: &Clip) {
    use super::{quote, start};

    match clip.path() {
        Some(path) => start(&format!("wl-copy < {}", quote(&path.to_string_lossy()))),
        None => start(&format!("printf %s {} | wl-copy", quote(&clip.text))),
    }
}

/// Leaves nothing to paste. What is left in the list comes up as the next thing to be offered.
fn clear() {
    let remote = hold(&REMOTE);

    if let Some(remote) = remote.as_ref() {
        match &remote.way {
            Way::Ext(_, device) => device.set_selection(None),
            Way::Wlr(_, device) => device.set_selection(None),
        }

        let _ = remote.wire.flush();
    }
}

fn serve() -> Result<(), String> {
    let wire = Connection::connect_to_env().map_err(|error| error.to_string())?;

    let (globals, mut events): (_, EventQueue<Watch>) = registry_queue_init(&wire).map_err(|error| error.to_string())?;

    let queue = events.handle();

    let seat: wl_seat::WlSeat = globals.bind(&queue, 1..=1, ()).map_err(|error| error.to_string())?;

    let way = if let Ok(manager) = globals.bind::<ExtDataControlManagerV1, _, _>(&queue, 1..=1, ()) {
        let device = manager.get_data_device(&seat, &queue, ());

        Way::Ext(manager, device)
    } else if let Ok(manager) = globals.bind::<ZwlrDataControlManagerV1, _, _>(&queue, 1..=2, ()) {
        let device = manager.get_data_device(&seat, &queue, ());

        Way::Wlr(manager, device)
    } else {
        return Err(String::from("the compositor has no data control protocol"));
    };

    *hold(&REMOTE) = Some(Remote { wire: wire.clone(), queue, way });

    let mut watch = Watch { wire, over: false };

    while !watch.over {
        events.blocking_dispatch(&mut watch).map_err(|error| error.to_string())?;
    }

    Err(String::from("the compositor ended it"))
}

struct Watch {
    wire: Connection,
    over: bool,
}

impl Watch {
    /// Something else is on the clipboard now, or nothing at all.
    fn selected(&self, offered: Option<(Offer, Vec<String>)>) {
        let turn = TURNS.fetch_add(1, Ordering::Relaxed) + 1;

        let Some((offer, types)) = offered else {
            // from another thread, since this one has to go on and answer
            std::thread::spawn(move || Clips::restore(turn));

            return;
        };

        let has = |kind: &str| types.iter().any(|known| known == kind);

        // a text in several forms is still a text, and a picture often comes with the page it was on
        let read = if has(MARK) || has(SECRET) {
            None
        } else if let Some(kind) = TEXT.into_iter().find(|kind| has(kind)) {
            let text = offer.read(kind, &self.wire).ok();
            let files = has(FILES).then(|| offer.read(FILES, &self.wire).ok()).flatten();

            Some((text, files, None))
        } else {
            let picture = PICTURES.iter().find(|(kind, _)| has(kind)).and_then(|(kind, _)| offer.read(kind, &self.wire).ok());

            picture.map(|picture| (None, None, Some(picture)))
        };

        offer.destroy();

        if let Some((text, files, picture)) = read {
            // the program may take its time to write
            std::thread::spawn(move || {
                let text = text.and_then(|pipe| words(pipe)).unwrap_or_default();
                let files = files.and_then(|pipe| words(pipe)).unwrap_or_default();
                let bytes = picture.and_then(|pipe| whole(pipe, LARGEST_PICTURE));

                let _held = hold(&PICTURES_HELD);

                let picture = bytes.and_then(|bytes| keep(&bytes).ok()).unwrap_or_default();

                let clip = Clip { text, files, picture, ..Default::default() };

                if !clip.text.trim().is_empty() || !clip.picture.is_empty() {
                    Clips::write().add(clip);
                }
            });
        }
    }
}

/// Some programs hand over a pipe that takes only as much as fits into it, and a longer text would
/// end there.
fn waits(pipe: &impl AsRawFd) {
    // SAFETY: reads and sets the flags of a pipe this holds
    unsafe {
        let flags = libc::fcntl(pipe.as_raw_fd(), libc::F_GETFL);

        if flags >= 0 {
            libc::fcntl(pipe.as_raw_fd(), libc::F_SETFL, flags & !libc::O_NONBLOCK);
        }
    }
}

/// All a program writes, unless that is nothing or too much.
fn whole(pipe: impl Read, most: u64) -> Option<Vec<u8>> {
    let mut bytes = Vec::new();

    pipe.take(most + 1).read_to_end(&mut bytes).ok()?;

    (!bytes.is_empty() && bytes.len() as u64 <= most).then_some(bytes)
}

fn words(pipe: impl Read) -> Option<String> {
    String::from_utf8(whole(pipe, LONGEST_TEXT)?).ok().map(|text| text.trim_end_matches('\0').to_owned())
}

impl Dispatch<wl_registry::WlRegistry, GlobalListContents> for Watch {
    fn event(
        _: &mut Self,
        _: &wl_registry::WlRegistry,
        _: wl_registry::Event,
        _: &GlobalListContents,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
    }
}

impl Dispatch<wl_seat::WlSeat, ()> for Watch {
    fn event(_: &mut Self, _: &wl_seat::WlSeat, _: wl_seat::Event, (): &(), _: &Connection, _: &QueueHandle<Self>) {}
}

/// The two protocols say the same with other names.
macro_rules! protocol {
    ($way:ident, $manager:ident, $device:ident in $devices:ident, $offer:ident in $offers:ident, $source:ident in $sources:ident) => {
        impl Dispatch<$manager, ()> for Watch {
            fn event(
                _: &mut Self,
                _: &$manager,
                _: <$manager as Proxy>::Event,
                (): &(),
                _: &Connection,
                _: &QueueHandle<Self>,
            ) {
            }
        }

        impl Dispatch<$offer, Types> for Watch {
            fn event(
                _: &mut Self,
                _: &$offer,
                event: $offers::Event,
                types: &Types,
                _: &Connection,
                _: &QueueHandle<Self>,
            ) {
                if let $offers::Event::Offer { mime_type } = event {
                    types.lock().unwrap_or_else(PoisonError::into_inner).push(mime_type);
                }
            }
        }

        impl Dispatch<$device, ()> for Watch {
            fn event(
                watch: &mut Self,
                _: &$device,
                event: $devices::Event,
                (): &(),
                _: &Connection,
                _: &QueueHandle<Self>,
            ) {
                match event {
                    $devices::Event::Selection { id } => watch.selected(id.map(|offer| {
                        let types = offer
                            .data::<Types>()
                            .map(|types| types.lock().unwrap_or_else(PoisonError::into_inner).clone())
                            .unwrap_or_default();

                        (Offer::$way(offer), types)
                    })),
                    $devices::Event::PrimarySelection { id: Some(offer) } => offer.destroy(),
                    $devices::Event::Finished => watch.over = true,
                    _ => {}
                }
            }

            event_created_child!(Watch, $device, [$devices::EVT_DATA_OFFER_OPCODE => ($offer, Types::default())]);
        }

        impl Dispatch<$source, Arc<Clip>> for Watch {
            fn event(
                _: &mut Self,
                source: &$source,
                event: $sources::Event,
                clip: &Arc<Clip>,
                _: &Connection,
                _: &QueueHandle<Self>,
            ) {
                match event {
                    $sources::Event::Send { mime_type, fd } => {
                        let clip = Arc::clone(clip);

                        // a program that reads slowly must not hold up the others
                        std::thread::spawn(move || {
                            waits(&fd);

                            let _ = fs::File::from(fd).write_all(&clip.content(&mime_type));
                        });
                    }
                    $sources::Event::Cancelled => source.destroy(),
                    _ => {}
                }
            }
        }
    };
}

protocol!(
    Ext,
    ExtDataControlManagerV1,
    ExtDataControlDeviceV1 in ext_data_control_device_v1,
    ExtDataControlOfferV1 in ext_data_control_offer_v1,
    ExtDataControlSourceV1 in ext_data_control_source_v1
);

protocol!(
    Wlr,
    ZwlrDataControlManagerV1,
    ZwlrDataControlDeviceV1 in zwlr_data_control_device_v1,
    ZwlrDataControlOfferV1 in zwlr_data_control_offer_v1,
    ZwlrDataControlSourceV1 in zwlr_data_control_source_v1
);

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_clip_is_offered_as_what_it_is() {
        let files = Clip {
            text: String::from("/home/me/a b.txt"),
            files: String::from("file:///home/me/a%20b.txt\r\nfile:///home/me/c\r\n"),
            ..Default::default()
        };

        assert!(files.types().contains(&String::from(FILES)));
        assert!(!files.types().iter().any(|kind| kind.starts_with("image/")));

        assert_eq!(files.content("UTF8_STRING"), b"/home/me/a b.txt");
        assert_eq!(files.content(GNOME_FILES), b"copy\nfile:///home/me/a%20b.txt\nfile:///home/me/c");

        let picture = Clip { picture: String::from("picture-1.jpg"), ..Default::default() };

        assert_eq!(picture.types(), ["image/jpeg", MARK]);
    }

    #[test]
    fn a_long_text_goes_through_a_pipe_that_would_not_wait() {
        let (mut reader, writer) = std::io::pipe().unwrap();

        unsafe { libc::fcntl(writer.as_raw_fd(), libc::F_SETFL, libc::O_NONBLOCK) };

        let long = vec![b'a'; 300 * 1024];
        let sent = long.clone();

        let sending = std::thread::spawn(move || {
            waits(&writer);

            let mut writer = writer;

            writer.write_all(&sent)
        });

        std::thread::sleep(Duration::from_millis(30));

        let mut came = Vec::new();

        reader.read_to_end(&mut came).unwrap();

        assert!(sending.join().unwrap().is_ok());
        assert_eq!(came.len(), long.len());
    }

    #[test]
    fn too_much_is_not_kept() {
        assert_eq!(whole(&b"abc"[..], 3), Some(b"abc".to_vec()));
        assert_eq!(whole(&b"abcd"[..], 3), None);
        assert_eq!(whole(&b""[..], 3), None);
        assert_eq!(words(&b"text\0"[..]), Some(String::from("text")));
        assert_eq!(words(&[0xff, 0xfe, 0x00][..]), None);
    }
}
