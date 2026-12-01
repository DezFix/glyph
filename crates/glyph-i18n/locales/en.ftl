menu-file = File
menu-open = Open…
menu-recent = Recent
menu-recent-empty = Nothing yet
menu-close = Close document
menu-quit = Quit
menu-view = View
menu-zoom-in = Zoom in
menu-zoom-out = Zoom out
menu-fit-width = Fit page width
menu-settings = Settings
menu-language = Interface language
menu-help = Help
menu-about = About

tb-open = Open
tb-recognize = Recognize
tb-save = Save as
tb-soon = Coming in the next version

start-title = What do you want to do?
task-word = Convert to Word
task-word-desc = PDF, scan or photo → editable DOCX
task-searchable = Searchable PDF
task-searchable-desc = Add a text layer to a scan, keep its look
task-text = Extract text
task-text-desc = Quick copy to TXT or clipboard
task-edit = Edit PDF
task-edit-desc = Text, images, annotations
task-pages = Pages
task-pages-desc = Merge, split, rotate
task-compress = Compress PDF
task-compress-desc = Make it small enough to email
later = later
drop-title = Drop a file here
drop-formats = PDF, JPEG, PNG, TIFF
recent = Recent
recent-empty = Files you open will appear here.
pages-count = { $count ->
    [one] { $count } page
   *[other] { $count } pages
}

panel-image = Image
panel-text = Text
text-loading = Loading…
text-layer-empty = This page has no text layer. It looks like a scan: you will be able to recognize it with the Recognize button.
page-of = Page { $page } of { $total }
page-short = P. { $page }
zoom = Zoom { $percent }%
opening = Opening { $file }…

error-title = Error
error-open = Could not open { $file }: { $reason }
error-not-found = File not found: { $file }
error-unsupported = This format is not supported: { $file }. Open a PDF, JPEG, PNG or TIFF.
error-pdfium = Showing PDFs needs the PDFium library ({ $name }). Put it next to the program or set its path in the GLYPH_PDFIUM variable.
dialog-files = Documents and images
about-text = Glyph { $version }. Offline text recognition and PDF tools.
about-license = Free software, licensed under GPL-3.0.
close = Close

tb-cancel = Cancel
tb-save-first = Recognize the document first
tb-exact = Exact copy
tb-exact-hint = Word will match the page to the millimetre: every line in a frame at its place. The normal mode is easier to edit.
recognizing = Recognizing: page { $page } of { $total }
recognizing-start = Preparing recognition…
cancelling = Cancelling…
recognized = { $count ->
    [0] Recognized, no doubtful words
    [one] Recognized, { $count } doubtful word
   *[other] Recognized, { $count } doubtful words
}
recognize-cancelled = Recognition cancelled
review-unsure = Doubtful: { $count }
review-none = No doubtful words
review-prev = Previous doubtful word
review-next = Next doubtful word
review-word = Word:
review-fix = Fix
review-ok = Correct
review-page-empty = No text found on this page.
saved = Saved: { $file }
save-word = Word document
save-text = Text
error-recognize = Could not recognize { $file }: { $reason }
error-save = Could not save { $file }: { $reason }
