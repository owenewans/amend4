//! The network, from whoever looks after it here: NetworkManager or iwd. Without either there is still
//! what the kernel knows.

use std::fs;
use std::path::Path;
use std::sync::{Mutex, Once, PoisonError};
use std::time::Duration;

use amane::{Argument, Bus, Service, Value};

use super::notify::Note;
use crate::i18n::t;
use crate::services::held::{held, shared};
use crate::ui::{icons, wifi_icon};

pub use amane::Link;

/// A wireless network in reach.
#[derive(Clone, PartialEq, Default, Debug)]
pub struct Point {
    pub ssid: String,
    /// From 0 to 100.
    pub strength: u8,
    pub secured: bool,
    /// The one in use.
    pub active: bool,
    /// Its password is known already.
    pub saved: bool,
}

#[derive(Clone, PartialEq, Default, Debug)]
pub struct State {
    pub link: Link,
    /// The name of the wireless network in use.
    pub ssid: String,
    pub strength: u8,
    /// Whether anybody is there who can change something.
    pub managed: bool,
    pub wifi_enabled: bool,
    pub connecting: bool,
    pub points: Vec<Point>,
}

impl State {
    pub fn connected(&self) -> bool {
        self.link != Link::Offline
    }

    /// The symbol for it, and a name when there is one worth telling.
    pub fn looks(&self) -> (&'static str, &str) {
        match self.link {
            Link::Wifi if self.ssid.is_empty() => (wifi_icon(self.strength), t("Connected", "Подключено")),
            Link::Wifi => (wifi_icon(self.strength), &self.ssid),
            Link::Wired => (icons::LAN, t("Wired", "По кабелю")),
            Link::Other => (icons::VPN_KEY, t("Connected", "Подключено")),
            Link::Offline => (icons::WIFI_OFF, t("Offline", "Нет сети")),
        }
    }
}

#[derive(Clone, Copy, PartialEq, Default)]
enum Keeper {
    /// amane follows it by itself.
    NetworkManager,
    Iwd,
    #[default]
    Nobody,
}

#[derive(Default)]
pub struct Network {
    keeper: Keeper,
    state: State,
}

shared!(Network);

impl Service for Network {
    fn new() -> Self {
        let keeper = Keeper::find();

        Self { keeper, state: keeper.look() }
    }

    fn listen() {
        /// Rounds, a second each, until it is looked again who is there.
        const AGAIN: u32 = 5;

        for round in 1_u32.. {
            std::thread::sleep(Duration::from_secs(1));

            let before = Self::read().keeper;

            let keeper = if round % AGAIN == 0 { Keeper::find() } else { before };

            renew(keeper);
        }
    }
}

/// Writes only what is new, as every writing draws the bar again.
fn renew(keeper: Keeper) {
    let state = keeper.look();

    let known = Network::read();
    let same = known.keeper == keeper && known.state == state;

    drop(known);

    if !same {
        *Network::write() = Network { keeper, state };
    }
}

impl Network {
    pub fn now() -> State {
        let network = Self::read();

        if network.keeper == Keeper::NetworkManager { by_manager() } else { network.state.clone() }
    }

    fn keeper() -> Keeper {
        Self::read().keeper
    }

    pub fn scan() {
        match Self::keeper() {
            Keeper::NetworkManager => amane::Network::scan(),
            Keeper::Iwd => iwd::scan(),
            Keeper::Nobody => {}
        }
    }

    pub fn connect(ssid: &str, password: Option<&str>) {
        match Self::keeper() {
            Keeper::NetworkManager => amane::Network::connect(ssid, password),
            Keeper::Iwd => iwd::connect(ssid, password),
            Keeper::Nobody => {}
        }
    }

    pub fn disconnect() {
        match Self::keeper() {
            Keeper::NetworkManager => amane::Network::disconnect(),
            Keeper::Iwd => iwd::disconnect(),
            Keeper::Nobody => {}
        }
    }

