//! Фоновый поток: открывает документ и рисует страницы, чтобы окно
//! не подвисало. Окно шлёт запросы, поток отвечает картинками.
//!
//! Новые запросы важнее старых: при быстрой прокрутке сначала рисуются
//! страницы, которые видны сейчас, а не те, мимо которых уже пролистали.

use std::path::{Path, PathBuf};
use std::sync::mpsc::{channel, Receiver, Sender, TryRecvError};

use eframe::egui;
use glyph_pdf::PdfiumDoc;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Kind {
    Thumb,
    Page,
}

pub enum Request {
    Open {
        doc: u64,
        path: PathBuf,
    },
    Render {
        doc: u64,
        page: usize,
        kind: Kind,
        width: u32,
    },
    Text {
        doc: u64,
        page: usize,
    },
}

#[derive(Debug, Clone, PartialEq)]
pub enum OpenError {
    /// Не найдена библиотека PDFium.
    NoPdfium,
    Other(String),
}

pub enum Response {
    /// Документ открыт: размеры страниц (пункты PDF или пиксели картинки).
    Opened {
        doc: u64,
        pages: Vec<egui::Vec2>,
    },
    OpenFailed {
        doc: u64,
        error: OpenError,
    },
    Image {
        doc: u64,
        page: usize,
        kind: Kind,
        width: u32,
        image: egui::ColorImage,
    },
    Text {
        doc: u64,
        page: usize,
        text: String,
    },
}

pub struct Worker {
    tx: Sender<Request>,
    rx: Receiver<Response>,
}

impl Worker {
    pub fn spawn(ctx: egui::Context) -> Self {
        let (tx, req_rx) = channel();
        let (resp_tx, rx) = channel();
        std::thread::Builder::new()
            .name("glyph-render".into())
            .spawn(move || run(req_rx, resp_tx, ctx))
            .expect("поток рендера");
        Self { tx, rx }
    }

    pub fn send(&self, r: Request) {
        let _ = self.tx.send(r);
    }

    pub fn poll(&self) -> Vec<Response> {
        self.rx.try_iter().collect()
    }
}

enum Source {
    Pdf(Box<PdfiumDoc>),
    Image(image::RgbaImage),
}

fn run(rx: Receiver<Request>, tx: Sender<Response>, ctx: egui::Context) {
    let mut current: Option<(u64, Source)> = None;
    let mut queue: Vec<Request> = Vec::new();
    loop {
        if queue.is_empty() {
            match rx.recv() {
                Ok(r) => queue.push(r),
                Err(_) => return, // окно закрыто
            }
        }
        loop {
            match rx.try_recv() {
                Ok(r) => queue.push(r),
                Err(TryRecvError::Empty) => break,
                Err(TryRecvError::Disconnected) => return,
            }
        }
        // Открытие документа отменяет всё, что было запрошено до него.
        if let Some(i) = queue
            .iter()
            .rposition(|r| matches!(r, Request::Open { .. }))
        {
            let Request::Open { doc, path } = queue.remove(i) else {
                unreachable!()
            };
            queue.drain(..i);
            current = None; // закрыть прошлый файл до открытия нового
            match open(&path) {
                Ok((src, pages)) => {
                    current = Some((doc, src));
                    let _ = tx.send(Response::Opened { doc, pages });
                }
                Err(error) => {
                    let _ = tx.send(Response::OpenFailed { doc, error });
                }
            }
            ctx.request_repaint();
            continue;
        }
        let Some(req) = queue.pop() else { continue };
        let Some((cur, src)) = &current else { continue };
        let resp = match req {
            Request::Render {
                doc,
                page,
                kind,
                width,
            } if doc == *cur => render(src, page, width).map(|image| Response::Image {
                doc,
                page,
                kind,
                width,
                image,
            }),
            Request::Text { doc, page } if doc == *cur => Some(Response::Text {
                doc,
                page,
                text: match src {
                    // Переносы строк макета склеиваются в абзацы, иначе
                    // в узкой панели текст рвётся посреди фразы.
                    Source::Pdf(d) => glyph_pdf::paragraphs(&d.text(page).unwrap_or_default())
                        .join(
                            "

",
                        ),
                    Source::Image(_) => String::new(),
                },
            }),
            _ => None, // запрос к уже закрытому документу
        };
        if let Some(r) = resp {
            let _ = tx.send(r);
            ctx.request_repaint();
        }
    }
}

pub const IMAGE_EXT: &[&str] = &["png", "jpg", "jpeg", "tif", "tiff"];

pub fn is_supported(path: &Path) -> bool {
    let ext = extension(path);
    ext == "pdf" || IMAGE_EXT.contains(&ext.as_str())
}

fn extension(path: &Path) -> String {
    path.extension()
        .and_then(|e| e.to_str())
        .unwrap_or("")
        .to_ascii_lowercase()
}

fn open(path: &Path) -> Result<(Source, Vec<egui::Vec2>), OpenError> {
    if extension(path) == "pdf" {
        if glyph_pdf::render::pdfium().is_err() {
            return Err(OpenError::NoPdfium);
        }
        let doc = PdfiumDoc::open(path).map_err(|e| OpenError::Other(e.to_string()))?;
        let pages = doc
            .page_sizes()
            .into_iter()
            .map(|(w, h)| egui::vec2(w, h))
            .collect();
        Ok((Source::Pdf(Box::new(doc)), pages))
    } else {
        let img = image::open(path)
            .map_err(|e| OpenError::Other(e.to_string()))?
            .into_rgba8();
        let size = egui::vec2(img.width() as f32, img.height() as f32);
        Ok((Source::Image(img), vec![size]))
    }
}

fn render(src: &Source, page: usize, width: u32) -> Option<egui::ColorImage> {
    let img = match src {
        Source::Pdf(d) => d.render(page, width).ok()?,
        Source::Image(img) if img.width() <= width => img.clone(),
        Source::Image(img) => {
            let h = (img.height() as f64 * width as f64 / img.width() as f64).round() as u32;
            image::imageops::resize(img, width, h.max(1), image::imageops::FilterType::Triangle)
        }
    };
    Some(egui::ColorImage::from_rgba_unmultiplied(
        [img.width() as usize, img.height() as usize],
        img.as_raw(),
    ))
}
