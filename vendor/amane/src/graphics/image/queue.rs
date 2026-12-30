use std::collections::VecDeque;
use std::sync::{LazyLock, Mutex, PoisonError};
use std::thread;

use super::{Key, decode};

struct Queue {
    waiting: VecDeque<Key>,
    workers: usize,
}

static QUEUE: LazyLock<Mutex<Queue>> = LazyLock::new(|| {
    Mutex::new(Queue {
        waiting: VecDeque::new(),
        workers: 0,
    })
});

// a full size image takes tens of megabytes while it is read, so only a few are read at a time
static MOST_WORKERS: LazyLock<usize> = LazyLock::new(|| {
    thread::available_parallelism()
        .map_or(2, usize::from)
        .clamp(2, 6)
});

// a thread takes one image after another, and ends when none is left
pub fn push(key: Key) {
    let mut queue = QUEUE.lock().unwrap_or_else(PoisonError::into_inner);

    queue.waiting.push_back(key);

    if queue.workers >= *MOST_WORKERS {
        return;
    }

    let worker = thread::Builder::new()
        .name(String::from("amane image"))
        .spawn(work);

    // without a thread to spare, one that is at it already takes the image as well
    if worker.is_ok() {
        queue.workers += 1;
    }
}

fn work() {
    // counted down even when a broken file makes the decoder panic
    let _working = Working;

    while let Some(key) = next() {
        decode(key);
    }
}

fn next() -> Option<Key> {
    let mut queue = QUEUE.lock().unwrap_or_else(PoisonError::into_inner);

    queue.waiting.pop_front()
}

struct Working;

impl Drop for Working {
    fn drop(&mut self) {
        let mut queue = QUEUE.lock().unwrap_or_else(PoisonError::into_inner);

        queue.workers -= 1;

        // what came in after the last look, or was left waiting by a panic
        let Some(key) = queue.waiting.pop_front() else {
            return;
        };

        drop(queue);

        push(key);
    }
}
