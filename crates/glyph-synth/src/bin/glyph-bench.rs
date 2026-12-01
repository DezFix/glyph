//! Замер распознавания на страницах с известным текстом.
//!
//! cargo run --release -p glyph-synth --bin glyph-bench -- [--lang ru] [--save папка] [--quick]

use std::path::PathBuf;

use clap::Parser;
use glyph_synth::bench;

#[derive(Parser)]
#[command(about = "Замер распознавания Glyph: доля ошибок по символам (CER) и словам (WER)")]
struct Args {
    /// Языки через запятую: ru,uk,en
    #[arg(long, default_value = "ru,uk,en", value_delimiter = ',')]
    lang: Vec<String>,
    /// Сохранить картинки страниц и правильный текст в эту папку
    #[arg(long)]
    save: Option<PathBuf>,
    /// Только первое условие (чистый скан)
    #[arg(long)]
    quick: bool,
    /// Замерить подготовку скана (бинаризация, наклон, чистка) вместо распознавания
    #[arg(long)]
    prep: bool,
    /// Замерить разрезание на строки, слова и буквы
    #[arg(long)]
    seg: bool,
    /// Замерить вёрстку: шрифт, кегль, поля, шаг строк
    #[arg(long)]
    layout: bool,
    /// Замерить сложные страницы: колонки, таблицы, картинки
    #[arg(long)]
    doc: bool,
    /// Порог границы слова (доля x-высоты) для --seg
    #[arg(long)]
    word_gap: Option<f32>,
}

fn main() -> anyhow::Result<()> {
    let args = Args::parse();
    let mut conds = bench::conditions();
    if args.quick {
        conds.truncate(1);
    }
    let langs: Vec<&str> = args.lang.iter().map(String::as_str).collect();
    if args.prep {
        return prep(&conds, &langs, args.save.as_deref());
    }
    if args.doc {
        doc(&langs);
        return Ok(());
    }
    if args.layout {
        layout(&conds, &langs);
        return Ok(());
    }
    if args.seg {
        let mut p = glyph_ocr::segment::Params::default();
        if let Some(g) = args.word_gap {
            p.word_gap = g;
        }
        seg(&conds, &langs, p);
        return Ok(());
    }
    let engine = glyph_ocr::default_engine();
    println!("движок: {}", engine.name());
    let rows = bench::run(engine.as_ref(), &conds, &langs, args.save.as_deref())?;

    println!(
        "{:<30} {:>4} {:>8} {:>8} {:>8}",
        "условие", "язык", "CER", "WER", "время"
    );
    for r in &rows {
        println!(
            "{:<30} {:>4} {:>7.1}% {:>7.1}% {:>6.0}мс{}",
            r.condition,
            r.lang,
            r.cer * 100.0,
            r.wer * 100.0,
            r.time.as_secs_f64() * 1000.0,
            r.error
                .as_deref()
                .map(|e| format!("  ({e})"))
                .unwrap_or_default()
        );
    }
    let n = rows.len().max(1) as f64;
    println!(
        "{:<30} {:>4} {:>7.1}% {:>7.1}%",
        "среднее",
        "",
        rows.iter().map(|r| r.cer).sum::<f64>() / n * 100.0,
        rows.iter().map(|r| r.wer).sum::<f64>() / n * 100.0
    );
    Ok(())
}

fn doc(langs: &[&str]) {
    let rows = bench::run_doc(langs);
    println!(
        "{:<14} {:>4} {:>7} {:>7} {:>8} {:>8} {:>7} {:>9} {:>7}",
        "страница", "язык", "CER", "WER", "колонки", "таблицы", "ячейки", "картинка", "время"
    );
    for r in &rows {
        println!(
            "{:<14} {:>4} {:>6.1}% {:>6.1}% {:>4}/{:<3} {:>4}/{:<3} {:>6.0}% {:>8.2} {:>5.0}мс",
            r.page,
            r.lang,
            r.cer * 100.0,
            r.wer * 100.0,
            r.columns_found,
            r.columns_true,
            r.tables_found,
            r.tables_true,
            r.cells_ok * 100.0,
            r.picture_iou,
            r.time.as_secs_f64() * 1000.0
        );
    }
}

