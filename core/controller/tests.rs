use super::*;
use crate::tests::{png, signal, wake};
use std::sync::mpsc;

struct FakeHost(Answer);

impl Host for FakeHost {
    fn confirm_unsaved(&mut self, _count: usize) -> Answer {
        self.0
    }
    fn save_path(&mut self, _: &str, _: &Path, _: &str, _: &str) -> Option<PathBuf> {
        None
    }
    fn pick_folder(&mut self, _: &str) -> Option<PathBuf> {
        None
    }
    fn print(&mut self, _: &RgbaImage) -> Result<bool, String> {
        Ok(false)
    }
    fn set_title(&mut self, _: &str) {}
}

fn controller(dir: &Path, answer: Answer) -> (Controller, mpsc::Receiver<()>) {
    let (waker, rx) = signal();
    let core =
        Controller::with_config_path(waker, Box::new(FakeHost(answer)), dir.join("chromink.ini"));
    (core, rx)
}

fn settle(core: &mut Controller, rx: &mpsc::Receiver<()>) {
    while [
        Kind::Decode,
        Kind::Preview,
        Kind::Trace,
        Kind::Metadata,
        Kind::Print,
    ]
    .iter()
    .any(|&kind| core.engine.busy(kind))
    {
        wake(rx);
        core.poll();
    }
}

#[test]
fn paging_preserves_resolution_and_keeps_the_previous_frame_until_ready() {
    let dir = tempfile::tempdir().unwrap();
    let path = png(dir.path(), "a.png", 80, 30);
    let width = crate::document::PREVIEW_SIDE + 400;
    png(dir.path(), "b.png", width, 20);
    let (mut core, rx) = controller(dir.path(), Answer::Cancel);
    core.open_path(&path);
    settle(&mut core, &rx);
    core.set_actual_size(true);
    core.next_image(1);
    assert_eq!(core.frame().0.unwrap().image.width(), 80);
    settle(&mut core, &rx);
    assert_eq!(core.frame().0.unwrap().image.width(), width);
    core.set_actual_size(false);
    core.next_image(-1);
    core.next_image(1);
    settle(&mut core, &rx);
    assert_eq!(
        core.frame().0.unwrap().image.width(),
        crate::document::PREVIEW_SIDE
    );
}

#[test]
fn batch_save_keeps_crop_when_an_inactive_image_cannot_be_opened() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("a.png");
    let pixels = image::RgbaImage::new(40, 30);
    pixels.save(&path).unwrap();
    pixels.save(dir.path().join("b.png")).unwrap();
    let (mut core, rx) = controller(dir.path(), Answer::Save);
    core.export.format = "png".into();
    core.export.scale = 100.0;
    core.export.suffix = "_edited".into();
    core.open_path(&path);
    settle(&mut core, &rx);
    assert!(core.enter(Mode::Crop));
    core.set_crop_selection(Some([2.0, 2.0, 20.0, 10.0]));
    core.crop_key();
    core.load_entry(1);
    settle(&mut core, &rx);
    std::fs::remove_file(&path).unwrap();
    assert!(!core.leave(Leave::Ask));
    assert_eq!(core.unsaved_count(), 1);
    pixels.save(&path).unwrap();
    assert!(core.leave(Leave::Ask));
    assert_eq!(core.unsaved_count(), 0);
    assert_eq!(
        image::image_dimensions(dir.path().join("a_edited.png")).unwrap(),
        (20, 10)
    );
}

#[test]
fn modes_enter_trigger_tools_and_leave_to_normal() {
    let dir = tempfile::tempdir().unwrap();
    let path = png(dir.path(), "a.png", 40, 30);
    let (mut core, rx) = controller(dir.path(), Answer::Cancel);
    core.open_path(&path);
    settle(&mut core, &rx);
    assert!(core.doc.is_some() && core.frame().0.is_some());

    // Crop: Y with a selection crops and stays; Esc clears, then leaves
    // without asking even though the crop is unsaved.
    assert!(core.enter(Mode::Crop));
    core.set_crop_selection(Some([2.0, 2.0, 20.0, 10.0]));
    core.crop_key();
    assert_eq!(core.mode(), Mode::Crop);
    assert!(core.unsaved_count() > 0);
    core.set_crop_selection(Some([1.0, 1.0, 5.0, 5.0]));
    assert!(core.escape());
    assert!(core.crop_selection().is_none());
    assert!(core.escape());
    assert_eq!(core.mode(), Mode::Normal);
    assert_eq!(core.unsaved_count(), 0, "discarding clears the file state");

    // A tracked change asks on leaving; Cancel keeps the mode.
    core.enter(Mode::Correction);
    settle(&mut core, &rx);
    assert!(core.correction().is_some(), "entering starts the tool");
    core.rotate(90);
    core.toggle(Mode::Correction);
    assert_eq!(core.mode(), Mode::Correction);

    // Marks are kept apart from file state.
    core.toggle_mark();
    core.leave(Leave::Discard);
    assert!(core.current_marked());
    assert_eq!(core.layout().overlay, crate::layout::Overlay::None);
}