    pub fn set_wifi(enabled: bool) {
        match Self::keeper() {
            Keeper::NetworkManager => amane::Network::set_wifi(enabled),
            Keeper::Iwd => iwd::set_wifi(enabled),
            Keeper::Nobody => {}
        }
    }
}

const BUS: &str = "org.freedesktop.DBus";
const BUS_PATH: &str = "/org/freedesktop/DBus";

impl Keeper {
    /// NetworkManager goes first, as it can have iwd work for it.
    fn find() -> Self {
        let runs = |name: &str| Bus::system().call(BUS, BUS_PATH, BUS, "NameHasOwner", &[Argument::from(name)]).bool();

        match () {
            () if runs("org.freedesktop.NetworkManager") => Self::NetworkManager,
            () if runs(iwd::NAME) => Self::Iwd,
            () => Self::Nobody,
        }
    }

    fn look(self) -> State {
        match self {
            Self::NetworkManager => State::default(),
            Self::Iwd => iwd::look(),
            Self::Nobody => by_kernel(),
        }
    }
}

fn by_manager() -> State {
    let network = held::<amane::Network>();

    let points = network.access_points().iter().map(|point| Point {
        ssid: String::from(point.ssid()),
        strength: point.strength(),
        secured: point.secured(),
        active: point.active(),
        saved: point.saved(),
    });

    State {
        link: network.link(),
        ssid: String::from(network.ssid()),
        strength: network.strength(),
        managed: true,
        wifi_enabled: network.wifi_enabled(),
        connecting: network.connecting(),
        points: points.collect(),
    }
}

/// How the machine is connected, from the way packets go when no other way is known.
fn by_kernel() -> State {
    let text = |path: &str| fs::read_to_string(path).unwrap_or_default();

    let way = way_out(&text("/proc/net/route")).or_else(|| way_out_v6(&text("/proc/net/ipv6_route")));

    let Some(card) = way else {
        return State::default();
    };

    let link = kind(&Path::new("/sys/class/net").join(&card));

    let strength = if link == Link::Wifi { signal(&text("/proc/net/wireless"), &card).unwrap_or(100) } else { 0 };

    State { link, strength, ..State::default() }
}

fn kind(card: &Path) -> Link {
    let about = fs::read_to_string(card.join("uevent")).unwrap_or_default();

    let kind = about.lines().find_map(|line| line.strip_prefix("DEVTYPE=")).unwrap_or("");

    match kind {
        "wlan" => Link::Wifi,
        "bridge" | "bond" | "vlan" => Link::Wired,
        _ if card.join("wireless").exists() => Link::Wifi,
        // a tunnel has no hardware behind it
        _ if card.join("device").exists() || !card.exists() => Link::Wired,
        _ => Link::Other,
    }
}

const UP: u32 = 1;

fn way_out(routes: &str) -> Option<String> {
    routes
        .lines()
        .skip(1)
        .filter_map(|line| {
            let fields: Vec<&str> = line.split_whitespace().collect();

            let &[card, to, _, flags, _, _, metric, mask, ..] = fields.as_slice() else {
                return None;
            };

            let up = u32::from_str_radix(flags, 16).ok()? & UP != 0;

            let anywhere = to == "00000000" && mask == "00000000";

            (up && anywhere).then_some((metric.parse::<u32>().ok()?, String::from(card)))
        })
        .min()
        .map(|(_, card)| card)
}

fn way_out_v6(routes: &str) -> Option<String> {
    const REJECTED: u32 = 0x200;

    routes
        .lines()
        .filter_map(|line| {
            let fields: Vec<&str> = line.split_whitespace().collect();

            let &[to, length, _, _, _, metric, _, _, flags, card] = fields.as_slice() else {
                return None;
            };

            let flags = u32::from_str_radix(flags, 16).ok()?;

            let anywhere = length == "00" && to.bytes().all(|sign| sign == b'0');

            (anywhere && flags & UP != 0 && flags & REJECTED == 0 && card != "lo")
                .then_some((u32::from_str_radix(metric, 16).ok()?, String::from(card)))
        })
        .min()
        .map(|(_, card)| card)
}