fn layout(conds: &[bench::Condition], langs: &[&str]) {
    let rows = bench::run_layout(conds, langs);
    println!(
        "{:<30} {:>4} {:>6} {:>11} {:>11} {:>11} {:>11} {:>6} {:>9}",
        "условие", "язык", "шрифт", "кегль пт", "поле мм", "база мм", "шаг пт", "влево", "переносы"
    );
    for r in &rows {
        println!(
            "{:<30} {:>4} {:>5.0}% {:>5.1}/{:<5.1} {:>5.1}/{:<5.1} {:>5.1}/{:<5.1} {:>5.1}/{:<5.1} {:>5.0}% {:>8.0}%",
            r.condition,
            r.lang,
            r.font_ok * 100.0,
            r.size_true,
            r.size_found,
            r.left_true,
            r.left_found,
            r.base_true,
            r.base_found,
            r.pitch_true,
            r.pitch_found,
            r.left_aligned * 100.0,
            r.breaks_ok * 100.0
        );
    }
}

fn prep(
    conds: &[bench::Condition],
    langs: &[&str],
    save: Option<&std::path::Path>,
) -> anyhow::Result<()> {
    let rows = bench::run_prep(conds, langs, save)?;
    println!(
        "{:<30} {:>4} {:>7} {:>7} {:>13} {:>6} {:>6} {:>7}",
        "условие", "язык", "F", "F Оцу", "наклон/найден", "шум", "сор", "время"
    );
    for r in &rows {
        println!(
            "{:<30} {:>4} {:>6.1}% {:>6.1}% {:>6.2}/{:<6.2} {:>6.1} {:>6} {:>5.0}мс",
            r.condition,
            r.lang,
            r.f * 100.0,
            r.f_otsu * 100.0,
            r.skew_true,
            r.skew_found,
            r.noise,
            r.specks,
            r.time.as_secs_f64() * 1000.0
        );
    }
    let n = rows.len().max(1) as f64;
    println!(
        "{:<30} {:>4} {:>6.1}% {:>6.1}%",
        "среднее",
        "",
        rows.iter().map(|r| r.f).sum::<f64>() / n * 100.0,
        rows.iter().map(|r| r.f_otsu).sum::<f64>() / n * 100.0
    );
    Ok(())
}

fn seg(conds: &[bench::Condition], langs: &[&str], p: glyph_ocr::segment::Params) {
    let rows = bench::run_seg(conds, langs, p);
    let pct = |a: usize, b: usize| a as f64 / b.max(1) as f64 * 100.0;
    println!(
        "{:<30} {:>4} {:>7} {:>8} {:>9} {:>7} {:>7} {:>7} {:>10} {:>7}",
        "условие",
        "язык",
        "буквы",
        "слиплись",
        "из них ✂",
        "развал",
        "слова",
        "строки",
        "строк/надо",
        "время"
    );
    for r in &rows {
        println!(
            "{:<30} {:>4} {:>6.1}% {:>7.1}% {:>8.1}% {:>6.1}% {:>6.1}% {:>6.1}% {:>5}/{:<4} {:>5.0}мс",
            r.condition,
            r.lang,
            pct(r.chars_ok, r.chars),
            pct(r.merged, r.chars),
            pct(r.merged_cuttable, r.merged),
            pct(r.split, r.chars),
            pct(r.words_ok, r.words),
            pct(r.lines_ok, r.lines),
            r.lines_found,
            r.lines,
            r.time.as_secs_f64() * 1000.0
        );
    }
    let sum = |f: fn(&bench::SegRow) -> usize| rows.iter().map(f).sum::<usize>();
    println!(
        "{:<30} {:>4} {:>6.1}% {:>7.1}% {:>8.1}% {:>6.1}% {:>6.1}% {:>6.1}%",
        "всего",
        "",
        pct(sum(|r| r.chars_ok), sum(|r| r.chars)),
        pct(sum(|r| r.merged), sum(|r| r.chars)),
        pct(sum(|r| r.merged_cuttable), sum(|r| r.merged)),
        pct(sum(|r| r.split), sum(|r| r.chars)),
        pct(sum(|r| r.words_ok), sum(|r| r.words)),
        pct(sum(|r| r.lines_ok), sum(|r| r.lines))
    );
}
