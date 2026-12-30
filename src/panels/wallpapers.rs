//! Choosing a wallpaper, from the folder or from Wallhaven, and the palette made from it.

use std::path::PathBuf;

use amane::{
    Center, Color, Column, Full, Image, Key, Parent, Rectangle, Row, Service, Stack, Start,
    TextInput, Widget, children,
};

use crate::config::{Mode, Settings, Variant};
use crate::i18n::t;
use crate::services::held::shared;
use crate::services::scenery::{is_movie, still};
use crate::services::wallpapers::{Online, Search, TOPICS, Wallpapers, choose, random, take};
use crate::theme::{Scheme, Theme, alpha, luminance};
use crate::ui::shapes::{Form, shape};
use crate::ui::motion::{STEADY, glide};
use crate::ui::scroll;
use crate::ui::{self, BODY, Items, Look, SMALL, icon, icons, lit, strong, tap, text};

#[derive(Clone, Copy, PartialEq, Default)]
pub enum Source {
    #[default]
    Folder,
    Favourites,
    Online,
}

#[derive(Default)]
pub struct Picker {
    source: Source,
}

shared!(Picker);

impl Service for Picker {
    fn new() -> Self {
        Self::default()
    }

    fn listen() {}
}

pub fn reset() {}

pub fn key(key: Key) {
    if key == Key::Tab {
        let next = match Picker::read().source {
            Source::Folder => Source::Favourites,
            Source::Favourites => Source::Online,
            Source::Online => Source::Folder,
        };

        show(next);
    }
}

fn show(source: Source) {
    Picker::write().source = source;

    let search = Search::read();

    let fresh = search.results.is_empty() && !search.busy;

    drop(search);

    if source == Source::Online && fresh {
        Search::start("");
    }
}

pub fn variant_name(variant: Variant) -> &'static str {
    match variant {
        Variant::Neutral => t("Neutral", "Нейтральная"),
        Variant::TonalSpot => t("Tonal", "Тональная"),
        Variant::Content => t("Content", "По содержимому"),
        Variant::Fidelity => t("Faithful", "Точная"),
        Variant::Vibrant => t("Vibrant", "Сочная"),
        Variant::Expressive => t("Expressive", "Выразительная"),
        Variant::FruitSalad => t("Fruit salad", "Фруктовая"),
        Variant::Rainbow => t("Rainbow", "Радуга"),
        Variant::Monochrome => t("Monochrome", "Монохром"),
    }
}

/// The colours found in the wallpaper, to build the palette from one of them.
pub fn seeds(place: &str) -> Option<Row> {
    const SIZE: f32 = 36.0;

    let theme = Theme::read();
    let chosen = Settings::read().config.theme.clone();

    // with one colour there is nothing to choose
    if theme.found.len() < 2 {
        return None;
    }

    let mut row: Items = Vec::new();

    for (index, color) in theme.found.iter().copied().enumerate() {
        let id = format!("{place} seed {index}");

        let selected = chosen.scheme.is_empty() && chosen.accent.is_empty() && chosen.pick.min(theme.found.len() - 1) == index;

        let part = ui::motion::spring(format!("chosen {id}"), if selected { 1.0 } else { 0.0 });

        let form = if selected { Form::Cookie(9) } else { Form::Circle };

        let size = 28.0 + 6.0 * part + 2.0 * ui::motion::hover(&id);

        let ink = if luminance(color) > 0.35 { Color::BLACK } else { Color::WHITE };

        let mark = if selected { icon(icons::CHECK, 18.0, ink) } else { text("", 18.0, ink) };

        let dot = Rectangle::new()
            .width(SIZE)
            .height(SIZE)
            .align_child(Center, Center)
            .child(ui::stack_center(size, size, shape(form, size, 0.0, color), mark));

        row.push(Box::new(tap(dot, &id, move || {
            Settings::change(|config| {
                config.theme.pick = index;
                config.theme.scheme.clear();
                config.theme.accent.clear();
            });

            TextInput::set_text("settings accent", "");
        })));
    }

    Some(Row::new(row).gap(2.0))
}

