//! Главное окно: меню, панель инструментов, экран «Старт» и просмотр документа.

use std::path::{Path, PathBuf};

use eframe::egui::{self, Key, KeyboardShortcut, Modifiers, RichText};
use glyph_i18n::{I18n, Lang};
use serde::{Deserialize, Serialize};

use crate::recognize::{Job, Outcome};
use crate::review::Review;
use crate::shot::Shot;
use crate::viewer::{DocView, Zoom};
use crate::worker::{self, OpenError, Request, Response, Worker};

const RECENT_MAX: usize = 10;
const SHORTCUT_OPEN: KeyboardShortcut = KeyboardShortcut::new(Modifiers::COMMAND, Key::O);
const SHORTCUT_CLOSE: KeyboardShortcut = KeyboardShortcut::new(Modifiers::COMMAND, Key::W);
const SHORTCUT_ZOOM_IN: KeyboardShortcut = KeyboardShortcut::new(Modifiers::COMMAND, Key::Equals);
const SHORTCUT_ZOOM_IN2: KeyboardShortcut = KeyboardShortcut::new(Modifiers::COMMAND, Key::Plus);
const SHORTCUT_ZOOM_OUT: KeyboardShortcut = KeyboardShortcut::new(Modifiers::COMMAND, Key::Minus);
const SHORTCUT_FIT: KeyboardShortcut = KeyboardShortcut::new(Modifiers::COMMAND, Key::Num0);

/// Что сохраняется между запусками.
#[derive(Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    /// Код языка интерфейса; `None` — как в системе.
    pub lang: Option<String>,
    pub recent: Vec<PathBuf>,
    /// Сохранять Word точной копией (строки в рамках на своих местах).
    pub exact: bool,
}

impl Settings {
    fn add_recent(&mut self, path: &Path) {
        self.recent.retain(|p| p != path);
        self.recent.insert(0, path.to_owned());
        self.recent.truncate(RECENT_MAX);
    }
}

pub struct GlyphApp {
    t: I18n,
    settings: Settings,
    worker: Worker,
    doc: Option<DocView>,
    next_id: u64,
    error: Option<String>,
    show_about: bool,
    /// Распознавание, которое идёт сейчас.
    job: Option<Job>,
    /// Сообщение в строке состояния (сохранено, распознано).
    notice: Option<String>,
    /// Режим снимка окна (`GLYPH_SHOT`), настройки тогда не сохраняются.
    shot: Option<Shot>,
}

impl GlyphApp {
    pub fn new(cc: &eframe::CreationContext<'_>, open: Option<PathBuf>) -> Self {
        crate::fonts::install(&cc.egui_ctx);
        // Ctrl+плюс/минус масштабируют страницу, а не весь интерфейс.
        cc.egui_ctx.options_mut(|o| o.zoom_with_keyboard = false);

        let mut settings: Settings = cc
            .storage
            .and_then(|s| eframe::get_value(s, eframe::APP_KEY))
            .unwrap_or_default();
        settings.recent.retain(|p| p.is_file());
        let shot = Shot::from_env();
        let lang = shot
            .as_ref()
            .and_then(|s| s.lang.as_deref())
            .or(settings.lang.as_deref())
            .and_then(Lang::from_code)
            .unwrap_or_else(Lang::detect);

        let mut app = Self {
            t: I18n::new(lang),
            settings,
            worker: Worker::spawn(cc.egui_ctx.clone()),
            doc: None,
            next_id: 1,
            error: None,
            show_about: false,
            job: None,
            notice: None,
            shot,
        };
        if let Some(p) = open {
            app.open(&cc.egui_ctx, p);
        }
        app
    }

    fn set_lang(&mut self, lang: Lang) {
        self.t = I18n::new(lang);
        self.settings.lang = Some(lang.code().into());
    }

    fn file_name(path: &Path) -> String {
        path.file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_else(|| path.display().to_string())
    }

    fn open_dialog(&mut self, ctx: &egui::Context) {
        let mut exts = vec!["pdf"];
        exts.extend_from_slice(worker::IMAGE_EXT);
        let picked = rfd::FileDialog::new()
            .add_filter(self.t.tr("dialog-files"), &exts)
            .pick_file();
        if let Some(p) = picked {
            self.open(ctx, p);
        }
    }

