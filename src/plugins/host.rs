//! The thread a plugin runs in, and what it can ask the shell for.

use std::any::TypeId;
use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::rc::Rc;
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender};
use std::time::{Duration, Instant};

use amane::{Audio, Battery, Service, Watch};
use mlua::{Error, Function, HookTriggers, Lua, LuaSerdeExt, MultiValue, Table, Value, VmState};
use serde_json::{Value as Json, json};

use super::node::{self, words};
use super::scene::{self, Scene};
use super::{Choice, ChoiceKind, Event, Found, Item, Launcher, Plugin, Plugins, State, Values, option, set_option, tell};
use crate::commands;
use crate::config::{Anchor, BarItem, Mode, Placement, Settings, WidgetKind, keep, write_privately};
use crate::services::clock::Clock;
use crate::services::held::held;
use crate::services::network::{Link, Network};
use crate::services::player::Media;
use crate::paths;
use crate::services::notify::Note;
use crate::services::toplevels::Toplevels;
use crate::services::weather::{Weather, describe};
use crate::services::windows::Windows;
use crate::services::{self, quote, window_name, workspaces};
use crate::state::{Panel, Panels};
use crate::theme::Theme;
use crate::ui::icons;

/// How long one step of a plugin may take. Programs and the network are waited for elsewhere.
const PATIENCE: Duration = Duration::from_secs(3);

const MEMORY: usize = 128 << 20;

/// The most that is taken from a program or an address.
const LONGEST: u64 = 4 << 20;

struct Timer {
    id: u64,
    due: Instant,
    every: Option<Duration>,
    action: Function,
}

#[derive(Default)]
struct Handlers {
    click: Option<Function>,
    scroll: Option<Function>,
    view: Option<Function>,
    /// The functions in its panel, as it was last drawn.
    actions: Vec<Function>,
}

#[derive(Default)]
struct Inner {
    items: HashMap<String, Handlers>,
    timers: Vec<Timer>,
    waiting: HashMap<u64, Function>,
    listeners: Vec<(String, Function)>,
    commands: HashMap<String, Function>,
    search: Option<Function>,
    found: Vec<Option<Function>>,
    last: u64,
}

struct Host {
    name: String,
    folder: PathBuf,
    run: u64,
    sender: Sender<Event>,
    inner: RefCell<Inner>,
    /// When the step that is running has to be over.
    deadline: Cell<Instant>,
    complained: RefCell<String>,
}

pub fn start(name: String, script: PathBuf, run: u64, sender: Sender<Event>, events: Receiver<Event>) {
    let thread = std::thread::Builder::new().name(format!("plugin {name}"));

    let started = thread.spawn(move || {
        let folder = script.parent().map(Path::to_path_buf).unwrap_or_default();

        let host = Rc::new(Host {
            name,
            folder,
            run,
            sender,
            inner: RefCell::default(),
            deadline: Cell::new(Instant::now() + PATIENCE),
            complained: RefCell::default(),
        });

        host.live(&script, &events);
    });

    if let Err(error) = started {
        eprintln!("amend4: could not start a plugin: {error}");
    }
}

/// The part of an error that says what is wrong, without the way that led there.
fn short(error: &Error) -> String {
    let text = match error {
        Error::CallbackError { cause, .. } => return short(cause),
        Error::RuntimeError(text) | Error::SyntaxError { message: text, .. } => text.clone(),
        other => other.to_string(),
    };

    text.lines().next().unwrap_or("").trim().trim_start_matches("runtime error: ").to_string()
}

impl Host {
    /// Changes what the shell knows about this plugin, unless it has been started again since.
    fn change(&self, edit: impl FnOnce(&mut Plugin)) {
        let mut plugins = Plugins::write();

        if let Some(plugin) = plugins.list.iter_mut().find(|plugin| plugin.name == self.name && plugin.run == self.run) {
            edit(plugin);
        }
    }

    fn current(&self) -> bool {
        Plugins::read().list.iter().any(|plugin| plugin.name == self.name && plugin.run == self.run)
    }

    fn log(&self, text: &str) {
        eprintln!("amend4: plugin {}: {text}", self.name);
    }

    fn fail(&self, error: &Error) {
        let text = short(error);

        // a timer that fails does so every time
        if *self.complained.borrow() == text {
            return;
        }

        self.log(&error.to_string());

        self.change(|plugin| plugin.error.clone_from(&text));

        *self.complained.borrow_mut() = text;
    }

    /// Runs a function of the plugin, with a limit on how long it can take.
    fn call<T: mlua::FromLuaMulti>(&self, action: &Function, values: impl mlua::IntoLuaMulti) -> Option<T> {
        self.deadline.set(Instant::now() + PATIENCE);

        action.call(values).inspect_err(|error| self.fail(error)).ok()
    }

