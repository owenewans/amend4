use std::borrow::Cow;
use std::path::{Path, PathBuf};

use amane::Color;

use super::{looks, quote};
use crate::config::{Settings, write_atomically};
use crate::paths;
use crate::theme::{Scheme, luminance, mix};

pub(super) const NAME: &str = "Amend4";

fn folder() -> PathBuf {
    paths::state("theme").join("dolphin")
}

pub fn export(scheme: &Scheme, icons: Option<&str>) {
    let folder = folder();

    let icons = icons.map(|name| format!("\n[Icons]\nTheme={name}\n")).unwrap_or_default();

    let files = [
        (folder.join("share/color-schemes").join(format!("{NAME}.colors")), colors(scheme, true)),
        (folder.join("xdg/dolphinrc"), settings()),
        (folder.join("xdg/gwenviewrc"), format!("[UiSettings]\nColorScheme={NAME}\n")),
        (folder.join("xdg/haruna/haruna.conf"), format!("[UiSettings]\nColorScheme={NAME}\n")),
        (folder.join("xdg/kdeglobals"), format!("{}{icons}", colors(scheme, true))),
        (folder.join("style.qss"), style(scheme)),
    ];

    for (path, text) in files {
        if let Err(error) = write_atomically(&path, &text) {
            eprintln!("amend4: could not write {}: {error}", path.display());
        }
    }
}

pub fn dressed(command: &str) -> Cow<'_, str> {
    let (program, rest) = command.trim_start().split_once(' ').unwrap_or((command.trim(), ""));

    let name = program.strip_prefix("/usr/bin/").unwrap_or(program);

    if let Some(command) = looks::dressed(name, program, rest) {
        return Cow::Owned(command);
    }

    let is_ours = matches!(name, "dolphin" | "gwenview" | "haruna");

    if !is_ours || !Settings::read().config.theme.dolphin || !folder().join("style.qss").is_file() {
        return Cow::Borrowed(command);
    }

    let set = |name: &str| std::env::var(name).unwrap_or_default();

    Cow::Owned(in_style(program, rest, &folder(), &set("XDG_CONFIG_DIRS"), &set("XDG_DATA_DIRS")))
}

fn in_style(program: &str, rest: &str, folder: &Path, configs: &str, data: &str) -> String {
    let or = |known: &str, usual: &str| String::from(if known.is_empty() { usual } else { known });

    let ours = |name: &str, others: String| quote(&format!("{}:{others}", folder.join(name).display()));

    format!(
        "XDG_CONFIG_DIRS={} XDG_DATA_DIRS={} exec {program} -stylesheet {} {rest}",
        ours("xdg", or(configs, "/etc/xdg")),
        ours("share", or(data, "/usr/local/share:/usr/share")),
        quote(&folder.join("style.qss").to_string_lossy()),
    )
}

fn settings() -> String {
    format!(
        "[UiSettings]\nColorScheme={NAME}\n\n\
         [General]\nShowSpaceInfo=true\nUseTabForSwitchingSplitView=true\n\n\
         [IconsMode]\nIconSize=64\nPreviewSize=128\n\n\
         [MainWindow]\nMenuBar=Disabled\n"
    )
}

fn numbers(color: Color) -> String {
    format!("{},{},{}", color.red(), color.green(), color.blue())
}

pub(super) fn colors(c: &Scheme, clear: bool) -> String {
    let group = |name: &str, back: Color, other: Color, ink: Color, quiet: Color| {
        let lines = [
            ("BackgroundNormal", back),
            ("BackgroundAlternate", other),
            ("ForegroundNormal", ink),
            ("ForegroundInactive", quiet),
            ("ForegroundActive", c.primary),
            ("ForegroundLink", c.primary),
            ("ForegroundVisited", c.tertiary),
            ("ForegroundNegative", c.error),
            ("ForegroundNeutral", c.tertiary),
            ("ForegroundPositive", c.secondary),
            ("DecorationFocus", c.primary),
            ("DecorationHover", c.primary),
        ];

        let lines: String = lines.iter().map(|(key, color)| format!("{key}={}\n", numbers(*color))).collect();

        format!("[Colors:{name}]\n{lines}\n")
    };

    let plain = |name: &str, back: Color, other: Color| group(name, back, other, c.on_surface, c.on_surface_variant);

    [
        format!("[General]\nColorScheme={NAME}\nName={NAME}\n\n[KDE]\ncontrast=0\n\n"),
        plain("Window", c.surface_container, c.surface_container_high),
        plain("View", c.surface, c.surface_container_low),
        plain("Button", c.surface_container_high, c.surface_container_highest),
        plain("Header", c.surface_container, c.surface_container_high),
        plain("Tooltip", c.surface_container_highest, c.surface_container_high),
        plain("Complementary", c.surface_container_low, c.surface_container),
        if clear {
            let chosen = numbers(c.primary);

            group("Selection", c.primary, c.primary_container, c.on_surface, c.on_surface_variant).replacen(&chosen, &format!("{chosen},64"), 1)
        } else {
            group("Selection", c.primary, c.primary_container, c.on_primary, c.on_primary)
        },
        format!(
            "[WM]\nactiveBackground={0}\nactiveForeground={1}\ninactiveBackground={0}\ninactiveForeground={2}\n",
            numbers(c.surface_container),
            numbers(c.on_surface),
            numbers(c.on_surface_variant),
        ),
    ]
    .concat()
}

