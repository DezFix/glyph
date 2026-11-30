use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use anyhow::Result;
use clap::{CommandFactory, Parser, Subcommand};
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

fn convert_file(input: &Path, output: Option<PathBuf>, engine: Box<dyn OcrEngine>) -> Result<()> {
    let convert = glyph_convert::Convert::new(engine);
    let output = output.unwrap_or_else(|| input.with_extension("docx"));
    let started = std::time::Instant::now();
    let report = convert.convert(input, &output, &mut Stderr)?;
    println!(
        "Сохранено: {} ({} стр., OCR: {}, {:.1} с)",
        output.display(),
        report.pages,
        report.ocr_pages.len(),
        started.elapsed().as_secs_f32()
    );
    if report.fixed_words > 0 {
        println!(
            "Исправлено слов со смешанными алфавитами и буквами в числах: {}",
            report.fixed_words
        );
    }
    if !report.skipped_pages.is_empty() {
        println!(
            "Не распознаны (нет моделей или неподдерживаемый скан): стр. {:?}",
            report.skipped_pages
        );
    }
    Ok(())
}

fn run(cli: Cli) -> Result<()> {
    match cli.cmd {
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
        } => convert_file(&input, output, load_engine(models, ort, threads))?,
    }
    Ok(())
}

/// Окно консоли создано только для нас (запуск из Проводника, а не из терминала).
#[cfg(windows)]
fn own_console() -> bool {
    #[link(name = "kernel32")]
    extern "system" {
        fn GetConsoleProcessList(list: *mut u32, count: u32) -> u32;
    }
    let mut ids = [0u32; 4];
    // SAFETY: буфер на 4 элемента, его длина передаётся вместе с указателем.
    unsafe { GetConsoleProcessList(ids.as_mut_ptr(), ids.len() as u32) == 1 }
}

#[cfg(not(windows))]
fn own_console() -> bool {
    false
}

/// Не даём окну закрыться сразу, если программу запустили из Проводника.
fn pause() {
    if own_console() {
        eprint!("\nНажмите Enter, чтобы закрыть окно...");
        let _ = std::io::stdin().read_line(&mut String::new());
    }
}

fn main() -> ExitCode {
    let args: Vec<OsString> = std::env::args_os().skip(1).collect();

    // Двойной клик по glyph.exe: показать справку и подсказку.
    if args.is_empty() {
        let _ = Cli::command().print_help();
        println!(
            "\nЧтобы сконвертировать файл, перетащите PDF или картинку на glyph.exe \
             (результат .docx появится рядом с исходником)."
        );
        pause();
        return ExitCode::SUCCESS;
    }

    // Перетаскивание файлов на glyph.exe: каждый путь — отдельная конвертация.
    if args.iter().all(|a| Path::new(a).is_file()) {
        let mut failed = false;
        for input in args.iter().map(PathBuf::from) {
            println!("{}", input.display());
            if let Err(e) = convert_file(&input, None, load_engine(None, None, 2)) {
                eprintln!("Ошибка: {e:#}");
                failed = true;
            }
        }
        pause();
        return if failed {
            ExitCode::FAILURE
        } else {
            ExitCode::SUCCESS
        };
    }

    match run(Cli::parse()) {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("Ошибка: {e:#}");
            ExitCode::FAILURE
        }
    }
}
