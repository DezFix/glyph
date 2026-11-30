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
}

fn main() -> anyhow::Result<()> {
    let args = Args::parse();
    let mut conds = bench::conditions();
    if args.quick {
        conds.truncate(1);
    }
    let langs: Vec<&str> = args.lang.iter().map(String::as_str).collect();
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
