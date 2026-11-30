//! Прогон движка распознавания по набору условий.

use std::path::Path;
use std::time::{Duration, Instant};

use glyph_fonts::{Face, Family};
use glyph_ocr::OcrEngine;

use crate::{cer, degrade, render, wer, Degrade, PageSpec};

/// Условие замера: как напечатано и как испорчено.
#[derive(Debug, Clone)]
pub struct Condition {
    pub name: &'static str,
    pub spec: PageSpec,
    pub degrade: Degrade,
}

fn spec(family: Family, size_pt: f32, dpi: f32) -> PageSpec {
    PageSpec {
        face: Face::new(family, false, false),
        size_pt,
        dpi,
        ..PageSpec::default()
    }
}

/// Стандартный набор: от чистого скана до снимка телефоном.
pub fn conditions() -> Vec<Condition> {
    let d = Degrade::default;
    vec![
        Condition {
            name: "чистый, Serif 12, 300 dpi",
            spec: spec(Family::Serif, 12.0, 300.0),
            degrade: d(),
        },
        Condition {
            name: "чистый, Sans 11, 300 dpi",
            spec: spec(Family::Sans, 11.0, 300.0),
            degrade: d(),
        },
        Condition {
            name: "мелкий, Serif 9, 300 dpi",
            spec: spec(Family::Serif, 9.0, 300.0),
            degrade: d(),
        },
        Condition {
            name: "200 dpi, Serif 12",
            spec: spec(Family::Serif, 12.0, 200.0),
            degrade: d(),
        },
        Condition {
            name: "наклон 1.5°",
            spec: spec(Family::Serif, 12.0, 300.0),
            degrade: Degrade {
                skew_deg: 1.5,
                ..d()
            },
        },
        Condition {
            name: "размытие",
            spec: spec(Family::Serif, 12.0, 300.0),
            degrade: Degrade { blur: 1.3, ..d() },
        },
        Condition {
            name: "шум и точки",
            spec: spec(Family::Sans, 11.0, 300.0),
            degrade: Degrade {
                noise: 25.0,
                speckle: 0.002,
                seed: 1,
                ..d()
            },
        },
        Condition {
            name: "бледная печать",
            spec: spec(Family::Serif, 11.0, 300.0),
            degrade: Degrade {
                contrast: 0.3,
                noise: 5.0,
                seed: 3,
                ..d()
            },
        },
        Condition {
            name: "ч/б скан (порог)",
            spec: spec(Family::Serif, 11.0, 300.0),
            degrade: Degrade {
                blur: 0.8,
                threshold: Some(150),
                ..d()
            },
        },
        Condition {
            name: "как фото: тень, шум, наклон",
            spec: spec(Family::Sans, 11.0, 200.0),
            degrade: Degrade {
                skew_deg: 0.7,
                blur: 1.0,
                shadow: 0.35,
                noise: 12.0,
                seed: 2,
                ..d()
            },
        },
    ]
}

#[derive(Debug, Clone)]
pub struct Row {
    pub condition: &'static str,
    pub lang: &'static str,
    pub cer: f64,
    pub wer: f64,
    pub time: Duration,
    /// Ошибка движка, если он не смог распознать страницу.
    pub error: Option<String>,
}

/// Прогнать движок. `save` — папка для картинок и правильного текста.
pub fn run(
    engine: &dyn OcrEngine,
    conditions: &[Condition],
    langs: &[&str],
    save: Option<&Path>,
) -> std::io::Result<Vec<Row>> {
    let mut rows = Vec::new();
    for (ci, c) in conditions.iter().enumerate() {
        for (lang, text) in crate::corpus::ALL {
            if !langs.contains(&lang) {
                continue;
            }
            let page = render(text, &c.spec);
            let img = degrade(&page.image, &c.degrade);
            let truth = page.text();
            if let Some(dir) = save {
                std::fs::create_dir_all(dir)?;
                let stem = format!("{ci:02}-{lang}");
                img.save_png(&dir.join(format!("{stem}.png")))?;
                std::fs::write(dir.join(format!("{stem}.txt")), &truth)?;
            }
            let started = Instant::now();
            let result = engine.recognize(&img.to_image());
            let time = started.elapsed();
            let (got, error) = match result {
                Ok(blocks) => (
                    blocks
                        .iter()
                        .map(glyph_core::Block::text)
                        .collect::<Vec<_>>()
                        .join("\n"),
                    None,
                ),
                Err(e) => (String::new(), Some(e.to_string())),
            };
            rows.push(Row {
                condition: c.name,
                lang,
                cer: cer(&truth, &got),
                wer: wer(&truth, &got),
                time,
                error,
            });
        }
    }
    Ok(rows)
}

