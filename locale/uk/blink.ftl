translator-credits = sachesi <xsachesi@pm.me>
app-summary = Редагуйте Markdown із живим переглядом
app-title = Редактор Markdown
menu-file = Файл
menu-edit = Редагування
menu-view = Перегляд
menu-window = Вікно
close-active-tab = Закрити вкладку
close-window = Закрити вікно
undo = Скасувати
redo = Повторити
cut = Вирізати
copy = Копіювати
paste = Вставити
select-all = Виділити все
sidebar = Бічна панель
window-title = { $name } — Редактор Markdown
window-title-modified = • { $name } — Редактор Markdown
untitled-document = Документ без назви
untitled-filename = Без назви.md
untitled-stem = Без назви
no-document-open = Немає відкритого документа
pick-file-sidebar = Виберіть файл на бічній панелі

mode-edit = Редактор
mode-preview = Перегляд
mode-split = Розділений
mode-edit-tooltip = Редагувати документ
mode-preview-tooltip = Попередній перегляд
mode-split-tooltip = Розділений перегляд

open-document = Відкрити документ
save-document = Зберегти документ
new-document = Новий документ
open-folder = Відкрити теку…
open-recent = Відкрити нещодавні
no-recent-items = Немає нещодавніх файлів або тек
recent-folders = Теки
recent-files = Файли
save-as = Зберегти як…
export-html = Експортувати в HTML…
export-pdf = Експортувати в PDF…
focus-mode = Режим фокусування
exit-focus-mode = Вийти з режиму фокусування
preferences = Параметри
content-width = Ширина вмісту
content-width-px = { $width } пкс

move-to-new-window = Перемістити в нове вікно
close-other-tabs = Закрити інші
close-tab = Закрити

search-files = Шукати файли
no-markdown-files = Немає файлів Markdown
no-markdown-files-desc = У цій теці та теках у ній немає файлів Markdown
no-results-found = Нічого не знайдено
try-different-search = Спробуйте інший запит
folder-truncated = { $count ->
    [one] Показано лише перший { $count } файл
    [few] Показано лише перші { $count } файли
   *[other] Показано лише перші { $count } файлів
}
open-in-new-window = Відкрити в новому вікні
copy-path = Копіювати шлях
show-in-files = Показати у Файлах
path-copied = Шлях скопійовано

alert-note = Примітка
alert-tip = Порада
alert-important = Важливо
alert-warning = Попередження
alert-caution = Обережно
copy-code = Копіювати код
code-copied = Код скопійовано
details-summary = Подробиці
task-checked = Виконане завдання
task-unchecked = Невиконане завдання
linked-file-missing = Файл, на який вказує посилання, не існує

find = Знайти
find-replace = Пошук і заміна
search-placeholder = Пошук
replace-placeholder = Замінити
previous-match = Попередній збіг
next-match = Наступний збіг
close-search = Закрити пошук
replace = Замінити
replace-all = Замінити все
case-sensitive = Враховувати регістр
match-case-label = Aa
no-matches = Немає збігів
match-of-total = { $total ->
    [one] { $current } з { $total } збігу
    [few] { $current } з { $total } збігів
   *[other] { $current } з { $total } збігів
}
matches-replaced = { $count ->
    [one] Замінено { $count } збіг
    [few] Замінено { $count } збіги
   *[other] Замінено { $count } збігів
}

word-count = { $count ->
    [one] { $count } слово
    [few] { $count } слова
   *[other] { $count } слів
}
char-count = { $count ->
    [one] { $count } символ
    [few] { $count } символи
   *[other] { $count } символів
}
cursor-position = Ряд { $line }, Стовп { $col }

prefs-appearance = Вигляд
prefs-style = Стиль
style-system = Системна
style-light = Світла
style-dark = Темна
prefs-content-width-desc = Найбільша ширина редактора та перегляду
prefs-text-font = Шрифт тексту
prefs-text-font-desc = Перегляд та експортовані документи
prefs-monospace-font = Моноширинний шрифт
prefs-monospace-font-desc = Редактор і код
prefs-use-system-font = Використовувати системний шрифт
prefs-windows = Вікна
prefs-open-in-tabs = Відкривати документи у вкладках
prefs-open-in-tabs-desc = Інакше кожен документ отримує власне вікно
prefs-editor = Редактор
prefs-wrap-text = Перенесення тексту
prefs-line-numbers = Номери рядків
prefs-highlight-current-line = Підсвічувати поточний рядок
prefs-shade-alternate-lines = Затіняти рядки через один
prefs-tab-width = Ширина табуляції

unsaved-changes-title = Незбережені зміни
unsaved-changes-body = «{ $name }» має незбережені зміни. Бажаєте закрити без збереження?
unsaved-changes-many-body = { $others ->
    [one] «{ $first }» та ще { $others } документ мають незбережені зміни. Бажаєте закрити без збереження?
    [few] «{ $first }» та ще { $others } документи мають незбережені зміни. Бажаєте закрити без збереження?
   *[other] «{ $first }» та ще { $others } документів мають незбережені зміни. Бажаєте закрити без збереження?
}
cancel = Скасувати
save = Зберегти
recover-title = Відновити незбережений документ?
recover-body = Знайдено незбережені зміни у «{ $name }» з попереднього сеансу.
discard = Відхилити
restore = Відновити
conflict-banner-modified = «{ $name }» змінено на диску: автозбереження призупинено
conflict-banner-deleted = «{ $name }» видалено з диска: збережіть, щоб не втратити зміни
reload = Перезавантажити
overwrite = Перезаписати

markdown-files = Файли Markdown
all-files = Усі файли
html-files = Файли HTML
pdf-files = Файли PDF
error-open-file = Не вдалося відкрити «{ $name }»: { $reason }
error-file-too-large = Файл «{ $name }» занадто великий для відкриття
error-save-file = Не вдалося зберегти «{ $name }»: { $reason }
error-save-already-open = «{ $name }» уже відкрито в іншій вкладці
error-file-dialog = Не вдалося відкрити діалог вибору файлів: { $error }
error-export = Не вдалося експортувати файл: { $reason }
exported-file = Експортовано «{ $name }»
saved-file = Збережено «{ $name }»
autosave-failed = Не вдалося автоматично зберегти «{ $name }»: { $reason }
folder-missing = Теки «{ $name }» більше не існує
unsaved-tabs-kept = { $count ->
    [one] Залишено відкритою { $count } незбережену вкладку
    [few] Залишено відкритими { $count } незбережені вкладки
   *[other] Залишено відкритими { $count } незбережених вкладок
}

shortcuts-documents = Документи
shortcuts-editing = Редагування
shortcuts-view = Вигляд
shortcut-bold = Жирний
shortcut-italic = Курсив
shortcut-link = Посилання
shortcut-zoom-in = Збільшити
shortcut-zoom-out = Зменшити
shortcut-zoom-reset = Скинути масштаб
shortcut-next-tab = Наступна вкладка
shortcut-prev-tab = Попередня вкладка
