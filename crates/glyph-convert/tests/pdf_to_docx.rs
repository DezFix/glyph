use std::io::Read;

use glyph_convert::Convert;
use glyph_core::{Error, Progress, Silent};
use glyph_ocr::{Image, Line, OcrEngine};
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
    // Пустая вторая страница распознаётся, если есть PDFium (рендер),
    // иначе пропускается; текста на ней нет в любом случае.
    assert_eq!(report.pages, 2);
    assert_eq!(report.fixed_words, 0);
    let mut second: Vec<usize> = report
        .ocr_pages
        .iter()
        .chain(&report.skipped_pages)
        .copied()
        .collect();
    second.sort_unstable();
    assert_eq!(second, vec![2], "{report:?}");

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

/// Движок-заглушка: на любой странице «видит» одну строку со смешанными
/// алфавитами в пикселях (100, 200)–(500, 240).
struct Fake;
impl OcrEngine for Fake {
    fn name(&self) -> &'static str {
        "fake"
    }
    fn lines(&self, _: &Image) -> glyph_core::Result<Vec<Line>> {
        Ok(vec![Line {
            text: "директор Петренкo И. В.".into(),
            confidence: 0.97,
            x: 100.0,
            y: 200.0,
            w: 400.0,
            h: 40.0,
            ..Default::default()
        }])
    }
}

/// PDF из одной страницы A4 со сканом 119×168 (серый, без сжатия):
/// 1 пиксель скана = 5 пунктов страницы.
fn scan_pdf(path: &std::path::Path) {
    let mut doc = Document::with_version("1.5");
    let pages_id = doc.new_object_id();
    let img = doc.add_object(Stream::new(
        dictionary! {
            "Type" => "XObject", "Subtype" => "Image", "Width" => 119, "Height" => 168,
            "ColorSpace" => "DeviceGray", "BitsPerComponent" => 8,
        },
        vec![255u8; 119 * 168],
    ));
    let ops = vec![
        Operation::new("q", vec![]),
        Operation::new(
            "cm",
            vec![
                595.into(),
                0.into(),
                0.into(),
                842.into(),
                0.into(),
                0.into(),
            ],
        ),
        Operation::new("Do", vec!["Im1".into()]),
        Operation::new("Q", vec![]),
    ];
    let content = doc.add_object(Stream::new(
        dictionary! {},
        Content { operations: ops }.encode().unwrap(),
    ));
    let page = doc.add_object(dictionary! {
        "Type" => "Page", "Parent" => pages_id, "Contents" => content,
        "Resources" => dictionary! { "XObject" => dictionary! { "Im1" => img } },
    });
    doc.objects.insert(
        pages_id,
        Object::Dictionary(dictionary! {
            "Type" => "Pages", "Kids" => vec![page.into()], "Count" => 1,
            "MediaBox" => vec![0.into(), 0.into(), 595.into(), 840.into()],
        }),
    );
    let catalog = doc.add_object(dictionary! { "Type" => "Catalog", "Pages" => pages_id });
    doc.trailer.set("Root", catalog);
    doc.save(path).unwrap();
}

fn temp(name: &str) -> std::path::PathBuf {
    let dir = std::env::temp_dir().join(format!("glyph-test-{}-{name}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    dir.join("scan.pdf")
}

#[test]
fn scan_gets_word_boxes_in_points_and_autofix() {
    let pdf = temp("scan");
    scan_pdf(&pdf);
    let mut conv = Convert::new(Box::new(Fake));
    conv.keep_images = true;
    let (doc, report) = conv.recognize(&pdf, &mut Silent).unwrap();
    assert_eq!(report.ocr_pages, vec![1]);
    assert_eq!(report.fixed_words, 1);

    let page = &doc.pages[0];
    assert_eq!(
        page.image.as_ref().map(|i| (i.width, i.height)),
        Some((119, 168))
    );
    let words = &page.blocks[0].words;
    assert_eq!(words[1].text, "Петренко"); // латинская «o» заменена
                                           // 100 px × 5 = 500 пт; все слова внутри строки 500..2500 пт
    let r = words[0].bbox.unwrap();
    assert_eq!((r.x, r.y, r.h), (500.0, 1000.0, 200.0));
    for w in words {
        let b = w.bbox.unwrap();
        assert!(b.x >= 500.0 && b.x + b.w <= 2500.01, "{w:?}");
    }

    // Без autofix слово остаётся как распознано, картинки не хранятся.
    let mut conv = Convert::new(Box::new(Fake));
    conv.autofix = false;
    let (doc, report) = conv.recognize(&pdf, &mut Silent).unwrap();
    assert_eq!(report.fixed_words, 0);
    assert_eq!(doc.pages[0].blocks[0].words[1].text, "Петренкo");
    assert!(doc.pages[0].image.is_none());
}

#[test]
fn cancel_stops_before_ocr() {
    struct Stop;
    impl Progress for Stop {
        fn step(&mut self, _: usize, _: usize, _: &str) {}
        fn cancelled(&self) -> bool {
            true
        }
    }
    let pdf = temp("cancel");
    scan_pdf(&pdf);
    let err = Convert::new(Box::new(Fake))
        .recognize(&pdf, &mut Stop)
        .unwrap_err();
    assert!(matches!(err, Error::Cancelled));
}