pub(super) fn style(c: &Scheme) -> String {
    let over = |back: Color, part: f32| mix(back, c.on_surface, part).hex();

    let bar = c.surface_container;

    let edge = if luminance(c.surface) > 0.5 { c.outline_variant } else { c.surface_container_highest };

    format!(
        "QMainWindow, QToolBar, QStatusBar, QDockWidget {{ background: {bar}; border: none; }}
QToolBar {{ padding: 6px; spacing: 4px; }}
QToolBar::separator, QMainWindow::separator {{ background: transparent; width: 4px; height: 4px; }}
QToolButton {{ background: {high}; border: none; border-radius: 10px; padding: 4px 10px; color: {ink}; }}
QToolButton:hover {{ background: {high_over}; }}
QToolButton:checked {{ background: {chosen}; color: {on_chosen}; }}
QToolBar QToolButton {{ background: transparent; border: none; border-radius: 12px; padding: 7px; color: {ink}; }}
QToolBar QToolButton:hover {{ background: {bar_over}; }}
QToolBar QToolButton:pressed {{ background: {bar_press}; }}
QToolBar QToolButton:checked {{ background: {chosen}; color: {on_chosen}; }}
QToolBar QToolButton::menu-button {{ background: transparent; border: none; width: 16px; }}
QPushButton {{ background: {high}; border: none; border-radius: 16px; padding: 7px 18px; color: {ink}; }}
QPushButton:hover {{ background: {high_over}; }}
QPushButton:default {{ background: {primary}; color: {on_primary}; }}
QPushButton:disabled {{ color: {quiet}; }}
QLineEdit {{ background: {field}; border: 2px solid transparent; border-radius: 14px; padding: 4px 10px; color: {ink}; selection-background-color: {primary}; selection-color: {on_primary}; }}
QLineEdit:focus {{ border-color: {primary}; }}
QAbstractItemView::item {{ border-radius: 10px; }}
QAbstractItemView::item:hover {{ background: {bar_over}; }}
QAbstractItemView::item:selected {{ background: {chosen}; color: {on_chosen}; }}
QMenu {{ background: {high}; border: 1px solid {edge}; padding: 6px; }}
QMenu::item {{ border-radius: 8px; padding: 7px 24px 7px 12px; color: {ink}; }}
QMenu::item:selected {{ background: {chosen}; color: {on_chosen}; }}
QMenu::item:disabled {{ color: {quiet}; }}
QMenu::icon {{ padding-left: 8px; }}
QMenu::separator {{ background: {edge}; height: 1px; margin: 6px 8px; }}
QTabBar::tab {{ background: transparent; border: none; border-radius: 12px; padding: 7px 16px; margin: 4px 2px; color: {quiet}; }}
QTabBar::tab:hover {{ background: {bar_over}; }}
QTabBar::tab:selected {{ background: {chosen}; color: {on_chosen}; }}
QToolTip {{ background: {field}; color: {ink}; border: none; padding: 6px; }}
QScrollBar {{ background: transparent; border: none; margin: 0; }}
QScrollBar:vertical {{ width: 10px; }}
QScrollBar:horizontal {{ height: 10px; }}
QScrollBar::handle {{ background: {outline}; border-radius: 3px; margin: 2px; }}
QScrollBar::handle:vertical {{ min-height: 40px; }}
QScrollBar::handle:horizontal {{ min-width: 40px; }}
QScrollBar::handle:hover {{ background: {primary}; }}
QScrollBar::add-line, QScrollBar::sub-line {{ width: 0; height: 0; }}
QScrollBar::add-page, QScrollBar::sub-page {{ background: transparent; }}
",
        bar = bar.hex(),
        bar_over = over(bar, 0.08),
        bar_press = over(bar, 0.14),
        ink = c.on_surface.hex(),
        quiet = c.on_surface_variant.hex(),
        chosen = c.secondary_container.hex(),
        on_chosen = c.on_secondary_container.hex(),
        high = c.surface_container_high.hex(),
        high_over = over(c.surface_container_high, 0.08),
        field = c.surface_container_highest.hex(),
        primary = c.primary.hex(),
        on_primary = c.on_primary.hex(),
        outline = c.outline_variant.hex(),
        edge = edge.hex(),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dolphin_looks_into_our_folders_first() {
        let command = in_style("dolphin", "-- '/a b'", Path::new("/state/it's"), "", "/flatpak:/usr/share");

        assert_eq!(
            command,
            r"XDG_CONFIG_DIRS='/state/it'\''s/xdg:/etc/xdg' XDG_DATA_DIRS='/state/it'\''s/share:/flatpak:/usr/share' exec dolphin -stylesheet '/state/it'\''s/style.qss' -- '/a b'"
        );
    }
}
