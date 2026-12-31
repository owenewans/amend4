use std::collections::HashMap;
use std::fs::{self, File};
use std::io::Read;
use std::path::Path;
use std::sync::mpsc::channel;
use std::sync::LazyLock;
use std::time::Duration;

use aes::Aes128;
use cbc::Decryptor;
use cbc::cipher::block_padding::Pkcs7;
use cbc::cipher::{BlockModeDecrypt, KeyIvInit};
use hkdf::Hkdf;
use num_bigint::BigUint;
use sha2::Sha256;
use zbus::blocking::{Connection, MessageIterator};
use zbus::message::{Flags, Type};
use zbus::zvariant::{DynamicType, ObjectPath, OwnedObjectPath, OwnedValue, Value};
use zbus::{MatchRule, Message};

use super::vaults::{Entry, Trouble};
use crate::config::Source;

const NAME: &str = "org.freedesktop.secrets";
const PATH: &str = "/org/freedesktop/secrets";
const SERVICE: &str = "org.freedesktop.Secret.Service";
const COLLECTION: &str = "org.freedesktop.Secret.Collection";
const ITEM: &str = "org.freedesktop.Secret.Item";
const PROMPT: &str = "org.freedesktop.Secret.Prompt";
const WINDOW: &str = "org.keepassxc.KeePassXC.MainWindow";
const USUAL: &str = "/org/freedesktop/secrets/aliases/default";

pub const STORE: &str = "amend4-programs";

impl From<zbus::Error> for Trouble {
    fn from(_: zbus::Error) -> Self {
        Self::Failed
    }
}

static BUS: LazyLock<Option<Connection>> = LazyLock::new(|| Connection::session().ok());

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Standing {
    Nobody,
    Other,
    Empty,
    Locked,
    Open,
}

pub fn standing() -> Standing {
    standing_of(Keepass::collections)
}

pub fn own_standing() -> Standing {
    standing_of(Keepass::others)
}

pub fn store_standing() -> Standing {
    standing_of(|keepass| Ok(keepass.store().into_iter().collect()))
}

fn standing_of(which: impl Fn(&Keepass) -> Result<Vec<OwnedObjectPath>, Trouble>) -> Standing {
    let Some(bus) = BUS.as_ref() else {
        return Standing::Nobody;
    };

    if owner(bus, NAME).is_none() {
        return Standing::Nobody;
    }

    let Ok(keepass) = Keepass::find() else {
        return Standing::Other;
    };

    match which(&keepass) {
        Ok(collections) if collections.is_empty() => Standing::Empty,
        Ok(collections) if collections.iter().any(|path| keepass.locked(path, COLLECTION) == Ok(false)) => Standing::Open,
        _ => Standing::Locked,
    }
}

pub fn mend() {
    let Ok(keepass) = Keepass::find() else {
        return;
    };

    if keepass.property(USUAL, COLLECTION, "Locked").is_ok() {
        return;
    }

    let Some(main) = keepass.main().or_else(|| keepass.store()) else {
        return;
    };

    for path in [ObjectPath::from_static_str_unchecked("/"), main.as_ref()] {
        let _ = keepass.call(PATH, SERVICE, "SetAlias", &("default", path));
    }
}

fn login_keyring_process(bus: &Connection) -> Option<u32> {
    owner_process(bus, NAME).filter(|process| fs::read_to_string(format!("/proc/{process}/comm")).is_ok_and(|name| name.starts_with("gnome-keyring")))
}

pub fn login_keyring() -> Option<bool> {
    let bus = BUS.as_ref()?;

    login_keyring_process(bus)?;

    let reply = bus.call_method(Some(NAME), PATH, Some(SERVICE), "ReadAlias", &"default").ok()?;

    let collection: OwnedObjectPath = reply.body().deserialize().ok()?;

    let reply = bus.call_method(Some(NAME), &collection, Some("org.freedesktop.DBus.Properties"), "Get", &(COLLECTION, "Locked"));

    let locked = reply.ok().and_then(|reply| reply.body().deserialize::<OwnedValue>().ok()).and_then(|value| bool::try_from(value).ok());

    Some(locked == Some(false))
}

pub fn is_running() -> bool {
    BUS.as_ref().is_some_and(|bus| owner(bus, WINDOW).is_some())
}

