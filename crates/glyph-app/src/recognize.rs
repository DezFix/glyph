//! Распознавание в фоновом потоке: окно видит ход работы и может
//! отменить её (отмена проверяется между страницами).

use std::path::PathBuf;
use std::sync::mpsc::{channel, Receiver, Sender};

use eframe::egui;
use glyph_core::{CancelToken, Document, Progress};

/// Ход работы, который шлёт поток распознавания, и перерисовка окна.
struct UiProgress {
    tx: Sender<(usize, usize)>,
    cancel: CancelToken,
    ctx: egui::Context,
}

impl Progress for UiProgress {
    fn step(&mut self, done: usize, total: usize, _message: &str) {
        let _ = self.tx.send((done, total));
        self.ctx.request_repaint();
    }
    fn cancelled(&self) -> bool {
        self.cancel.is_cancelled()
    }
}

/// Чем кончилось распознавание.
pub enum Outcome {
    Done(Box<Document>),
    Cancelled,
    Failed(String),
}

pub struct Job {
    /// Документ окна, для которого идёт распознавание.
    pub doc: u64,
    /// Сделано страниц и всего (0/0 — ещё не начато).
    pub progress: (usize, usize),
    cancel: CancelToken,
    steps: Receiver<(usize, usize)>,
    done: Receiver<Outcome>,
}

impl Job {
    pub fn start(ctx: &egui::Context, doc: u64, path: PathBuf) -> Self {
        let (tx, steps) = channel();
        let (done_tx, done) = channel();
        let cancel = CancelToken::new();
        let mut progress = UiProgress {
            tx,
            cancel: cancel.clone(),
            ctx: ctx.clone(),
        };
        let ctx = ctx.clone();
        std::thread::Builder::new()
            .name("glyph-ocr".into())
            .spawn(move || {
                let convert = glyph_convert::Convert::new(glyph_ocr::default_engine());
                let outcome = match convert.recognize(&path, &mut progress) {
                    Ok((doc, _report)) => Outcome::Done(Box::new(doc)),
                    Err(glyph_core::Error::Cancelled) => Outcome::Cancelled,
                    Err(e) => Outcome::Failed(e.to_string()),
                };
                let _ = done_tx.send(outcome);
                ctx.request_repaint();
            })
            .expect("поток распознавания");
        Self {
            doc,
            progress: (0, 0),
            cancel,
            steps,
            done,
        }
    }

    pub fn cancel(&self) {
        self.cancel.cancel();
    }

    pub fn is_cancelling(&self) -> bool {
        self.cancel.is_cancelled()
    }

    /// Обновить ход работы; `Some` — работа кончилась.
    pub fn poll(&mut self) -> Option<Outcome> {
        if let Some(p) = self.steps.try_iter().last() {
            self.progress = p;
        }
        self.done.try_recv().ok()
    }
}
