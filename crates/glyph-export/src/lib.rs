//! Экспортёры читают только [`Document`] и ничего не знают про OCR.

use std::fs::File;
use std::path::Path;

use docx_rs::{BreakType, Docx, Paragraph, Run, Table, TableCell, TableRow};
use glyph_core::{BlockKind, Document, Error, Result};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Format {
    Docx,
    Txt,
}

impl Format {
    pub fn from_path(path: &Path) -> Option<Self> {
        match path.extension()?.to_str()?.to_ascii_lowercase().as_str() {
            "docx" => Some(Self::Docx),
            "txt" => Some(Self::Txt),
            _ => None,
        }
    }
}

pub fn export(doc: &Document, path: &Path, format: Format) -> Result<()> {
    let werr = |msg: String| Error::Write {
        path: path.to_owned(),
        msg,
    };
    match format {
        Format::Txt => std::fs::write(path, doc.plain_text()).map_err(|e| werr(e.to_string())),
        Format::Docx => {
            let file = File::create(path).map_err(|e| werr(e.to_string()))?;
            to_docx(doc)
                .build()
                .pack(file)
                .map_err(|e| werr(e.to_string()))
        }
    }
}

/// Потоковая вёрстка: абзацы, заголовки и таблицы, разрыв страницы между страницами.
pub fn to_docx(doc: &Document) -> Docx {
    let mut d = Docx::new();
    for (i, page) in doc.pages.iter().enumerate() {
        if i > 0 {
            d = d.add_paragraph(Paragraph::new().add_run(Run::new().add_break(BreakType::Page)));
        }
        for block in &page.blocks {
            d = match &block.kind {
                BlockKind::Title => d.add_paragraph(
                    Paragraph::new()
                        .align(docx_rs::AlignmentType::Center)
                        .add_run(Run::new().add_text(block.text()).bold().size(32)),
                ),
                BlockKind::Heading => d.add_paragraph(
                    Paragraph::new().add_run(Run::new().add_text(block.text()).bold().size(26)),
                ),
                BlockKind::Paragraph => {
                    d.add_paragraph(Paragraph::new().add_run(Run::new().add_text(block.text())))
                }
                BlockKind::Table { rows } => d.add_table(Table::new(
                    rows.iter()
                        .map(|r| {
                            TableRow::new(
                                r.iter()
                                    .map(|c| {
                                        TableCell::new().add_paragraph(
                                            Paragraph::new().add_run(Run::new().add_text(c)),
                                        )
                                    })
                                    .collect(),
                            )
                        })
                        .collect(),
                )),
                // Картинки появятся вместе с рендером страниц (PDFium).
                BlockKind::Image => d,
            };
        }
    }
    d
}
