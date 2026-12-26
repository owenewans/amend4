//! A short list of things to do, kept in one file.

use std::fs;

use amane::Service;
use serde::{Deserialize, Serialize};

use crate::config::write_atomically;
use crate::paths;

#[derive(Clone, PartialEq, Serialize, Deserialize)]
pub struct Task {
    pub text: String,
    pub done: bool,
}

pub struct Todo {
    pub tasks: Vec<Task>,
}

impl Service for Todo {
    fn new() -> Self {
        let text = fs::read_to_string(paths::state("todo.json")).unwrap_or_default();

        Self { tasks: serde_json::from_str(&text).unwrap_or_default() }
    }

    fn listen() {}
}

impl Todo {
    fn change(edit: impl FnOnce(&mut Vec<Task>)) {
        let mut todo = Self::write();

        edit(&mut todo.tasks);

        let text = serde_json::to_string_pretty(&todo.tasks).expect("tasks are plain data");

        if let Err(error) = write_atomically(&paths::state("todo.json"), &text) {
            eprintln!("amend4: could not save the to-do list: {error}");
        }
    }

    pub fn add(text: &str) {
        let text = String::from(text.trim());

        if !text.is_empty() {
            Self::change(|tasks| tasks.push(Task { text, done: false }));
        }
    }

    pub fn toggle(index: usize) {
        Self::change(|tasks| {
            if let Some(task) = tasks.get_mut(index) {
                task.done = !task.done;
            }
        });
    }

    pub fn clear_done() {
        Self::change(|tasks| tasks.retain(|task| !task.done));
    }
}
