use std::fs;
use std::io::{self, Read};
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};

use aes::Aes256;
use aes::cipher::{Array, BlockCipherDecrypt, BlockCipherEncrypt, KeyInit};
use hmac::{Hmac, Mac};
use md5::Md5;
use serde::{Deserialize, Serialize};
use sha1::{Digest, Sha1};

use crate::config::write_as;
use crate::i18n::t;

pub const LOOK: &str = "telegram";

const MAGIC: &[u8] = b"TDF$";
const SETTINGS: &str = "settings";
const TAG: &str = "special://new_tag";

const THEME: u32 = 0x54;
const BACKGROUND: u32 = 0x61;

const NUMBERS: [u32; 8] = [0x06, 0x07, 0x1d, 0x0a, 0x0c, 0x0d, 0x58, 0x57];
const TEXTS: [u32; 3] = [0x60, 0x5e, 0x23];
const KEYS: [u32; 2] = [0x4e, 0x5a];
const TILES: u32 = 0x55;

const SALT: usize = 32;
const ROUNDS: usize = 4;
const KEY: usize = 256;
const BLOCK: usize = 16;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Standing {
    Chosen,
    Waits,
    Left,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Choice {
    themes: [u64; 2],
    dark: bool,
    backgrounds: Option<[u64; 2]>,
}

struct Tdata {
    folder: PathBuf,
    mode: u32,
    version: i32,
    salt: Vec<u8>,
    key: Vec<u8>,
    blocks: Vec<(u32, Vec<u8>)>,
}

pub fn choose(folder: &Path, theme: &Path, dark: bool, copies: &Path, before: &mut Option<Choice>, is_busy: &dyn Fn() -> bool) -> io::Result<Standing> {
    let Some(mut tdata) = Tdata::open(folder)? else {
        return Ok(Standing::Waits);
    };

    let old = tdata.choice();

    if tdata.shows(old, theme) {
        return Ok(Standing::Chosen);
    }

    if before.is_some() {
        return Ok(Standing::Left);
    }

    if is_busy() {
        return Ok(Standing::Waits);
    }

    tdata.copy(old, copies)?;

    let sheet = sheet(&fs::read(theme)?, theme);
    let themes = [tdata.free_key()?, tdata.free_key()?];

    for key in themes {
        tdata.write(&file_name(key), &tdata.locked(&sheet)?)?;
    }

    tdata.set(Choice { themes, dark, backgrounds: Some([0, 0]) });

    if is_busy() {
        tdata.remove(&themes);

        return Ok(Standing::Waits);
    }

    tdata.save()?;

    *before = Some(old);

    Ok(Standing::Chosen)
}

pub fn put_back(folder: &Path, theme: &Path, copies: &Path, before: &mut Option<Choice>, is_busy: &dyn Fn() -> bool) -> io::Result<Standing> {
    let tdata = Tdata::open(folder)?;

    let Some(mut tdata) = tdata.filter(|tdata| tdata.shows(tdata.choice(), theme)) else {
        *before = None;

        return Ok(Standing::Left);
    };

    if is_busy() {
        return Ok(Standing::Waits);
    }

    let ours: Vec<u64> = tdata.choice().themes.into_iter().filter(|key| tdata.path_of(*key).is_some_and(|path| path == theme)).collect();

    let old = before.take().unwrap_or_default();

    tdata.take_copies(old, copies)?;
    tdata.set(old);
    tdata.save()?;
    tdata.remove(&ours);

    Ok(Standing::Left)
}

impl Tdata {
    fn open(folder: &Path) -> io::Result<Option<Self>> {
        let file = folder.join(format!("{SETTINGS}s"));

        let bytes = match fs::read(&file) {
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
            bytes => bytes?,
        };

        let mode = fs::metadata(&file)?.permissions().mode() & 0o777;

        let (version, data) = unwrapped(&bytes).ok_or_else(unknown)?;

        let mut data = Reader(data);

        let (salt, secret) = (data.bytes().ok_or_else(unknown)?, data.bytes().ok_or_else(unknown)?);

        if salt.len() != SALT {
            return Err(unknown());
        }

        let key = stretched(salt);

        let blocks = blocks(&unlocked(secret, &key).ok_or_else(unknown)?).ok_or_else(unknown)?;

        Ok(Some(Self { folder: folder.to_path_buf(), mode, version, salt: salt.to_vec(), key, blocks }))
    }

    fn choice(&self) -> Choice {
        let find = |wanted: u32| self.blocks.iter().rev().find(|(id, _)| *id == wanted).map(|(_, bytes)| Reader(bytes));

        let pair = |mut reader: Reader| Some([reader.long()?, reader.long()?]);

        Choice {
            themes: find(THEME).and_then(pair).unwrap_or_default(),
            dark: self.blocks.iter().rev().find(|(id, _)| *id == THEME).is_some_and(|(_, bytes)| bytes.last() == Some(&1)),
            backgrounds: find(BACKGROUND).and_then(pair),
        }
    }

    fn set(&mut self, choice: Choice) {
        self.blocks.retain(|(id, _)| ![THEME, BACKGROUND].contains(id));

        let pair = |keys: [u64; 2]| keys.iter().flat_map(|key| key.to_be_bytes()).collect::<Vec<u8>>();

        self.blocks.push((THEME, [pair(choice.themes), u32::from(choice.dark).to_be_bytes().to_vec()].concat()));

        if let Some(backgrounds) = choice.backgrounds {
            self.blocks.push((BACKGROUND, pair(backgrounds)));
        }
    }

    fn shows(&self, choice: Choice, theme: &Path) -> bool {
        self.path_of(choice.themes[usize::from(choice.dark)]).is_some_and(|path| path == theme)
    }

    fn path_of(&self, key: u64) -> Option<PathBuf> {
        let bytes = fs::read(self.folder.join(file_name(key))).ok().filter(|_| key != 0)?;

        let (_, data) = unwrapped(&bytes)?;

        let sheet = unlocked(Reader(data).bytes()?, &self.key)?;

        let mut sheet = Reader(&sheet);

        sheet.bytes()?;
        sheet.text()?;

        Some(PathBuf::from(sheet.text()?))
    }

    fn free_key(&self) -> io::Result<u64> {
        loop {
            let key = u64::from_le_bytes(random(8)?.try_into().unwrap_or_default());

            let is_taken = ['s', '0', '1'].iter().any(|end| self.folder.join(format!("{}{end}", name(key))).exists());

            if key != 0 && !is_taken {
                return Ok(key);
            }
        }
    }

    fn locked(&self, data: &[u8]) -> io::Result<Vec<u8>> {
        Ok(bytes(&locked(data, &self.key)?))
    }

    fn save(&self) -> io::Result<()> {
        let mut data = Vec::new();

        for (id, bytes) in &self.blocks {
            data.extend(id.to_be_bytes());
            data.extend(bytes);
        }

        self.write(&format!("{SETTINGS}s"), &[bytes(&self.salt), self.locked(&data)?].concat())
    }

    fn write(&self, name: &str, data: &[u8]) -> io::Result<()> {
        write_as(&self.folder.join(name), &wrapped(data, self.version), self.mode)
    }

    fn remove(&self, keys: &[u64]) {
        for key in keys.iter().filter(|key| **key != 0) {
            let _ = fs::remove_file(self.folder.join(file_name(*key)));
        }
    }

    fn copy(&self, choice: Choice, copies: &Path) -> io::Result<()> {
        for name in names(choice).chain([format!("{SETTINGS}s")]) {
            match fs::read(self.folder.join(&name)) {
                Err(error) if error.kind() == io::ErrorKind::NotFound => {}
                bytes => write_as(&copies.join(name), &bytes?, 0o600)?,
            }
        }

        Ok(())
    }

    fn take_copies(&self, choice: Choice, copies: &Path) -> io::Result<()> {
        for name in names(choice) {
            let file = self.folder.join(&name);

            if !file.exists()
                && let Ok(bytes) = fs::read(copies.join(&name))
            {
                write_as(&file, &bytes, self.mode)?;
            }
        }

        Ok(())
    }
}

fn names(choice: Choice) -> impl Iterator<Item = String> {
    choice.themes.into_iter().chain(choice.backgrounds.unwrap_or_default()).filter(|key| *key != 0).map(file_name)
}

fn name(key: u64) -> String {
    (0..16).map(|digit| format!("{:X}", key >> (digit * 4) & 15)).collect()
}

fn file_name(key: u64) -> String {
    name(key) + "s"
}

pub fn by_hand() -> &'static str {
    t("Choose it in Telegram: Chat settings, Choose from file, amend4 in the Documents", "Выберите в Telegram: Настройки чатов, Выбрать файл, amend4 в «Документах»")
}