pub fn wake() {
    const TRIES: u32 = 40;
    const STEP: Duration = Duration::from_millis(100);

    let Some(bus) = BUS.as_ref() else {
        return;
    };

    if owner(bus, NAME).is_some() {
        return;
    }

    let started = bus.call_method(Some("org.freedesktop.DBus"), "/org/freedesktop/DBus", Some("org.freedesktop.DBus"), "StartServiceByName", &(NAME, 0u32));

    for _ in 0..if started.is_ok() { TRIES } else { 0 } {
        if is_running() {
            break;
        }

        std::thread::sleep(STEP);
    }
}

pub fn end_login_keyring() -> bool {
    const TRIES: u32 = 30;
    const STEP: Duration = Duration::from_millis(100);

    let Some(bus) = BUS.as_ref() else {
        return false;
    };

    let Some(process) = login_keyring_process(bus) else {
        return false;
    };

    unsafe { libc::kill(process.cast_signed(), libc::SIGTERM) };

    (0..TRIES).any(|_| {
        std::thread::sleep(STEP);

        owner_process(bus, NAME) != Some(process)
    })
}

pub fn is_ours() -> bool {
    Keepass::find().is_ok()
}

pub fn show_base(base: &Path) {
    if let Some(bus) = BUS.as_ref() {
        let _ = bus.call_method(Some(WINDOW), "/keepassxc", Some(WINDOW), "openDatabase", &base.to_string_lossy().as_ref());
    }
}

pub fn open_base(base: &Path, password: &str) {
    if let Some(bus) = BUS.as_ref() {
        let _ = bus.call_method(Some(WINDOW), "/keepassxc", Some(WINDOW), "openDatabase", &(base.to_string_lossy().as_ref(), password));
    }
}

pub fn window() -> Option<String> {
    owner(BUS.as_ref()?, WINDOW)
}

pub fn follow_collections(changed: impl Fn()) {
    let changes = || {
        let rule = MatchRule::builder().msg_type(Type::Signal).path(PATH)?.interface(SERVICE)?.member("CollectionDeleted")?.build();

        MessageIterator::for_match_rule(rule, BUS.as_ref().ok_or(zbus::Error::InvalidReply)?, None)
    };

    if let Ok(changes) = changes() {
        changes.flatten().for_each(|_| changed());
    }
}

pub fn follow_window(changed: impl Fn()) {
    let changes = || {
        let rule = MatchRule::builder()
            .msg_type(Type::Signal)
            .sender("org.freedesktop.DBus")?
            .interface("org.freedesktop.DBus")?
            .member("NameOwnerChanged")?
            .add_arg(WINDOW)?
            .build();

        MessageIterator::for_match_rule(rule, BUS.as_ref().ok_or(zbus::Error::InvalidReply)?, None)
    };

    if let Ok(changes) = changes() {
        changes.flatten().for_each(|_| changed());
    }
}

pub fn leave() -> bool {
    const TRIES: u32 = 150;
    const AGAIN: u32 = 20;
    const STEP: Duration = Duration::from_millis(100);

    let Some(bus) = BUS.as_ref() else {
        return false;
    };

    let ask = || {
        let call = Message::method_call("/keepassxc", "appExit")?.destination(WINDOW)?.interface(WINDOW)?.with_flags(Flags::NoReplyExpected)?.build(&())?;

        bus.send(&call)
    };

    ask().is_ok()
        && (1..=TRIES).any(|step| {
            std::thread::sleep(STEP);

            let is_gone = !is_running();

            if !is_gone && step % AGAIN == 0 {
                let _ = ask();
            }

            is_gone
        })
}

pub fn password(title: &str, user: &str, wanted: bool, aside: &dyn Fn()) -> Result<String, Trouble> {
    if wanted {
        wake();
    }

    let keepass = Keepass::find()?;

    keepass.open(wanted, aside)?;

    let item = keepass.entry(title, user)?.ok_or(Trouble::Missing)?;

    keepass.take(&item, aside)
}

