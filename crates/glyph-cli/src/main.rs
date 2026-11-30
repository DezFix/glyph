use std::path::{Path, PathBuf};

use anyhow::Result;
use clap::{Parser, Subcommand};
use glyph_core::{Progress, Tool};
use glyph_ocr::{OcrEngine, PpOcr, PpOcrConfig};

#[derive(Parser)]
#[command(name = "glyph", version, about = "Glyph: офлайн-инструменты для PDF")]
struct Cli {
    #[command(subcommand)]
    cmd: Cmd,
}

#[derive(Subcommand)]
enum Cmd {
    /// Конвертировать PDF или картинку в Word (.docx) или текст (.txt)
    Convert {
        input: PathBuf,
        /// Куда сохранить; по умолчанию рядом с исходником, .docx
        #[arg(short, long)]
        output: Option<PathBuf>,
        /// Папка OCR-моделей (det.onnx, rec.onnx); по умолчанию models рядом с программой
        #[arg(long, env = "GLYPH_MODELS")]
        models: Option<PathBuf>,
        /// Библиотека ONNX Runtime; по умолчанию onnxruntime рядом с программой
        #[arg(long, env = "GLYPH_ORT")]
        ort: Option<PathBuf>,
        /// Потоков процессора для OCR
        #[arg(long, default_value_t = 2)]
        threads: usize,
    },
    /// Показать доступные модули
    Tools,
}

struct Stderr;
impl Progress for Stderr {
    fn step(&mut self, done: usize, total: usize, message: &str) {
        eprint!("\r[{done}/{total}] {message}              ");
        if done == total {
            eprintln!();
        }
    }
}

fn exe_dir() -> PathBuf {
    std::env::current_exe()
        .ok()
        .and_then(|p| p.parent().map(Path::to_owned))
        .unwrap_or_default()
}

fn load_engine(
    models: Option<PathBuf>,
    ort: Option<PathBuf>,
    threads: usize,
) -> Box<dyn OcrEngine> {
    let models = models.unwrap_or_else(|| exe_dir().join("models"));
    if !models.join("det.onnx").exists() {
        return Box::new(glyph_ocr::NotInstalled);
    }
    let lib = if cfg!(windows) {
        "onnxruntime.dll"
    } else {
        "libonnxruntime.so"
    };
    let ort = ort.or_else(|| Some(exe_dir().join(lib)).filter(|p| p.exists()));
    let cfg = PpOcrConfig {
        threads,
        ..Default::default()
    };
    match PpOcr::load(&models, ort.as_deref(), cfg) {
        Ok(e) => Box::new(e),
        Err(e) => {
            eprintln!("OCR недоступен: {e}");
            Box::new(glyph_ocr::NotInstalled)
        }
    }
}

fn main() -> Result<()> {
    match Cli::parse().cmd {
        Cmd::Tools => {
            let convert = glyph_convert::Convert::default();
            let tools: [&dyn Tool; 1] = [&convert];
            for t in tools {
                println!("{:<10} {}  ({})", t.id(), t.title(), t.accepts().join(", "));
            }
        }
        Cmd::Convert {
            input,
            output,
            models,
            ort,
            threads,
        } => {
            let convert = glyph_convert::Convert {
                engine: load_engine(models, ort, threads),
            };
            let output = output.unwrap_or_else(|| input.with_extension("docx"));
            let started = std::time::Instant::now();
            let report = convert.convert(&input, &output, &mut Stderr)?;
            println!(
                "Сохранено: {} ({} стр., OCR: {}, {:.1} с)",
                output.display(),
                report.pages,
                report.ocr_pages.len(),
                started.elapsed().as_secs_f32()
            );
            if !report.skipped_pages.is_empty() {
                println!(
                    "Не распознаны (нет моделей или неподдерживаемый скан): стр. {:?}",
                    report.skipped_pages
                );
            }
        }
    }
    Ok(())
}
