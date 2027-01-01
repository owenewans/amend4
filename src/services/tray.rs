//! The system tray: programs register here as StatusNotifierItems, some with a menu.

use std::fs::File;
use std::io::BufWriter;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use amane::{Argument, Bus, Service, Value, arguments};

use crate::paths;
use crate::services::held::shared;

use super::discord;
use super::track::hash;

const WATCHER: &str = "org.kde.StatusNotifierWatcher";
const WATCHER_PATH: &str = "/StatusNotifierWatcher";
const ITEM: &str = "org.kde.StatusNotifierItem";
const MENU: &str = "com.canonical.dbusmenu";

/// What the watcher can do.
const MEMBERS: &str = r#"
    <method name="RegisterStatusNotifierItem"><arg name="service" type="s" direction="in"/></method>
    <method name="RegisterStatusNotifierHost"><arg name="service" type="s" direction="in"/></method>
    <property name="RegisteredStatusNotifierItems" type="as" access="read"/>
    <property name="IsStatusNotifierHostRegistered" type="b" access="read"/>
    <property name="ProtocolVersion" type="i" access="read"/>
    <signal name="StatusNotifierItemRegistered"><arg type="s"/></signal>
    <signal name="StatusNotifierItemUnregistered"><arg type="s"/></signal>
    <signal name="StatusNotifierHostRegistered"/>"#;

#[derive(Clone, PartialEq, Default)]
pub struct Item {
    /// The bus name and object path, as registered.
    pub service: String,
    pub path: String,
    pub title: String,
    pub icon: Option<PathBuf>,
    pub before: Option<PathBuf>,
    pub menu: String,
    /// The item has no action of its own, only a menu.
    pub only_menu: bool,
    pub wants_attention: bool,
}

#[derive(Clone, PartialEq, Default)]
pub struct Entry {
    pub id: i32,
    pub label: String,
    pub enabled: bool,
    pub separator: bool,
    /// None when it cannot be checked.
    pub checked: Option<bool>,
    pub children: Vec<Entry>,
}

#[derive(Default)]
pub struct Tray {
    pub items: Vec<Item>,

    /// The menu being shown: its item and entries.
    pub menu: Option<(Item, Vec<Entry>)>,
    /// The submenus opened inside it, outermost first.
    pub trail: Vec<i32>,
}

#[derive(Default)]
struct Registered {
    service: String,
    path: String,
    owner: String,
    turn: Mutex<()>,
    is_waiting: AtomicBool,
}

impl Registered {
    fn is_at(&self, service: &str, path: &str) -> bool {
        self.service == service && self.path == path
    }

    fn sent(&self, sender: &str, path: &str) -> bool {
        self.path == path && (self.owner == sender || self.service == sender)
    }
}

static REGISTERED: Mutex<Vec<Arc<Registered>>> = Mutex::new(Vec::new());

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

fn registered() -> Vec<Arc<Registered>> {
    lock(&REGISTERED).clone()
}

fn register(service: String, path: String, owner: &str) -> Arc<Registered> {
    let mut all = lock(&REGISTERED);

    let known = all.iter().position(|item| item.is_at(&service, &path));

    if let Some(at) = known
        && all[at].owner == owner
    {
        return all[at].clone();
    }

    let new = Arc::new(Registered { service, path, owner: String::from(owner), ..Registered::default() });

    match known {
        Some(at) => all[at] = new.clone(),
        None => all.push(new.clone()),
    }

    new
}

shared!(Tray);

impl Service for Tray {
    fn new() -> Self {
        Self::default()
    }

    fn listen() {
        let bus = Bus::session();

        let methods = bus.methods(WATCHER_PATH, WATCHER);
        let properties = bus.methods(WATCHER_PATH, "org.freedesktop.DBus.Properties");

        super::describe(WATCHER_PATH, WATCHER, MEMBERS);

        // another bar already has the tray
        if !bus.own(WATCHER) {
            return;
        }

        bus.own(&format!("org.kde.StatusNotifierHost-{}", std::process::id()));

        std::thread::spawn(move || answer_properties(properties));
        std::thread::spawn(poll);
        std::thread::spawn(follow_changes);
        std::thread::spawn(follow_owners);

        bus.emit(WATCHER_PATH, WATCHER, "StatusNotifierHostRegistered", &[]);

        for method in methods {
            // answered first: many programs wait for it, and cannot say anything about themselves until then
            method.reply(&[]);

            if method.name() == "RegisterStatusNotifierItem" {
                let name = method.arguments().first().map_or("", Value::text);

                let (service, path) = address(name, method.sender());

                let name = format!("{service}{path}");

                let item = register(service, path, method.sender());

                bus.emit(WATCHER_PATH, WATCHER, "StatusNotifierItemRegistered", &arguments![name]);

                look_soon(&item);
            }
        }
    }
}

