//! Просмотр документа: миниатюры слева, страницы в центре, текст справа.
//!
//! Рисуются только видимые страницы: размеры всех страниц известны
//! заранее, поэтому прокрутка не зависит от числа страниц. Картинки
//! приходят из фонового потока; пока страницы нет, на её месте белый лист.

use std::collections::{HashMap, HashSet};
use std::path::PathBuf;

use eframe::egui::{self, pos2, vec2, Color32, Rect, TextureHandle, Vec2};
use glyph_i18n::I18n;

use crate::review::{Review, WordId, UNSURE};
use crate::worker::{Kind, Request, Response, Worker};

/// 100 % — страница в натуральную величину: 1 пункт = 1/72 дюйма,
/// а точка экрана egui — 1/96 дюйма.
const PT_TO_PX: f32 = 96.0 / 72.0;
const PAGE_GAP: f32 = 16.0;
const THUMB_W: f32 = 96.0;
const ZOOM_MIN: f32 = 0.1;
const ZOOM_MAX: f32 = 8.0;
/// Сколько страниц держать нарисованными за пределами экрана.
const KEEP_AROUND: usize = 3;

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Zoom {
    FitWidth,
    /// Точек экрана на пункт страницы.
    Scale(f32),
}

impl Zoom {
    /// Масштаб в процентах (100 % — натуральная величина).
    pub fn percent(p: f32) -> Self {
        Zoom::Scale((p / 100.0 * PT_TO_PX).clamp(ZOOM_MIN, ZOOM_MAX))
    }
}

pub struct DocView {
    pub id: u64,
    pub path: PathBuf,
    /// Размеры страниц; `None`, пока документ открывается.
    pages: Option<Vec<Vec2>>,
    thumbs: HashMap<usize, TextureHandle>,
    views: HashMap<usize, (u32, TextureHandle)>,
    pending: HashSet<(usize, Kind, u32)>,
    texts: HashMap<usize, String>,
    text_pending: HashSet<usize>,
    pub current: usize,
    zoom: Zoom,
    /// Масштаб, посчитанный в прошлом кадре (для режима «по ширине»).
    scale: f32,
    scroll_to: Option<usize>,
    /// Видимая полоса списка миниатюр в прошлом кадре и страница,
    /// для которой список уже подстроен.
    thumbs_viewport: (f32, f32),
    thumbs_followed: usize,
    /// Распознанный текст на проверке.
    pub review: Option<Review>,
    /// Прокрутить страницы к этому слову.
    scroll_word: Option<WordId>,
    /// Высота области страниц в прошлом кадре.
    view_h: f32,
}

impl DocView {
    pub fn new(id: u64, path: PathBuf) -> Self {
        Self {
            id,
            path,
            pages: None,
            thumbs: HashMap::new(),
            views: HashMap::new(),
            pending: HashSet::new(),
            texts: HashMap::new(),
            text_pending: HashSet::new(),
            current: 0,
            zoom: Zoom::FitWidth,
            scale: 1.0,
            scroll_to: None,
            thumbs_viewport: (0.0, 0.0),
            thumbs_followed: 0,
            review: None,
            scroll_word: None,
            view_h: 0.0,
        }
    }

    pub fn page_count(&self) -> Option<usize> {
        self.pages.as_ref().map(Vec::len)
    }

    pub fn zoom_percent(&self) -> u32 {
        (self.scale / PT_TO_PX * 100.0).round() as u32
    }

    pub fn set_zoom(&mut self, z: Zoom) {
        self.zoom = z;
        self.scroll_to = Some(self.current);
    }

    pub fn go_to(&mut self, page: usize) {
        if let Some(n) = self.page_count() {
            self.scroll_to = Some(page.min(n.saturating_sub(1)));
        }
    }

    /// Всё, что запрошено у фонового потока, уже пришло.
    pub fn is_idle(&self) -> bool {
        self.pages.is_some()
            && self.pending.is_empty()
            && self.text_pending.is_empty()
            && self.scroll_to.is_none()
    }