fn unknown() -> io::Error {
    io::Error::other(by_hand())
}

fn random(count: usize) -> io::Result<Vec<u8>> {
    let mut bytes = vec![0; count];

    fs::File::open("/dev/urandom")?.read_exact(&mut bytes)?;

    Ok(bytes)
}

struct Reader<'a>(&'a [u8]);

impl<'a> Reader<'a> {
    fn take(&mut self, count: usize) -> Option<&'a [u8]> {
        let (taken, rest) = self.0.split_at_checked(count)?;

        self.0 = rest;

        Some(taken)
    }

    fn short(&mut self) -> Option<u32> {
        Some(u32::from_be_bytes(self.take(4)?.try_into().ok()?))
    }

    fn long(&mut self) -> Option<u64> {
        Some(u64::from_be_bytes(self.take(8)?.try_into().ok()?))
    }

    fn bytes(&mut self) -> Option<&'a [u8]> {
        match self.short()? {
            u32::MAX => Some(&[]),
            count => self.take(count as usize),
        }
    }

    fn text(&mut self) -> Option<String> {
        let units: Vec<u16> = self.bytes()?.as_chunks().0.iter().map(|unit| u16::from_be_bytes(*unit)).collect();

        String::from_utf16(&units).ok()
    }
}

fn bytes(bytes: &[u8]) -> Vec<u8> {
    [&(bytes.len() as u32).to_be_bytes(), bytes].concat()
}