pub fn entries(aside: &dyn Fn()) -> Result<Vec<Entry>, Trouble> {
    wake();

    let keepass = Keepass::find()?;

    keepass.open(true, aside)?;

    let mut entries = Vec::new();

    for collection in keepass.others()? {
        if keepass.locked(&collection, COLLECTION)? {
            continue;
        }

        let items = Vec::<OwnedObjectPath>::try_from(keepass.property(&collection, COLLECTION, "Items")?).map_err(|_| Trouble::Failed)?;

        for item in items {
            let Ok(Ok(mut attributes)) = keepass.property(&item, ITEM, "Attributes").map(HashMap::<String, String>::try_from) else {
                continue;
            };

            let mut take = |name: &str| attributes.remove(name).unwrap_or_default();

            entries.push(Entry { title: take("Title"), user: take("UserName"), address: take("URL"), from: Source::Keepass, key: item.as_str().into() });
        }
    }

    Ok(entries)
}

pub fn password_of(entry: &Entry, aside: &dyn Fn()) -> Result<String, Trouble> {
    let item = OwnedObjectPath::try_from(entry.key.as_str()).map_err(|_| Trouble::Failed)?;

    Keepass::find()?.take(&item, aside)
}

struct Keepass {
    bus: &'static Connection,
    owner: String,
}

impl Keepass {
    fn find() -> Result<Self, Trouble> {
        let bus = BUS.as_ref().ok_or(Trouble::Failed)?;

        let owner = owner(bus, NAME).ok_or(Trouble::Off)?;

        if owner_process(bus, &owner).is_none() || owner_process(bus, &owner) != owner_process(bus, WINDOW) {
            return Err(Trouble::Off);
        }

        Ok(Self { bus, owner })
    }

    fn call<B: serde::Serialize + DynamicType>(&self, path: &str, interface: &str, method: &str, body: &B) -> Result<Message, Trouble> {
        Ok(self.bus.call_method(Some(self.owner.as_str()), path, Some(interface), method, body)?)
    }

    fn property(&self, path: &str, interface: &str, name: &str) -> Result<OwnedValue, Trouble> {
        let reply = self.call(path, "org.freedesktop.DBus.Properties", "Get", &(interface, name))?;

        Ok(reply.body().deserialize()?)
    }

    fn collections(&self) -> Result<Vec<OwnedObjectPath>, Trouble> {
        Vec::try_from(self.property(PATH, SERVICE, "Collections")?).map_err(|_| Trouble::Failed)
    }

    fn is_store(&self, path: &OwnedObjectPath) -> bool {
        self.property(path, COLLECTION, "Label").ok().and_then(|label| String::try_from(label).ok()).is_some_and(|label| label == STORE)
    }

    fn store(&self) -> Option<OwnedObjectPath> {
        self.collections().ok()?.into_iter().find(|path| self.is_store(path))
    }

    fn others(&self) -> Result<Vec<OwnedObjectPath>, Trouble> {
        Ok(self.collections()?.into_iter().filter(|path| !self.is_store(path)).collect())
    }

    fn locked(&self, path: &OwnedObjectPath, interface: &str) -> Result<bool, Trouble> {
        bool::try_from(self.property(path, interface, "Locked")?).map_err(|_| Trouble::Failed)
    }

    fn open(&self, wanted: bool, aside: &dyn Fn()) -> Result<(), Trouble> {
        if self.any_open()? {
            return Ok(());
        }

        if !wanted {
            return Err(Trouble::Locked);
        }

        aside();

        match self.main().filter(|main| !self.is_store(main)) {
            Some(main) => self.unlock(&[main]),
            None => self.unlock(&self.others()?),
        }
    }

    fn main(&self) -> Option<OwnedObjectPath> {
        let reply = self.call(PATH, SERVICE, "ReadAlias", &"default").ok()?;

        reply.body().deserialize::<OwnedObjectPath>().ok().filter(|path| path.as_str() != "/")
    }

    fn take(&self, item: &OwnedObjectPath, aside: &dyn Fn()) -> Result<String, Trouble> {
        if self.locked(item, ITEM)? {
            aside();

            self.unlock(std::slice::from_ref(item))?;
        }

        self.secret(item)
    }

    fn any_open(&self) -> Result<bool, Trouble> {
        let collections = self.others()?;

        if collections.is_empty() {
            return Err(Trouble::Off);
        }

        Ok(collections.iter().any(|path| self.locked(path, COLLECTION) == Ok(false)))
    }