fn signal(cards: &str, card: &str) -> Option<u8> {
    let line = cards.lines().find_map(|line| line.trim_start().strip_prefix(card)?.strip_prefix(':'))?;

    let level: f64 = line.split_whitespace().nth(2)?.trim_end_matches('.').parse().ok()?;

    Some(share(level))
}

/// How good a signal is, from its strength in dBm.
fn share(level: f64) -> u8 {
    (2.0 * (level + 100.0)).clamp(0.0, 100.0) as u8
}

mod iwd {
    use super::*;

    pub const NAME: &str = "net.connman.iwd";

    const MANAGER: &str = "net.connman.iwd.AgentManager";
    const MANAGER_PATH: &str = "/net/connman/iwd";

    const ADAPTER: &str = "net.connman.iwd.Adapter";
    const DEVICE: &str = "net.connman.iwd.Device";
    const STATION: &str = "net.connman.iwd.Station";
    const NETWORK: &str = "net.connman.iwd.Network";
    const KNOWN: &str = "net.connman.iwd.KnownNetwork";

    /// Whoever it asks for passwords, which is this shell while it connects.
    const AGENT: &str = "net.connman.iwd.Agent";
    const AGENT_PATH: &str = "/org/amend4/wifi";

    /// The password to answer with.
    static PASSWORD: Mutex<Option<String>> = Mutex::new(None);

    /// Everything iwd has, by path and interface.
    fn objects() -> Value {
        Bus::system().call(NAME, "/", "org.freedesktop.DBus.ObjectManager", "GetManagedObjects", &[])
    }