    fn live(self: &Rc<Self>, script: &Path, events: &Receiver<Event>) {
        let lua = Lua::new();

        let store = paths::state("plugins").join(format!("{}.json", self.name));
        let mut stored = std::fs::read_to_string(&store).unwrap_or_default();

        let loaded = self.prepare(&lua, &stored).and_then(|()| {
            let code = std::fs::read(script).map_err(Error::external)?;

            self.deadline.set(Instant::now() + PATIENCE);

            lua.load(code).set_name(format!("@{}", script.file_name().unwrap_or_default().to_string_lossy())).exec()
        });

        if let Err(error) = loaded {
            self.fail(&error);

            self.change(|plugin| {
                plugin.state = State::Failed;
                plugin.items.clear();
                plugin.scenes.clear();
            });

            return;
        }

        self.change(|plugin| plugin.state = State::Running);

        // what the panels show at first is there before they are opened
        self.draw(&lua, true);

        loop {
            stored = self.save(&lua, &store, stored);

            let due = self.inner.borrow().timers.iter().map(|timer| timer.due).min();

            let event = match due {
                Some(due) => events.recv_timeout(due.saturating_duration_since(Instant::now())),
                None => events.recv().map_err(|_| RecvTimeoutError::Disconnected),
            };

            match event {
                Ok(Event::Stop) | Err(RecvTimeoutError::Disconnected) => return,
                Ok(event) => self.handle(&lua, event),
                Err(RecvTimeoutError::Timeout) => {}
            }

            self.ring();

            if !self.current() {
                return;
            }

            self.draw(&lua, false);
        }
    }

    /// Runs the timers that are due.
    fn ring(&self) {
        let now = Instant::now();

        loop {
            let action = {
                let mut inner = self.inner.borrow_mut();

                let Some(at) = inner.timers.iter().position(|timer| timer.due <= now) else {
                    return;
                };

                match inner.timers[at].every {
                    // after a pause, as when the machine slept, it does not catch up
                    Some(every) => {
                        inner.timers[at].due = now + every;

                        inner.timers[at].action.clone()
                    }
                    None => inner.timers.remove(at).action,
                }
            };

            self.call::<()>(&action, ());
        }
    }

    fn handle(&self, lua: &Lua, event: Event) {
        let give = |value: &Json| to_lua(lua, value);

        match event {
            Event::Press(item, button) => {
                let action = self.inner.borrow().items.get(&item).and_then(|item| item.click.clone());

                if let Some(action) = action {
                    self.call::<()>(&action, button);
                }
            }
            Event::Scroll(item, by) => {
                let action = self.inner.borrow().items.get(&item).and_then(|item| item.scroll.clone());

                if let Some(action) = action {
                    self.call::<()>(&action, by);
                }
            }
            Event::Act(item, index, value) => {
                let action = self.inner.borrow().items.get(&item).and_then(|item| item.actions.get(index).cloned());

                if let Some(action) = action {
                    self.call::<()>(&action, give(&value));
                }
            }
            Event::Answer(id, values) => {
                let action = self.inner.borrow_mut().waiting.remove(&id);

                if let Some(action) = action {
                    let values: MultiValue = values.iter().map(give).collect();

                    self.call::<()>(&action, values);
                }
            }
            Event::Command(mut words, answer) => {
                let action = self.inner.borrow().commands.get(&words.remove(0)).cloned();

                let said = action.and_then(|action| self.call::<Value>(&action, MultiValue::from_iter(words.iter().map(|word| to_lua(lua, &json!(word))))));

                // whoever asked may have stopped waiting
                let _ = answer.send(match said {
                    Some(value) => node::words(&value).unwrap_or_else(|| String::from("ok")),
                    None => String::from("the command failed, see the log"),
                });
            }
            Event::Search(query) => self.search(&query),
            Event::Chosen(index) => {
                let action = self.inner.borrow().found.get(index).cloned().flatten();

                if let Some(action) = action {
                    self.call::<()>(&action, ());
                }
            }
            Event::Signal(signal, value) => {
                let actions: Vec<Function> =
                    self.inner.borrow().listeners.iter().filter(|(known, _)| known == signal).map(|(_, action)| action.clone()).collect();

                for action in actions {
                    self.call::<()>(&action, give(&value));
                }
            }
            // drawing comes after every event anyway
            Event::Opened | Event::Stop => {}
        }
    }

    fn search(&self, query: &str) {
        let action = self.inner.borrow().search.clone();

        let Some(answer) = action.and_then(|action| self.call::<Option<Vec<Table>>>(&action, query)) else {
            return;
        };

        let mut found = Vec::new();
        let mut actions = Vec::new();

        for entry in answer.unwrap_or_default().iter().take(50) {
            let text = |name: &str| entry.get::<Value>(name).ok().and_then(|value| words(&value)).unwrap_or_default();

            let icon = node::icon(&text("icon"), &self.folder).inspect_err(|error| self.fail(error)).unwrap_or_default();

            found.push(Found { title: text("title"), detail: text("detail"), icon });

            actions.push(entry.get::<Option<Function>>("on_click").ok().flatten());
        }

        self.inner.borrow_mut().found = actions;

        self.change(|plugin| plugin.found = (String::from(query), found));
    }