    fn entry(&self, title: &str, user: &str) -> Result<Option<OwnedObjectPath>, Trouble> {
        let reply = self.call(PATH, SERVICE, "SearchItems", &HashMap::from([("Title", title)]))?;

        let (open, locked): (Vec<OwnedObjectPath>, Vec<OwnedObjectPath>) = reply.body().deserialize()?;

        let store = self.store().map(|store| format!("{}/", store.as_str()));

        let mut found = Vec::new();

        for path in open.into_iter().chain(locked) {
            if store.as_ref().is_some_and(|store| path.as_str().starts_with(store)) {
                continue;
            }

            let Ok(attributes) = HashMap::<String, String>::try_from(self.property(&path, ITEM, "Attributes")?) else {
                continue;
            };

            found.push((path, attributes));
        }

        Ok(choose(found, title, user))
    }

    fn unlock(&self, paths: &[OwnedObjectPath]) -> Result<(), Trouble> {
        let reply = self.call(PATH, SERVICE, "Unlock", &paths)?;

        let (_, prompt): (Vec<OwnedObjectPath>, OwnedObjectPath) = reply.body().deserialize()?;

        if prompt.as_str() == "/" { Ok(()) } else { self.wait_for(&prompt) }
    }

    fn wait_for(&self, prompt: &ObjectPath) -> Result<(), Trouble> {
        const PATIENCE: Duration = Duration::from_secs(120);

        let rule = MatchRule::builder()
            .msg_type(Type::Signal)
            .sender(self.owner.as_str())?
            .path(prompt.as_str())?
            .interface(PROMPT)?
            .member("Completed")?
            .build();

        let mut answers = MessageIterator::for_match_rule(rule, self.bus, None)?;

        let (tell, told) = channel();

        std::thread::spawn(move || {
            let dismissed = answers
                .next()
                .and_then(Result::ok)
                .and_then(|answer| answer.body().deserialize::<(bool, OwnedValue)>().ok())
                .is_none_or(|(dismissed, _)| dismissed);

            let _ = tell.send(dismissed);
        });

        self.call(prompt, PROMPT, "Prompt", &"")?;

        match told.recv_timeout(PATIENCE) {
            Ok(false) => Ok(()),
            Ok(true) => Err(Trouble::Refused),
            Err(_) => {
                let _ = self.call(prompt, PROMPT, "Dismiss", &());

                Err(Trouble::Refused)
            }
        }
    }

    fn secret(&self, item: &OwnedObjectPath) -> Result<String, Trouble> {
        let ours = Exchange::new().ok_or(Trouble::Failed)?;

        let reply = self.call(PATH, SERVICE, "OpenSession", &(Exchange::NAME, Value::from(ours.public())))?;

        let (theirs, session): (OwnedValue, OwnedObjectPath) = reply.body().deserialize()?;

        let answer = self.call(item, ITEM, "GetSecret", &session);

        let _ = self.call(&session, "org.freedesktop.Secret.Session", "Close", &());

        let theirs = Vec::<u8>::try_from(theirs).map_err(|_| Trouble::Failed)?;

        let ((_, start, hidden, _),): ((OwnedObjectPath, Vec<u8>, Vec<u8>, String),) =
            answer.map_err(|_| Trouble::Refused)?.body().deserialize()?;

        ours.open(&theirs, &start, &hidden).and_then(|bytes| String::from_utf8(bytes).ok()).ok_or(Trouble::Failed)
    }
}

fn choose<T>(found: Vec<(T, HashMap<String, String>)>, title: &str, user: &str) -> Option<T> {
    let name = |attributes: &HashMap<String, String>| attributes.get("UserName").cloned().unwrap_or_default();

    found
        .into_iter()
        .filter(|(_, attributes)| attributes.get("Title").is_some_and(|known| known == title))
        .filter(|(_, attributes)| name(attributes).is_empty() || name(attributes) == user)
        .max_by_key(|(_, attributes)| name(attributes) == user)
        .map(|(entry, _)| entry)
}

fn owner(bus: &Connection, name: &str) -> Option<String> {
    let reply = bus.call_method(Some("org.freedesktop.DBus"), "/org/freedesktop/DBus", Some("org.freedesktop.DBus"), "GetNameOwner", &name).ok()?;

    reply.body().deserialize().ok()
}

fn owner_process(bus: &Connection, name: &str) -> Option<u32> {
    let reply = bus
        .call_method(Some("org.freedesktop.DBus"), "/org/freedesktop/DBus", Some("org.freedesktop.DBus"), "GetConnectionUnixProcessID", &name)
        .ok()?;

    reply.body().deserialize().ok()
}