/// Замер подготовки скана на одной странице.
#[derive(Debug, Clone)]
pub struct PrepRow {
    pub condition: &'static str,
    pub lang: &'static str,
    /// F-мера маски чернил после подготовки против чистой страницы.
    pub f: f64,
    /// То же для простого порога Оцу без подготовки (для сравнения).
    pub f_otsu: f64,
    pub skew_true: f32,
    pub skew_found: f32,
    pub noise: f32,
    pub specks: usize,
    pub time: Duration,
}

/// Прогнать подготовку скана: бинаризацию, наклон, чистку.
pub fn run_prep(
    conditions: &[Condition],
    langs: &[&str],
    save: Option<&Path>,
) -> std::io::Result<Vec<PrepRow>> {
    use glyph_ocr::binarize::otsu;
    use glyph_ocr::prep::{f_measure, prepare};
    use glyph_ocr::raster::Bitmap;

    let mut rows = Vec::new();
    for (ci, c) in conditions.iter().enumerate() {
        for (lang, text) in crate::corpus::ALL {
            if !langs.contains(&lang) {
                continue;
            }
            let page = render(text, &c.spec);
            let truth = Bitmap::threshold(&page.image, 128);
            let img = degrade(&page.image, &c.degrade);
            let started = Instant::now();
            let p = prepare(&img.to_image());
            let time = started.elapsed();
            if let Some(dir) = save {
                std::fs::create_dir_all(dir)?;
                p.ink
                    .to_gray()
                    .save_png(&dir.join(format!("{ci:02}-{lang}-ink.png")))?;
            }
            rows.push(PrepRow {
                condition: c.name,
                lang,
                f: f_measure(&p.ink, &truth),
                f_otsu: f_measure(&Bitmap::threshold(&img, otsu(&img)), &truth),
                skew_true: c.degrade.skew_deg,
                skew_found: p.skew,
                noise: p.noise,
                specks: p.specks,
                time,
            });
        }
    }
    Ok(rows)
}

#[cfg(test)]
mod tests {
    use super::*;
    use glyph_core::{Block, Source};
    use glyph_ocr::Line;

    /// «Движок», который подглядывает в правильный ответ: проверка стенда.
    struct Oracle(String);
    impl OcrEngine for Oracle {
        fn name(&self) -> &'static str {
            "oracle"
        }
        fn lines(&self, _: &glyph_core::Image) -> glyph_core::Result<Vec<Line>> {
            Ok(vec![])
        }
        fn recognize(&self, _: &glyph_core::Image) -> glyph_core::Result<Vec<Block>> {
            Ok(vec![Block::paragraph(&self.0, Source::Ocr)])
        }
    }

    #[test]
    fn perfect_engine_scores_zero_and_stub_scores_one() {
        let c = &conditions()[..1];
        let truth = render(crate::corpus::EN, &c[0].spec).text();
        let rows = run(&Oracle(truth), c, &["en"], None).unwrap();
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].cer, 0.0);
        let rows = run(&glyph_ocr::NotInstalled, c, &["en"], None).unwrap();
        assert_eq!(rows[0].cer, 1.0);
        assert!(rows[0].error.is_some());
    }

    #[test]
    fn prep_on_clean_page_matches_truth() {
        let c = &conditions()[..1];
        let rows = run_prep(c, &["uk"], None).unwrap();
        assert!(rows[0].f > 0.9, "{:?}", rows[0]);
        assert_eq!(rows[0].skew_found, 0.0);
    }

    #[test]
    fn corpus_fits_on_one_page_in_every_condition() {
        for c in conditions() {
            for (lang, text) in crate::corpus::ALL {
                let p = render(text, &c.spec);
                assert!(p.overflow.is_empty(), "{} / {lang} не влез", c.name);
            }
        }
    }
}