/// The palettes a wallpaper can give, as circles of their main colours, no wider than `most` together.
pub fn swatches(c: &Scheme, place: &str, most: f32) -> Row {
    let chosen = Settings::read().config.theme.clone();
    let theme = Theme::read();

    let count = theme.previews.len().max(2) as f32;

    // smaller in a narrow window, so that none of them is cut off
    let whole = (most / count).clamp(24.0, 40.0);
    let gap = ((most - count * whole) / (count - 1.0)).clamp(0.0, 4.0);

    let mut row: Items = Vec::new();

    for (variant, [primary, secondary, tertiary]) in theme.previews.iter().copied() {
        let id = format!("{place} variant {variant:?}");

        let selected = chosen.scheme.is_empty() && chosen.variant == variant;

        let ring = glide(format!("ring {id}"), if selected { 1.0 } else { 0.0 }, STEADY);

        let size = whole - 10.0 * ring;
        let half = size / 2.0;

        let colors = Rectangle::new().width(size).height(size).radius(Full).clip().fill(primary).child(Stack::new(children![
            Rectangle::new().width(half).height(half).fill(secondary).translate(0.0, half),
            Rectangle::new().width(half).height(half).fill(tertiary).translate(half, half),
        ]));

        let button = Rectangle::new()
            .width(whole)
            .height(whole)
            .radius(Full)
            .fill(lit(&id, Color::TRANSPARENT, c.on_surface))
            .border(2.0, alpha(c.primary, ring))
            .align_child(Center, Center)
            .child(colors);

        row.push(Box::new(tap(button, &id, move || {
            Settings::change(|config| {
                config.theme.variant = variant;
                config.theme.scheme.clear();
            });
        })));
    }

    Row::new(row).gap(gap)
}

const PALETTE: f32 = 64.0;

/// The height of the searches to begin with.
const TOPIC: f32 = 36.0;

/// Between two pictures.
const GAP: f32 = 12.0;

/// How wide a picture is at least: one of your own, and one of the many to choose from.
const OWN: f32 = 258.0;
const FOUND: f32 = 206.0;

/// The names of the search field and of the list below it.
const INPUT: &str = "wallhaven";
const LIST: &str = "online wallpapers";

/// How many pictures of at least this width stand beside each other.
fn columns(inside: f32, least: f32) -> f32 {
    ((inside + GAP) / (least + GAP)).floor().max(2.0)
}

/// The largest width up to this that both kinds of pictures fill to the last pixel.
fn across(most: f32) -> f32 {
    let mut inside = most.floor();

    while inside > 100.0 && [OWN, FOUND].iter().any(|least| (inside + GAP) % columns(inside, *least) != 0.0) {
        inside -= 1.0;
    }

    inside
}

