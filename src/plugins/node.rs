//! What a plugin puts into its panel, taken out of the Lua tables it is written as.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use mlua::{Error, Function, Table, Value};

use crate::paths;

/// More than this in one panel is a loop that went wrong.
const MOST: usize = 2000;
const DEEPEST: usize = 24;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Column,
    Row,
    Card,
    Text,
    Icon,
    Image,
    Button,
    Entry,
    Switch,
    Slider,
    Progress,
    Ring,
    Graph,
    Input,
    Digits,
    Space,
    Spacer,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub enum Icon {
    #[default]
    None,
    Symbol(String),
    File(PathBuf),
}

/// One piece of a panel. Each kind uses the few fields it knows.
#[derive(Debug, Clone, PartialEq)]
pub struct Node {
    pub kind: Kind,
    pub children: Vec<Node>,
    pub text: String,
    pub detail: String,
    pub icon: Icon,
    /// The program whose icon stands in front of an entry.
    pub app: String,
    pub id: String,
    pub style: String,
    pub color: String,
    /// The name of a font, or nothing for the usual one.
    pub font: String,
    pub align: String,
    pub bold: bool,
    pub on: bool,
    /// Only there while the pointer is on the entry it stands in.
    pub hover: bool,
    pub value: f32,
    pub values: Vec<f32>,
    pub gap: Option<f32>,
    pub width: Option<f32>,
    pub height: Option<f32>,
    pub size: Option<f32>,
    /// The place of its function among those of the panel.
    pub action: Option<usize>,
}

/// A symbol by its Material name, or a picture by its path.
pub fn icon(name: &str, folder: &Path) -> mlua::Result<Icon> {
    if name.is_empty() {
        return Ok(Icon::None);
    }

    if name.contains(['/', '.']) {
        let path = paths::expand(name);

        return Ok(Icon::File(if path.is_absolute() { path } else { folder.join(path) }));
    }

    symbol(name).map(Icon::Symbol).ok_or_else(|| Error::runtime(format!("no Material symbol is called \"{name}\"")))
}

pub fn symbol(name: &str) -> Option<String> {
    const SYMBOLS: &str = include_str!("../../assets/symbols.txt");

    let point = SYMBOLS.lines().find_map(|line| line.strip_prefix(name)?.strip_prefix(' '))?;

    char::from_u32(u32::from_str_radix(point, 16).ok()?).map(String::from)
}

/// Text can be given as a number as well, and whole numbers are shown without a ".0".
pub fn words(value: &Value) -> Option<String> {
    match value {
        Value::String(text) => Some(text.to_string_lossy()),
        Value::Integer(number) => Some(number.to_string()),
        Value::Number(number) if number.fract() == 0.0 && number.abs() < 1e15 => Some(format!("{number:.0}")),
        Value::Number(number) => Some(number.to_string()),
        Value::Boolean(on) => Some(on.to_string()),
        _ => None,
    }
}

/// Reads a panel. The functions in it go to `actions`, and the pieces remember their places.
pub fn read(value: &Value, folder: &Path, actions: &mut Vec<Function>) -> mlua::Result<Node> {
    let mut left = MOST;

    piece(value, folder, actions, 0, &mut left)
}