    /// Выбрать слово на проверку и показать его на странице.
    pub fn select_word(&mut self, id: WordId) {
        if let Some(r) = &mut self.review {
            r.select(id);
            self.scroll_word = Some(id);
        }
    }

    pub fn zoom_by(&mut self, k: f32) {
        self.set_zoom(Zoom::Scale((self.scale * k).clamp(ZOOM_MIN, ZOOM_MAX)));
    }

    pub fn on_response(&mut self, ctx: &egui::Context, r: Response) {
        match r {
            Response::Opened { doc, pages } if doc == self.id => self.pages = Some(pages),
            Response::Image {
                doc,
                page,
                kind,
                width,
                image,
            } if doc == self.id => {
                self.pending.remove(&(page, kind, width));
                let name = format!("{}-{page}-{kind:?}", self.id);
                let tex = ctx.load_texture(name, image, egui::TextureOptions::LINEAR);
                match kind {
                    Kind::Thumb => {
                        self.thumbs.insert(page, tex);
                    }
                    Kind::Page => {
                        self.views.insert(page, (width, tex));
                    }
                }
            }
            Response::Text { doc, page, text } if doc == self.id => {
                self.text_pending.remove(&page);
                self.texts.insert(page, text);
            }
            _ => {}
        }
    }

    fn request(&mut self, worker: &Worker, page: usize, kind: Kind, width: u32) {
        if self.pending.insert((page, kind, width)) {
            worker.send(Request::Render {
                doc: self.id,
                page,
                kind,
                width,
            });
        }
    }

    pub fn ui(&mut self, ui: &mut egui::Ui, t: &I18n, worker: &Worker) {
        let Some(pages) = self.pages.clone() else {
            egui::CentralPanel::default().show(ui, |ui| {
                ui.centered_and_justified(|ui| ui.spinner());
            });
            return;
        };
        self.thumbnails(ui, t, worker, &pages);
        self.text_panel(ui, t, worker);
        egui::CentralPanel::default()
            .frame(egui::Frame::central_panel(ui.style()).fill(ui.visuals().faint_bg_color))
            .show(ui, |ui| self.pages_view(ui, worker, &pages));
    }