/// Programs register with a bus name, an object path, or both in one.
fn address(name: &str, sender: &str) -> (String, String) {
    if name.starts_with('/') {
        return (String::from(sender), String::from(name));
    }

    match name.find('/') {
        Some(at) => (String::from(&name[..at]), String::from(&name[at..])),
        None => (String::from(name), String::from("/StatusNotifierItem")),
    }
}

fn answer_properties(calls: impl Iterator<Item = amane::Method>) {
    let value = |name: &str| match name {
        "RegisteredStatusNotifierItems" => {
            Argument::TextList(registered().iter().map(|item| format!("{}{}", item.service, item.path)).collect())
        }
        "IsStatusNotifierHostRegistered" => Argument::Bool(true),
        _ => Argument::Int(0),
    };

    for call in calls {
        match call.name() {
            "Get" => {
                let name = call.arguments().get(1).map_or("", Value::text);

                call.reply(&[Argument::Variant(Box::new(value(name)))]);
            }
            "GetAll" => {
                let names = ["RegisteredStatusNotifierItems", "IsStatusNotifierHostRegistered", "ProtocolVersion"];

                call.reply(&[Argument::Map(names.map(|name| (String::from(name), value(name))).into())]);
            }
            _ => call.reply(&[]),
        }
    }
}

fn poll() {
    loop {
        std::thread::sleep(Duration::from_secs(2));

        registered().iter().for_each(look_soon);
    }
}

fn follow_changes() {
    for signal in Bus::session().every_signal(ITEM) {
        registered().iter().filter(|item| item.sent(signal.sender(), signal.path())).for_each(look_soon);
    }
}

fn follow_owners() {
    for signal in Bus::session().signals("org.freedesktop.DBus", "NameOwnerChanged") {
        let name = signal.arguments().first().map_or("", Value::text);

        registered().iter().filter(|item| item.owner == name || item.service == name).for_each(look_soon);
    }
}

fn look_soon(item: &Arc<Registered>) {
    if item.is_waiting.swap(true, Ordering::AcqRel) {
        return;
    }

    let item = item.clone();

    std::thread::spawn(move || {
        let _turn = lock(&item.turn);

        item.is_waiting.store(false, Ordering::Release);

        look(&item);
    });
}

fn look(item: &Arc<Registered>) {
    let bus = Bus::session();

    let answer = bus.call(&item.service, &item.path, "org.freedesktop.DBus.Properties", "GetAll", &arguments![ITEM]);

    if matches!(answer, Value::Map(_)) {
        let is_shown = answer.get("Status").text() != "Passive";

        put(item, is_shown.then(|| read_item(item.service.clone(), item.path.clone(), &answer)));

        return;
    }

    // a busy program keeps its place, only one that is gone loses it
    if is_there(&item.service) {
        return;
    }

    put(item, None);

    let mut all = lock(&REGISTERED);

    let Some(at) = all.iter().position(|known| Arc::ptr_eq(known, item)) else {
        return;
    };

    all.remove(at);

    drop(all);

    bus.emit(WATCHER_PATH, WATCHER, "StatusNotifierItemUnregistered", &arguments![format!("{}{}", item.service, item.path)]);
}

fn put(item: &Arc<Registered>, new: Option<Item>) {
    let all = registered();

    if !all.iter().any(|known| Arc::ptr_eq(known, item)) {
        return;
    }

    let order: Vec<(&str, &str)> = all.iter().map(|known| (known.service.as_str(), known.path.as_str())).collect();

    if placed(&Tray::read().items, &order, (&item.service, &item.path), new.clone()).is_none() {
        return;
    }

    let mut tray = Tray::write();

    if let Some(items) = placed(&tray.items, &order, (&item.service, &item.path), new) {
        tray.items = items;
    }
}

