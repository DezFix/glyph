use std::io::Read;

use glyph_convert::{Convert, Report};
use glyph_core::Silent;
use lopdf::content::{Content, Operation};
use lopdf::{dictionary, Document, Object, Stream};

/// Собрать PDF: первая страница с текстом, вторая пустая (как скан без текста).
fn sample_pdf(path: &std::path::Path) {
    let mut doc = Document::with_version("1.5");
    let pages_id = doc.new_object_id();
    let font_id = doc.add_object(dictionary! {
        "Type" => "Font", "Subtype" => "Type1", "BaseFont" => "Helvetica",
    });
    let resources_id = doc.add_object(dictionary! { "Font" => dictionary! { "F1" => font_id } });
    let text = |s: &str, y: i64| {
        vec![
            Operation::new("BT", vec![]),
            Operation::new("Tf", vec!["F1".into(), 12.into()]),
            Operation::new("Td", vec![72.into(), y.into()]),
            Operation::new("Tj", vec![Object::string_literal(s)]),
            Operation::new("ET", vec![]),
        ]
    };
    let mut ops = text("Lease agreement 14/26", 760);
    ops.extend(text("The tenant pays rent monthly.", 700));
    let c1 = doc.add_object(Stream::new(
        dictionary! {},
        Content { operations: ops }.encode().unwrap(),
    ));
    let c2 = doc.add_object(Stream::new(
        dictionary! {},
        Content { operations: vec![] }.encode().unwrap(),
    ));
    let page = |c| dictionary! { "Type" => "Page", "Parent" => pages_id, "Contents" => c };
    let p1 = doc.add_object(page(c1));
    let p2 = doc.add_object(page(c2));
    doc.objects.insert(
        pages_id,
        Object::Dictionary(dictionary! {
            "Type" => "Pages", "Kids" => vec![p1.into(), p2.into()], "Count" => 2,
            "Resources" => resources_id, "MediaBox" => vec![0.into(), 0.into(), 595.into(), 842.into()],
        }),
    );
    let catalog = doc.add_object(dictionary! { "Type" => "Catalog", "Pages" => pages_id });
    doc.trailer.set("Root", catalog);
    doc.save(path).unwrap();
}

#[test]
fn text_pdf_becomes_docx_and_txt() {
    let dir = std::env::temp_dir().join(format!("glyph-test-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let pdf = dir.join("in.pdf");
    sample_pdf(&pdf);

    let conv = Convert::default();
    let report = conv
        .convert(&pdf, &dir.join("out.docx"), &mut Silent)
        .unwrap();
    assert_eq!(
        report,
        Report {
            pages: 2,
            ocr_pages: vec![],
            skipped_pages: vec![2]
        }
    );

    // В document.xml должен оказаться наш текст.
    let f = std::fs::File::open(dir.join("out.docx")).unwrap();
    let mut buf = Vec::new();
    std::io::BufReader::new(f).read_to_end(&mut buf).unwrap();
    let docx = docx_rs::read_docx(&buf).unwrap();
    let json = docx.json();
    assert!(json.contains("Lease agreement 14/26"), "нет текста в docx");
    assert!(json.contains("rent monthly"));

    conv.convert(&pdf, &dir.join("out.txt"), &mut Silent)
        .unwrap();
    let txt = std::fs::read_to_string(dir.join("out.txt")).unwrap();
    assert!(txt.contains("Lease agreement"));
}

#[test]
fn rejects_unknown_output() {
    let err = Convert::default()
        .convert("a.pdf".as_ref(), "a.xyz".as_ref(), &mut Silent)
        .unwrap_err();
    assert!(err.to_string().contains("неподдерживаемый"));
}
