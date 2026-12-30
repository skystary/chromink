//! Background scheduling. The front end submits [`Job`]s; when a result is
//! ready the engine calls the front end's [`Waker`] (which hops to the UI
//! thread) and the front end takes it with [`Engine::take_ready`]. The front
//! end never asks on its own. Decoding, preview rendering and tracing never
//! run on the UI thread.
//!
//! Exports keep every request. Other job kinds keep only their newest: a new one cancels
//! the running one of the same kind (through its [`WorkControl`]) and results
//! of superseded requests are dropped by [`Engine::take_ready`]. Jobs work on
//! [`Document`] clones, which share pixels, so the UI keeps its own copy.
use crate::{
    control::{memory_budget, WorkControl},
    document::{Document, Pixels},
    export,
    file_state::{FileState, Key},
    library::Entry,
    mode::Mode,
    pipeline::{self, Frame},
    tools::{self, Trace},
    TraceOptions,
};
use std::{
    collections::HashMap,
    path::PathBuf,
    sync::{
        mpsc::{channel, Receiver, Sender},
        Arc,
    },
    thread,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Kind {
    Decode,
    Metadata,
    Preview,
    Trace,
    /// Exports never supersede each other: every save is written.
    Export,
    Print,
}

impl Kind {
    /// A newer request makes older ones of this kind pointless.
    fn superseded(self) -> bool {
        !matches!(self, Self::Export)
    }
}

pub enum Job {
    /// Decode an image (its full content when `true`, see
    /// [`Entry::preview_only`]) and build its preview copy.
    Decode(Entry, bool),
    Metadata(PathBuf),
    /// Render the preview frame of a document snapshot in `state`.
    Preview(Box<Document>, Mode),
    /// Trace a document snapshot.
    Trace(Box<Document>, Box<TraceOptions>),
    /// Render, encode and write a document snapshot.
    Export(Box<Document>, Mode, Box<export::Settings>, export::Target),
    /// Render a document snapshot upright at full size for printing.
    Print(Box<Document>, Mode),
}

impl Job {
    fn kind(&self) -> Kind {
        match self {
            Self::Decode(..) => Kind::Decode,
            Self::Metadata(..) => Kind::Metadata,
            Self::Preview(..) => Kind::Preview,
            Self::Trace(..) => Kind::Trace,
            Self::Export(..) => Kind::Export,
            Self::Print(..) => Kind::Print,
        }
    }
}

pub enum Output {
    Decoded(Key, Result<Pixels, String>),
    Metadata(PathBuf, crate::codec::Info),
    Preview(Key, Result<Frame, String>),
    Traced(Key, Result<Trace, String>),
    /// The snapshot's state is returned so the caller can tell whether the
    /// file changed after the save was requested.
    Exported(u64, Key, Box<FileState>, Result<PathBuf, String>),
    Printable(Result<image::RgbaImage, String>),
}

type Request = (u64, Job, WorkControl);

/// Called from a worker thread whenever a result is ready. The front end
/// forwards it to its UI thread.
pub type Waker = Arc<dyn Fn() + Send + Sync>;

pub struct Engine {
    decode: Sender<Request>,
    render: Sender<Request>,
    metadata: Sender<Request>,
    results: Receiver<(Kind, u64, Output)>,
    latest: HashMap<Kind, (u64, WorkControl)>,
    next: u64,
}

impl Engine {
    /// Send directly to independent queues. Reading a large file for the
    /// information panel must not hold up paging, editing or printing.
    pub fn new(waker: Waker) -> Self {
        let (outgoing, results) = channel();
        let worker = |name: &str| {
            let (tx, rx) = channel();
            let (outgoing, waker) = (outgoing.clone(), waker.clone());
            thread::Builder::new()
                .name(format!("chromink-{name}"))
                .spawn(move || run(rx, outgoing, waker))
                .expect("start background worker");
            tx
        };
        Self {
            decode: worker("decode"),
            render: worker("render"),
            metadata: worker("metadata"),
            results,
            latest: HashMap::new(),
            next: 0,
        }
    }

    /// Queue `job`, cancelling the running job of the same kind unless the
    /// kind keeps every request (exports).
    pub fn submit(&mut self, job: Job) -> u64 {
        self.next += 1;
        let kind = job.kind();
        let control = WorkControl::new(memory_budget());
        if kind.superseded() {
            if let Some((_, previous)) = self.latest.insert(kind, (self.next, control.clone())) {
                previous.cancel();
            }
        }
        let queue = match kind {
            Kind::Decode => &self.decode,
            Kind::Metadata => &self.metadata,
            _ => &self.render,
        };
        let _ = queue.send((self.next, job, control));
        self.next
    }

    /// Cancel whatever of `kind` is pending.
    pub fn cancel(&mut self, kind: Kind) {
        if let Some((_, control)) = self.latest.remove(&kind) {
            control.cancel();
        }
    }

    /// Whether a job of `kind` is still pending.
    pub fn busy(&self, kind: Kind) -> bool {
        self.latest.contains_key(&kind)
    }

    /// All completed exports and the latest result of each other kind. Call when
    /// the [`Waker`] fires.
    pub fn take_ready(&mut self) -> Vec<Output> {
        let mut outputs = Vec::new();
        for (kind, id, output) in self.results.try_iter() {
            if !kind.superseded() {
                outputs.push(output);
                continue;
            }
            if self
                .latest
                .get(&kind)
                .is_some_and(|(latest, _)| *latest == id)
            {
                self.latest.remove(&kind);
                outputs.push(output);
            }
        }
        outputs
    }
}

fn run(requests: Receiver<Request>, results: Sender<(Kind, u64, Output)>, waker: Waker) {
    for (id, job, control) in requests {
        if control.cancelled() {
            continue;
        }
        let kind = job.kind();
        let output = match job {
            Job::Metadata(path) => {
                let info = crate::codec::info(&path);
                Output::Metadata(path, info)
            }
            Job::Decode(entry, detail) => {
                Output::Decoded(entry.key(), Pixels::decode_with(&entry, detail, &control))
            }
            Job::Preview(document, mode) => Output::Preview(
                document.entry.key(),
                pipeline::preview(&document, mode, &control),
            ),
            Job::Trace(document, options) => Output::Traced(
                document.entry.key(),
                tools::trace::run(&document, &options, &control),
            ),
            Job::Export(document, mode, settings, target) => {
                let result = document
                    .clone()
                    .detailed()
                    .and_then(|document| export::export(&document, mode, &settings, &target));
                Output::Exported(
                    id,
                    document.entry.key(),
                    Box::new(document.file.clone()),
                    result,
                )
            }
            Job::Print(document, mode) => Output::Printable(
                document
                    .detailed()
                    .and_then(|document| pipeline::full(&document, mode, true)),
            ),
        };
        if results.send((kind, id, output)).is_err() {
            break;
        }
        waker();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        library,
        tests::{png, signal, wake},
    };

    fn engine() -> (Engine, Receiver<()>) {
        let (waker, rx) = signal();
        (Engine::new(waker), rx)
    }

    fn wait(engine: &mut Engine, rx: &Receiver<()>) -> Output {
        loop {
            wake(rx);
            let mut ready = engine.take_ready().into_iter();
            if let Some(output) = ready.next() {
                assert!(ready.next().is_none(), "unexpected extra worker output");
                return output;
            }
        }
    }

    #[test]
    fn metadata_is_independent_and_stale_results_are_discarded() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("current");
        std::fs::write(&path, b"\x89PNG\r\n\x1a\n").unwrap();
        let (mut engine, signal) = engine();
        engine.submit(Job::Metadata(dir.path().join("previous")));
        engine.submit(Job::Metadata(path.clone()));
        let Output::Metadata(file, info) = wait(&mut engine, &signal) else {
            panic!("expected metadata")
        };
        assert_eq!(file, path);
        assert_eq!(info.format, Some(crate::codec::Format::Png));
        assert!(!engine.busy(Kind::Metadata));
    }

    #[test]
    fn cancelled_metadata_is_discarded_even_if_already_queued() {
        let dir = tempfile::tempdir().unwrap();
        let (mut engine, signal) = engine();
        engine.submit(Job::Metadata(dir.path().join("missing")));
        wake(&signal);
        engine.cancel(Kind::Metadata);
        assert!(engine.take_ready().is_empty());
    }

    #[test]
    fn decodes_and_renders_in_the_background() {
        let directory = tempfile::tempdir().unwrap();
        let path = png(directory.path(), "a.png", 4, 3);
        let entry = library::import_path(&path).unwrap().remove(0);
        let (mut engine, signal) = engine();
        engine.submit(Job::Decode(entry.clone(), false));
        let Output::Decoded(key, pixels) = wait(&mut engine, &signal) else {
            panic!("expected a decode result");
        };
        assert_eq!(key, entry.key());
        let document = Document::from_pixels(entry, pixels.unwrap(), Default::default());
        engine.submit(Job::Preview(Box::new(document), Mode::Normal));
        let Output::Preview(_, frame) = wait(&mut engine, &signal) else {
            panic!("expected a preview frame");
        };
        assert_eq!(frame.unwrap().image.dimensions(), (4, 3));
    }

    #[test]
    fn delivers_every_export_including_failures() {
        let dir = tempfile::tempdir().unwrap();
        let path = png(dir.path(), "source.png", 4, 3);
        let entry = library::import_path(&path).unwrap().remove(0);
        let doc = Document::open(entry, Default::default()).unwrap();
        let (mut engine, rx) = engine();
        let output = dir.path().join("saved.png");
        let mut ids = Vec::new();
        for target in [output.clone(), dir.path().join("missing/error.png")] {
            let settings = export::Settings {
                format: "png".into(),
                quality: 95,
                scale: 100.0,
                filter: "area".into(),
                suffix: String::new(),
            };
            ids.push(engine.submit(Job::Export(
                Box::new(doc.clone()),
                Mode::Normal,
                Box::new(settings),
                export::Target::Path(target),
            )));
        }
        for _ in &ids {
            wake(&rx);
        }
        let delivered: Vec<_> = engine
            .take_ready()
            .into_iter()
            .map(|result| match result {
                Output::Exported(id, _, _, result) => (id, result.ok()),
                _ => panic!("expected export"),
            })
            .collect();
        assert_eq!(delivered, [(ids[0], Some(output)), (ids[1], None)]);
    }

    #[test]
    fn newer_requests_supersede_older_ones() {
        let directory = tempfile::tempdir().unwrap();
        let [first, second] = [("a.png", 2), ("b.png", 5)].map(|(name, width)| {
            library::import_path(&png(directory.path(), name, width, 1))
                .unwrap()
                .remove(0)
        });
        let (mut engine, signal) = engine();
        engine.submit(Job::Decode(first, false));
        // Wait until the stale result is actually queued before superseding it.
        wake(&signal);
        let expected = second.key();
        engine.submit(Job::Decode(second, false));
        let Output::Decoded(key, _) = wait(&mut engine, &signal) else {
            panic!("expected a decode result");
        };
        assert_eq!(key, expected);
        assert!(!engine.busy(Kind::Decode));
        assert!(engine.take_ready().is_empty());
    }
}
