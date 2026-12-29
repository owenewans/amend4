use std::io::{ErrorKind, Read, Write};
use std::thread;

use smithay_client_toolkit::data_device_manager::{WritePipe, data_source::CopyPasteSource};
use smithay_client_toolkit::reexports::calloop::PostAction;
use wayland_client::protocol::{wl_data_source::WlDataSource, wl_seat::WlSeat};

use crate::input::focus::{self, Exchange};

use super::WaylandState;

// what text is called, the best one first
const TEXT: [&str; 5] = ["text/plain;charset=utf-8", "UTF8_STRING", "text/plain", "TEXT", "STRING"];

// a file that was copied as text by mistake does not have to fit into a text input
const MOST_BYTES: usize = 1 << 20;

// text copied in an input, which other programs ask for one by one until something else is copied
pub struct Copied {
    source: CopyPasteSource,
    text: String,
}

impl WaylandState {
    // the clipboard and dragged files both come through this, one for the seat is enough
    pub fn make_data_device(&mut self, seat: &WlSeat) {
        if self.data_device.is_some() {
            return;
        }

        if let Some(manager) = &self.data_device_manager {
            self.data_device = Some(manager.get_data_device(&self.qh, seat));
        }
    }

    // runs after every key, since that is when a text input asks for something
    pub fn exchange_if_asked(&mut self) {
        match focus::take_asked() {
            Some(Exchange::Copy(text)) => self.copy(text),
            Some(Exchange::Paste(id)) => self.paste_into(id),
            None => {}
        }
    }

    fn copy(&mut self, text: String) {
        let (Some(manager), Some(device)) = (&self.data_device_manager, &self.data_device) else {
            return;
        };

        let source = manager.create_copy_paste_source(&self.qh, TEXT);

        source.set_selection(device, self.key_serial);

        self.copied = Some(Copied { source, text });
    }

    fn paste_into(&mut self, id: &'static str) {
        let offer = self.data_device.as_ref().and_then(|device| device.data().selection_offer());

        let Some(offer) = offer else {
            return;
        };

        let kind = offer.with_mime_types(|types| TEXT.into_iter().find(|known| types.iter().any(|kind| kind == known)));

        // a picture has no text to give
        let Some(kind) = kind else {
            return;
        };

        let Ok(pipe) = offer.receive(String::from(kind)) else {
            return;
        };

        let mut bytes = Vec::new();

        /*
         * read on the loop as it comes, since the text can be amane's own,
         * which it could not write while it waits for it
         */
        let read = self.loop_handle.insert_source(pipe, move |_, file, state| {
            let mut part = [0; 16 * 1024];

            match (&**file).read(&mut part) {
                Ok(0) => {}

                Ok(count) => {
                    bytes.extend_from_slice(&part[..count]);

                    if bytes.len() < MOST_BYTES {
                        return PostAction::Continue;
                    }
                }

                Err(error) if matches!(error.kind(), ErrorKind::WouldBlock | ErrorKind::Interrupted) => {
                    return PostAction::Continue;
                }

                Err(_) => {}
            }

            let text = String::from_utf8_lossy(&bytes).into_owned();

            if focus::paste(id, text)
                && let Some(surface) = state.keyboard_focus.clone()
            {
                state.request_frame_on(&surface);
            }

            PostAction::Remove
        });

        if read.is_err() {
            eprintln!("amane: failed to read the clipboard");
        }
    }

    // another program pastes what was copied here
    pub fn send_copied(&self, source: &WlDataSource, mut pipe: WritePipe) {
        let Some(copied) = self.copied.as_ref().filter(|copied| copied.source.inner() == source) else {
            return;
        };

        let text = copied.text.clone();

        // it may take its time to read
        thread::spawn(move || {
            let _ = pipe.write_all(text.as_bytes());
        });
    }

    pub fn forget_copied(&mut self, source: &WlDataSource) {
        if self.copied.as_ref().is_some_and(|copied| copied.source.inner() == source) {
            self.copied = None;
        }
    }
}