    fn open(&mut self, ctx: &egui::Context, path: PathBuf) {
        let file = Self::file_name(&path);
        if !path.is_file() {
            self.error = Some(self.t.tr_args("error-not-found", &[("file", file.into())]));
            self.settings.recent.retain(|p| p != &path);
            return;
        }
        if !worker::is_supported(&path) {
            self.error = Some(
                self.t
                    .tr_args("error-unsupported", &[("file", file.into())]),
            );
            return;
        }
        let id = self.next_id;
        self.next_id += 1;
        self.worker.send(Request::Open {
            doc: id,
            path: path.clone(),
        });
        self.settings.add_recent(&path);
        ctx.send_viewport_cmd(egui::ViewportCommand::Title(format!("{file} — Glyph")));
        let mut doc = DocView::new(id, path);
        if let Some(z) = self.shot.as_ref().and_then(|s| s.zoom) {
            doc.set_zoom(Zoom::percent(z));
        }
        self.doc = Some(doc);
    }

    fn close(&mut self, ctx: &egui::Context) {
        if let Some(job) = self.job.take() {
            job.cancel();
        }
        self.notice = None;
        self.doc = None;
        ctx.send_viewport_cmd(egui::ViewportCommand::Title("Glyph".into()));
    }

    /// Запустить распознавание открытого документа.
    fn recognize(&mut self, ctx: &egui::Context) {
        if self.job.is_some() {
            return;
        }
        if let Some(doc) = &self.doc {
            self.notice = None;
            self.job = Some(Job::start(ctx, doc.id, doc.path.clone()));
        }
    }

    /// Ход и итог распознавания.
    fn poll_job(&mut self) {
        let Some(job) = &mut self.job else { return };
        let Some(outcome) = job.poll() else { return };
        let id = job.doc;
        self.job = None;
        let Some(doc) = self.doc.as_mut().filter(|d| d.id == id) else {
            return; // документ уже закрыт
        };
        match outcome {
            Outcome::Done(d) => {
                let review = Review::new(*d);
                let n = review.unsure().len();
                self.notice = Some(self.t.tr_args("recognized", &[("count", n.into())]));
                doc.review = Some(review);
            }
            Outcome::Cancelled => self.notice = Some(self.t.tr("recognize-cancelled")),
            Outcome::Failed(reason) => {
                let file = Self::file_name(&doc.path);
                self.error = Some(self.t.tr_args(
                    "error-recognize",
                    &[("file", file.into()), ("reason", reason.into())],
                ));
            }
        }
    }

    /// Сохранить распознанный документ в Word или TXT.
    fn save_dialog(&mut self) {
        let Some(doc) = &self.doc else { return };
        let Some(review) = &doc.review else { return };
        let stem = doc
            .path
            .file_stem()
            .map(|s| s.to_string_lossy().into_owned())
            .unwrap_or_else(|| "document".into());
        let picked = rfd::FileDialog::new()
            .add_filter(self.t.tr("save-word"), &["docx"])
            .add_filter(self.t.tr("save-text"), &["txt"])
            .set_file_name(format!("{stem}.docx"))
            .save_file();
        let Some(path) = picked else { return };
        let path = if glyph_export::Format::from_path(&path).is_none() {
            path.with_extension("docx")
        } else {
            path
        };
        let format = glyph_export::Format::from_path(&path).unwrap_or(glyph_export::Format::Docx);
        let mode = if self.settings.exact {
            glyph_export::Mode::Exact
        } else {
            glyph_export::Mode::Editable
        };
        let file = Self::file_name(&path);
        match glyph_export::export_with(&review.doc, &path, format, mode) {
            Ok(()) => self.notice = Some(self.t.tr_args("saved", &[("file", file.into())])),
            Err(e) => {
                self.error = Some(self.t.tr_args(
                    "error-save",
                    &[("file", file.into()), ("reason", e.to_string().into())],
                ))
            }
        }
    }

