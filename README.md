<div align="center">

# Glyph

**Turns scans, photos and PDFs into Word without the internet**

[![License](https://img.shields.io/badge/license-GPL--3.0-blue)](LICENSE)
![Platform](https://img.shields.io/badge/platform-Windows-blue)
![Status](https://img.shields.io/badge/status-early%20version-orange)

**English** · [Русский](README.ru.md)

[Website](https://dezfix.github.io/glyph/) · [Development](docs/DEVELOPMENT.md) · [Report a bug](https://github.com/DezFix/glyph/issues)

</div>

Glyph recognizes text in scans and phone photos and saves it to Word with the layout of the original. It also converts PDFs that already have text. Everything happens on your computer, documents are not sent anywhere.

> This is an early version. There are no ready builds yet, the program has to be [built from source](#install).

## Features

- **Three languages.** Russian, Ukrainian and English, together in one document too.
- **Layout is kept.** Page size, fonts, bold and italic, paragraphs, columns, tables and pictures.
- **Exact copy.** A separate mode puts every line in its original place.
- **Photos from a phone.** The program finds the sheet, straightens the perspective and enlarges small text.
- **Doubtful words are visible.** They are underlined in the text and outlined on the scan, and you can correct them at once.
- **Window and command line.** Both can convert to `.docx` and `.txt`.
- **No neural networks.** Glyph has its own recognition engine: it compares letters with samples and checks words with dictionaries.

## Install

You need [Rust](https://rustup.rs/) and Python 3.

```bash
git clone https://github.com/DezFix/glyph.git
cd glyph
cargo build --release -p glyph-cli -p glyph-app
python scripts/fetch-pdfium.py
```

Put these files in one folder:

| File | Where to get it | What it is for |
|---|---|---|
| `glyph-app.exe` | `target/release` | The program with a window |
| `glyph.exe` | `target/release` | The command line |
| `pdfium.dll` | `dist` | Shows PDFs and some scans |
| `dict` | `assets/dict` | Dictionaries. Without them recognition works worse |

## Quick start

1. Open `glyph-app.exe` and drop a PDF or picture into the window.
2. Press **Recognize**.
3. Check the underlined words. Click one to see it on the scan.
4. Press **Save as** and choose Word or text.

The same from the command line:

```bash
glyph convert contract.pdf                # contract.docx next to it
glyph convert contract.pdf -o text.txt    # text only
glyph convert scan.jpg --exact            # exact copy of the page
```

You can also drop files onto `glyph.exe`: the `.docx` appears next to them.

## Limitations

- **Printed text only.** The engine compares letters with samples of printed fonts.
- **An exact copy is harder to edit.** Each line is in its own frame. For editing, choose the usual mode.
- **Other PDF tools are not ready.** Searchable PDF, page editing and compression are marked "later" in the window.

## Documentation

| Document | What it covers |
|---|---|
| [Recognition](docs/RECOGNITION.md) | How the engine reads text and builds the Word file |
| [Development](docs/DEVELOPMENT.md) | Modules, tests, measurements, variables |

## Build

The commands are in the [Install](#install) section. Tests are started with `cargo test --all`.

## Support

Glyph is free. If you find it useful, you can support it on [Ko-fi](https://ko-fi.com/dezfix).

## License

[GPL-3.0](LICENSE). Liberation fonts: [SIL OFL 1.1](assets/fonts/LICENSE-Liberation.txt). Dictionaries have their own licenses: [Russian](assets/dict/README_ru_RU.txt) BSD, [Ukrainian](assets/dict/README_uk_UA.txt) MPL 1.1, [English](assets/dict/README_en_US.txt) SCOWL.