fn placed(items: &[Item], order: &[(&str, &str)], (service, path): (&str, &str), new: Option<Item>) -> Option<Vec<Item>> {
    let old = items.iter().find(|item| item.service == service && item.path == path);

    let new = new.map(|new| {
        let before = old.and_then(|old| if old.icon == new.icon { old.before.clone() } else { old.icon.clone() });

        Item { before, ..new }
    });

    if old == new.as_ref() {
        return None;
    }

    let mut items: Vec<Item> = items.iter().filter(|item| item.service != service || item.path != path).cloned().chain(new).collect();

    items.sort_by_key(|item| order.iter().position(|(service, path)| item.service == *service && item.path == *path));

    Some(items)
}

fn is_there(service: &str) -> bool {
    const BUS: &str = "org.freedesktop.DBus";

    Bus::session().call(BUS, "/org/freedesktop/DBus", BUS, "NameHasOwner", &arguments![service]).bool()
}

fn read_item(service: String, path: String, answer: &Value) -> Item {
    let text = |name: &str| String::from(answer.get(name).text());

    let wants_attention = answer.get("Status").text() == "NeedsAttention";

    let icon = |kind: &str| {
        find_icon(&text(&format!("{kind}Name")), &text("IconThemePath"))
            .or_else(|| {
                let (width, height, colors) = largest_pixels(answer.get(&format!("{kind}Pixmap")))?;

                let known = if discord::is_it(answer.get("Id").text()) { discord::sign(width, height, &colors) } else { None };

                known.or_else(|| save_pixels((width, height, colors)))
            })
    };

    let attention = if wants_attention { icon("AttentionIcon") } else { None };

    // the tooltip is (icon name, pixels, title, text)
    let tooltip = answer.get("ToolTip").list().get(2).map_or("", Value::text);

    let title = [tooltip, answer.get("Title").text(), answer.get("Id").text()]
        .into_iter()
        .find(|title| !title.is_empty())
        .unwrap_or("");

    Item {
        icon: attention.or_else(|| icon("Icon")),
        before: None,
        title: String::from(title),
        menu: text("Menu"),
        only_menu: answer.get("ItemIsMenu").bool(),
        wants_attention,
        service,
        path,
    }
}

fn find_icon(name: &str, extra: &str) -> Option<PathBuf> {
    if name.is_empty() {
        return None;
    }

    if name.starts_with('/') {
        return Some(PathBuf::from(name)).filter(|path| path.is_file()).map(larger);
    }

    let file = |folder: &Path, kind: &str| Some(folder.join(format!("{name}.{kind}"))).filter(|path| path.is_file());

    let named = |folder: &Path| file(folder, "svg").or_else(|| file(folder, "png"));

    if !extra.is_empty()
        && let Some(found) = named(Path::new(extra)).or_else(|| search(Path::new(extra), &named))
    {
        return Some(larger(found));
    }

    let data = std::env::var("XDG_DATA_DIRS").unwrap_or_else(|_| String::from("/usr/local/share:/usr/share"));

    let mut roots = vec![paths::home().join(".local/share/icons"), paths::home().join(".icons")];

    roots.extend(data.split(':').map(|folder| Path::new(folder).join("icons")));

    const DRAWN: &[&str] = &["22x22", "24x24", "scalable", "32x32", "48x48", "symbolic", "128x128", "256x256"];
    const PAINTED: &[&str] = &["128x128", "64x64", "256x256", "512x512", "48x48", "32x32", "24x24", "22x22", "16x16"];

    for (ending, sizes) in [("svg", DRAWN), ("png", PAINTED)] {
        for root in &roots {
            for theme in ["Papirus-Dark", "Papirus", "breeze-dark", "Adwaita", "hicolor"] {
                let theme = root.join(theme);

                for size in sizes {
                    for kind in ["status", "panel", "apps", "devices"] {
                        if let Some(found) = file(&theme.join(size).join(kind), ending) {
                            return Some(found);
                        }
                    }
                }
            }
        }
    }

    named(Path::new("/usr/share/pixmaps")).map(larger)
}