    /// Draws the panels that can be seen again.
    fn draw(&self, _: &Lua, all: bool) {
        let views: Vec<(String, Function)> = {
            let panels = Panels::read();

            let widgets: Vec<String> = Plugins::read()
                .list
                .iter()
                .filter(|plugin| plugin.name == self.name)
                .flat_map(|plugin| plugin.items.iter().filter(|(_, item)| item.desktop).map(|(id, _)| id.clone()))
                .collect();

            let seen = |id: &str| widgets.iter().any(|known| known == id) || panels.is_open(Panel::Plugin(keep(&format!("{}/{id}", self.name))));

            self.inner
                .borrow()
                .items
                .iter()
                .filter(|(id, _)| all || seen(id))
                .filter_map(|(id, item)| Some((id.clone(), item.view.clone()?)))
                .collect()
        };

        for (id, view) in views {
            let Some(value) = self.call::<Value>(&view, ()) else {
                continue;
            };

            let mut actions = Vec::new();

            match node::read(&value, &self.folder, &mut actions) {
                Ok(node) => {
                    if let Some(item) = self.inner.borrow_mut().items.get_mut(&id) {
                        item.actions = actions;
                    }

                    let known = Plugins::read().item(&format!("{}/{id}", self.name)).is_some_and(|item| item.node.as_ref() == Some(&node));

                    if !known {
                        self.change(|plugin| {
                            if let Some(item) = plugin.items.get_mut(&id) {
                                item.node = Some(node);
                            }
                        });
                    }
                }
                Err(error) => self.fail(&error),
            }
        }
    }

    /// Saves what the plugin keeps, when that has changed.
    fn save(&self, lua: &Lua, path: &Path, before: String) -> String {
        let kept = lua
            .globals()
            .get::<Table>("amend4")
            .and_then(|table| table.get::<Value>("store"))
            .and_then(|store| lua.from_value::<Json>(store));

        let text = match kept {
            // an empty table could be a list as well
            Ok(Json::Null) | Err(_) => return before,
            Ok(Json::Array(list)) if list.is_empty() => String::from("{}"),
            Ok(value) => value.to_string(),
        };

        if text == before || (before.is_empty() && text == "{}") {
            return before;
        }

        // a plugin may keep keys in it
        if let Err(error) = write_privately(path, &text) {
            self.log(&format!("could not save: {error}"));
        }

        text
    }

    fn item(&self, id: &str, edit: impl FnOnce(&mut Item)) {
        let full = format!("{}/{id}", self.name);

        let mut item = Plugins::read().item(&full).cloned().unwrap_or_default();
        let before = item.clone();

        edit(&mut item);

        let new = Plugins::read().item(&full).is_none();

        if new || item != before {
            self.change(|plugin| {
                plugin.items.insert(String::from(id), item);
            });
        }
    }

    /// Puts an item into the bar the first time it is ever seen.
    fn place(&self, id: &str, side: &str) {
        let full = format!("{}/{id}", self.name);

        if !self.current() || Settings::read().config.plugins.placed.contains(&full) {
            return;
        }

        let part = match side {
            "left" => (0, usize::MAX),
            "center" => (1, usize::MAX),
            _ => (2, 0),
        };

        Settings::change(|config| {
            let item = BarItem::plugin(&full);

            if !config.bar.holds(item) {
                config.bar.put(item, Some(part));
            }

            config.plugins.placed.push(full);
        });
    }

    /// The same for the desktop.
    fn place_widget(&self, id: &str) {
        let full = format!("{}/{id}", self.name);

        if !self.current() || Settings::read().config.plugins.placed.contains(&full) {
            return;
        }

        Settings::change(|config| {
            let kind = WidgetKind::Plugin(keep(&full));

            if !config.widgets.iter().any(|placement| placement.kind == kind) {
                config.widgets.push(Placement { kind, shown: true, anchor: Anchor::TopLeft, x: 24.0, y: 24.0, scale: 1.0, size: None, mode: None });
            }

            config.plugins.placed.push(full);
        });
    }

    /// Changes what is drawn over the screen.
    fn set_scene(&self, id: &str, fields: &Table) -> mlua::Result<()> {
        let known = Plugins::read()
            .list
            .iter()
            .find(|plugin| plugin.name == self.name && plugin.run == self.run)
            .and_then(|plugin| plugin.scenes.get(id).cloned());

        let shader = match words(&fields.get::<Value>("shader")?) {
            // the program itself, or the file it is in
            Some(text) => {
                let text = if text.contains('\n') {
                    text
                } else {
                    std::fs::read_to_string(self.folder.join(&text)).map_err(|error| Error::runtime(format!("{text}: {error}")))?
                };

                scene::keep(&self.name, &text).map_err(Error::runtime)?
            }
            None => known.as_ref().map(|scene| scene.shader.clone()).ok_or_else(|| Error::runtime("a scene needs a shader"))?,
        };

        let front = match words(&fields.get::<Value>("layer")?).as_deref() {
            Some("front") => true,
            Some("back") => false,
            Some(other) => return Err(Error::runtime(format!("a scene has no layer \"{other}\", there are front and back"))),
            None => known.as_ref().is_none_or(|scene| scene.front),
        };

        let numbers = match fields.get::<Option<Vec<f64>>>("values")? {
            Some(list) => std::array::from_fn(|index| list.get(index).copied().filter(|number| number.is_finite()).unwrap_or(0.0) as f32),
            None => known.as_ref().map(|scene| scene.numbers).unwrap_or_default(),
        };

        let was = known.as_ref().is_some_and(|scene| scene.visible);
        let visible = fields.get::<Option<bool>>("visible")?.unwrap_or(known.is_none() || was);

        let since = known.as_ref().map(|scene| scene.since).filter(|_| was).unwrap_or_else(Instant::now);

        let scene = Scene { shader, front, visible, numbers, since };

        if known.as_ref() != Some(&scene) {
            self.change(|plugin| {
                plugin.scenes.insert(String::from(id), scene);
            });
        }

        Ok(())
    }

