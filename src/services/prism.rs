use std::path::{Path, PathBuf};

use serde_json::json;

use super::dolphin;
use crate::config::write_atomically;
use crate::theme::{Scheme, mix};

const NAME: &str = "Amend4";

fn homes() -> Vec<PathBuf> {
    let Some(home) = std::env::var_os("HOME").map(PathBuf::from) else {
        return Vec::new();
    };

    let data = std::env::var_os("XDG_DATA_HOME")
        .map(PathBuf::from)
        .filter(|path| path.is_absolute())
        .unwrap_or_else(|| home.join(".local/share"));

    [data, home.join(".var/app/org.prismlauncher.PrismLauncher/data")]
        .into_iter()
        .map(|data| data.join("PrismLauncher"))
        .filter(|folder| folder.is_dir())
        .collect()
}

pub fn export(scheme: &Scheme) {
    for home in homes() {
        write(&home.join("themes").join(NAME), scheme);
    }
}

fn write(folder: &Path, scheme: &Scheme) {
    for (name, text) in [("theme.json", colors(scheme)), ("themeStyle.css", style(scheme))] {
        let path = folder.join(name);

        if let Err(error) = write_atomically(&path, &text) {
            eprintln!("amend4: could not write {}: {error}", path.display());
        }
    }
}

fn colors(c: &Scheme) -> String {
    let ground = |color| mix(c.surface, color, 0.14).hex();

    let theme = json!({
        "name": NAME,
        "widgets": "Fusion",
        "qssFilePath": "themeStyle.css",
        "colors": {
            "Window": c.surface_container.hex(),
            "WindowText": c.on_surface.hex(),
            "Base": c.surface.hex(),
            "AlternateBase": c.surface_container_low.hex(),
            "Text": c.on_surface.hex(),
            "Button": c.surface_container_high.hex(),
            "ButtonText": c.on_surface.hex(),
            "BrightText": c.error.hex(),
            "Link": c.primary.hex(),
            "Highlight": c.primary.hex(),
            "HighlightedText": c.on_primary.hex(),
            "ToolTipBase": c.surface_container_highest.hex(),
            "ToolTipText": c.on_surface.hex(),
            "fadeColor": c.surface_container.hex(),
            "fadeAmount": 0.5,
        },
        "logColors": {
            "Message": c.on_surface.hex(),
            "Launcher": c.primary.hex(),
            "Debug": c.on_surface_variant.hex(),
            "Warning": c.tertiary.hex(),
            "Error": c.error.hex(),
            "Fatal": c.on_error_container.hex(),
            "WarningHighlight": ground(c.tertiary),
            "ErrorHighlight": ground(c.error),
            "FatalHighlight": c.error_container.hex(),
        },
    });

    serde_json::to_string_pretty(&theme).unwrap_or_default()
}

fn style(c: &Scheme) -> String {
    let common = dolphin::style(c);

    format!(
        "{common}QAbstractItemView {{ background: {ground}; border: none; border-radius: 14px; outline: none; }}
QHeaderView, QHeaderView::section {{ background: {ground}; color: {quiet}; border: none; padding: 6px; }}
QPlainTextEdit, QTextEdit, QTextBrowser {{ background: {ground}; color: {ink}; border: none; border-radius: 14px; padding: 6px; }}
QToolBar QPlainTextEdit, QToolBar QTextEdit, QToolBar QTextBrowser {{ background: transparent; border-radius: 0; padding: 0; }}
QGroupBox {{ background: {card}; border: none; border-radius: 16px; margin-top: 26px; padding: 10px; }}
QGroupBox::title {{ subcontrol-origin: margin; left: 12px; top: 4px; color: {primary}; }}
QGroupBox QPushButton, QGroupBox QToolButton {{ background: {field}; }}
QGroupBox QPushButton:hover, QGroupBox QToolButton:hover {{ background: {over}; }}
QCheckBox::indicator, QRadioButton::indicator, QGroupBox::indicator, QAbstractItemView::indicator {{ width: 12px; height: 12px; border: 2px solid {quiet}; border-radius: 5px; background: transparent; }}
QRadioButton::indicator {{ border-radius: 8px; }}
QCheckBox::indicator:checked, QRadioButton::indicator:checked, QGroupBox::indicator:checked, QAbstractItemView::indicator:checked {{ background: {primary}; border-color: {primary}; }}
QCheckBox::indicator:disabled, QRadioButton::indicator:disabled {{ border-color: {field}; }}
QTabWidget::pane {{ border: none; }}
QProgressBar {{ background: {field}; color: {ink}; border: none; border-radius: 8px; text-align: center; }}
QProgressBar::chunk {{ background: {chosen}; border-radius: 8px; }}
",
        ground = c.surface.hex(),
        card = c.surface_container_high.hex(),
        field = c.surface_container_highest.hex(),
        over = mix(c.surface_container_highest, c.on_surface, 0.1).hex(),
        chosen = c.primary_container.hex(),
        ink = c.on_surface.hex(),
        quiet = c.on_surface_variant.hex(),
        primary = c.primary.hex(),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn prism_can_read_the_theme() {
        let (scheme, _) = crate::theme::of_picture(Path::new("/nowhere"));

        let theme: serde_json::Value = serde_json::from_str(&colors(&scheme)).unwrap();

        assert!(theme["name"].is_string() && theme["widgets"].is_string());

        for part in ["colors", "logColors"] {
            for (name, color) in theme[part].as_object().unwrap().iter().filter(|(name, _)| *name != "fadeAmount") {
                let color = color.as_str().unwrap();

                assert!(color.starts_with('#') && color.len() == 7, "{name} is {color}");
            }
        }

        let style = style(&scheme);

        assert_eq!(style.matches('{').count(), style.matches('}').count());
    }
}
