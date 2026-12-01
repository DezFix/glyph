menu-file = Файл
menu-open = Открыть…
menu-recent = Недавние
menu-recent-empty = Пока пусто
menu-close = Закрыть документ
menu-quit = Выход
menu-view = Вид
menu-zoom-in = Увеличить
menu-zoom-out = Уменьшить
menu-fit-width = По ширине страницы
menu-settings = Настройки
menu-language = Язык интерфейса
menu-help = Справка
menu-about = О программе

tb-open = Открыть
tb-recognize = Распознать
tb-save = Сохранить как
tb-soon = Появится в следующей версии

start-title = Что сделать?
task-word = Распознать в Word
task-word-desc = PDF, скан или фото → редактируемый DOCX
task-searchable = PDF с поиском
task-searchable-desc = Добавить текстовый слой в скан, вид не меняется
task-text = Извлечь текст
task-text-desc = Быстро в TXT или буфер обмена
task-edit = Редактировать PDF
task-edit-desc = Текст, картинки, аннотации
task-pages = Страницы
task-pages-desc = Объединить, разделить, повернуть
task-compress = Сжать PDF
task-compress-desc = Уменьшить размер для почты
later = позже
drop-title = Перетащите файл сюда
drop-formats = PDF, JPEG, PNG, TIFF
recent = Недавние
recent-empty = Здесь появятся открытые файлы.
pages-count = { $count ->
    [one] { $count } страница
    [few] { $count } страницы
   *[many] { $count } страниц
}

panel-image = Изображение
panel-text = Текст
text-loading = Загрузка…
text-layer-empty = На этой странице нет текстового слоя. Похоже, это скан: его можно будет распознать кнопкой «Распознать».
page-of = Страница { $page } из { $total }
page-short = Стр. { $page }
zoom = Масштаб { $percent } %
opening = Открываю { $file }…

error-title = Ошибка
error-open = Не удалось открыть { $file }: { $reason }
error-not-found = Файл не найден: { $file }
error-unsupported = Этот формат не поддерживается: { $file }. Откройте PDF, JPEG, PNG или TIFF.
error-pdfium = Для показа PDF нужна библиотека PDFium ({ $name }). Положите её рядом с программой или укажите путь в переменной GLYPH_PDFIUM.
dialog-files = Документы и изображения
about-text = Glyph { $version }. Распознавание текста и работа с PDF без интернета.
about-license = Свободная программа, лицензия GPL-3.0.
close = Закрыть

tb-cancel = Отмена
tb-save-first = Сначала распознайте документ
tb-exact = Точная копия
tb-exact-hint = Word повторит страницу до миллиметра: каждая строка в рамке на своём месте. Обычный режим удобнее править.
recognizing = Распознаю: страница { $page } из { $total }
recognizing-start = Готовлю распознавание…
cancelling = Отменяю…
recognized = { $count ->
    [0] Распознано, сомнительных слов нет
    [one] Распознано, { $count } сомнительное слово
    [few] Распознано, { $count } сомнительных слова
   *[many] Распознано, { $count } сомнительных слов
}
recognize-cancelled = Распознавание отменено
review-unsure = Сомнительных: { $count }
review-none = Сомнительных слов нет
review-prev = Предыдущее сомнительное
review-next = Следующее сомнительное
review-word = Слово:
review-fix = Исправить
review-ok = Верно
review-page-empty = На этой странице текст не найден.
saved = Сохранено: { $file }
save-word = Документ Word
save-text = Текст
error-recognize = Не удалось распознать { $file }: { $reason }
error-save = Не удалось сохранить { $file }: { $reason }