    fn set_item(&self, id: &str, fields: &Table) -> mlua::Result<()> {
        if id.is_empty() || !id.chars().all(|letter| letter.is_ascii_alphanumeric() || "-_".contains(letter)) {
            return Err(Error::runtime(format!("\"{id}\" is not a name for an item")));
        }

        let text = |name: &str| -> mlua::Result<Option<String>> { Ok(words(&fields.get::<Value>(name)?)) };
        let flag = |name: &str| fields.get::<Option<bool>>(name);
        let function = |name: &str| fields.get::<Option<Function>>(name);

        let icon = text("icon")?.map(|name| node::icon(&name, &self.folder)).transpose()?;

        let (name, label, title, color) = (text("name")?, text("text")?, text("tooltip")?, text("color")?);
        let (active, visible, desktop) = (flag("active")?, flag("visible")?, flag("desktop")?);

        // false takes the ring away again
        let progress = match fields.get::<Value>("progress")? {
            Value::Nil => None,
            Value::Boolean(_) => Some(None),
            Value::Integer(part) => Some(Some(part as f32)),
            Value::Number(part) => Some(Some(part as f32)),
            other => return Err(Error::runtime(format!("progress cannot be a {}", other.type_name()))),
        };

        let (click, scroll, view) = (function("on_click")?, function("on_scroll")?, function("view")?);
        let width = fields.get::<Option<f64>>("width")?.map(|width| (width as f32).clamp(160.0, 1000.0));

        let (clicks, scrolls, shows) = {
            let mut inner = self.inner.borrow_mut();
            let item = inner.items.entry(String::from(id)).or_default();

            item.click = click.or(item.click.take());
            item.scroll = scroll.or(item.scroll.take());
            item.view = view.or(item.view.take());

            (item.click.is_some(), item.scroll.is_some(), item.view.is_some())
        };

        self.item(id, |item| {
            let put = |place: &mut String, new: Option<String>| {
                if let Some(new) = new {
                    *place = new;
                }
            };

            put(&mut item.name, name);
            put(&mut item.text, label);
            put(&mut item.label, title);
            put(&mut item.color, color);

            item.icon = icon.unwrap_or(std::mem::take(&mut item.icon));
            item.active = active.unwrap_or(item.active);
            item.visible = visible.unwrap_or(item.visible);
            item.progress = progress.unwrap_or(item.progress).map(|part| part.clamp(0.0, 1.0));
            item.panel = shows.then(|| width.or(item.panel).unwrap_or(320.0));
            item.desktop = desktop.unwrap_or(item.desktop);

            (item.clicks, item.scrolls) = (clicks, scrolls);
        });

        if Plugins::read().item(&format!("{}/{id}", self.name)).is_some_and(|item| item.desktop) {
            self.place_widget(id);
        } else {
            self.place(id, &text("side")?.unwrap_or_default());
        }

        Ok(())
    }

    fn add_option(&self, fields: &Table) -> mlua::Result<()> {
        let text = |name: &str| -> mlua::Result<String> { Ok(words(&fields.get::<Value>(name)?).unwrap_or_default()) };
        let number = |name: &str, usual: f64| -> mlua::Result<f64> { Ok(fields.get::<Option<f64>>(name)?.unwrap_or(usual)) };

        let id = text("id")?;

        if id.is_empty() {
            return Err(Error::runtime("an option needs an id"));
        }

        let usual = fields.get::<Value>("default")?;

        let is_font = text("kind")? == "font";

        let (kind, usual) = match (fields.get::<Option<Vec<Value>>>("choices")?, &usual) {
            (Some(choices), _) => {
                // each is a word, or { "saved", "Shown" }
                let list: Vec<(String, String)> = choices
                    .iter()
                    .filter_map(|choice| match choice {
                        Value::Table(pair) => Some((words(&pair.get(1).ok()?)?, words(&pair.get(2).ok()?)?)),
                        other => words(other).map(|word| (word.clone(), word)),
                    })
                    .collect();

                let first = list.first().map(|(value, _)| value.clone()).unwrap_or_default();

                (ChoiceKind::List(list), json!(words(&usual).unwrap_or(first)))
            }
            (None, _) if is_font => (ChoiceKind::Font, json!(words(&usual).unwrap_or_default())),
            (None, Value::Boolean(on)) => (ChoiceKind::Switch, json!(on)),
            (None, Value::Integer(_) | Value::Number(_)) => {
                let (least, most, step) = (number("min", 0.0)?, number("max", 100.0)?, number("step", 1.0)?);

                if !(least < most && step > 0.0) {
                    return Err(Error::runtime(format!("the limits of the option \"{id}\" make no sense")));
                }

                (ChoiceKind::Number { least, most, step }, json!(number("default", 0.0)?))
            }
            (None, other) => (ChoiceKind::Text, json!(words(other).unwrap_or_default())),
        };

        let name = Some(text("name")?).filter(|name| !name.is_empty()).unwrap_or_else(|| id.clone());

        let choice = Choice { id, name, kind, usual };

        self.change(|plugin| {
            plugin.options.retain(|known| known.id != choice.id);
            plugin.options.push(choice);
        });

        Ok(())
    }