    fn handle_responses(&mut self, ctx: &egui::Context) {
        for r in self.worker.poll() {
            let Some(doc) = self.doc.as_mut() else {
                continue;
            };
            match r {
                Response::OpenFailed { doc: id, error } if id == doc.id => {
                    let file = Self::file_name(&doc.path);
                    self.error = Some(match error {
                        OpenError::NoPdfium => self.t.tr_args(
                            "error-pdfium",
                            &[("name", glyph_pdf::render::library_name().into())],
                        ),
                        OpenError::Other(reason) => self.t.tr_args(
                            "error-open",
                            &[("file", file.into()), ("reason", reason.into())],
                        ),
                    });
                    self.close(ctx);
                }
                r => doc.on_response(ctx, r),
            }
        }
    }

    fn shortcuts(&mut self, ctx: &egui::Context) {
        let (open, close, zin, zout, fit) = ctx.input_mut(|i| {
            (
                i.consume_shortcut(&SHORTCUT_OPEN),
                i.consume_shortcut(&SHORTCUT_CLOSE),
                i.consume_shortcut(&SHORTCUT_ZOOM_IN) || i.consume_shortcut(&SHORTCUT_ZOOM_IN2),
                i.consume_shortcut(&SHORTCUT_ZOOM_OUT),
                i.consume_shortcut(&SHORTCUT_FIT),
            )
        });
        if open {
            self.open_dialog(ctx);
        }
        if close {
            self.close(ctx);
        }
        if let Some(doc) = &mut self.doc {
            if zin {
                doc.zoom_by(1.25);
            }
            if zout {
                doc.zoom_by(0.8);
            }
            if fit {
                doc.set_zoom(Zoom::FitWidth);
            }
        }
        // Файл, перетащенный на окно.
        let dropped = ctx.input(|i| {
            i.raw
                .dropped_files
                .iter()
                .map(|f| f.path().to_path_buf())
                .find(|p| !p.as_os_str().is_empty())
        });
        if let Some(p) = dropped {
            self.open(ctx, p);
        }
    }

    fn menu(&mut self, ui: &mut egui::Ui) {
        let ctx = ui.ctx().clone();
        egui::MenuBar::new().ui(ui, |ui| {
            ui.menu_button(self.t.tr("menu-file"), |ui| {
                if ui
                    .add(
                        egui::Button::new(self.t.tr("menu-open"))
                            .shortcut_text(ctx.format_shortcut(&SHORTCUT_OPEN)),
                    )
                    .clicked()
                {
                    ui.close();
                    self.open_dialog(&ctx);
                }
                ui.menu_button(self.t.tr("menu-recent"), |ui| {
                    if self.settings.recent.is_empty() {
                        ui.weak(self.t.tr("menu-recent-empty"));
                    }
                    let mut pick = None;
                    for p in &self.settings.recent {
                        if ui
                            .button(Self::file_name(p))
                            .on_hover_text(p.display().to_string())
                            .clicked()
                        {
                            pick = Some(p.clone());
                        }
                    }
                    if let Some(p) = pick {
                        ui.close();
                        self.open(&ctx, p);
                    }
                });
                if ui
                    .add_enabled(
                        self.doc.is_some(),
                        egui::Button::new(self.t.tr("menu-close"))
                            .shortcut_text(ctx.format_shortcut(&SHORTCUT_CLOSE)),
                    )
                    .clicked()
                {
                    ui.close();
                    self.close(&ctx);
                }
                ui.separator();
                if ui.button(self.t.tr("menu-quit")).clicked() {
                    ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                }
            });
            ui.menu_button(self.t.tr("menu-view"), |ui| {
                let has = self.doc.is_some();
                let items = [
                    ("menu-zoom-in", SHORTCUT_ZOOM_IN, 1),
                    ("menu-zoom-out", SHORTCUT_ZOOM_OUT, 2),
                    ("menu-fit-width", SHORTCUT_FIT, 3),
                ];
                for (key, sc, action) in items {
                    let b =
                        egui::Button::new(self.t.tr(key)).shortcut_text(ctx.format_shortcut(&sc));
                    if ui.add_enabled(has, b).clicked() {
                        if let Some(doc) = &mut self.doc {
                            match action {
                                1 => doc.zoom_by(1.25),
                                2 => doc.zoom_by(0.8),
                                _ => doc.set_zoom(Zoom::FitWidth),
                            }
                        }
                        ui.close();
                    }
                }
            });
            ui.menu_button(self.t.tr("menu-settings"), |ui| {
                ui.menu_button(self.t.tr("menu-language"), |ui| {
                    for lang in Lang::ALL {
                        if ui
                            .radio(self.t.lang() == lang, lang.native_name())
                            .clicked()
                        {
                            self.set_lang(lang);
                            ui.close();
                        }
                    }
                });
            });
            ui.menu_button(self.t.tr("menu-help"), |ui| {
                if ui.button(self.t.tr("menu-about")).clicked() {
                    self.show_about = true;
                    ui.close();
                }
            });
        });
    }