fn piece(value: &Value, folder: &Path, actions: &mut Vec<Function>, depth: usize, left: &mut usize) -> mlua::Result<Node> {
    if depth > DEEPEST || *left == 0 {
        return Err(Error::runtime("the panel has too many pieces"));
    }

    *left -= 1;

    // plain text can stand where a piece can
    let Value::Table(table) = value else {
        let text = words(value).ok_or_else(|| Error::runtime(format!("a panel cannot hold a {}", value.type_name())))?;

        return Ok(Node { text, ..blank(Kind::Text) });
    };

    let mut node = blank(kind(table)?);

    let text = |name: &str| -> mlua::Result<String> { Ok(words(&table.get::<Value>(name)?).unwrap_or_default()) };

    let number = |name: &str| -> mlua::Result<Option<f32>> {
        Ok(table.get::<Option<f64>>(name)?.filter(|number| number.is_finite()).map(|number| number as f32))
    };

    node.text = text("text")?;
    node.detail = text("detail")?;
    node.app = text("app")?;
    node.id = text("id")?;
    node.style = text("style")?;
    node.color = text("color")?;
    node.font = text("font")?;
    node.align = text("align")?;
    node.bold = table.get::<Option<bool>>("bold")?.unwrap_or(false);
    node.on = table.get::<Option<bool>>("on")?.unwrap_or(false);
    node.hover = table.get::<Option<bool>>("hover")?.unwrap_or(false);
    node.value = number("value")?.unwrap_or(0.0).clamp(0.0, 1.0);
    node.gap = number("gap")?.map(|gap| gap.clamp(0.0, 100.0));
    node.width = number("width")?.map(|width| width.clamp(0.0, 2000.0));
    node.height = number("height")?.map(|height| height.clamp(0.0, 2000.0));
    node.size = number("size")?.map(|size| size.clamp(8.0, 200.0));

    let picture = if node.kind == Kind::Image { text("path")? } else { text("icon")? };

    node.icon = icon(&picture, folder)?;

    if let Some(values) = table.get::<Option<Vec<f64>>>("values")? {
        node.values = values.into_iter().take(1000).map(|value| (value as f32).clamp(0.0, 1.0)).collect();
    }

    // digits move by themselves, and have to be told from the others for that
    if node.kind == Kind::Digits && node.id.is_empty() {
        node.id = left.to_string();
    }

    for name in ["on_click", "on_change", "on_submit"] {
        if let Some(action) = table.get::<Option<Function>>(name)? {
            node.action = Some(actions.len());

            actions.push(action);
        }
    }

    // `cond and piece` leaves a false behind, or a nil, where the length of the table may end
    let mut children = BTreeMap::new();

    for pair in table.pairs::<Value, Value>() {
        if let (Value::Integer(index), child) = pair?
            && !matches!(child, Value::Boolean(_))
        {
            children.insert(index, child);
        }
    }

    for child in children.values() {
        node.children.push(piece(child, folder, actions, depth + 1, left)?);
    }

    Ok(node)
}

fn kind(table: &Table) -> mlua::Result<Kind> {
    let name: Option<String> = table.get("kind")?;

    Ok(match name.as_deref() {
        // a bare table is a column
        None | Some("column") => Kind::Column,
        Some("row") => Kind::Row,
        Some("card") => Kind::Card,
        Some("text") => Kind::Text,
        Some("icon") => Kind::Icon,
        Some("image") => Kind::Image,
        Some("button") => Kind::Button,
        Some("entry") => Kind::Entry,
        Some("switch") => Kind::Switch,
        Some("slider") => Kind::Slider,
        Some("progress") => Kind::Progress,
        Some("ring") => Kind::Ring,
        Some("graph") => Kind::Graph,
        Some("input") => Kind::Input,
        Some("digits") => Kind::Digits,
        Some("space") => Kind::Space,
        Some("spacer") => Kind::Spacer,
        Some(other) => return Err(Error::runtime(format!("a panel has no \"{other}\""))),
    })
}

fn blank(kind: Kind) -> Node {
    Node {
        kind,
        children: Vec::new(),
        text: String::new(),
        detail: String::new(),
        icon: Icon::None,
        app: String::new(),
        id: String::new(),
        style: String::new(),
        color: String::new(),
        font: String::new(),
        align: String::new(),
        bold: false,
        on: false,
        hover: false,
        value: 0.0,
        values: Vec::new(),
        gap: None,
        width: None,
        height: None,
        size: None,
        action: None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn symbols_are_found_by_name() {
        assert_eq!(symbol("timer").as_deref(), Some("\u{e425}"));
        assert_eq!(symbol("time"), None);
        assert_eq!(symbol(""), None);
    }
}