    fn known_option(&self, id: &str) -> mlua::Result<Choice> {
        Plugins::read()
            .list
            .iter()
            .find(|plugin| plugin.name == self.name)
            .and_then(|plugin| plugin.options.iter().find(|choice| choice.id == id))
            .cloned()
            .ok_or_else(|| Error::runtime(format!("there is no option \"{id}\"")))
    }

    /// Keeps a function until its answer is there. Without one, nobody waits.
    fn wait(&self, action: Option<Function>) -> u64 {
        let mut inner = self.inner.borrow_mut();

        inner.last += 1;

        let id = inner.last;

        if let Some(action) = action {
            inner.waiting.insert(id, action);
        }

        id
    }

    /// Builds the `amend4` table.
    fn prepare(self: &Rc<Self>, lua: &Lua, stored: &str) -> mlua::Result<()> {
        lua.set_memory_limit(MEMORY)?;

        let host = Rc::clone(self);

        lua.set_global_hook(HookTriggers::new().every_nth_instruction(10_000), move |_, _| {
            if Instant::now() > host.deadline.get() {
                return Err(Error::runtime(format!("took longer than {} seconds", PATIENCE.as_secs())));
            }

            Ok(VmState::Continue)
        })?;

        // a plugin in a folder can be split into files
        let package: Table = lua.globals().get("package")?;

        package.set("path", self.folder.join("?.lua").to_string_lossy().into_owned())?;

        let table = lua.create_table()?;

        macro_rules! give {
            ($name:literal, |$host:ident, $lua:ident, $args:ident: $kind:ty| $body:expr) => {{
                let $host = Rc::clone(self);

                table.set($name, lua.create_function(move |$lua, $args: $kind| $body)?)?;
            }};
        }

        give!("plugin", |host, _lua, fields: Table| {
            let title = words(&fields.get::<Value>("name")?);
            let icon = words(&fields.get::<Value>("icon")?).map(|name| node::icon(&name, &host.folder)).transpose()?;

            host.change(|plugin| {
                plugin.title = title.unwrap_or(std::mem::take(&mut plugin.title));
                plugin.icon = icon.unwrap_or_default();
            });

            Ok(())
        });

        give!("set_item", |host, _lua, args: (String, Table)| host.set_item(&args.0, &args.1));

        give!("set_scene", |host, _lua, args: (String, Table)| host.set_scene(&args.0, &args.1));

        give!("scene_age", |host, _lua, id: String| {
            let plugins = Plugins::read();

            let scene = plugins.list.iter().find(|plugin| plugin.name == host.name).and_then(|plugin| plugin.scenes.get(&id));

            Ok(scene.filter(|scene| scene.visible).map_or(0.0, |scene| scene.since.elapsed().as_secs_f64()))
        });

        give!("open_panel", |host, _lua, args: (String, bool)| {
            super::show_panel(&format!("{}/{}", host.name, args.0), args.1);

            Ok(())
        });

        give!("start_timer", |host, _lua, args: (f64, bool, Function)| {
            let (seconds, again, action) = args;

            if !(seconds.is_finite() && (0.0..1e8).contains(&seconds)) {
                return Err(Error::runtime("a timer needs a number of seconds"));
            }

            let time = Duration::from_secs_f64(seconds.max(0.05));

            let mut inner = host.inner.borrow_mut();

            inner.last += 1;

            let id = inner.last;

            // what repeats runs right away as well, or there would be nothing to see at first
            let due = if again { Instant::now() } else { Instant::now() + time };

            inner.timers.push(Timer { id, due, every: again.then_some(time), action });

            Ok(id)
        });

        give!("stop_timer", |host, _lua, id: u64| {
            host.inner.borrow_mut().timers.retain(|timer| timer.id != id);

            Ok(())
        });

        give!("option", |host, _lua, fields: Table| host.add_option(&fields));

        give!("option_value", |host, lua, id: String| Ok(to_lua(lua, &option(&host.name, &host.known_option(&id)?))));

        give!("set_option", |host, lua, args: (String, Value)| {
            host.known_option(&args.0)?;

            set_option(&host.name, &args.0, lua.from_value(args.1)?);

            Ok(())
        });

        give!("spawn", |_host, _lua, command: String| {
            services::start(&command);

            Ok(())
        });

        give!("run", |host, _lua, args: (String, Option<Function>)| {
            let id = host.wait(args.1);
            let sender = host.sender.clone();

            std::thread::spawn(move || {
                let answer = match Command::new("sh").arg("-c").arg(&args.0).output() {
                    Ok(output) => {
                        let text = String::from_utf8_lossy(&output.stdout[..output.stdout.len().min(LONGEST as usize)]).into_owned();

                        vec![json!(text.trim_end_matches('\n')), json!(output.status.code().unwrap_or(-1))]
                    }
                    Err(error) => vec![json!(error.to_string()), json!(-1)],
                };

                let _ = sender.send(Event::Answer(id, answer));
            });

            Ok(())
        });

        give!("fetch", |host, _lua, args: (String, Option<Function>)| {
            let id = host.wait(args.1);
            let sender = host.sender.clone();

            std::thread::spawn(move || {
                let _ = sender.send(Event::Answer(id, fetch(&args.0)));
            });

            Ok(())
        });

        give!("on", |host, _lua, args: (String, Function)| {
            const SIGNALS: [&str; 10] = ["window", "workspace", "media", "volume", "battery", "network", "weather", "theme", "options", "minute"];

            if !SIGNALS.contains(&args.0.as_str()) {
                return Err(Error::runtime(format!("nothing is called \"{}\", there are: {}", args.0, SIGNALS.join(", "))));
            }

            host.change(|plugin| plugin.listens.push(args.0.clone()));

            host.inner.borrow_mut().listeners.push(args);

            Ok(())
        });

        give!("state", |_host, lua, name: String| {
            let value = state(&name).ok_or_else(|| Error::runtime(format!("nothing is called \"{name}\"")))?;

            Ok(to_lua(lua, &value))
        });

        give!("command", |host, _lua, args: (String, Function)| {
            host.change(|plugin| plugin.commands.push(args.0.clone()));

            host.inner.borrow_mut().commands.insert(args.0, args.1);

            Ok(())
        });

        // the same commands a key bind has
        give!("call", |_host, _lua, words: mlua::Variadic<String>| {
            let command = commands::COMMANDS.iter().find(|command| words.first().is_some_and(|name| name == command.name));

            match command {
                // a plugin waiting for itself would wait for good
                Some(command) if command.name != "plugin" => Ok(command.run(&words[1..])),
                _ => Err(Error::runtime("amend4 help lists the commands there are")),
            }
        });

        give!("launcher", |host, _lua, fields: Table| {
            let prefix = words(&fields.get::<Value>("prefix")?).unwrap_or_default();

            host.inner.borrow_mut().search = Some(fields.get("search")?);

            host.change(|plugin| plugin.launcher = Some(Launcher { prefix }));

            Ok(())
        });

        give!("notify", |host, _lua, fields: Table| {
            let text = |name: &str| words(&fields.get::<Value>(name).unwrap_or(Value::Nil)).unwrap_or_default();

            let title = Some(text("title")).filter(|title| !title.is_empty()).unwrap_or_else(|| host.name.clone());

            // it comes with the name and the sign the settings show for the plugin
            let known = Plugins::read().list.iter().find(|plugin| plugin.name == host.name).map(|plugin| (plugin.title.clone(), plugin.icon.clone()));

            let (from, sign) = known.unwrap_or_default();

            let from = if from.is_empty() { host.name.clone() } else { from };
            let sign = if let node::Icon::Symbol(symbol) = sign { symbol } else { String::from(icons::EXTENSION) };

            Note::new(&title, &text("text")).from(&from).symbol(&sign).aloud().send();

            Ok(())
        });

        give!("copy", |_host, _lua, text: String| {
            services::clipboard::Clips::copy_text(&text);

            Ok(())
        });

        give!("clipboard", |_host, _lua, _args: ()| {
            Ok(held::<services::clipboard::Clips>().list.first().map(|clip| clip.text.clone()).filter(|text| !text.is_empty()))
        });

        give!("base64", |_host, lua, text: String| {
            services::packed::base64(&text).map(|bytes| lua.create_string(bytes)).transpose()
        });

        give!("inflate", |_host, lua, bytes: mlua::String| {
            services::packed::inflate(&bytes.as_bytes(), LONGEST).map(|bytes| lua.create_string(bytes)).transpose()
        });

        give!("quote", |_host, _lua, text: String| Ok(quote(&text)));

        give!("t", |_host, _lua, args: (String, Option<String>)| {
            Ok(if crate::i18n::russian() { args.1.unwrap_or(args.0) } else { args.0 })
        });

        give!("log", |host, _lua, text: String| {
            host.log(&text);

            Ok(())
        });

        let json = lua.create_table()?;

        json.set(
            "decode",
            lua.create_function(|lua, text: String| {
                // text that cannot be read is an answer too: nil, and what is wrong with it
                Ok(match serde_json::from_str::<Json>(&text) {
                    Ok(value) => (to_lua(lua, &value), None),
                    Err(error) => (Value::Nil, Some(error.to_string())),
                })
            })?,
        )?;

        json.set("encode", lua.create_function(|lua, value: Value| Ok(lua.from_value::<Json>(value)?.to_string()))?)?;

        table.set("json", json)?;
        table.set("folder", self.folder.to_string_lossy().into_owned())?;

        let store = serde_json::from_str::<Json>(stored).ok().filter(|store| store.is_object() || store.is_array());

        table.set("store", store.map_or_else(|| lua.create_table().map(Value::Table), |store| Ok(to_lua(lua, &store)))?)?;

        lua.load(include_str!("prelude.lua")).set_name("@amend4").call::<()>(&table)?;

        lua.globals().set("amend4", table)
    }
}