    fn toolbar(&mut self, ui: &mut egui::Ui) {
        let ctx = ui.ctx().clone();
        ui.horizontal(|ui| {
            if ui.button(format!("📂 {}", self.t.tr("tb-open"))).clicked() {
                self.open_dialog(&ctx);
            }
            ui.separator();
            match &self.job {
                Some(job) => {
                    let (done, total) = job.progress;
                    let text = if job.is_cancelling() {
                        self.t.tr("cancelling")
                    } else if total == 0 {
                        self.t.tr("recognizing-start")
                    } else {
                        self.t.tr_args(
                            "recognizing",
                            &[
                                ("page", (done + 1).min(total).into()),
                                ("total", total.into()),
                            ],
                        )
                    };
                    let frac = if total == 0 {
                        0.0
                    } else {
                        done as f32 / total as f32
                    };
                    ui.add(
                        egui::ProgressBar::new(frac)
                            .desired_width(220.0)
                            .text(text)
                            .animate(true),
                    );
                    if ui
                        .add_enabled(
                            !job.is_cancelling(),
                            egui::Button::new(self.t.tr("tb-cancel")),
                        )
                        .clicked()
                    {
                        job.cancel();
                    }
                }
                None => {
                    let ready = self.doc.as_ref().is_some_and(|d| d.page_count().is_some());
                    if ui
                        .add_enabled(
                            ready,
                            egui::Button::new(format!("🔍 {}", self.t.tr("tb-recognize"))),
                        )
                        .clicked()
                    {
                        self.recognize(&ctx);
                    }
                }
            }
            let can_save = self.doc.as_ref().is_some_and(|d| d.review.is_some());
            if ui
                .add_enabled(
                    can_save,
                    egui::Button::new(format!("💾 {}", self.t.tr("tb-save"))),
                )
                .on_disabled_hover_text(self.t.tr("tb-save-first"))
                .clicked()
            {
                self.save_dialog();
            }
            ui.checkbox(&mut self.settings.exact, self.t.tr("tb-exact"))
                .on_hover_text(self.t.tr("tb-exact-hint"));

            if let Some(doc) = &mut self.doc {
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if ui
                        .button(self.t.tr("menu-fit-width"))
                        .on_hover_text(ctx.format_shortcut(&SHORTCUT_FIT))
                        .clicked()
                    {
                        doc.set_zoom(Zoom::FitWidth);
                    }
                    if ui
                        .button("+")
                        .on_hover_text(self.t.tr("menu-zoom-in"))
                        .clicked()
                    {
                        doc.zoom_by(1.25);
                    }
                    ui.label(format!("{} %", doc.zoom_percent()));
                    if ui
                        .button("−")
                        .on_hover_text(self.t.tr("menu-zoom-out"))
                        .clicked()
                    {
                        doc.zoom_by(0.8);
                    }
                });
            }
        });
    }

    fn status_bar(&self, ui: &mut egui::Ui) {
        ui.horizontal(|ui| match &self.doc {
            Some(doc) => {
                ui.label(Self::file_name(&doc.path));
                if let Some(n) = &self.notice {
                    ui.separator();
                    ui.label(n);
                }
                if let Some(n) = doc.page_count() {
                    ui.separator();
                    ui.label(self.t.tr_args(
                        "page-of",
                        &[("page", (doc.current + 1).into()), ("total", n.into())],
                    ));
                    ui.separator();
                    ui.label(
                        self.t
                            .tr_args("zoom", &[("percent", doc.zoom_percent().into())]),
                    );
                } else {
                    ui.separator();
                    ui.spinner();
                }
            }
            None => {
                ui.weak(format!("Glyph {}", env!("CARGO_PKG_VERSION")));
            }
        });
    }

    fn start_screen(&mut self, ui: &mut egui::Ui) {
        let ctx = ui.ctx().clone();
        egui::Panel::right("recent")
            .resizable(false)
            .exact_size(280.0)
            .show(ui, |ui| {
                ui.add_space(16.0);
                ui.label(RichText::new(self.t.tr("recent")).strong());
                ui.add_space(6.0);
                if self.settings.recent.is_empty() {
                    ui.weak(self.t.tr("recent-empty"));
                }
                let mut pick = None;
                for p in &self.settings.recent {
                    let dir = p
                        .parent()
                        .map(|d| d.display().to_string())
                        .unwrap_or_default();
                    let resp = ui
                        .add(
                            egui::Button::new(Self::file_name(p))
                                .frame(false)
                                .wrap_mode(egui::TextWrapMode::Truncate),
                        )
                        .on_hover_text(p.display().to_string());
                    ui.weak(RichText::new(dir).small());
                    ui.add_space(4.0);
                    if resp.clicked() {
                        pick = Some(p.clone());
                    }
                }
                if let Some(p) = pick {
                    self.open(&ctx, p);
                }
            });

        egui::CentralPanel::default().show(ui, |ui| {
            ui.add_space(24.0);
            ui.heading(self.t.tr("start-title"));
            ui.add_space(16.0);
            let tiles = [
                ("task-word", "task-word-desc", true),
                ("task-searchable", "task-searchable-desc", true),
                ("task-text", "task-text-desc", true),
                ("task-edit", "task-edit-desc", false),
                ("task-pages", "task-pages-desc", false),
                ("task-compress", "task-compress-desc", false),
            ];
            let gap = 12.0;
            let cols = if ui.available_width() > 640.0 { 3 } else { 2 };
            let w = ((ui.available_width() - gap * (cols as f32 - 1.0)) / cols as f32).min(260.0);
            let mut clicked = false;
            for row in tiles.chunks(cols) {
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = gap;
                    for &(title, desc, ready) in row {
                        clicked |= tile(ui, &self.t, title, desc, ready, w);
                    }
                });
                ui.add_space(gap);
            }
            if clicked {
                self.open_dialog(&ctx);
            }
            ui.add_space(8.0);
            let drop = egui::Frame::new()
                .stroke(ui.visuals().widgets.noninteractive.bg_stroke)
                .corner_radius(8.0)
                .inner_margin(20.0);
            drop.show(ui, |ui| {
                ui.set_width(w * cols as f32 + gap * (cols as f32 - 1.0) - 40.0);
                ui.vertical_centered(|ui| {
                    ui.label(RichText::new(self.t.tr("drop-title")).strong());
                    ui.weak(self.t.tr("drop-formats"));
                });
            });
        });
    }

    fn dialogs(&mut self, ctx: &egui::Context) {
        if let Some(msg) = self.error.clone() {
            let resp = egui::Modal::new(egui::Id::unique("error")).show(ctx, |ui| {
                ui.set_max_width(420.0);
                ui.heading(self.t.tr("error-title"));
                ui.add_space(8.0);
                ui.label(msg);
                ui.add_space(12.0);
                ui.button(self.t.tr("close")).clicked()
            });
            if resp.inner || resp.should_close() {
                self.error = None;
            }
        }
        if self.show_about {
            let resp = egui::Modal::new(egui::Id::unique("about")).show(ctx, |ui| {
                ui.set_max_width(380.0);
                ui.heading("Glyph");
                ui.add_space(8.0);
                ui.label(self.t.tr_args(
                    "about-text",
                    &[("version", env!("CARGO_PKG_VERSION").into())],
                ));
                ui.label(self.t.tr("about-license"));
                ui.add_space(12.0);
                ui.button(self.t.tr("close")).clicked()
            });
            if resp.inner || resp.should_close() {
                self.show_about = false;
            }
        }
    }
}