pub fn view(c: &Scheme, screen: f32, room: f32) -> Rectangle {
    let settings = Settings::read();
    let source = Picker::read().source;

    let padding = super::inset();
    let inside = across((screen - 80.0).min(1160.0) - padding * 2.0);
    let width = inside + padding * 2.0;

    let columns = columns(inside, if source == Source::Online { FOUND } else { OWN });
    let tile_width = (inside + GAP) / columns - GAP;
    let tile_height = (tile_width * 0.5625).floor();

    let tabs = ui::segmented(
        c,
        "wallpaper source",
        &[
            (Source::Folder, String::from(t("Folder", "Папка"))),
            (Source::Favourites, String::from(t("Favorites", "Избранное"))),
            (Source::Online, String::from("Wallhaven")),
        ],
        source,
        show,
    );

    let right: Rectangle = if source == Source::Online {
        ui::field(
            c,
            Some(icons::SEARCH),
            300.0,
            40.0,
            TextInput::new(INPUT)
                .placeholder(t("Search Wallhaven", "Поиск на Wallhaven"))
                .on_submit(|query| Search::start(&query)),
        )
    } else {
        ui::button(c, "wallpaper random", Some(icons::SHUFFLE), t("Random", "Случайные"), Look::Tonal, random)
    };

    let mode = settings.config.theme.mode;

    let mut choices: Items = Vec::new();

    if let Some(seeds) = seeds("wallpapers") {
        choices.push(Box::new(seeds));
        choices.push(Box::new(Rectangle::new().width(2.0).height(24.0).radius(1.0).fill(c.outline_variant)));
    }

    choices.push(Box::new(swatches(c, "wallpapers", inside * 0.45)));
    choices.push(Box::new(text(variant_name(settings.config.theme.variant), BODY, c.on_surface_variant)));

    let palette = ui::group(c, Parent, PALETTE, amane::Padding { top: 0.0, right: 12.0, bottom: 0.0, left: 16.0 })
        .align_child(Start, Center)
        .child(ui::spread(
            Row::new(choices).gap(14.0).align(Center),
            ui::segmented(
                c,
                "wallpaper mode",
                &[(Mode::Dark, String::from(t("Dark", "Тёмная"))), (Mode::Light, String::from(t("Light", "Светлая")))],
                mode,
                |mode| Settings::change(|config| config.theme.mode = mode),
            ),
        ));

    let current = settings.config.wallpaper.path.clone();
    let favourites = settings.config.wallpaper.favourites.clone();

    let size = (tile_width, tile_height);

    let (query, busy, results) = {
        let search = Search::read();

        (search.query.clone(), search.busy, search.results.len())
    };

    // what stands around the pictures
    let above = if source == Source::Online { TOPIC + 16.0 } else { 0.0 };
    let around = padding * 2.0 + 40.0 + above + PALETTE + 32.0;

    let shown = match source {
        Source::Folder => Wallpapers::read().list.len(),
        Source::Favourites => favourites.len(),
        // there are 24 on a page, and the panel stays as large as it is while they come
        Source::Online if busy => 24,
        Source::Online => results,
    };

    let lines = (shown as f32 / columns).ceil();
    let tall = if shown == 0 { 176.0 } else { lines * (tile_height + GAP) - GAP };

    let height = (around + tall).min(room.min(860.0));

    let room = (inside, (height - around).max(1.0));

    let body: Box<dyn Widget> = match source {
        Source::Folder | Source::Favourites => {
            let list: Vec<PathBuf> = if source == Source::Folder {
                Wallpapers::read().list.clone()
            } else {
                favourites.iter().map(PathBuf::from).collect()
            };

            if list.is_empty() {
                let (title, detail) = if source == Source::Folder {
                    (t("No pictures", "Нет картинок"), settings.config.wallpaper.folder.clone())
                } else {
                    (t("No favorites", "Избранного нет"), String::new())
                };

                Box::new(ui::empty(c, icons::IMAGE, title, &detail))
            } else {
                let tiles = list.iter().map(|path| local(c, path, &current, &favourites, size)).collect();

                Box::new(ui::scroll::rounded(c, "wallpapers", room, ui::corner(), 0.0, grid(tiles, columns as usize)))
            }
        }
        Source::Online => online(c, &current, size, columns as usize, room),
    };

    let mut parts: Items = vec![Box::new(ui::spread(tabs, right))];

    if source == Source::Online {
        parts.push(Box::new(topics(c, &query, inside)));
    }

    parts.push(Box::new(Rectangle::new().width(Parent).height(room.1).child(Column::new(vec![body]).width(Parent).height(Parent))));
    parts.push(Box::new(palette));

    ui::sheet(c, width, height, padding).clip().child(Column::new(parts).gap(16.0).width(Parent))
}