    /// The paths of everything of one kind.
    fn having<'a>(objects: &'a Value, interface: &str) -> Vec<&'a str> {
        let Value::Map(all) = objects else {
            return Vec::new();
        };

        all.iter().filter(|(_, has)| *has.get(interface) != Value::Nothing).map(|(path, _)| path.as_str()).collect()
    }

    /// The networks one of them sees, with how strong they are, the most useful first.
    fn seen(station: &str) -> Value {
        Bus::system().call(NAME, station, STATION, "GetOrderedNetworks", &[])
    }

    pub fn look() -> State {
        let objects = objects();

        let seen = having(&objects, STATION).first().map(|station| seen(station)).unwrap_or_default();

        let state = read(&objects, &seen);

        // it only knows about its own cards
        if state.connected() { state } else { State { link: by_kernel().link, ..state } }
    }

    pub fn read(objects: &Value, seen: &Value) -> State {
        let mut state = State {
            managed: true,
            wifi_enabled: having(objects, DEVICE).iter().any(|path| objects.get(path).get(DEVICE).get("Powered").bool()),
            ..State::default()
        };

        let Some(station) = having(objects, STATION).first().map(|path| objects.get(path).get(STATION)) else {
            return state;
        };

        let connected = matches!(station.get("State").text(), "connected" | "roaming");

        state.connecting = station.get("State").text() == "connecting";

        for pair in seen.list() {
            let [path, level] = pair.list() else {
                continue;
            };

            let network = objects.get(path.text()).get(NETWORK);

            let ssid = String::from(network.get("Name").text());

            // the same name can be there with and without a password
            if ssid.is_empty() || state.points.iter().any(|point| point.ssid == ssid) {
                continue;
            }

            let point = Point {
                ssid,
                strength: share(level.number() / 100.0),
                secured: network.get("Type").text() != "open",
                active: connected && station.get("ConnectedNetwork").text() == path.text(),
                saved: *network.get("KnownNetwork") != Value::Nothing,
            };

            if point.active {
                (state.link, state.strength) = (Link::Wifi, point.strength);
                state.ssid.clone_from(&point.ssid);
            }

            state.points.push(point);
        }

        state
    }

    pub fn scan() {
        std::thread::spawn(|| {
            for station in having(&objects(), STATION) {
                Bus::system().call(NAME, station, STATION, "Scan", &[]);
            }
        });
    }

    pub fn disconnect() {
        std::thread::spawn(|| {
            for station in having(&objects(), STATION) {
                Bus::system().call(NAME, station, STATION, "Disconnect", &[]);
            }

            renew(Keeper::Iwd);
        });
    }

    pub fn set_wifi(enabled: bool) {
        std::thread::spawn(move || {
            let objects = objects();

            let set = |kind: &str| {
                for path in having(&objects, kind) {
                    Bus::system().set_property(NAME, path, kind, "Powered", Argument::from(enabled));
                }
            };

            // a card can only be on when its adapter is
            if enabled {
                set(ADAPTER);
            }

            set(DEVICE);

            renew(Keeper::Iwd);
        });
    }

    pub fn connect(ssid: &str, password: Option<&str>) {
        /// One after the other, as there is only one card and one password.
        static TURN: Mutex<()> = Mutex::new(());

        let (ssid, password) = (String::from(ssid), password.map(String::from));

        std::thread::spawn(move || {
            let _turn = TURN.lock().unwrap_or_else(PoisonError::into_inner);

            let before = objects();

            let networks = having(&before, NETWORK);

            let Some(path) = networks.into_iter().find(|path| before.get(path).get(NETWORK).get("Name").text() == ssid) else {
                return;
            };

            let bus = Bus::system();
            let agent = [Argument::Path(String::from(AGENT_PATH))];

            let asked = password.is_some();

            if asked {
                answer();

                *PASSWORD.lock().unwrap_or_else(PoisonError::into_inner) = password;

                bus.call(NAME, MANAGER_PATH, MANAGER, "RegisterAgent", &agent);
            }

            // this only returns when it is through, one way or the other
            bus.call(NAME, path, NETWORK, "Connect", &[]);

            if asked {
                // iwctl and others may want to be asked again
                bus.call(NAME, MANAGER_PATH, MANAGER, "UnregisterAgent", &agent);

                *PASSWORD.lock().unwrap_or_else(PoisonError::into_inner) = None;
            }

            renew(Keeper::Iwd);

            let after = objects();

            let network = after.get(path).get(NETWORK);

            if !network.get("Connected").bool() {
                failed(&ssid, network.get("KnownNetwork").text());
            }
        });
    }

    /// Says that it did not work. A saved password that does not fit is never asked for again, so
    /// there is a way to forget it.
    fn failed(ssid: &str, known: &str) {
        let title = if crate::i18n::russian() { format!("Не удалось подключиться к {ssid}") } else { format!("Could not connect to {ssid}") };

        let note = Note::new(&title, "").symbol(icons::WIFI_OFF);

        if known.is_empty() {
            note.send();

            return;
        }

        let known = String::from(known);

        note.action("forget", t("Forget its password", "Забыть пароль"), move || {
            Bus::system().call(NAME, &known, KNOWN, "Forget", &[]);
        })
        .send();
    }

    /// Answers with the password, as soon as iwd asks for it.
    fn answer() {
        static STARTED: Once = Once::new();

        STARTED.call_once(|| {
            let questions = Bus::system().methods(AGENT_PATH, AGENT);

            std::thread::spawn(move || {
                for question in questions {
                    let owner = Bus::system().call(BUS, BUS_PATH, BUS, "GetNameOwner", &[Argument::from(NAME)]);

                    // nobody else gets to know it, and the others expect no answer
                    if question.sender() != owner.text() || !question.name().starts_with("Request") {
                        continue;
                    }

                    let password = PASSWORD.lock().unwrap_or_else(PoisonError::into_inner).clone().unwrap_or_default();

                    match question.name() {
                        // networks of companies want more than there is a field for
                        "RequestUserNameAndPassword" => question.reply(&[Argument::from(""), Argument::from("")]),
                        _ => question.reply(&[Argument::from(password)]),
                    }
                }
            });
        });
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use super::*;

    #[test]
    fn the_shortest_way_out_counts() {
        let routes = "Iface\tDestination\tGateway\tFlags\tRefCnt\tUse\tMetric\tMask\tMTU\tWindow\tIRTT\n\
                      wlan0\t00000000\t0102A8C0\t0003\t0\t0\t600\t00000000\t0\t0\t0\n\
                      eth0\t00000000\t0102A8C0\t0003\t0\t0\t100\t00000000\t0\t0\t0\n\
                      eth0\t0002A8C0\t00000000\t0001\t0\t0\t10\t00FFFFFF\t0\t0\t0\n";

        assert_eq!(way_out(routes).as_deref(), Some("eth0"));
        assert_eq!(way_out("Iface Destination"), None);
    }

    #[test]
    fn a_way_out_only_over_the_new_protocol_counts_too() {
        let zeros = "0".repeat(32);

        let routes = format!(
            "{zeros} 00 {zeros} 00 {zeros} ffffffff 00000001 00000000 00200200 lo\n\
             fe800000000000000000000000000000 40 {zeros} 00 {zeros} 00000100 00000001 00000000 00000001 eth0\n\
             {zeros} 00 {zeros} 00 fe800000000000000000000000000001 00000400 00000001 00000000 00450003 wlan0\n"
        );

        assert_eq!(way_out_v6(&routes).as_deref(), Some("wlan0"));
    }

    #[test]
    fn the_signal_is_read_from_its_line() {
        let cards = "Inter-| sta-|   Quality        |   Discarded packets\n face | tus | link level noise |  nwid\n wlan0: 0000   54.  -56.  -256        0      0\n";

        assert_eq!(signal(cards, "wlan0"), Some(88));
        assert_eq!(signal(cards, "wlan1"), None);
    }

    fn map(entries: &[(&str, Value)]) -> Value {
        Value::Map(entries.iter().map(|(key, value)| (String::from(*key), value.clone())).collect::<BTreeMap<_, _>>())
    }

    fn text(text: &str) -> Value {
        Value::Text(String::from(text))
    }

    #[test]
    fn iwd_is_understood() {
        let network = |name: &str, kind: &str, known: bool| {
            let mut entries = vec![("Name", text(name)), ("Type", text(kind)), ("Connected", Value::Bool(known))];

            if known {
                entries.push(("KnownNetwork", text("/net/connman/iwd/home_psk")));
            }

            map(&[("net.connman.iwd.Network", map(&entries))])
        };

        let station = map(&[("State", text("connected")), ("ConnectedNetwork", text("/0/3/home_psk"))]);

        let objects = map(&[
            ("/0", map(&[("net.connman.iwd.Adapter", map(&[("Powered", Value::Bool(true))]))])),
            ("/0/3", map(&[("net.connman.iwd.Device", map(&[("Powered", Value::Bool(true))])), ("net.connman.iwd.Station", station)])),
            ("/0/3/home_psk", network("home", "psk", true)),
            ("/0/3/cafe_open", network("cafe", "open", false)),
        ]);

        let pair = |path: &str, level: f64| Value::List(vec![text(path), Value::Number(level)]);

        let state = iwd::read(&objects, &Value::List(vec![pair("/0/3/home_psk", -5500.0), pair("/0/3/cafe_open", -9900.0)]));

        assert_eq!((state.link, state.ssid.as_str(), state.strength), (Link::Wifi, "home", 90));
        assert!(state.wifi_enabled && state.managed && !state.connecting);

        let home = Point { ssid: String::from("home"), strength: 90, secured: true, active: true, saved: true };
        let cafe = Point { ssid: String::from("cafe"), strength: 2, ..Point::default() };

        assert_eq!(state.points, [home, cafe]);

        // without a station the card is off
        assert_eq!(iwd::read(&map(&[]), &Value::Nothing), State { managed: true, ..State::default() });
    }
}
