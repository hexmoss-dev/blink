translator-credits = sachesi <xsachesi@pm.me>
app-summary = Редактируйте Markdown с живым предпросмотром
app-title = Редактор Markdown
menu-file = Файл
menu-edit = Правка
menu-view = Вид
menu-window = Окно
close-active-tab = Закрыть вкладку
close-window = Закрыть окно
undo = Отменить
redo = Повторить
cut = Вырезать
copy = Копировать
paste = Вставить
select-all = Выделить всё
sidebar = Боковая панель
window-title = { $name } — Редактор Markdown
window-title-modified = • { $name } — Редактор Markdown
untitled-document = Безымянный документ
untitled-filename = Без названия.md
untitled-stem = Без названия
no-document-open = Нет открытого документа
pick-file-sidebar = Выберите файл на боковой панели

mode-edit = Редактор
mode-preview = Предпросмотр
mode-split = Разделённый
mode-edit-tooltip = Редактировать документ
mode-preview-tooltip = Предпросмотр документа
mode-split-tooltip = Разделённый вид

open-document = Открыть документ
save-document = Сохранить документ
new-document = Новый документ
open-folder = Открыть папку…
open-recent = Открыть недавние
no-recent-items = Нет недавних файлов или папок
recent-folders = Папки
recent-files = Файлы
save-as = Сохранить как…
export-html = Экспорт в HTML…
export-pdf = Экспорт в PDF…
focus-mode = Режим фокусировки
exit-focus-mode = Выйти из режима фокусировки
preferences = Параметры
content-width = Ширина содержимого
content-width-px = { $width } пикс.

move-to-new-window = Переместить в новое окно
close-other-tabs = Закрыть остальные
close-tab = Закрыть

search-files = Искать файлы
no-markdown-files = Нет файлов Markdown
no-markdown-files-desc = В этой папке и папках в ней нет файлов Markdown
no-results-found = Ничего не найдено
try-different-search = Попробуйте другой запрос
folder-truncated = { $count ->
    [one] Показан только первый { $count } файл
    [few] Показаны только первые { $count } файла
   *[other] Показаны только первые { $count } файлов
}
open-in-new-window = Открыть в новом окне
copy-path = Копировать путь
show-in-files = Показать в Файлах
path-copied = Путь скопирован

alert-note = Примечание
alert-tip = Совет
alert-important = Важно
alert-warning = Предупреждение
alert-caution = Осторожно
copy-code = Копировать код
code-copied = Код скопирован
details-summary = Подробности
task-checked = Выполненная задача
task-unchecked = Невыполненная задача
linked-file-missing = Файл, на который указывает ссылка, не существует

find = Найти
find-replace = Поиск и замена
search-placeholder = Поиск
replace-placeholder = Заменить
previous-match = Предыдущее совпадение
next-match = Следующее совпадение
close-search = Закрыть поиск
replace = Заменить
replace-all = Заменить все
case-sensitive = С учётом регистра
match-case-label = Aa
no-matches = Нет совпадений
match-of-total = { $total ->
    [one] { $current } из { $total } совпадения
    [few] { $current } из { $total } совпадений
   *[other] { $current } из { $total } совпадений
}
matches-replaced = { $count ->
    [one] Заменено { $count } совпадение
    [few] Заменено { $count } совпадения
   *[other] Заменено { $count } совпадений
}

word-count = { $count ->
    [one] { $count } слово
    [few] { $count } слова
   *[other] { $count } слов
}
char-count = { $count ->
    [one] { $count } символ
    [few] { $count } символа
   *[other] { $count } символов
}
cursor-position = Стр { $line }, Стб { $col }

prefs-appearance = Внешний вид
prefs-style = Стиль
style-system = Системный
style-light = Светлый
style-dark = Тёмный
prefs-content-width-desc = Наибольшая ширина редактора и предпросмотра
prefs-text-font = Шрифт текста
prefs-text-font-desc = Предпросмотр и экспортированные документы
prefs-monospace-font = Моноширинный шрифт
prefs-monospace-font-desc = Редактор и код
prefs-use-system-font = Использовать системный шрифт
prefs-windows = Окна
prefs-open-in-tabs = Открывать документы во вкладках
prefs-open-in-tabs-desc = Иначе каждый документ получает собственное окно
prefs-editor = Редактор
prefs-wrap-text = Переносить текст
prefs-line-numbers = Номера строк
prefs-highlight-current-line = Подсвечивать текущую строку
prefs-shade-alternate-lines = Затенять строки через одну
prefs-tab-width = Ширина табуляции

unsaved-changes-title = Несохранённые изменения
unsaved-changes-body = В «{ $name }» есть несохранённые изменения. Закрыть без сохранения?
unsaved-changes-many-body = { $others ->
    [one] В «{ $first }» и ещё { $others } документе есть несохранённые изменения. Закрыть без сохранения?
    [few] В «{ $first }» и ещё { $others } документах есть несохранённые изменения. Закрыть без сохранения?
   *[other] В «{ $first }» и ещё { $others } документах есть несохранённые изменения. Закрыть без сохранения?
}
cancel = Отмена
save = Сохранить
recover-title = Восстановить несохранённый документ?
recover-body = Найдены несохранённые изменения в «{ $name }» из прошлого сеанса.
discard = Отбросить
restore = Восстановить
conflict-banner-modified = «{ $name }» изменён на диске: автосохранение приостановлено
conflict-banner-deleted = «{ $name }» удалён с диска: сохраните, чтобы не потерять изменения
reload = Перезагрузить
overwrite = Перезаписать

markdown-files = Файлы Markdown
all-files = Все файлы
html-files = Файлы HTML
pdf-files = Файлы PDF
error-open-file = Не удалось открыть «{ $name }»: { $reason }
error-file-too-large = Файл «{ $name }» слишком велик для открытия
error-save-file = Не удалось сохранить «{ $name }»: { $reason }
error-save-already-open = «{ $name }» уже открыт в другой вкладке
error-file-dialog = Не удалось открыть диалог выбора файлов: { $error }
error-export = Не удалось экспортировать файл: { $reason }
exported-file = Экспортировано «{ $name }»
saved-file = Сохранено «{ $name }»
autosave-failed = Не удалось автоматически сохранить «{ $name }»: { $reason }
folder-missing = Папки «{ $name }» больше не существует
unsaved-tabs-kept = { $count ->
    [one] Оставлена открытой { $count } несохранённая вкладка
    [few] Оставлены открытыми { $count } несохранённые вкладки
   *[other] Оставлены открытыми { $count } несохранённых вкладок
}

shortcuts-documents = Документы
shortcuts-editing = Редактирование
shortcuts-view = Вид
shortcut-bold = Полужирный
shortcut-italic = Курсив
shortcut-link = Ссылка
shortcut-zoom-in = Увеличить
shortcut-zoom-out = Уменьшить
shortcut-zoom-reset = Сбросить масштаб
shortcut-next-tab = Следующая вкладка
shortcut-prev-tab = Предыдущая вкладка