fn text(text: &str) -> Vec<u8> {
    bytes(&text.encode_utf16().flat_map(u16::to_be_bytes).collect::<Vec<u8>>())
}

fn blocks(data: &[u8]) -> Option<Vec<(u32, Vec<u8>)>> {
    let mut reader = Reader(data);
    let mut blocks = Vec::new();

    while !reader.0.is_empty() {
        let id = reader.short()?;
        let start = reader.0;

        match id {
            id if NUMBERS.contains(&id) => drop(reader.take(4)?),
            id if TEXTS.contains(&id) => drop(reader.bytes()?),
            id if KEYS.contains(&id) => drop(reader.take(8)?),
            TILES => drop(reader.take(8)?),
            THEME => drop(reader.take(20)?),
            BACKGROUND => drop(reader.take(16)?),
            _ => return None,
        }

        blocks.push((id, start[..start.len() - reader.0.len()].to_vec()));
    }

    Some(blocks)
}

fn sheet(content: &[u8], path: &Path) -> Vec<u8> {
    let none = || bytes(&[]);

    [
        bytes(content),
        text(TAG),
        text(&path.to_string_lossy()),
        none(),
        vec![0; 16],
        none(),
        none(),
        vec![0; 8],
        vec![0; 4],
        vec![0; 8],
        none(),
        none(),
        vec![0; 4],
        none(),
    ]
    .concat()
}

fn signed(data: &[u8], version: i32) -> [u8; 16] {
    let mut hash = Md5::new();

    hash.update(data);
    hash.update((data.len() as i32).to_le_bytes());
    hash.update(version.to_le_bytes());
    hash.update(MAGIC);

    hash.finalize().into()
}

fn wrapped(data: &[u8], version: i32) -> Vec<u8> {
    [MAGIC, &version.to_le_bytes(), data, &signed(data, version)].concat()
}

fn unwrapped(file: &[u8]) -> Option<(i32, &[u8])> {
    let mut reader = Reader(file.strip_prefix(MAGIC)?);

    let version = i32::from_le_bytes(reader.take(4)?.try_into().ok()?);

    let (data, sign) = reader.0.split_at_checked(reader.0.len().checked_sub(16)?)?;

    (signed(data, version) == sign).then_some((version, data))
}