    fn thumbnails(&mut self, ui: &mut egui::Ui, t: &I18n, worker: &Worker, pages: &[Vec2]) {
        let ppp = ui.ctx().pixels_per_point();
        let label_h = 22.0;
        let heights: Vec<f32> = pages
            .iter()
            .map(|p| THUMB_W * p.y / p.x.max(1.0) + label_h + 12.0)
            .collect();
        let tops = prefix_sums(&heights);
        let total: f32 = heights.iter().sum();
        let thumb_px = (THUMB_W * ppp).ceil() as u32;
        let mut clicked = None;

        egui::Panel::left("thumbs")
            .resizable(false)
            .exact_size(THUMB_W + 36.0)
            .show(ui, |ui| {
                let mut area = egui::ScrollArea::vertical()
                    .id_salt(("thumbs-scroll", &self.path))
                    .auto_shrink([false, false]);
                // Текущая страница сменилась и её миниатюра за краем — подвинуть список.
                let cur = self.current.min(tops.len() - 1);
                if cur != self.thumbs_followed {
                    self.thumbs_followed = cur;
                    let (y0, y1) = self.thumbs_viewport;
                    if tops[cur] < y0 || tops[cur] + heights[cur] > y1 {
                        let h = y1 - y0;
                        area = area.vertical_scroll_offset(
                            (tops[cur] - (h - heights[cur]) / 2.0).max(0.0),
                        );
                    }
                }
                let mut seen = self.thumbs_viewport;
                area.show_viewport(ui, |ui, viewport| {
                    seen = (viewport.min.y, viewport.max.y);
                    let (rect, _) = ui.allocate_exact_size(
                        vec2(ui.available_width(), total),
                        egui::Sense::hover(),
                    );
                    for i in visible(&tops, &heights, viewport.min.y, viewport.max.y) {
                        let size = vec2(THUMB_W, heights[i] - label_h - 12.0);
                        let x = rect.center().x - THUMB_W / 2.0;
                        let r = Rect::from_min_size(pos2(x, rect.top() + tops[i] + 6.0), size);
                        let resp = ui.interact(
                            r.expand(4.0),
                            ui.scope_id().with(("thumb", i)),
                            egui::Sense::click(),
                        );
                        if resp.clicked() {
                            clicked = Some(i);
                        }
                        let p = ui.painter();
                        if i == self.current {
                            p.rect_stroke(
                                r.expand(3.0),
                                3.0,
                                ui.visuals().selection.stroke,
                                egui::StrokeKind::Outside,
                            );
                        }
                        p.rect_filled(r, 0.0, Color32::WHITE);
                        match self.thumbs.get(&i) {
                            Some(tex) => paint_texture(p, tex, r),
                            None => self.request(worker, i, Kind::Thumb, thumb_px),
                        }
                        p.text(
                            pos2(r.center().x, r.bottom() + 4.0),
                            egui::Align2::CENTER_TOP,
                            t.tr_args("page-short", &[("page", (i + 1).into())]),
                            egui::FontId::proportional(12.0),
                            ui.visuals().weak_text_color(),
                        );
                    }
                });
                self.thumbs_viewport = seen;
            });
        if let Some(i) = clicked {
            self.scroll_to = Some(i);
            self.thumbs_followed = i; // по клику список уже на месте
        }
    }

    fn text_panel(&mut self, ui: &mut egui::Ui, t: &I18n, worker: &Worker) {
        let page = self.current;
        if !self.texts.contains_key(&page) && self.text_pending.insert(page) {
            worker.send(Request::Text { doc: self.id, page });
        }
        egui::Panel::right("text")
            .resizable(true)
            .default_size(340.0)
            .size_range(220.0..=700.0)
            .show(ui, |ui| {
                ui.add_space(6.0);
                ui.horizontal(|ui| {
                    ui.strong(t.tr("panel-text"));
                    ui.weak(t.tr_args("page-short", &[("page", (page + 1).into())]));
                });
                ui.separator();
                if self
                    .review
                    .as_ref()
                    .is_some_and(|r| page < r.doc.pages.len())
                {
                    self.review_panel(ui, t, page);
                    return;
                }
                match self.texts.get(&page) {
                    None => {
                        ui.weak(t.tr("text-loading"));
                    }
                    Some(s) if s.trim().is_empty() => {
                        ui.add_space(8.0);
                        ui.label(t.tr("text-layer-empty"));
                    }
                    Some(s) => {
                        egui::ScrollArea::vertical()
                            .id_salt(("text", page))
                            .auto_shrink([false, false])
                            .show(ui, |ui| {
                                // Только чтение, но выделять и копировать можно.
                                let mut view: &str = s;
                                ui.add(
                                    egui::TextEdit::multiline(&mut view)
                                        .desired_width(f32::INFINITY)
                                        .frame(egui::Frame::NONE),
                                );
                            });
                    }
                }
            });
    }