fn larger(path: PathBuf) -> PathBuf {
    const MOST: u32 = 512;

    let is_png = |path: &Path| path.extension().is_some_and(|ending| ending == "png");

    let parts = path.file_stem().and_then(|name| name.to_str()).and_then(|name| {
        let end = name.rfind(|letter: char| letter.is_ascii_digit())? + 1;
        let start = name[..end].rfind(|letter: char| !letter.is_ascii_digit()).map_or(0, |last| last + 1);

        let side: u32 = name[start..end].parse().ok()?;

        (16..MOST).contains(&side).then(|| (String::from(&name[..start]), side, String::from(&name[end..])))
    });

    let (Some((before, side, after)), true, Some(folder)) = (parts, is_png(&path), path.parent()) else {
        return path;
    };

    let others = std::fs::read_dir(folder).into_iter().flatten().flatten().map(|entry| entry.path()).filter(|other| is_png(other));

    let best = others
        .filter_map(|other| {
            let size: u32 = other.file_stem()?.to_str()?.strip_prefix(before.as_str())?.strip_suffix(after.as_str())?.parse().ok()?;

            (side + 1..=MOST).contains(&size).then_some((size, other))
        })
        .max_by_key(|(size, _)| *size);

    best.map_or(path, |(_, other)| other)
}

fn width_of(path: &Path) -> u32 {
    if path.extension().is_some_and(|ending| ending == "svg") {
        return u32::MAX;
    }

    File::open(path).ok().and_then(|file| Some(png::Decoder::new(std::io::BufReader::new(file)).read_info().ok()?.info().width)).unwrap_or(0)
}

// an icon theme of the program's own is only a few folders deep
fn search(folder: &Path, named: &impl Fn(&Path) -> Option<PathBuf>) -> Option<PathBuf> {
    let mut all = Vec::new();
    let mut folders = vec![(folder.to_path_buf(), 0)];

    while let Some((folder, depth)) = folders.pop() {
        for entry in std::fs::read_dir(&folder).into_iter().flatten().flatten() {
            let path = entry.path();

            if depth < 4 && path.is_dir() {
                all.extend(named(&path));

                folders.push((path, depth + 1));
            }
        }
    }

    all.into_iter().max_by_key(|path| width_of(path))
}

type Pixels = (u32, u32, Vec<u8>);

fn largest_pixels(pictures: &Value) -> Option<Pixels> {
    let (width, height, pixels) = pictures
        .list()
        .iter()
        .filter_map(|picture| {
            let [width, height, pixels] = picture.list() else {
                return None;
            };

            let (width, height) = (width.number() as u32, height.number() as u32);

            let fits = width > 0 && height > 0 && width <= 1024 && height <= 1024;

            (fits && pixels.list().len() == (width * height * 4) as usize).then_some((width, height, pixels.list()))
        })
        .max_by_key(|(width, _, _)| *width)?;

    let colors = pixels.chunks_exact(4).flat_map(|pixel| [1, 2, 3, 0].map(|channel: usize| pixel[channel].number() as u8)).collect();

    Some((width, height, colors))
}

fn save_pixels((width, height, colors): Pixels) -> Option<PathBuf> {
    // named after its contents, because a changed picture needs a new path to be drawn
    let name = colors.iter().fold(hash(&format!("{width}x{height}")), |hash, byte| {
        (hash ^ u64::from(*byte)).wrapping_mul(0x0100_0000_01b3)
    });

    let path = paths::cache("tray").join(format!("{name:016x}.png"));

    if path.is_file() {
        return Some(path);
    }

    std::fs::create_dir_all(path.parent()?).ok()?;

    let mut encoder = png::Encoder::new(BufWriter::new(File::create(&path).ok()?), width, height);

    encoder.set_color(png::ColorType::Rgba);

    encoder.write_header().ok()?.write_image_data(&colors).ok()?;

    Some(path)
}

pub fn activate(item: &Item) {
    let item = item.clone();

    std::thread::spawn(move || Bus::session().call(&item.service, &item.path, ITEM, "Activate", &arguments![0, 0]));
}

pub fn open_menu(item: &Item) {
    let item = item.clone();

    std::thread::spawn(move || {
        let bus = Bus::session();

        bus.call(&item.service, &item.menu, MENU, "AboutToShow", &arguments![0]);

        let answer = bus.call(&item.service, &item.menu, MENU, "GetLayout", &arguments![0, -1, Vec::<String>::new()]);

        // (revision, (id, properties, children))
        let entries = answer.list().get(1).map(|root| read_entry(root).children).unwrap_or_default();

        let mut tray = Tray::write();

        tray.trail.clear();
        tray.menu = Some((item, entries));
    });
}