fn stretched(salt: &[u8]) -> Vec<u8> {
    let hash = |parts: &[&[u8]]| {
        let mut mac = Hmac::<Sha1>::new_from_slice(&[]).expect("a key of any length is taken");

        parts.iter().for_each(|part| mac.update(part));

        <[u8; 20]>::from(mac.finalize().into_bytes())
    };

    let mut key = Vec::new();

    for index in 1u32.. {
        let mut last = hash(&[salt, &index.to_be_bytes()]);
        let mut mixed = last;

        for _ in 1..ROUNDS {
            last = hash(&[&last]);

            mixed.iter_mut().zip(last).for_each(|(mixed, last)| *mixed ^= last);
        }

        key.extend(mixed);

        if key.len() >= KEY {
            break;
        }
    }

    key.truncate(KEY);

    key
}

fn cipher(key: &[u8], sign: &[u8]) -> (Aes256, [u8; BLOCK], [u8; BLOCK]) {
    let key = &key[8..];

    let hash = |parts: [&[u8]; 3]| <[u8; 20]>::from(Sha1::digest(parts.concat()));

    let first = hash([sign, &key[..32], &[]]);
    let second = hash([&key[32..48], sign, &key[48..64]]);
    let third = hash([&key[64..96], sign, &[]]);
    let fourth = hash([sign, &key[96..128], &[]]);

    let secret: Vec<u8> = [&first[..8], &second[8..20], &third[4..16]].concat();
    let start: Vec<u8> = [&first[8..20], &second[..8], &third[16..20], &fourth[..8]].concat();

    let part = |from: usize| std::array::from_fn(|index| start[from + index]);

    (Aes256::new_from_slice(&secret).expect("the key has 32 bytes"), part(0), part(BLOCK))
}

fn mixed(first: &[u8], second: &[u8]) -> [u8; BLOCK] {
    std::array::from_fn(|index| first[index] ^ second[index])
}

fn unlocked(secret: &[u8], key: &[u8]) -> Option<Vec<u8>> {
    let (sign, secret) = secret.split_at_checked(BLOCK)?;

    if secret.is_empty() || !secret.len().is_multiple_of(BLOCK) {
        return None;
    }

    let (cipher, mut last_secret, mut last_open) = cipher(key, sign);

    let mut open = Vec::with_capacity(secret.len());

    for part in secret.as_chunks::<BLOCK>().0 {
        let mut block = Array::from(mixed(part, &last_open));

        cipher.decrypt_block(&mut block);

        last_open = mixed(&block, &last_secret);
        last_secret = mixed(part, &[0; BLOCK]);

        open.extend(last_open);
    }

    let long = u32::from_le_bytes(open[..4].try_into().ok()?) as usize;

    if Sha1::digest(&open)[..BLOCK] != *sign || long > open.len() || long + BLOCK <= open.len() || long < 4 {
        return None;
    }

    open.truncate(long);

    Some(open.split_off(4))
}