#[test]
fn deleting_a_mark_before_the_current_image_keeps_navigation_in_sync() {
    let dir = tempfile::tempdir().unwrap();
    let [a, b, c] = ["a.png", "b.png", "c.png"].map(|name| png(dir.path(), name, 3, 2));
    let (mut core, rx) = controller(dir.path(), Answer::Cancel);
    core.open_path(&a);
    core.toggle_mark();
    core.next_image(1);
    core.delete_marked();
    settle(&mut core, &rx);
    assert!(!a.exists());
    assert_eq!(core.index, 0);
    assert_eq!(core.entries[core.index].path, b.canonicalize().unwrap());
    core.next_image(1);
    assert_eq!(core.entry.as_ref().unwrap().path, c.canonicalize().unwrap());
}

#[test]
fn reopening_restores_the_selected_frame_and_explicit_suffix() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("frames.gif");
    let mut gif = image::codecs::gif::GifEncoder::new(std::fs::File::create(&path).unwrap());
    for value in [0, 255] {
        gif.encode_frame(image::Frame::new(image::RgbaImage::from_pixel(
            4,
            3,
            image::Rgba([value, 0, 0, 255]),
        )))
        .unwrap();
    }
    drop(gif);
    let (mut core, rx) = controller(dir.path(), Answer::Cancel);
    core.open_path(&path);
    core.next_image(1);
    settle(&mut core, &rx);
    assert_eq!(core.entry.as_ref().unwrap().frame(), Some(1));
    core.export.suffix = "_min".into();
    core.save_session();
    drop(core);
    let (mut core, rx) = controller(dir.path(), Answer::Cancel);
    core.start(None);
    settle(&mut core, &rx);
    assert_eq!(core.entry.as_ref().unwrap().frame(), Some(1));
    assert_eq!(core.export.suffix, "_min");
}

#[test]
fn browsing_does_not_persist_default_options_for_every_file() {
    let dir = tempfile::tempdir().unwrap();
    let path = png(dir.path(), "a.png", 4, 3);
    png(dir.path(), "b.png", 4, 3);
    let (mut core, rx) = controller(dir.path(), Answer::Cancel);
    core.open_path(&path);
    core.next_image(1);
    settle(&mut core, &rx);
    core.save_session();
    let stored = config::load(&dir.path().join("chromink.ini")).unwrap();
    assert!(stored.files.is_empty());
    assert!(stored.selected.unwrap().path.ends_with("b.png"));
}

#[test]
fn unreadable_settings_survive_a_session() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("chromink.ini");
    std::fs::write(&path, [0xff, 0xfe]).unwrap();
    let (mut core, _) = controller(dir.path(), Answer::Cancel);
    core.save_session();
    assert_eq!(std::fs::read(path).unwrap(), [0xff, 0xfe]);
    assert!(core.take_notes().iter().any(|n| n.error));
}

#[test]
fn invalid_selection_never_opens_a_neighbour() {
    let dir = tempfile::tempdir().unwrap();
    png(dir.path(), "a.png", 4, 3);
    let invalid = dir.path().join("broken.png");
    std::fs::write(&invalid, b"not an image").unwrap();
    let (mut core, _) = controller(dir.path(), Answer::Cancel);
    core.open_path(&invalid);
    assert!(core.entry.is_none());
    assert!(core.take_notes().iter().any(|n| n.error));
}

#[test]
fn trace_parameters_follow_the_edited_file_across_navigation_and_restart() {
    use crate::params::Field;

    let dir = tempfile::tempdir().unwrap();
    let first = png(dir.path(), "a.png", 16, 12);
    png(dir.path(), "b.png", 16, 12);
    let (mut core, rx) = controller(dir.path(), Answer::Cancel);
    core.open_path(&first);
    settle(&mut core, &rx);
    assert!(core.enter(Mode::Trace));
    core.set_field_number(Field::Colors, 7.);
    core.after_field_change(Field::Colors);
    core.next_image(1);
    assert_eq!(core.options.colors, config::default_options().colors);
    core.next_image(-1);
    assert_eq!(core.options.colors, 7);
    settle(&mut core, &rx);
    core.save_session();
    drop(core);

    let (mut core, rx) = controller(dir.path(), Answer::Cancel);
    core.start(None);
    settle(&mut core, &rx);
    assert_eq!(core.options.colors, 7);
    assert_eq!(core.config.files.len(), 1);
}