fn grid(tiles: Vec<Rectangle>, columns: usize) -> Column {
    let mut rows: Items = Vec::new();
    let mut tiles = tiles.into_iter().peekable();

    while tiles.peek().is_some() {
        let row: Items = tiles.by_ref().take(columns).map(|tile| Box::new(tile) as Box<dyn Widget>).collect();

        rows.push(Box::new(Row::new(row).gap(GAP)));
    }

    Column::new(rows).gap(GAP).width(Parent)
}

fn picture(path: &PathBuf, id: &str, (width, height): (f32, f32), selected: bool, c: &Scheme) -> Rectangle {
    let amount = ui::motion::hover(id);

    Rectangle::new()
        .width(width)
        .height(height)
        .radius(ui::corner())
        .fill(Image::cover(still(path)).thumbnail(540, 304))
        .border(if selected { 3.0 } else { 2.0 * amount }, if selected { c.primary } else { alpha(c.primary, amount) })
}

fn local(c: &Scheme, path: &PathBuf, current: &str, favourites: &[String], size: (f32, f32)) -> Rectangle {
    let name = path.to_string_lossy().into_owned();
    let id = format!("wallpaper {name}");

    let selected = name == current;
    let favourite = favourites.contains(&name);

    let mut tile = picture(path, &id, size, selected, c).padding(10.0).align_child(amane::End, Start);

    let heart = format!("heart {name}");

    if favourite || ui::motion::is_hovered(&id) || ui::motion::is_hovered(&heart) {
        let (symbol, ink) = (ui::icon(icons::FAVORITE, 20.0, c.primary), ui::line_icon(icons::FAVORITE, 20.0, c.on_surface));

        let button = Rectangle::new()
            .width(36.0)
            .height(36.0)
            .radius(Full)
            .fill(ui::lit(&heart, alpha(c.surface, 0.88), c.on_surface))
            .align_child(Center, Center)
            .child(if favourite { symbol } else { ink });

        tile = tile.child(tap(button, &heart, move || {
            Settings::change(|config| {
                let list = &mut config.wallpaper.favourites;

                match list.iter().position(|kept| *kept == name) {
                    Some(at) => {
                        list.remove(at);
                    }
                    None => list.push(name.clone()),
                }
            });
        }));
    }

    let path = path.clone();

    let tile = tap(tile, &id, {
        let path = path.clone();

        move || choose(&path)
    });

    if !is_movie(&path) {
        return tile;
    }

    let mark = Rectangle::new()
        .width(28.0)
        .height(28.0)
        .radius(Full)
        .fill(alpha(c.surface, 0.88))
        .align_child(Center, Center)
        .translate(10.0, size.1 - 38.0)
        .child(ui::icon(icons::PLAY_ARROW, 18.0, c.on_surface));

    Rectangle::new().width(size.0).height(size.1).child(Stack::new(children![tile, mark]))
}