/// Missing values become nil, so that a plugin can test for them.
fn to_lua(lua: &Lua, value: &Json) -> Value {
    let options = mlua::SerializeOptions::new().serialize_none_to_null(false).serialize_unit_to_null(false).set_array_metatable(false);

    lua.to_value_with(value, options).unwrap_or(Value::Nil)
}

/// The text at an address, and the status, or what went wrong and 0.
fn fetch(address: &str) -> Vec<Json> {
    let agent: ureq::Agent = ureq::Agent::config_builder()
        .timeout_global(Some(Duration::from_secs(20)))
        .http_status_as_error(false)
        .build()
        .into();

    let answer = agent.get(address).call().and_then(|mut answer| {
        let text = answer.body_mut().with_config().limit(LONGEST).lossy_utf8(true).read_to_string()?;

        Ok((text, answer.status().as_u16()))
    });

    match answer {
        Ok((text, status)) => vec![json!(text), json!(status)],
        Err(error) => vec![json!(error.to_string()), json!(0)],
    }
}

/// What the shell knows about one thing, the same for asking and for listening.
fn state(name: &str) -> Option<Json> {
    Some(match name {
        "window" => match Windows::read().focused() {
            Some(window) => {
                json!({ "app": window.app, "title": window.title, "name": window_name(&held::<amane::Apps>(), &window.app, &window.title) })
            }
            None => json!({}),
        },
        "workspace" => {
            match workspaces::list().into_iter().find(|workspace| workspace.focused) {
                Some(workspace) => json!({ "index": workspace.index, "name": workspace.name, "output": workspace.output }),
                None => json!({}),
            }
        }
        "media" => {
            let media = Media::read();

            json!({ "title": media.title(), "artist": media.artist(), "playing": media.playing() })
        }
        "volume" => {
            let audio = held::<Audio>();

            json!({ "level": audio.volume(), "muted": audio.muted() })
        }
        "battery" => {
            let battery = held::<Battery>();

            json!({ "present": battery.present(), "percent": battery.percent(), "charging": battery.charging() })
        }
        "network" => {
            let network = Network::now();

            let link = match network.link {
                Link::Wifi => "wifi",
                Link::Wired => "wired",
                Link::Other => "other",
                Link::Offline => "offline",
            };

            json!({ "link": link, "connected": network.connected(), "name": network.ssid })
        }
        "weather" => match &Weather::read().forecast {
            Some(now) => json!({
                "place": now.place,
                "temperature": now.temperature,
                "text": describe(now.code),
                "code": now.code,
                "day": now.day,
                "rain": matches!(now.code, 51..=67 | 80..=82 | 95..=99),
                "snow": matches!(now.code, 71..=77 | 85 | 86),
            }),
            None => json!({}),
        },
        "theme" => {
            let c = Theme::colors();

            json!({
                "mode": if Settings::read().config.theme.mode == Mode::Dark { "dark" } else { "light" },
                "primary": c.primary.hex(),
                "secondary": c.secondary.hex(),
                "tertiary": c.tertiary.hex(),
                "error": c.error.hex(),
                "surface": c.surface.hex(),
                "text": c.on_surface.hex(),
            })
        }
        "minute" => json!(Clock::read().now.format("%H:%M").to_string()),
        _ => return None,
    })
}

