# Glyph

Офлайн-инструменты для PDF с открытым кодом. Первый модуль — распознавание и конвертация PDF в Word (.docx).

> Статус: ранний MVP. Работает: PDF с текстовым слоем и сканы (JPEG/PNG/TIFF и PDF с JPEG- или Flate-картинками) → DOCX/TXT. OCR на PP-OCR через ONNX Runtime, только CPU.

## Использование

```
glyph convert договор.pdf                 # → договор.docx рядом
glyph convert договор.pdf -o текст.txt    # только текст
glyph tools                               # список модулей
```

## OCR-модели

Программа ищет рядом с `glyph.exe`:

```
glyph.exe
onnxruntime.dll
models/
  det.onnx        поиск строк (PP-OCR det)
  rec.onnx        распознавание (PP-OCR rec)
  rec_dict.txt    словарь символов (не нужен, если он зашит в модель)
```

Пути можно задать флагами `--models` и `--ort` или переменными `GLYPH_MODELS` и `GLYPH_ORT`.

`python scripts/fetch-runtime.py` скачивает из PyPI ONNX Runtime и модели PP-OCRv3 (латиница + китайский). **Для русского** нужна кириллическая модель распознавания PaddleOCR (`eslav_PP-OCRv5_mobile_rec` или `cyrillic_PP-OCRv3_rec`), сконвертированная в ONNX (`paddle2onnx`), и её словарь. Положите их как `models/rec.onnx` и `models/rec_dict.txt`; `det.onnx` подходит для любого языка.

Ограничения: CCITT- и JBIG2-сканы внутри PDF пока не читаются (нужен рендер PDFium), поворот страниц не определяется, одна колонка текста.

## Устройство

Cargo workspace, каждый модуль — отдельный крейт:

| Крейт | Назначение |
| --- | --- |
| `glyph-core` | Модель документа, трейты `Tool` и `Progress` |
| `glyph-pdf` | Общий PDF-слой: чтение текста, позже рендер (PDFium) и запись |
| `glyph-ocr` | Трейт `OcrEngine`; реализация PP-OCR на ONNX Runtime — следующий шаг |
| `glyph-export` | Экспорт в DOCX (`docx-rs`) и TXT |
| `glyph-convert` | Модуль «OCR и конвертер»: собирает всё вместе |
| `glyph-cli` | Консольная утилита `glyph` |

Новый модуль пакета (страницы, сжатие, аннотации) = новый крейт с реализацией `Tool` + подкоманда в CLI + экран в будущем Tauri-приложении.

## Сборка

```
cargo test
cargo build --release -p glyph-cli
```

Релизы для Windows собирает GitHub Actions по тегу `v*`.

## Лицензия

Apache-2.0.