    /// Распознанный текст страницы: сомнительные слова выделены, по клику
    /// слово выбирается, показывается на скане и его можно исправить.
    fn review_panel(&mut self, ui: &mut egui::Ui, t: &I18n, page: usize) {
        let Some(review) = &mut self.review else {
            return;
        };
        let unsure = review.unsure().len();
        let mut pick: Option<WordId> = None;
        ui.horizontal(|ui| {
            if unsure == 0 {
                ui.label(t.tr("review-none"));
            } else {
                ui.label(t.tr_args("review-unsure", &[("count", unsure.into())]));
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if ui.button("▶").on_hover_text(t.tr("review-next")).clicked() {
                        pick = review.step(true);
                    }
                    if ui.button("◀").on_hover_text(t.tr("review-prev")).clicked() {
                        pick = review.step(false);
                    }
                });
            }
        });
        // Выбранное слово: поле исправления.
        if let Some(id) = review.selected {
            let shown = review.word(id).map(|w| w.text.clone()).unwrap_or_default();
            egui::Frame::group(ui.style()).show(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.label(t.tr("review-word"));
                    let resp =
                        ui.add(egui::TextEdit::singleline(&mut review.edit).desired_width(160.0));
                    let enter = resp.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
                    let changed = review.edit.trim() != shown;
                    let label = if changed {
                        t.tr("review-fix")
                    } else {
                        t.tr("review-ok")
                    };
                    if ui.button(label).clicked() || enter {
                        review.apply_edit();
                        pick = review.step(true).filter(|&n| Some(n) != review.selected);
                    }
                });
            });
        }
        ui.add_space(4.0);
        // (блок, [(слово, текст, уверенность)]) — копия, чтобы рисовать без займа.
        // (блок, [(слово, текст, уверенность)], строки таблицы) — копия,
        // чтобы рисовать без займа. Таблица показывается по строкам.
        type Shown = (usize, Vec<(usize, String, f32)>, Vec<String>);
        let blocks: Vec<Shown> = review
            .doc
            .pages
            .get(page)
            .map(|p| {
                p.blocks
                    .iter()
                    .flat_map(|b| b.flatten())
                    .enumerate()
                    .filter_map(|(bi, b)| match &b.kind {
                        glyph_core::BlockKind::Image { .. } => None,
                        glyph_core::BlockKind::Table { rows, .. } => Some((
                            bi,
                            Vec::new(),
                            rows.iter().map(|r| r.join("  │  ")).collect(),
                        )),
                        _ => Some((
                            bi,
                            b.words
                                .iter()
                                .enumerate()
                                .map(|(wi, w)| (wi, w.text.clone(), w.confidence))
                                .collect(),
                            Vec::new(),
                        )),
                    })
                    .collect()
            })
            .unwrap_or_default();
        let selected = review.selected;
        egui::ScrollArea::vertical()
            .id_salt(("review", page))
            .auto_shrink([false, false])
            .show(ui, |ui| {
                if blocks
                    .iter()
                    .all(|(_, ws, rows)| ws.is_empty() && rows.is_empty())
                {
                    ui.label(t.tr("review-page-empty"));
                }
                for (bi, ws, rows) in &blocks {
                    for row in rows {
                        ui.label(egui::RichText::new(row).monospace());
                    }
                    ui.horizontal_wrapped(|ui| {
                        ui.spacing_mut().item_spacing.x = 4.0;
                        for (wi, text, conf) in ws {
                            let id = WordId {
                                page,
                                block: *bi,
                                word: *wi,
                            };
                            let mut rt = egui::RichText::new(text);
                            if *conf < UNSURE {
                                rt = rt.color(ui.visuals().warn_fg_color).underline();
                            }
                            let sel = selected == Some(id);
                            let resp = ui.add(egui::Button::selectable(sel, rt).frame(sel));
                            if resp.clicked() {
                                pick = Some(id);
                            }
                            if sel && self.scroll_word.is_some() {
                                resp.scroll_to_me(Some(egui::Align::Center));
                            }
                        }
                    });
                    ui.add_space(6.0);
                }
            });
        if let Some(id) = pick {
            self.select_word(id);
        }
    }

    fn pages_view(&mut self, ui: &mut egui::Ui, worker: &Worker, pages: &[Vec2]) {
        let ppp = ui.ctx().pixels_per_point();
        let max_w = pages.iter().map(|p| p.x).fold(1.0, f32::max);
        let avail_w = ui.available_width();

        // Ctrl + колесо мыши — масштаб.
        let pinch = ui.input(|i| i.zoom_delta());
        if pinch != 1.0 && ui.rect_contains_pointer(ui.max_rect()) {
            self.zoom = Zoom::Scale((self.scale * pinch).clamp(ZOOM_MIN, ZOOM_MAX));
        }
        self.scale = match self.zoom {
            Zoom::FitWidth => ((avail_w - 2.0 * PAGE_GAP - 16.0) / max_w).clamp(ZOOM_MIN, ZOOM_MAX),
            Zoom::Scale(s) => s,
        };
        let s = self.scale;
        let heights: Vec<f32> = pages.iter().map(|p| p.y * s + PAGE_GAP).collect();
        let tops = prefix_sums(&heights);
        let total = heights.iter().sum::<f32>() + PAGE_GAP;
        let content_w = (max_w * s + 2.0 * PAGE_GAP).max(avail_w);

        let mut area = egui::ScrollArea::both()
            .id_salt(("pages-scroll", &self.path))
            .auto_shrink([false, false]);
        if let Some(i) = self.scroll_to.take() {
            area = area.vertical_scroll_offset(tops.get(i).copied().unwrap_or(0.0));
            self.current = i;
        }
        // К выбранному слову: оно посередине области страниц.
        if let Some(id) = self.scroll_word.take() {
            if let (Some(review), Some(&top)) = (&self.review, tops.get(id.page)) {
                if let Some((r, (_, ph))) = review.word_rect(id) {
                    let k = pages[id.page].y * s / ph.max(1.0);
                    let y = top + PAGE_GAP + (r.y + r.h / 2.0) * k;
                    area = area.vertical_scroll_offset((y - self.view_h / 2.0).max(0.0));
                    self.current = id.page;
                }
            }
        }
        self.view_h = ui.available_height();
        let mut clicked_word: Option<WordId> = None;
        let mut visible_pages = Vec::new();
        let out = area.show_viewport(ui, |ui, viewport| {
            let (rect, _) = ui.allocate_exact_size(vec2(content_w, total), egui::Sense::hover());
            let painter = ui.painter();
            for i in visible(&tops, &heights, viewport.min.y, viewport.max.y) {
                visible_pages.push(i);
                let size = pages[i] * s;
                let r = Rect::from_min_size(
                    pos2(
                        rect.left() + (content_w - size.x) / 2.0,
                        rect.top() + PAGE_GAP + tops[i],
                    ),
                    size,
                );
                painter.rect_filled(
                    r.translate(vec2(2.0, 3.0)),
                    0.0,
                    Color32::from_black_alpha(40),
                );
                painter.rect_filled(r, 0.0, Color32::WHITE);
                // Ширина картинки округляется вверх до 128 px, чтобы плавный
                // зум не заказывал новый рендер на каждом кадре.
                let want = ((size.x * ppp / 128.0).ceil() as u32 * 128).clamp(128, 6144);
                match self.views.get(&i) {
                    Some((w, tex)) => {
                        paint_texture(painter, tex, r);
                        if *w != want {
                            self.request(worker, i, Kind::Page, want);
                        }
                    }
                    None => {
                        if let Some(tex) = self.thumbs.get(&i) {
                            paint_texture(painter, tex, r); // размыто, но сразу
                        }
                        self.request(worker, i, Kind::Page, want);
                    }
                }
                // Рамки сомнительных слов и выбранного; клик выбирает слово.
                if let Some(review) = &self.review {
                    if let Some(dp) = review.doc.pages.get(i) {
                        let (kx, ky) = (
                            r.width() / dp.width.max(1.0),
                            r.height() / dp.height.max(1.0),
                        );
                        let to_screen = |b: glyph_core::Rect| {
                            Rect::from_min_size(
                                pos2(r.left() + b.x * kx, r.top() + b.y * ky),
                                vec2(b.w * kx, b.h * ky),
                            )
                            .expand(1.5)
                        };
                        let click = ui.input(|inp| {
                            inp.pointer
                                .primary_clicked()
                                .then(|| inp.pointer.interact_pos())
                                .flatten()
                        });
                        for (id, w) in review.words(i) {
                            let Some(b) = w.bbox else { continue };
                            let sr = to_screen(b);
                            if review.selected == Some(id) {
                                painter.rect_filled(
                                    sr,
                                    2.0,
                                    ui.visuals().selection.bg_fill.gamma_multiply(0.35),
                                );
                                painter.rect_stroke(
                                    sr,
                                    2.0,
                                    ui.visuals().selection.stroke,
                                    egui::StrokeKind::Outside,
                                );
                            } else if w.confidence < UNSURE {
                                painter.rect_stroke(
                                    sr,
                                    2.0,
                                    egui::Stroke::new(1.5, Color32::from_rgb(230, 140, 20)),
                                    egui::StrokeKind::Outside,
                                );
                            }
                            if click.is_some_and(|p| {
                                sr.contains(p) && ui.rect_contains_pointer(viewport_screen(ui))
                            }) {
                                clicked_word = Some(id);
                            }
                        }
                    }
                }
            }
            viewport
        });
        if let Some(id) = clicked_word {
            if let Some(review) = &mut self.review {
                review.select(id);
            }
        }

        // Текущая страница — та, что пересекает середину экрана.
        let vp = out.inner;
        let mid = (vp.min.y + vp.max.y) / 2.0;
        if let Some(i) = visible(&tops, &heights, mid, mid).next() {
            self.current = i;
        }
        // Освободить картинки страниц, далёких от экрана.
        if let (Some(&first), Some(&last)) = (visible_pages.first(), visible_pages.last()) {
            let lo = first.saturating_sub(KEEP_AROUND);
            let hi = last + KEEP_AROUND;
            self.views.retain(|&i, _| (lo..=hi).contains(&i));
            self.pending
                .retain(|&(i, kind, _)| kind == Kind::Thumb || (lo..=hi).contains(&i));
        }
    }
}

