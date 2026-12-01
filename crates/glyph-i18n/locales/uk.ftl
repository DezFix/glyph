menu-file = Файл
menu-open = Відкрити…
menu-recent = Нещодавні
menu-recent-empty = Поки порожньо
menu-close = Закрити документ
menu-quit = Вихід
menu-view = Вигляд
menu-zoom-in = Збільшити
menu-zoom-out = Зменшити
menu-fit-width = За шириною сторінки
menu-settings = Налаштування
menu-language = Мова інтерфейсу
menu-help = Довідка
menu-about = Про програму

tb-open = Відкрити
tb-recognize = Розпізнати
tb-save = Зберегти як
tb-soon = З'явиться в наступній версії

start-title = Що зробити?
task-word = Розпізнати у Word
task-word-desc = PDF, скан або фото → редагований DOCX
task-searchable = PDF із пошуком
task-searchable-desc = Додати текстовий шар до скану, вигляд не змінюється
task-text = Витягти текст
task-text-desc = Швидко в TXT або буфер обміну
task-edit = Редагувати PDF
task-edit-desc = Текст, зображення, анотації
task-pages = Сторінки
task-pages-desc = Об'єднати, розділити, повернути
task-compress = Стиснути PDF
task-compress-desc = Зменшити розмір для пошти
later = згодом
drop-title = Перетягніть файл сюди
drop-formats = PDF, JPEG, PNG, TIFF
recent = Нещодавні
recent-empty = Тут з'являться відкриті файли.
pages-count = { $count ->
    [one] { $count } сторінка
    [few] { $count } сторінки
   *[many] { $count } сторінок
}

panel-image = Зображення
panel-text = Текст
text-loading = Завантаження…
text-layer-empty = На цій сторінці немає текстового шару. Схоже, це скан: його можна буде розпізнати кнопкою «Розпізнати».
page-of = Сторінка { $page } з { $total }
page-short = Стор. { $page }
zoom = Масштаб { $percent } %
opening = Відкриваю { $file }…

error-title = Помилка
error-open = Не вдалося відкрити { $file }: { $reason }
error-not-found = Файл не знайдено: { $file }
error-unsupported = Цей формат не підтримується: { $file }. Відкрийте PDF, JPEG, PNG або TIFF.
error-pdfium = Для показу PDF потрібна бібліотека PDFium ({ $name }). Покладіть її поруч із програмою або вкажіть шлях у змінній GLYPH_PDFIUM.
dialog-files = Документи та зображення
about-text = Glyph { $version }. Розпізнавання тексту й робота з PDF без інтернету.
about-license = Вільна програма, ліцензія GPL-3.0.
close = Закрити

tb-cancel = Скасувати
tb-save-first = Спершу розпізнайте документ
tb-exact = Точна копія
tb-exact-hint = Word повторить сторінку до міліметра: кожен рядок у рамці на своєму місці. Звичайний режим зручніше редагувати.
recognizing = Розпізнаю: сторінка { $page } з { $total }
recognizing-start = Готую розпізнавання…
cancelling = Скасовую…
recognized = { $count ->
    [0] Розпізнано, сумнівних слів немає
    [one] Розпізнано, { $count } сумнівне слово
    [few] Розпізнано, { $count } сумнівні слова
   *[many] Розпізнано, { $count } сумнівних слів
}
recognize-cancelled = Розпізнавання скасовано
review-unsure = Сумнівних: { $count }
review-none = Сумнівних слів немає
review-prev = Попереднє сумнівне
review-next = Наступне сумнівне
review-word = Слово:
review-fix = Виправити
review-ok = Правильно
review-page-empty = На цій сторінці текст не знайдено.
saved = Збережено: { $file }
save-word = Документ Word
save-text = Текст
error-recognize = Не вдалося розпізнати { $file }: { $reason }
error-save = Не вдалося зберегти { $file }: { $reason }
