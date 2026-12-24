# Development

**English** · [Русский](DEVELOPMENT.ru.md)

Modules of the project, tests and measurements.

## Modules

| Crate | What it does |
|---|---|
| `glyph-core` | Document model, the `Tool` and `Progress` traits, word checking |
| `glyph-pdf` | Text layer, scan images, page rendering with PDFium |
| `glyph-ocr` | Recognition: page preparation, splitting, letter samples, choice of words |
| `glyph-export` | Export to DOCX and TXT |
| `glyph-convert` | Combines recognition and export |
| `glyph-cli` | Command line |
| `glyph-app` | Window, egui |
| `glyph-i18n` | Interface strings, `locales/*.ftl` |
| `glyph-fonts` | Built-in Liberation fonts |
| `glyph-synth` | Test pages and measurements |

A new tool is a new crate that implements `Tool`, a command in `glyph-cli` and a tile on the start screen.

## Checks

```bash
cargo fmt --all --check
cargo clippy --all-targets -- -D warnings
cargo test --all
```

CI runs them on Windows and Linux. For the page rendering test, run `python scripts/fetch-pdfium.py` first.

## Measurements

```bash
cargo run --release -p glyph-synth --bin glyph-bench
```

The program draws pages with known text, spoils them like a scan or a photo and counts the errors.

| Flag | What it does |
|---|---|
| `--lang ru,uk` | Only these languages |
| `--quick` | Fast check |
| `--save folder` | Saves the pictures and correct text |
| `--prep` | Measures only the page preparation |
| `--seg` | Measures splitting into lines, words and letters |
| `--doc` | Pages with columns, a table and a picture |
| `--layout` | Measures the layout for Word |

## Variables

| Variable | What it sets |
|---|---|
| `GLYPH_DICT` | Path to the dictionaries |
| `GLYPH_PDFIUM` | Path to PDFium |
| `GLYPH_SHOT` | Saves a picture of the window to this file, for checking the interface |
| `GLYPH_SHOT_LANG`, `GLYPH_SHOT_PAGE`, `GLYPH_SHOT_ZOOM` | Language, page and zoom of this picture |
| `GLYPH_SHOT_RECOGNIZE=1` | Recognizes the document before the picture |

```bash
GLYPH_SHOT=out.png GLYPH_SHOT_LANG=uk glyph-app file.pdf
```

## Release

A `v*` tag starts the build in GitHub Actions. The archive for Windows gets both programs, PDFium, the README and the license.
