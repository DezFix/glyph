# Glyph

Офлайн-инструменты для PDF с открытым кодом. Первый модуль — распознавание и конвертация PDF в Word (.docx).

> Статус: ранний MVP. Сейчас работает PDF с текстовым слоем → DOCX/TXT. Сканы (OCR на PP-OCR) — следующий шаг.

## Использование

```
glyph convert договор.pdf                 # → договор.docx рядом
glyph convert договор.pdf -o текст.txt    # только текст
glyph tools                               # список модулей
```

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
