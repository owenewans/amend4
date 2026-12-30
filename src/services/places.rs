//! Where windows are on the screen, for the ones that can be seen.

use serde_json::Value;

use crate::shell::{bar, dock};

use super::frames::{Area, Frame};
use super::own_id;
use super::socket::{self, Sway};
use super::toplevels::Toplevels;
use super::windows::{Compositor, compositor, text};

/// A window that can be seen, in the order they lie on top of each other, the lowest first.
#[derive(Clone, PartialEq, Debug)]
pub struct Place {
    pub id: String,
    pub app: String,
    pub title: String,
    pub area: Area,
    /// A part of it is past the side of the screen.
    pub cut: bool,
    /// Another window could be there just as well.
    pub unsure: bool,
}

/// The windows on a monitor. `frame` is what it shows and `size` how large it is for widgets.
pub fn places(output: &str, frame: &Frame, size: (f32, f32)) -> Vec<Place> {
    // the compositor does not know that we draw larger or smaller
    let ours = crate::config::scale();

    let found = match compositor() {
        Compositor::Sway => {
            let mut found = Vec::new();

            sway(&socket::sway(Sway::Tree), output, (0.0, 0.0), &mut found);

            found
        }
        Compositor::Hyprland => hyprland(&socket::hyprland("clients"), &socket::hyprland("monitors"), output),
        Compositor::Niri => {
            let (top, bottom) = reserved();

            let (windows, workspaces) = (socket::niri("Windows"), socket::niri("Workspaces"));

            niri(&windows, &workspaces, output, frame, (size.0 * ours, size.1 * ours), (top * ours, bottom * ours))
        }
        Compositor::Jay => jay(&Toplevels::read(), output),
        Compositor::Mango | Compositor::Unknown => Vec::new(),
    };

    found
        .into_iter()
        .map(|place| {
            let Area { x, y, width, height } = place.area;

            let whole = Area::new(x / ours, y / ours, width / ours, height / ours);
            let area = whole.within(size.0, size.1);

            Place { area, cut: area.width < whole.width - 1.0 || area.height < whole.height - 1.0, ..place }
        })
        .filter(|place| place.area.width > 24.0 && place.area.height > 24.0)
        .collect()
}

fn number(value: &Value) -> f32 {
    value.as_f64().unwrap_or(0.0) as f32
}

fn sway(node: &Value, output: &str, origin: (f32, f32), found: &mut Vec<Place>) {
    let rect = &node["rect"];
    let (x, y) = (number(&rect["x"]), number(&rect["y"]));

    let origin = if node["type"] == "output" {
        if node["name"] != output {
            return;
        }

        (x, y)
    } else {
        origin
    };

    if node["pid"].is_number() && node["visible"] == true {
        // the borders are not part of the window
        let inside = &node["window_rect"];

        let app = if node["app_id"].is_string() { &node["app_id"] } else { &node["window_properties"]["class"] };

        found.push(Place {
            id: text(&node["id"]),
            app: own_id(text(app), &text(&node["name"])),
            title: text(&node["name"]),
            area: Area::new(
                x - origin.0 + number(&inside["x"]),
                y - origin.1 + number(&inside["y"]),
                number(&inside["width"]),
                number(&inside["height"]),
            ),
            cut: false,
            unsure: false,
        });
    }

    for kind in ["nodes", "floating_nodes"] {
        for child in node[kind].as_array().into_iter().flatten() {
            sway(child, output, origin, found);
        }
    }
}

fn jay(toplevels: &Toplevels, output: &str) -> Vec<Place> {
    let Some((_, (x, y))) = toplevels.monitors.iter().find(|(name, _)| name == output) else {
        return Vec::new();
    };

    let mut seen: Vec<_> = toplevels
        .matched()
        .into_iter()
        .filter_map(|(window, known)| Some((window, known?)))
        .filter(|(_, known)| known.visible && known.output == output)
        .collect();

    seen.sort_by_key(|(_, known)| known.floating);

    seen.into_iter()
        .map(|(window, known)| Place {
            id: window.id.clone(),
            app: own_id(window.app.clone(), &window.title),
            title: window.title.clone(),
            area: Area::new(known.at.0 - *x as f32, known.at.1 - *y as f32, known.size.0, known.size.1),
            cut: false,
            unsure: false,
        })
        .collect()
}

