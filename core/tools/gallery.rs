//! The gallery: a folder's sub-folders and images with thumbnails loaded on
//! a worker. An application tool: it has no open image and changes nothing.
use crate::{
    engine::Waker,
    library::{self, GalleryListing},
};
use image::RgbaImage;
use std::{
    collections::HashMap,
    path::{Path, PathBuf},
    sync::{
        atomic::{AtomicBool, Ordering},
        mpsc::{channel, Receiver, TryRecvError},
        Arc,
    },
};

/// Longest thumbnail side in pixels.
const THUMBNAIL: u32 = 240;
/// Thumbnails loaded per folder.
const MAX_THUMBNAILS: usize = 512;

type Thumb = (PathBuf, Result<RgbaImage, String>);

#[derive(Default)]
pub struct Gallery {
    pub directory: Option<PathBuf>,
    pub listing: Option<GalleryListing>,
    pub show_hidden: bool,
    thumbs: HashMap<PathBuf, Arc<RgbaImage>>,
    worker: Option<(Receiver<Thumb>, Arc<AtomicBool>)>,
}

impl Gallery {
    /// List `directory` (or the remembered folder, or Pictures/home).
    pub fn open(&mut self, directory: Option<&Path>, saved: Option<PathBuf>) -> Result<(), String> {
        let listing = library::gallery_listing(directory, saved, self.show_hidden)?;
        self.stop();
        self.directory = Some(listing.path.clone());
        self.listing = Some(listing);
        self.thumbs.clear();
        Ok(())
    }

    /// Start loading thumbnails of the listed images; `waker` fires as each
    /// arrives.
    pub fn start(&mut self, waker: &Waker) {
        self.stop();
        let Some(listing) = self.listing.as_ref() else {
            return;
        };
        let paths: Vec<PathBuf> = listing
            .images
            .iter()
            .take(MAX_THUMBNAILS)
            .map(|item| item.path.clone())
            .collect();
        let (tx, rx) = channel();
        let cancel = Arc::new(AtomicBool::new(false));
        let stop = cancel.clone();
        let waker = waker.clone();
        std::thread::spawn(move || {
            for path in paths {
                if stop.load(Ordering::Relaxed) {
                    break;
                }
                let result = library::gallery_thumbnail(&path, THUMBNAIL);
                if tx.send((path, result)).is_err() {
                    break;
                }
                waker();
            }
        });
        self.worker = Some((rx, cancel));
    }

    /// Stop loading thumbnails (leaving the gallery).
    pub fn stop(&mut self) {
        if let Some((_, cancel)) = self.worker.take() {
            cancel.store(true, Ordering::Relaxed);
        }
    }

    /// Take thumbnails that arrived. Returns whether any did.
    pub fn poll(&mut self) -> bool {
        let Some((rx, _)) = self.worker.as_ref() else {
            return false;
        };
        let mut changed = false;
        loop {
            match rx.try_recv() {
                Ok((path, Ok(image))) => {
                    self.thumbs.insert(path, Arc::new(image));
                    changed = true;
                }
                Ok((_, Err(_))) => {}
                Err(TryRecvError::Empty) => break,
                Err(TryRecvError::Disconnected) => {
                    self.worker = None;
                    break;
                }
            }
        }
        changed
    }

    pub fn thumbnail(&self, path: &Path) -> Option<&Arc<RgbaImage>> {
        self.thumbs.get(path)
    }

    /// Parent folder of the listing, if any.
    pub fn parent(&self) -> Option<PathBuf> {
        self.listing
            .as_ref()
            .and_then(|listing| listing.parent.clone())
    }
}
