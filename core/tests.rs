//! Shared fixtures. Every filesystem test supplies its own temporary directory.
use crate::engine::Waker;
use std::{
    path::{Path, PathBuf},
    sync::{mpsc, Arc},
    time::Duration,
};

pub fn png(dir: &Path, name: &str, width: u32, height: u32) -> PathBuf {
    let path = dir.join(name);
    image::RgbaImage::from_pixel(width, height, image::Rgba([90, 120, 150, 255]))
        .save(&path)
        .unwrap();
    path
}

pub fn signal() -> (Waker, mpsc::Receiver<()>) {
    let (tx, rx) = mpsc::channel();
    (
        Arc::new(move || {
            let _ = tx.send(());
        }),
        rx,
    )
}

pub fn wake(rx: &mpsc::Receiver<()>) {
    rx.recv_timeout(Duration::from_secs(10))
        .expect("worker did not notify the UI");
}

#[test]
fn folder_scan_filters_and_sorts_supported_images() {
    let directory = tempfile::tempdir().unwrap();
    // Content decides: a PNG named .jpg is kept, a fake .png is not.
    let png = b"\x89PNG\r\n\x1a\n";
    for name in ["b.png", "a.jpg", "10.png", "2.png"] {
        std::fs::write(directory.path().join(name), png).unwrap();
    }
    std::fs::write(directory.path().join("c.pdf"), b"%PDF-1.7\n").unwrap();
    std::fs::write(directory.path().join("a.txt"), png).unwrap();
    std::fs::write(directory.path().join("fake.png"), b"x").unwrap();
    let paths = crate::library::folder_image_paths(directory.path()).unwrap();
    let names: Vec<_> = paths
        .iter()
        .map(|path| path.file_name().unwrap().to_str().unwrap())
        .collect();
    assert_eq!(
        names,
        ["2.png", "10.png", "a.jpg", "a.txt", "b.png", "c.pdf"]
    );
}

#[test]
fn numbers_trim_without_trailing_zeroes() {
    for (value, expected) in [(100., "100"), (0.4, "0.4"), (1.25, "1.25")] {
        assert_eq!(crate::params::trim_number(value), expected);
    }
}
