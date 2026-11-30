//! Прогресс для работы в фоновом потоке: события уходят в канал,
//! оболочка читает их в своём цикле отрисовки и может отменить задачу.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::Sender;
use std::sync::Arc;

use crate::Progress;

/// Флаг отмены, общий для оболочки и фоновой задачи.
#[derive(Debug, Clone, Default)]
pub struct CancelToken(Arc<AtomicBool>);

impl CancelToken {
    pub fn new() -> Self {
        Self::default()
    }
    pub fn cancel(&self) {
        self.0.store(true, Ordering::Relaxed);
    }
    pub fn is_cancelled(&self) -> bool {
        self.0.load(Ordering::Relaxed)
    }
}

/// Шаг работы, отправленный в оболочку.
#[derive(Debug, Clone, PartialEq)]
pub struct Event {
    pub done: usize,
    pub total: usize,
    pub message: String,
}

/// [`Progress`], который шлёт [`Event`] в канал и слушает [`CancelToken`].
/// Если оболочка закрыла приёмник, события молча теряются.
pub struct ChannelProgress {
    tx: Sender<Event>,
    cancel: CancelToken,
}

impl ChannelProgress {
    pub fn new(tx: Sender<Event>, cancel: CancelToken) -> Self {
        Self { tx, cancel }
    }
}

impl Progress for ChannelProgress {
    fn step(&mut self, done: usize, total: usize, message: &str) {
        let _ = self.tx.send(Event {
            done,
            total,
            message: message.to_owned(),
        });
    }
    fn cancelled(&self) -> bool {
        self.cancel.is_cancelled()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Error;

    #[test]
    fn events_and_cancel() {
        let (tx, rx) = std::sync::mpsc::channel();
        let cancel = CancelToken::new();
        let mut p = ChannelProgress::new(tx, cancel.clone());
        p.step(1, 3, "стр. 1");
        assert!(p.check().is_ok());
        cancel.cancel();
        assert!(matches!(p.check(), Err(Error::Cancelled)));
        assert_eq!(rx.recv().unwrap().message, "стр. 1");
    }
}