/// Searches to begin with, as many as fit beside each other.
fn topics(c: &Scheme, chosen: &str, inside: f32) -> Row {
    const GAP: f32 = 2.0;
    const SIDE: f32 = 12.0;

    let wide = |(english, russian, _): &(&'static str, &'static str, &'static str)| ui::width_of(&strong(t(english, russian), BODY, c.on_surface)) + SIDE * 2.0;

    // as many as fit
    let mut taken = -GAP;

    let topics: Vec<_> = TOPICS
        .iter()
        .take_while(|topic| {
            taken += wide(topic) + GAP;

            taken <= inside
        })
        .collect();

    // and they go from one side to the other, like the pictures under them
    let used: f32 = topics.iter().map(|topic| wide(topic) + GAP).sum::<f32>() - GAP;
    let more = ((inside - used) / topics.len().max(1) as f32).max(0.0);

    let last = topics.len().saturating_sub(1);

    let row = topics.into_iter().enumerate().map(|(index, topic)| {
        let (english, russian, query) = *topic;

        let ends = (index == 0, index == last);

        let choice = ui::choice_in(c, &format!("topic {english}"), t(english, russian), chosen == query, wide(topic) + more, ends, move || {
            TextInput::set_text(INPUT, "");

            Search::start(query);
        });

        Box::new(choice) as Box<dyn Widget>
    });

    Row::new(row.collect()).gap(GAP).height(TOPIC)
}

/// A picture that was found. It is only drawn when it is in sight or close to it, what is on no
/// window takes no memory.
fn found(c: &Scheme, found: &Online, busy: bool, selected: bool, (width, height): (f32, f32), near: bool) -> Rectangle {
    let id = format!("online {}", found.id);

    let whole = || Rectangle::new().width(width).height(height).radius(ui::corner());

    let hovered = ui::motion::hover(&id);

    let mut layers: Items = Vec::new();

    if near && found.ready {
        layers.push(Box::new(whole().fill(Image::cover(&found.preview))));
    }

    if selected || hovered > 0.0 {
        layers.push(Box::new(whole().border(if selected { 3.0 } else { 2.0 * hovered }, alpha(c.primary, if selected { 1.0 } else { hovered }))));
    }

    // the size matters when choosing, but only for the one being looked at
    if busy || ui::motion::is_hovered(&id) {
        let caption = strong(if busy { t("Downloading", "Скачиваю") } else { found.resolution.as_str() }, SMALL, c.on_surface);

        let caption = Rectangle::new()
            .width(ui::width_of(&caption) + 20.0)
            .height(26.0)
            .radius(Full)
            .fill(alpha(c.surface, 0.88))
            .align_child(Center, Center)
            .child(caption);

        layers.push(Box::new(whole().padding(10.0).align_child(Start, amane::End).child(caption)));
    }

    let found = found.clone();

    tap(whole().fill(c.surface_container_high).child(Stack::new(layers)), &id, move || take(&found))
}

fn online(c: &Scheme, current: &str, size: (f32, f32), columns: usize, (width, height): (f32, f32)) -> Box<dyn Widget> {
    let search = Search::read();

    if search.results.is_empty() {
        return Box::new(if search.busy {
            ui::waiting(c, t("Searching", "Ищу"))
        } else {
            ui::empty(c, icons::IMAGE, &search.message, "")
        });
    }

    const LINE: f32 = 24.0;

    let view = if search.message.is_empty() { height } else { height - LINE - 10.0 };

    let step = size.1 + GAP;
    let whole = search.results.len().div_ceil(columns) as f32 * step - GAP;

    let offset = scroll::sight(LIST, search.number, view, whole).offset;

    // the next ones are there before anybody has come to the end
    if offset + view * 2.0 > whole {
        search.more();
    }

    let tiles = search
        .results
        .iter()
        .enumerate()
        .map(|(index, online)| {
            let top = (index / columns) as f32 * step - offset;

            let near = top < view * 2.0 && top + size.1 > -view;

            let selected = current.contains(&format!("/wallhaven-{}.", online.id));

            found(c, online, search.fetching == online.id, selected, size, near)
        })
        .collect();

    let list = ui::scroll::rounded(c, LIST, (width, view), ui::corner(), 0.0, grid(tiles, columns));

    if search.message.is_empty() {
        return Box::new(list);
    }

    Box::new(
        Column::new(vec![
            Box::new(
                Row::new(children![icon(icons::ERROR, 20.0, c.error), text(search.message.as_str(), BODY, c.on_surface)])
                    .gap(8.0)
                    .align(Center)
                    .height(LINE),
            ),
            Box::new(list),
        ])
        .gap(10.0),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pictures_end_where_the_panel_does() {
        for most in [1136.0, 856.4, 700.0, 1016.0] {
            let inside = across(most);

            assert!(inside <= most && inside > most - 40.0, "{most}: {inside}");
            assert!([OWN, FOUND].iter().all(|least| ((inside + GAP) / columns(inside, *least)).fract() == 0.0));
        }
    }
}