struct Exchange {
    secret: BigUint,
    prime: BigUint,
}

impl Exchange {
    const NAME: &str = "dh-ietf1024-sha256-aes128-cbc-pkcs7";

    const LONG: usize = 128;

    const PRIME: &[u8] = b"FFFFFFFFFFFFFFFFC90FDAA22168C234C4C6628B80DC1CD129024E088A67CC74\
        020BBEA63B139B22514A08798E3404DDEF9519B3CD3A431B302B0A6DF25F14374FE1356D6D51C245\
        E485B576625E7EC6F44C42E9A637ED6B0BFF5CB6F406B7EDEE386BFB5A899FA5AE9F24117C4B1FE6\
        49286651ECE65381FFFFFFFFFFFFFFFF";

    fn new() -> Option<Self> {
        let mut bytes = [0; Self::LONG];

        File::open("/dev/urandom").ok()?.read_exact(&mut bytes).ok()?;

        let prime = BigUint::parse_bytes(Self::PRIME, 16)?;

        Some(Self { secret: BigUint::from_bytes_be(&bytes) % &prime, prime })
    }

    fn public(&self) -> Vec<u8> {
        padded(&BigUint::from(2u8).modpow(&self.secret, &self.prime))
    }

    fn key(&self, theirs: &[u8]) -> Option<[u8; 16]> {
        let theirs = BigUint::from_bytes_be(theirs);
        let one = BigUint::from(1u8);

        if theirs <= one || theirs >= &self.prime - &one {
            return None;
        }

        let mut key = [0; 16];

        Hkdf::<Sha256>::new(None, &padded(&theirs.modpow(&self.secret, &self.prime))).expand(&[], &mut key).ok()?;

        Some(key)
    }

    fn open(&self, theirs: &[u8], start: &[u8], hidden: &[u8]) -> Option<Vec<u8>> {
        let key = self.key(theirs)?;

        Decryptor::<Aes128>::new_from_slices(&key, start).ok()?.decrypt_padded_vec::<Pkcs7>(hidden).ok()
    }
}

fn padded(number: &BigUint) -> Vec<u8> {
    let bytes = number.to_bytes_be();

    let mut long = vec![0; Exchange::LONG.saturating_sub(bytes.len())];

    long.extend(bytes);

    long
}

#[cfg(test)]
mod tests {
    use cbc::Encryptor;
    use cbc::cipher::BlockModeEncrypt;

    use super::*;

    #[test]
    fn both_sides_come_to_the_same_key() {
        let (ours, theirs) = (Exchange::new().unwrap(), Exchange::new().unwrap());

        let key = theirs.key(&ours.public()).unwrap();
        let start = [7; 16];

        let hidden = Encryptor::<Aes128>::new_from_slices(&key, &start).unwrap().encrypt_padded_vec::<Pkcs7>("пароль".as_bytes());

        assert_eq!(ours.open(&theirs.public(), &start, &hidden).unwrap(), "пароль".as_bytes());
        assert_eq!(ours.open(&[1], &start, &hidden), None);
        assert_eq!(ours.open(&theirs.public(), &[], &hidden), None);
    }

    #[test]
    fn nobody_gets_the_entry_of_somebody_else() {
        let entry = |title: &str, user: &str| HashMap::from([("Title", title), ("UserName", user)].map(|(key, value)| (key.into(), value.into())));

        let all = || vec![(1, entry("amend4", "root")), (2, entry("amend4", "")), (3, entry("amend4", "me")), (4, entry("Amend4 old", "me"))];

        assert_eq!(choose(all(), "amend4", "me"), Some(3));
        assert_eq!(choose(all(), "amend4", "root"), Some(1));
        assert_eq!(choose(all(), "amend4", "them"), Some(2));
        assert_eq!(choose(vec![(1, entry("amend4", "root"))], "amend4", "me"), None);
        assert_eq!(choose(all(), "bank", "me"), None);
    }

    #[test]
    #[ignore = "needs a running KeePassXC"]
    fn keepassxc_gives_the_password() {
        assert_eq!(password("amend4", "me", false, &|| {}), Ok(String::from("from keepass")));
        assert_eq!(password("not there", "me", false, &|| {}), Err(Trouble::Missing));
    }
}