/// Плитка задачи на экране «Старт». Возвращает true при нажатии.
fn tile(ui: &mut egui::Ui, t: &I18n, title: &str, desc: &str, ready: bool, w: f32) -> bool {
    let resp = ui
        .add_enabled_ui(ready, |ui| {
            egui::Frame::new()
                .fill(ui.visuals().extreme_bg_color)
                .stroke(ui.visuals().widgets.noninteractive.bg_stroke)
                .corner_radius(10.0)
                .inner_margin(14.0)
                .show(ui, |ui| {
                    ui.set_width(w - 28.0);
                    ui.set_min_height(84.0);
                    ui.vertical(|ui| {
                        ui.label(RichText::new(t.tr(title)).strong().size(15.0));
                        ui.label(t.tr(desc));
                        if !ready {
                            ui.label(
                                RichText::new(t.tr("later"))
                                    .small()
                                    .color(ui.visuals().warn_fg_color),
                            );
                        }
                    });
                })
                .response
        })
        .inner;
    if !ready {
        return false;
    }
    let resp = resp.interact(egui::Sense::click());
    if resp.hovered() {
        ui.painter().rect_stroke(
            resp.rect,
            10.0,
            ui.visuals().selection.stroke,
            egui::StrokeKind::Inside,
        );
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    }
    resp.clicked()
}

