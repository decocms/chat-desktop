//! People's photos and room icons, fetched once as the person (`/api/avatar/<email>?v=`, `/api/books/<id>/icon?v=`)
//! on one thread and kept in memory. A miss asks for the picture and the caller draws its fallback meanwhile.

use gpui_kit::{Image, ImageFormat};
use std::cell::RefCell;
use std::collections::HashMap;
use std::sync::Arc;
use std::sync::mpsc::{Sender, channel};

pub struct Images {
    /// None = asked (or failed): the fallback stays.
    map: RefCell<HashMap<String, Option<Arc<Image>>>>,
    ask: Sender<String>,
}

fn format(b: &[u8]) -> Option<ImageFormat> {
    match b {
        [0x89, b'P', b'N', b'G', ..] => Some(ImageFormat::Png),
        [0xff, 0xd8, ..] => Some(ImageFormat::Jpeg),
        [b'G', b'I', b'F', ..] => Some(ImageFormat::Gif),
        [b'R', b'I', b'F', b'F', _, _, _, _, b'W', b'E', b'B', b'P', ..] => Some(ImageFormat::Webp),
        _ => None,
    }
}

impl Images {
    /// `done(path, bytes)` runs on the fetch thread for each picture that came.
    pub fn new(origin: String, done: impl Fn(String, Vec<u8>) + Send + 'static) -> Self {
        let (ask, rx) = channel::<String>();
        std::thread::spawn(move || {
            while let Ok(path) = rx.recv() {
                if let Ok(bytes) = crate::person::get_bytes(&origin, &path) {
                    done(path, bytes);
                }
            }
        });
        Self { map: RefCell::new(HashMap::new()), ask }
    }

    pub fn get(&self, path: &str) -> Option<Arc<Image>> {
        let mut map = self.map.borrow_mut();
        match map.get(path) {
            Some(slot) => slot.clone(),
            None => {
                map.insert(path.to_string(), None);
                let _ = self.ask.send(path.to_string());
                None
            }
        }
    }

    pub fn put(&self, path: String, bytes: Vec<u8>) {
        if let Some(f) = format(&bytes) {
            self.map.borrow_mut().insert(path, Some(Arc::new(Image::from_bytes(f, bytes))));
        }
    }
}
