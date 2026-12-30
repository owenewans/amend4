use std::cell::RefCell;
use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};

use crate::graphics::{Area, Color, Corners, Renderer};

use super::Command;

// how many rows of four numbers a shader can be handed as values
pub const VALUE_ROWS: usize = 16;

thread_local! {
    // read once per shader file, a shader's source doesn't change while the shell runs
    static READS_TIME: RefCell<HashMap<PathBuf, bool>> = RefCell::new(HashMap::new());
}

impl Renderer {
    pub fn shadow(&mut self, area: Area, radius: Corners, color: Color, blur: f32) {
        self.commands.push(Command::Shadow {
            area,
            radius,
            transform: self.transform,
            color,
            blur,
        });
    }

    // the shadow fills the rectangle except for a soft hole, so only a rim is left
    pub fn inner_shadow(
        &mut self,
        area: Area,
        hole: Area,
        radius: Corners,
        color: Color,
        blur: f32,
    ) {
        let Some(clip) = area.trace(radius) else {
            return;
        };

        self.commands.push(Command::InnerShadow {
            clip,
            hole,
            radius,
            transform: self.transform,
            color,
            blur,
        });
    }

    pub fn blur(&mut self, area: Area, radius: Corners, amount: f32) {
        // most rectangles ask for no blur, so they skip copying pixels
        if amount == 0.0 {
            return;
        }

        let Some(path) = area.trace(radius) else {
            return;
        };

        self.commands.push(Command::Blur {
            path,
            transform: self.transform,
            amount,
        });
    }

    pub fn cut(&mut self, area: Area, radius: Corners, strength: f32) {
        if area.width <= 0.0 || area.height <= 0.0 {
            return;
        }

        self.commands.push(Command::Cut {
            area,
            radius,
            transform: self.transform,
            strength,
        });
    }

    // runs the shader file over the rounded rectangle, handing it the values
    pub fn shader(&mut self, area: Area, shader: &Path, radius: Corners, values: &[[f32; 4]]) {
        if area.width <= 0.0 || area.height <= 0.0 {
            return;
        }

        self.commands.push(Command::Shader {
            shader: shader.to_path_buf(),
            values: values.to_vec(),
            area,
            radius,
            transform: self.transform,
            erases: false,
        });
    }

    // erases as much of what came before as the shader's alpha says
    pub fn erasing_shader(&mut self, area: Area, shader: &Path, values: &[[f32; 4]]) {
        if area.width <= 0.0 || area.height <= 0.0 {
            return;
        }

        self.commands.push(Command::Shader {
            shader: shader.to_path_buf(),
            values: values.to_vec(),
            area,
            radius: 0.0.into(),
            transform: self.transform,
            erases: true,
        });
    }
}

/*
 * only a shader that reads time changes between frames, so only that
 * one keeps the window drawing; any `time` word counts, even in a comment
 */
pub fn reads_time(shader: &Path) -> bool {
    READS_TIME.with_borrow_mut(|known| {
        if let Some(&reads) = known.get(shader) {
            return reads;
        }

        let source = fs::read_to_string(shader).unwrap_or_default();

        let is_name_part = |character: char| character.is_alphanumeric() || character == '_';

        let reads = source
            .split(|character| !is_name_part(character))
            .any(|word| word == "time");

        known.insert(shader.to_path_buf(), reads);

        reads
    })
}