fn hyprland(clients: &Value, monitors: &Value, output: &str) -> Vec<Place> {
    let Some(monitor) = monitors.as_array().into_iter().flatten().find(|monitor| monitor["name"] == output) else {
        return Vec::new();
    };

    let (x, y) = (number(&monitor["x"]), number(&monitor["y"]));

    let on = |workspace: &Value| *workspace == monitor["activeWorkspace"]["id"] || *workspace == monitor["specialWorkspace"]["id"];

    let mut seen: Vec<&Value> = clients
        .as_array()
        .into_iter()
        .flatten()
        .filter(|client| client["mapped"] != false && client["hidden"] != true && on(&client["workspace"]["id"]))
        .collect();

    // floating ones lie on top, and among those the ones used last
    seen.sort_by_key(|client| (client["floating"] == true, -client["focusHistoryID"].as_i64().unwrap_or(0)));

    seen.into_iter()
        .map(|client| Place {
            id: text(&client["address"]),
            app: own_id(text(&client["class"]), &text(&client["title"])),
            title: text(&client["title"]),
            area: Area::new(
                number(&client["at"][0]) - x,
                number(&client["at"][1]) - y,
                number(&client["size"][0]),
                number(&client["size"][1]),
            ),
            cut: false,
            unsure: false,
        })
        .collect()
}

/// How much of the screen our own surfaces keep free of windows, at the top and at the bottom.
fn reserved() -> (f32, f32) {
    let around = bar::around();

    (around.top, around.bottom + dock::reserved())
}

struct Tile<'a> {
    window: &'a Value,
    size: (f32, f32),
}

/// niri says how large its tiled windows are but not where they are. They stand in columns with one
/// gap everywhere, so the gap follows from their heights, and where the columns begin can be seen:
/// it is where the picture has edges exactly as far apart as the window is wide.
fn niri(windows: &Value, workspaces: &Value, output: &str, frame: &Frame, (width, height): (f32, f32), reserved: (f32, f32)) -> Vec<Place> {
    let list = |value: &Value| value.as_array().cloned().unwrap_or_default();

    let Some(workspace) = list(workspaces).into_iter().find(|workspace| workspace["output"] == output && workspace["is_active"] == true) else {
        return Vec::new();
    };

    let windows: Vec<Value> = list(windows).into_iter().filter(|window| window["workspace_id"] == workspace["id"]).collect();

    let place = |window: &Value, x: f32, y: f32| {
        let layout = &window["layout"];

        Place {
            id: text(&window["id"]),
            app: own_id(text(&window["app_id"]), &text(&window["title"])),
            title: text(&window["title"]),
            area: Area::new(
                x + number(&layout["window_offset_in_tile"][0]),
                y + number(&layout["window_offset_in_tile"][1]),
                number(&layout["window_size"][0]),
                number(&layout["window_size"][1]),
            ),
            cut: false,
            unsure: false,
        }
    };

    let mut columns: Vec<(u64, Vec<Tile>)> = Vec::new();
    let mut floating = Vec::new();

    for window in &windows {
        let layout = &window["layout"];

        if let Some(at) = layout["tile_pos_in_workspace_view"].as_array() {
            floating.push(place(window, number(&at[0]), number(&at[1])));
        } else if let Some(column) = layout["pos_in_scrolling_layout"][0].as_u64() {
            let tile = Tile { window, size: (number(&layout["tile_size"][0]), number(&layout["tile_size"][1])) };

            match columns.iter_mut().find(|(index, _)| *index == column) {
                Some((_, tiles)) => tiles.push(tile),
                None => columns.push((column, vec![tile])),
            }
        }
    }

    columns.sort_by_key(|(index, _)| *index);

    for (_, tiles) in &mut columns {
        tiles.sort_by_key(|tile| tile.window["layout"]["pos_in_scrolling_layout"][1].as_u64());
    }

    let active = &workspace["active_window_id"];

    let focused = columns
        .iter()
        .position(|(_, tiles)| tiles.iter().any(|tile| tile.window["id"] == *active))
        .unwrap_or(0);

    let mut found = Vec::new();

    if !columns.is_empty() {
        let room = height - reserved.0 - reserved.1;

        let gap = columns
            .iter()
            .map(|(_, tiles)| (room - tiles.iter().map(|tile| tile.size.1).sum::<f32>()) / (tiles.len() + 1) as f32)
            .fold(f32::MAX, f32::min)
            .clamp(0.0, 200.0);

        let wide: Vec<f32> = columns.iter().map(|(_, tiles)| tiles.iter().map(|tile| tile.size.0).fold(0.0, f32::max)).collect();

        // the columns as they stand next to each other, counted from the focused one
        let mut offsets = vec![0.0; columns.len()];

        for index in focused + 1..columns.len() {
            offsets[index] = offsets[index - 1] + wide[index - 1] + gap;
        }

        for index in (0..focused).rev() {
            offsets[index] = offsets[index + 1] - wide[index] - gap;
        }

        let top = reserved.0 + gap;

        let start = lined_up(frame, frame.width as f32 / width, &offsets, &wide, (top, height - reserved.1 - gap), width, gap, focused);

        if let Some((start, unsure)) = start {
            for ((_, tiles), offset) in columns.iter().zip(&offsets) {
                let mut y = top;

                for tile in tiles {
                    found.push(Place { unsure, ..place(tile.window, start + offset, y) });

                    y += tile.size.1 + gap;
                }
            }
        }
    }

    found.extend(floating);

    found
}