fn read_entry(node: &Value) -> Entry {
    let [id, properties, children] = node.list() else {
        return Entry::default();
    };

    // everything is on unless the program says otherwise
    let is_on = |name: &str| !matches!(properties.get(name), Value::Bool(false));

    Entry {
        id: id.number() as i32,
        label: clean_label(properties.get("label").text()),
        enabled: is_on("enabled"),
        separator: properties.get("type").text() == "separator",
        checked: (!properties.get("toggle-type").text().is_empty())
            .then(|| properties.get("toggle-state").number() == 1.0),
        children: children
            .list()
            .iter()
            .filter(|child| !matches!(child.list().get(1).map(|p| p.get("visible")), Some(Value::Bool(false))))
            .map(read_entry)
            .collect(),
    }
}

// one underscore marks the shortcut letter, two mean a real one
fn clean_label(label: &str) -> String {
    label.replace("__", "\u{1}").replace('_', "").replace('\u{1}', "_")
}

pub fn choose(item: &Item, id: i32) {
    let item = item.clone();

    std::thread::spawn(move || {
        let data = Argument::Variant(Box::new(Argument::Int(0)));

        Bus::session().call(
            &item.service,
            &item.menu,
            MENU,
            "Event",
            &[Argument::Int(id), Argument::from("clicked"), data, Argument::Unsigned(0)],
        );
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn items_register_in_three_ways() {
        let pair = |service: &str, path: &str| (String::from(service), String::from(path));

        assert_eq!(address("/org/ayatana/item", ":1.5"), pair(":1.5", "/org/ayatana/item"));
        assert_eq!(address("org.app", ":1.5"), pair("org.app", "/StatusNotifierItem"));
        assert_eq!(address(":1.9/Item", ":1.5"), pair(":1.9", "/Item"));
    }

    fn item(service: &str, icon: &str) -> Item {
        Item {
            service: String::from(service),
            path: String::from("/a"),
            icon: Some(PathBuf::from(icon)),
            ..Item::default()
        }
    }

    #[test]
    fn a_changed_icon_remembers_the_one_before() {
        let order = [("one", "/a"), ("two", "/a")];

        let items = placed(&[], &order, ("two", "/a"), Some(item("two", "quiet"))).unwrap();
        let items = placed(&items, &order, ("one", "/a"), Some(item("one", "logo"))).unwrap();

        assert_eq!(items.iter().map(|item| item.service.as_str()).collect::<Vec<_>>(), ["one", "two"]);

        assert!(placed(&items, &order, ("two", "/a"), Some(item("two", "quiet"))).is_none());

        let items = placed(&items, &order, ("two", "/a"), Some(item("two", "speaking"))).unwrap();

        assert_eq!(items[1].before.as_deref(), Some(Path::new("quiet")));
        assert!(placed(&items, &order, ("two", "/a"), Some(item("two", "speaking"))).is_none());

        let items = placed(&items, &order, ("two", "/a"), None).unwrap();

        assert!(items == [item("one", "logo")]);
        assert!(placed(&items, &order, ("two", "/a"), None).is_none());
    }

    #[test]
    fn a_signal_belongs_to_the_program_that_sent_it() {
        let item = Registered { service: String::from("org.app-1"), path: String::from("/a"), owner: String::from(":1.5"), ..Registered::default() };

        assert!(item.sent(":1.5", "/a"));
        assert!(!item.sent(":1.6", "/a") && !item.sent(":1.5", "/b"));
    }

    #[test]
    fn a_small_picture_gives_way_to_the_largest_of_its_kind() {
        let folder = std::env::temp_dir().join(format!("amend4-tray-{}", std::process::id()));

        std::fs::create_dir_all(&folder).unwrap();

        for name in ["logo-32.png", "logo-32-white.png", "logo-128-white.png", "logo-512-white.png", "logo-1024-white.png", "logo-256.png", "tray4.png", "tray64.png"] {
            std::fs::write(folder.join(name), "").unwrap();
        }

        let found = |name: &str| larger(folder.join(name)).file_name().unwrap().to_string_lossy().into_owned();

        assert_eq!(found("logo-32-white.png"), "logo-512-white.png");
        assert_eq!(found("logo-32.png"), "logo-256.png");
        assert_eq!(found("logo-512-white.png"), "logo-512-white.png");
        assert_eq!(found("tray4.png"), "tray4.png");
        assert_eq!(found("logo-32.svg"), "logo-32.svg");
        assert_eq!(found("logo.png"), "logo.png");

        std::fs::remove_dir_all(&folder).unwrap();
    }

    #[test]
    fn menu_labels_lose_their_shortcut_marks() {
        assert_eq!(clean_label("_Quit my__app"), "Quit my_app");
    }
}
