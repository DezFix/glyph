use std::path::PathBuf;

use anyhow::Result;
use clap::{Parser, Subcommand};
use glyph_core::{Progress, Tool};

#[derive(Parser)]
#[command(name = "glyph", version, about = "Glyph: офлайн-инструменты для PDF")]
struct Cli {
    #[command(subcommand)]
    cmd: Cmd,
}

#[derive(Subcommand)]
enum Cmd {
    /// Конвертировать PDF в Word (.docx) или текст (.txt)
    Convert {
        input: PathBuf,
        /// Куда сохранить; по умолчанию рядом с исходником, .docx
        #[arg(short, long)]
        output: Option<PathBuf>,
    },
    /// Показать доступные модули
    Tools,
}

struct Stderr;
impl Progress for Stderr {
    fn step(&mut self, done: usize, total: usize, message: &str) {
        eprint!("\r[{done}/{total}] {message}      ");
        if done == total {
            eprintln!();
        }
    }
}

fn main() -> Result<()> {
    let convert = glyph_convert::Convert::default();
    let tools: [&dyn Tool; 1] = [&convert];

    match Cli::parse().cmd {
        Cmd::Tools => {
            for t in tools {
                println!("{:<10} {}  ({})", t.id(), t.title(), t.accepts().join(", "));
            }
        }
        Cmd::Convert { input, output } => {
            let output = output.unwrap_or_else(|| input.with_extension("docx"));
            let report = convert.convert(&input, &output, &mut Stderr)?;
            println!("Сохранено: {} ({} стр.)", output.display(), report.pages);
            if !report.scanned_pages.is_empty() {
                println!(
                    "Без текстового слоя (нужен OCR, появится в следующей версии): стр. {:?}",
                    report.scanned_pages
                );
            }
        }
    }
    Ok(())
}