/// Where the focused column begins: the place at which the sides of all columns fall on edges. Also
/// says whether there is another place that is as good.
#[allow(clippy::too_many_arguments)]
fn lined_up(
    frame: &Frame,
    scale: f32,
    offsets: &[f32],
    wide: &[f32],
    (top, bottom): (f32, f32),
    width: f32,
    gap: f32,
    focused: usize,
) -> Option<(f32, bool)> {
    let rows: Vec<usize> = ((top * scale) as usize..(bottom * scale) as usize).step_by(7).filter(|row| *row < frame.height).collect();

    if rows.is_empty() {
        return None;
    }

    // how much of the height the picture changes at, between this column of pixels and the one before
    let edges: Vec<f32> = (0..frame.width)
        .map(|x| {
            if x == 0 {
                return 0.0;
            }

            let changes = rows.iter().filter(|&&y| {
                let (before, after) = (frame.at(x - 1, y), frame.at(x, y));

                before.iter().zip(after).map(|(a, b)| u32::from(a.abs_diff(b))).sum::<u32>() > 12
            });

            changes.count() as f32 / rows.len() as f32
        })
        .collect();

    let edge = |x: f32| {
        let at = (x * scale).round();

        // the last column of pixels has nothing after it to differ from
        (at > 0.0 && (at as usize) < frame.width).then(|| edges[at as usize])
    };

    // of columns that are equally wide any could be the focused one. That has a ring around it, so
    // there is one more edge close by on both sides
    let ringed = |start: f32| {
        const SEEN: f32 = 0.6;

        let near = 1..=((gap * scale / 2.0) as usize).max(2);

        let (left, right) = ((start * scale).round() as usize, ((start + wide[focused]) * scale).round() as usize);

        let before = near.clone().filter_map(|step| edges.get(left.checked_sub(step)?)).any(|edge| *edge > SEEN);
        let after = near.filter_map(|step| edges.get(right + step)).any(|edge| *edge > SEEN);

        before && after
    };

    // an edge where a side should be speaks for a place, a side without one against it. Counted
    // together, so of two places that both fit the one that explains more windows is taken
    let score = |start: f32| {
        let sides = offsets.iter().zip(wide).flat_map(|(offset, wide)| [start + offset, start + offset + wide]);

        let sides = sides.filter_map(edge).map(|edge| edge - 0.35).sum::<f32>();

        sides + if ringed(start) { 1.0 } else { 0.0 }
    };

    let last = (width - wide[focused]).max(0.0);

    let steps = (last * scale) as usize;

    let scores: Vec<(f32, f32)> = (0..=steps).map(|step| step as f32 / scale).map(|start| (start, score(start))).collect();

    let (start, most) = scores.iter().copied().max_by(|a, b| a.1.total_cmp(&b.1))?;

    // the places right beside it are the same one
    let close = scores.iter().any(|(other, score)| (other - start).abs() > 24.0 && *score > most - 0.5);

    (most > 0.0).then_some((start, close))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    /// Two windows and a third that is cut off by the right side of the screen.
    #[test]
    fn niri_columns_are_found_in_the_picture() {
        let (width, height) = (400_usize, 200_usize);

        let mut frame = Frame { width, height, pixels: vec![20; width * height * 3] };

        // from 30 to 150, from 160 to 340, and from 350 on
        for (from, to, color) in [(30, 150, 90), (160, 340, 140), (350, 400, 200)] {
            for y in 30..190 {
                for x in from..to {
                    let at = (y * width + x) * 3;

                    frame.pixels[at..at + 3].fill(color);
                }
            }
        }

        let window = |id: u32, column: u32, wide: f32| {
            json!({"id": id, "app_id": "app", "title": "", "workspace_id": 1, "layout": {
                "pos_in_scrolling_layout": [column, 1], "tile_size": [wide, 160.0], "window_size": [wide, 160.0],
                "tile_pos_in_workspace_view": null, "window_offset_in_tile": [0.0, 0.0],
            }})
        };

        let windows = json!([window(3, 3, 120.0), window(1, 1, 120.0), window(2, 2, 180.0)]);
        let workspaces = json!([{"id": 1, "output": "A", "is_active": true, "active_window_id": 2}]);

        let found = niri(&windows, &workspaces, "A", &frame, (400.0, 200.0), (20.0, 0.0));

        let area = |id: &str| found.iter().find(|place| place.id == id).unwrap().area;

        assert_eq!(area("1"), Area::new(30.0, 30.0, 120.0, 160.0));
        assert_eq!(area("2"), Area::new(160.0, 30.0, 180.0, 160.0));
        assert_eq!(area("3").x, 350.0);

        // the same with two that are equally wide, where the second one is in front
        let windows = json!([window(1, 1, 120.0), window(2, 2, 120.0)]);

        let mut frame = Frame { width, height, pixels: vec![20; width * height * 3] };

        for from in [30, 160] {
            for y in 30..190 {
                for x in from..from + 120 {
                    let at = (y * width + x) * 3;

                    frame.pixels[at..at + 3].fill(90);
                }
            }
        }

        let found = niri(&windows, &workspaces, "A", &frame, (400.0, 200.0), (20.0, 0.0));

        assert_eq!(found.iter().find(|place| place.id == "2").unwrap().area.x, 160.0);

        // three of them, and two on the screen: the one in front can be on either side
        let windows = json!([window(1, 1, 120.0), window(2, 2, 120.0), window(3, 3, 120.0)]);

        let found = niri(&windows, &workspaces, "A", &frame, (400.0, 200.0), (20.0, 0.0));

        assert!(found.iter().all(|place| place.unsure));

        // until a ring around it tells
        for (from, to) in [(26, 30), (150, 154)] {
            for y in 26..194 {
                for x in from..to {
                    let at = (y * width + x) * 3;

                    frame.pixels[at..at + 3].fill(230);
                }
            }
        }

        let found = niri(&windows, &workspaces, "A", &frame, (400.0, 200.0), (20.0, 0.0));

        assert!(found.iter().all(|place| !place.unsure));
        assert_eq!(found.iter().find(|place| place.id == "2").unwrap().area.x, 30.0);

        // nothing to go by
        let blank = Frame { width, height, pixels: vec![20; width * height * 3] };

        assert!(niri(&windows, &workspaces, "A", &blank, (400.0, 200.0), (20.0, 0.0)).is_empty());
    }

    #[test]
    fn hyprland_shows_only_the_workspace_in_front() {
        let clients = json!([
            {"address": "0x1", "class": "a", "title": "", "workspace": {"id": 1}, "at": [1930, 50], "size": [500, 400], "focusHistoryID": 1},
            {"address": "0x2", "class": "b", "title": "", "workspace": {"id": 2}, "at": [0, 0], "size": [500, 400], "focusHistoryID": 0},
        ]);

        let monitors = json!([{"name": "B", "x": 1920, "y": 0, "activeWorkspace": {"id": 1}, "specialWorkspace": {"id": 0}}]);

        let found = hyprland(&clients, &monitors, "B");

        assert_eq!(found.len(), 1);
        assert_eq!(found[0].area, Area::new(10.0, 50.0, 500.0, 400.0));
    }
}