/// Видимая часть области прокрутки на экране.
fn viewport_screen(ui: &egui::Ui) -> Rect {
    ui.clip_rect()
}

fn paint_texture(p: &egui::Painter, tex: &TextureHandle, r: Rect) {
    p.image(
        tex.id(),
        r,
        Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)),
        Color32::WHITE,
    );
}

fn prefix_sums(h: &[f32]) -> Vec<f32> {
    let mut acc = 0.0;
    h.iter()
        .map(|v| {
            let top = acc;
            acc += v;
            top
        })
        .collect()
}

/// Номера элементов, попадающих в полосу `[y0, y1]` (по вертикали).
fn visible<'a>(
    tops: &'a [f32],
    heights: &'a [f32],
    y0: f32,
    y1: f32,
) -> impl Iterator<Item = usize> + 'a {
    let start = tops.partition_point(|&t| t <= y0).saturating_sub(1);
    (start..tops.len())
        .take_while(move |&i| tops[i] <= y1)
        .filter(move |&i| tops[i] + heights[i] >= y0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn visible_range() {
        let h = vec![100.0; 50];
        let tops = prefix_sums(&h);
        assert_eq!(tops[3], 300.0);
        let v: Vec<usize> = visible(&tops, &h, 250.0, 420.0).collect();
        assert_eq!(v, vec![2, 3, 4]);
        let v: Vec<usize> = visible(&tops, &h, 0.0, 50.0).collect();
        assert_eq!(v, vec![0]);
        let v: Vec<usize> = visible(&tops, &h, 4950.0, 6000.0).collect();
        assert_eq!(v, vec![49]);
        // точка ровно на стыке относится к странице, которая с неё начинается
        assert_eq!(visible(&tops, &h, 200.0, 200.0).next(), Some(2));
    }
}