/// Looks at everything a plugin listens for, and says what has changed.
pub fn watch() {
    const SEEN: [&str; 9] = ["window", "workspace", "media", "volume", "battery", "network", "weather", "theme", "minute"];

    let mut known = Values::new();

    let news = Watch::new([
        TypeId::of::<Plugins>(),
        TypeId::of::<Windows>(),
        TypeId::of::<amane::Workspaces>(),
        TypeId::of::<Toplevels>(),
        TypeId::of::<Media>(),
        TypeId::of::<Audio>(),
        TypeId::of::<Battery>(),
        TypeId::of::<Network>(),
        TypeId::of::<amane::Network>(),
        TypeId::of::<Weather>(),
        TypeId::of::<Settings>(),
        TypeId::of::<Theme>(),
        TypeId::of::<Clock>(),
    ]);

    loop {
        let wanted: Vec<&'static str> = {
            let plugins = Plugins::read();

            SEEN.into_iter().filter(|name| plugins.list.iter().any(|plugin| plugin.listens.iter().any(|listened| listened == name))).collect()
        };

        for name in &wanted {
            let Some(value) = state(name) else {
                continue;
            };

            let before = known.insert(name, value.clone());

            // the first look is what there was before anybody listened
            if before.is_some_and(|before| before != value) {
                tell(name, &value);
            }
        }

        // some of them change many times a second
        std::thread::sleep(Duration::from_millis(250));

        news.wait(None);
    }
}

#[cfg(test)]
mod tests {
    use std::sync::mpsc::channel;

    use super::*;

    fn host() -> Rc<Host> {
        Rc::new(Host {
            name: String::from("test"),
            folder: PathBuf::from("/nowhere"),
            run: 0,
            sender: channel().0,
            inner: RefCell::default(),
            deadline: Cell::new(Instant::now() + Duration::from_millis(200)),
            complained: RefCell::default(),
        })
    }

    fn lua(host: &Rc<Host>, stored: &str) -> Lua {
        let lua = Lua::new();

        host.prepare(&lua, stored).unwrap();

        lua
    }

    #[test]
    fn a_panel_is_read_from_tables() {
        let host = host();
        let lua = lua(&host, "");

        let code = r#"
            local ui = amend4.ui

            return ui.column {
                gap = 4,
                ui.text("Hello", { bold = true }),
                false,
                "plain",
                ui.button { text = "Go", icon = "timer", on_click = function() return 7 end },
            }
        "#;

        let mut actions = Vec::new();

        let node = node::read(&lua.load(code).eval().unwrap(), Path::new("/"), &mut actions).unwrap();

        assert_eq!(node.gap, Some(4.0));
        assert_eq!(node.children.iter().map(|child| child.text.as_str()).collect::<Vec<_>>(), ["Hello", "plain", "Go"]);
        assert!(node.children[0].bold);
        assert_eq!(node.children[2].action, Some(0));
        assert_eq!(actions[0].call::<i64>(()).unwrap(), 7);
    }