fn locked(data: &[u8], key: &[u8]) -> io::Result<Vec<u8>> {
    let long = data.len() + 4;

    let rest = random(long.next_multiple_of(BLOCK) - long)?;

    let open = [&(long as u32).to_le_bytes(), data, &rest].concat();

    let mut secret = Sha1::digest(&open)[..BLOCK].to_vec();

    let (cipher, mut last_secret, mut last_open) = cipher(key, &secret);

    for part in open.as_chunks::<BLOCK>().0 {
        let mut block = Array::from(mixed(part, &last_secret));

        cipher.encrypt_block(&mut block);

        last_secret = mixed(&block, &last_open);
        last_open = mixed(part, &[0; BLOCK]);

        secret.extend(last_secret);
    }

    Ok(secret)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn folder(name: &str) -> (PathBuf, PathBuf, PathBuf) {
        let root = std::env::temp_dir().join(format!("amend4-telegram-{name}-{}", std::process::id()));

        let _ = fs::remove_dir_all(&root);

        fs::create_dir_all(root.join("tdata")).unwrap();
        fs::write(root.join("ours"), "windowBg: #112233;").unwrap();

        (root.join("tdata"), root.join("ours"), root.join("copies"))
    }

    fn made(folder: &Path, choice: Choice) -> Tdata {
        let salt = vec![7; SALT];

        let blocks = vec![(0x06, vec![0, 0, 0, 1]), (0x5e, bytes(b"settings of the program")), (0x4e, vec![3; 8])];

        let mut tdata = Tdata { folder: folder.to_path_buf(), mode: 0o600, version: 7_005_004, key: stretched(&salt), salt, blocks };

        tdata.set(choice);
        tdata.save().unwrap();

        tdata
    }

    #[test]
    fn what_was_locked_opens_with_the_same_key_only() {
        let (key, other) = (stretched(&[1; SALT]), stretched(&[2; SALT]));

        for long in [0, 1, 11, 12, 13, 500] {
            let data = vec![5; long];
            let secret = locked(&data, &key).unwrap();

            assert_eq!(unlocked(&secret, &key), Some(data));
            assert_eq!(unlocked(&secret, &other), None);
        }

        let mut file = wrapped(b"data", 5);

        assert_eq!(unwrapped(&file), Some((5, &b"data"[..])));

        file[9] ^= 1;

        assert_eq!(unwrapped(&file), None);
    }

    #[test]
    fn the_theme_is_chosen_once_and_the_old_one_comes_back() {
        let (folder, theme, copies) = folder("choice");

        let old = Choice { themes: [0, 0x1234], dark: true, backgrounds: Some([0, 0x99]) };

        let tdata = made(&folder, old);

        tdata.write(&file_name(0x1234), &tdata.locked(&sheet(b"x", Path::new("/other"))).unwrap()).unwrap();
        tdata.write(&file_name(0x99), b"wallpaper").unwrap();

        let mut before = None;

        let choose = |before: &mut Option<Choice>, busy: bool| choose(&folder, &theme, false, &copies, before, &|| busy).unwrap();

        let untouched = fs::read(folder.join("settingss")).unwrap();

        assert_eq!(choose(&mut before, true), Standing::Waits);
        assert_eq!((fs::read(folder.join("settingss")).unwrap(), before), (untouched, None));

        assert_eq!(choose(&mut before, false), Standing::Chosen);
        assert_eq!(before, Some(old));

        let now = Tdata::open(&folder).unwrap().unwrap();

        assert!(now.shows(now.choice(), &theme) && !now.choice().dark && now.choice().backgrounds == Some([0, 0]));
        assert_eq!(now.blocks[..3], tdata.blocks[..3]);
        assert_eq!(choose(&mut before, true), Standing::Chosen);

        fs::remove_file(folder.join(file_name(0x1234))).unwrap();

        assert_eq!(put_back(&folder, &theme, &copies, &mut before, &|| true).unwrap(), Standing::Waits);
        assert_eq!(put_back(&folder, &theme, &copies, &mut before, &|| false).unwrap(), Standing::Left);

        let now = Tdata::open(&folder).unwrap().unwrap();

        assert_eq!((now.choice(), before), (old, None));
        assert_eq!(now.path_of(0x1234), Some(PathBuf::from("/other")));
        assert_eq!(fs::read_dir(&folder).unwrap().count(), 3);

        fs::remove_dir_all(folder.parent().unwrap()).unwrap();
    }

    #[test]
    fn a_theme_the_user_took_later_stays() {
        let (folder, theme, copies) = folder("later");

        assert_eq!(choose(&folder, &theme, true, &copies, &mut None, &|| false).unwrap(), Standing::Waits);

        made(&folder, Choice::default());

        let mut before = Some(Choice::default());

        assert_eq!(choose(&folder, &theme, true, &copies, &mut before, &|| false).unwrap(), Standing::Left);
        assert_eq!(put_back(&folder, &theme, &copies, &mut before, &|| false).unwrap(), Standing::Left);
        assert_eq!((Tdata::open(&folder).unwrap().unwrap().choice(), before), (Choice::default(), None));

        fs::write(folder.join("settingss"), "TDF$ something else").unwrap();

        assert!(choose(&folder, &theme, true, &copies, &mut before, &|| false).is_err());

        fs::remove_dir_all(folder.parent().unwrap()).unwrap();
    }
}
