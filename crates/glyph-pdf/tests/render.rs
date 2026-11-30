//! Рендер через PDFium. Если библиотеки нет (её кладёт
//! `scripts/fetch-runtime.py --only-pdfium`), тест пропускается.

use glyph_pdf::render;
use lopdf::content::{Content, Operation};
use lopdf::{dictionary, Document, Object, Stream};

fn text_pdf(path: &std::path::Path, pages: usize) {
    let mut doc = Document::with_version("1.5");
    let pages_id = doc.new_object_id();
    let font = doc.add_object(dictionary! {
        "Type" => "Font", "Subtype" => "Type1", "BaseFont" => "Helvetica",
    });
    let mut kids = Vec::new();
    for n in 1..=pages {
        let ops = vec![
            Operation::new("BT", vec![]),
            Operation::new("Tf", vec!["F1".into(), 36.into()]),
            Operation::new("Td", vec![72.into(), 700.into()]),
            Operation::new(
                "Tj",
                vec![Object::string_literal(format!("Page {n} lease"))],
            ),
            Operation::new("ET", vec![]),
        ];
        let c = doc.add_object(Stream::new(
            dictionary! {},
            Content { operations: ops }.encode().unwrap(),
        ));
        kids.push(
            doc.add_object(dictionary! {
                "Type" => "Page", "Parent" => pages_id, "Contents" => c,
                "Resources" => dictionary! { "Font" => dictionary! { "F1" => font } },
            })
            .into(),
        );
    }
    doc.objects.insert(
        pages_id,
        Object::Dictionary(dictionary! {
            "Type" => "Pages", "Count" => pages as i64, "Kids" => kids,
            "MediaBox" => vec![0.into(), 0.into(), 612.into(), 792.into()],
        }),
    );
    let catalog = doc.add_object(dictionary! { "Type" => "Catalog", "Pages" => pages_id });
    doc.trailer.set("Root", catalog);
    doc.save(path).unwrap();
}

#[test]
fn renders_pages_and_reads_text() {
    if let Err(e) = render::pdfium() {
        eprintln!("PDFium нет, тест пропущен: {e}");
        return;
    }
    let dir = std::env::temp_dir().join(format!("glyph-render-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("letter.pdf");
    text_pdf(&path, 3);

    let doc = render::PdfiumDoc::open(&path).unwrap();
    assert_eq!(doc.page_count(), 3);
    assert_eq!(doc.page_sizes()[1], (612.0, 792.0));

    let img = doc.render(1, 306).unwrap();
    assert_eq!(img.width(), 306);
    assert_eq!(img.height(), 396);
    let dark = img.pixels().filter(|p| p[0] < 128).count();
    assert!(
        dark > 50,
        "на странице должен быть текст, тёмных пикселей: {dark}"
    );

    let text = doc.text(2).unwrap();
    assert!(text.contains("Page 3 lease"), "{text:?}");
    assert!(!text.contains('\u{a0}'));

    let scan = render::render_for_ocr(&path, 1, 150.0).unwrap().unwrap();
    assert_eq!(scan.width(), 1275); // 612 пт / 72 × 150
    assert!(render::render_for_ocr(&path, 4, 150.0).unwrap().is_none());
}