    #[test]
    fn what_is_not_there_is_left_out() {
        let host = host();
        let lua = lua(&host, "");

        let code = "local no, nothing = false; return amend4.ui.row { no and 'a', 'b', no and 'c', nothing and 'd', 'e' }";

        let node = node::read(&lua.load(code).eval().unwrap(), Path::new("/"), &mut Vec::new()).unwrap();

        assert_eq!(node.children.iter().map(|child| child.text.as_str()).collect::<Vec<_>>(), ["b", "e"]);
    }

    #[test]
    fn mistakes_are_told_in_one_line() {
        let host = host();
        let lua = lua(&host, "");

        let error = lua.load("amend4.ui.icon('no_such_symbol').x.y = 1").set_name("@a.lua").exec().unwrap_err();

        assert_eq!(short(&error), "a.lua:1: attempt to index a nil value (field 'x')");

        let picture: Value = lua.load("return amend4.ui.icon { icon = 'no_such_symbol' }").eval().unwrap();

        assert!(node::read(&picture, Path::new("/"), &mut Vec::new()).is_err());
    }

    #[test]
    fn a_loop_without_an_end_is_stopped() {
        let host = host();
        let lua = lua(&host, "");

        let error = lua.load("while true do end").exec().unwrap_err();

        assert!(short(&error).contains("took longer"), "{error}");
    }

    #[test]
    fn the_codes_for_signing_in_are_the_ones_of_the_rfc() {
        let host = host();
        let lua = lua(&host, "");

        host.deadline.set(Instant::now() + Duration::from_secs(5));

        lua.load(include_str!("../../plugins/2fa.lua")).set_name("@2fa.lua").exec().unwrap();

        let call = |name: &str, words: &[&str]| -> Option<String> {
            let command = host.inner.borrow().commands[name].clone();

            command.call(mlua::Variadic::from_iter(words.iter().map(|word| String::from(*word)))).unwrap()
        };

        // the key is "12345678901234567890", or as much of it as the sum is long
        let key = |long: usize| "GEZDGNBVGY3TQOJQ".repeat(7)[..(long * 8).div_ceil(5)].to_owned();

        let cases = [
            ("SHA1", 20, ["94287082", "07081804", "65353130"]),
            ("SHA256", 32, ["46119246", "68084774", "77737706"]),
            ("SHA512", 64, ["90693936", "25091201", "47863826"]),
        ];

        for (sum, long, codes) in cases {
            let link = format!("otpauth://totp/Ship:me%40home?secret={}&issuer=Ship&algorithm={sum}&digits=8&period=30", key(long));

            for (time, code) in [59_u64, 1_111_111_109, 20_000_000_000].into_iter().zip(codes) {
                lua.load(format!("os.time = function() return {time} end")).exec().unwrap();

                assert_eq!(call("code", &[&link]).as_deref(), Some(code), "{sum} at {time}");
            }
        }

        // what a page shows is a key with spaces in it, which has no name yet
        assert_eq!(call("code", &["gezd gnbv gy3t qojq gezd gnbv gy3t qojq"]).as_deref(), Some("353130"));
        assert!(call("add", &["gezd gnbv gy3t qojq"]).is_some());
        assert_eq!(call("add", &["gezd gnbv gy3t qojq", "My", "ship"]), None);
        assert_eq!(call("add", &["otpauth://totp/GitHub:me?secret=GEZDGNBV&issuer=GitHub"]), None);

        // two at once from Google Authenticator, the second of which counts and is left out
        let export = "otpauth-migration://offline?data=ChwKCkhlbGxvId6tvu8SA2JvYhoDTGFiIAEoATACChAKBUhlbGxvEgFjIAEoATABEAEYASAA";

        assert_eq!(call("add", &[export]), None);
        assert_eq!(call("list", &[]).as_deref(), Some("My ship\nGitHub  me\nLab  bob"));
        assert_eq!(call("code", &["lab"]), call("code", &["JBSWY3DPEHPK3PXP"]));

        assert_eq!(call("delete", &["github"]), None);
        assert_eq!(call("list", &[]).as_deref(), Some("My ship\nLab  bob"));
        assert!(call("add", &["hello"]).is_some());
    }

    #[test]
    fn json_and_the_store_come_back_the_same() {
        let host = host();
        let lua = lua(&host, r#"{"count":3}"#);

        let count: i64 = lua.load("return amend4.store.count").eval().unwrap();

        assert_eq!(count, 3);

        let text: String = lua.load("return amend4.json.encode(amend4.json.decode('{\"list\":[1,2]}'))").eval().unwrap();

        assert_eq!(text, r#"{"list":[1,2]}"#);

        // {"a":1} as the link of an app would hold it
        let packed = "amend4.json.decode(amend4.inflate(amend4.base64('AAAAB3icq1ZKVLIyrAUACCoCCQ'):sub(5))).a";

        assert_eq!(lua.load(format!("return {packed}")).eval::<i64>().unwrap(), 1);
        assert!(lua.load("return amend4.base64('no *') == nil and amend4.inflate('nothing') == nil").eval::<bool>().unwrap());

        let nothing: bool = lua.load("return amend4.json.decode('{\"a\":null}').a == nil").eval().unwrap();

        assert!(nothing);
    }
}