impl eframe::App for GlyphApp {
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        self.handle_responses(&ctx);
        self.poll_job();
        self.shortcuts(&ctx);

        egui::Panel::top("menu").show(ui, |ui| self.menu(ui));
        egui::Panel::top("toolbar")
            .frame(egui::Frame::side_top_panel(ui.style()).inner_margin(6.0))
            .show(ui, |ui| self.toolbar(ui));
        egui::Panel::bottom("status").show(ui, |ui| self.status_bar(ui));

        match &mut self.doc {
            Some(doc) => doc.ui(ui, &self.t, &self.worker),
            None => self.start_screen(ui),
        }

        // Подсказка, пока файл тащат над окном.
        if ctx.input(|i| !i.raw.hovered_files.is_empty()) {
            let screen = ctx.content_rect();
            let painter = ctx.layer_painter(egui::LayerId::new(
                egui::Order::Foreground,
                egui::Id::unique("drop"),
            ));
            painter.rect_filled(screen, 0.0, egui::Color32::from_black_alpha(150));
            painter.text(
                screen.center(),
                egui::Align2::CENTER_CENTER,
                self.t.tr("drop-title"),
                egui::FontId::proportional(24.0),
                egui::Color32::WHITE,
            );
        }

        self.dialogs(&ctx);

        if let Some(shot) = &mut self.shot {
            let mut start = false;
            let ready = match &mut self.doc {
                Some(doc) if doc.page_count().is_some() => {
                    if let Some(p) = shot.take_page() {
                        doc.go_to(p);
                    }
                    if shot.recognize {
                        match &doc.review {
                            None => {
                                start = self.job.is_none();
                                false
                            }
                            // Есть сомнительные — показать первое.
                            Some(r) if r.selected.is_none() && r.step(true).is_some() => {
                                if let Some(first) = r.step(true) {
                                    doc.select_word(first);
                                }
                                false
                            }
                            Some(_) => doc.is_idle(),
                        }
                    } else {
                        doc.is_idle()
                    }
                }
                Some(_) => false,
                None => true,
            };
            shot.tick(&ctx, ready);
            if start {
                self.recognize(&ctx);
            }
        }
    }

    /// В режиме снимка ничего не запоминается, чтобы не трогать настройки
    /// пользователя (прокрутку, размер окна).
    fn persist_egui_memory(&self) -> bool {
        self.shot.is_none()
    }

    fn save(&mut self, storage: &mut dyn eframe::Storage) {
        if self.shot.is_none() {
            eframe::set_value(storage, eframe::APP_KEY, &self.settings);
        }
    }
}
