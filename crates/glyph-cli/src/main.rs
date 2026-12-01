use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use anyhow::Result;
use clap::{CommandFactory, Parser, Subcommand};
use glyph_core::{Progress, Tool};
use glyph_ocr::OcrEngine;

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
        /// Word — точная копия: каждая строка на своём месте листа
        /// (выглядит как оригинал, править менее удобно)
        #[arg(long)]
        exact: bool,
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

/// Движок распознавания. Свой движок без нейросетей ещё в работе,
/// пока сканы пропускаются, а текстовый слой PDF конвертируется.
fn engine() -> Box<dyn OcrEngine> {
    glyph_ocr::default_engine()
}

fn convert_file(
    input: &Path,
    output: Option<PathBuf>,
    exact: bool,
    engine: Box<dyn OcrEngine>,
) -> Result<()> {
    let mut convert = glyph_convert::Convert::new(engine);
    convert.exact = exact;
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
            "Не распознаны (движок распознавания ещё не готов): стр. {:?}",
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
            exact,
        } => convert_file(&input, output, exact, engine())?,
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
            if let Err(e) = convert_file(&input, None, false, engine()) {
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
