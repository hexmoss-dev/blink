translator-credits = sachesi <xsachesi@pm.me>
app-summary = Edytuj Markdown z podglądem na żywo
app-title = Edytor Markdown
menu-file = Plik
menu-edit = Edycja
menu-view = Widok
menu-window = Okno
close-active-tab = Zamknij kartę
close-window = Zamknij okno
undo = Cofnij
redo = Ponów
cut = Wytnij
copy = Kopiuj
paste = Wklej
select-all = Zaznacz wszystko
sidebar = Panel boczny
window-title = { $name } — Edytor Markdown
window-title-modified = • { $name } — Edytor Markdown
untitled-document = Dokument bez tytułu
untitled-filename = Bez tytułu.md
untitled-stem = Bez tytułu
no-document-open = Brak otwartego dokumentu
pick-file-sidebar = Wybierz plik w panelu bocznym

mode-edit = Edycja
mode-preview = Podgląd
mode-split = Podzielony
mode-edit-tooltip = Edytuj dokument
mode-preview-tooltip = Podgląd dokumentu
mode-split-tooltip = Widok podzielony

open-document = Otwórz dokument
save-document = Zapisz dokument
new-document = Nowy dokument
open-folder = Otwórz folder…
open-recent = Otwórz ostatnie
no-recent-items = Brak ostatnich plików ani folderów
recent-folders = Foldery
recent-files = Pliki
save-as = Zapisz jako…
export-html = Eksportuj jako HTML…
export-pdf = Eksportuj jako PDF…
focus-mode = Tryb skupienia
exit-focus-mode = Opuść tryb skupienia
preferences = Preferencje
content-width = Szerokość treści
content-width-px = { $width } px

move-to-new-window = Przenieś do nowego okna
close-other-tabs = Zamknij pozostałe
close-tab = Zamknij

search-files = Szukaj plików
no-markdown-files = Brak plików Markdown
no-markdown-files-desc = W tym folderze ani jego podfolderach nie ma plików Markdown
no-results-found = Nie znaleziono wyników
try-different-search = Spróbuj innego wyszukiwania
folder-truncated = { $count ->
    [one] Wyświetlono tylko pierwszy { $count } plik
    [few] Wyświetlono tylko pierwsze { $count } pliki
    [many] Wyświetlono tylko pierwszych { $count } plików
   *[other] Wyświetlono tylko pierwszych { $count } plików
}
open-in-new-window = Otwórz w nowym oknie
copy-path = Kopiuj ścieżkę
show-in-files = Pokaż w Plikach
path-copied = Skopiowano ścieżkę

alert-note = Uwaga
alert-tip = Wskazówka
alert-important = Ważne
alert-warning = Ostrzeżenie
alert-caution = Ostrożność
copy-code = Kopiuj kod
code-copied = Skopiowano kod
details-summary = Szczegóły
task-checked = Ukończone zadanie
task-unchecked = Nieukończone zadanie
linked-file-missing = Powiązany plik nie istnieje

find = Znajdź
find-replace = Znajdź i zamień
search-placeholder = Szukaj
replace-placeholder = Zamień
previous-match = Poprzednie dopasowanie
next-match = Następne dopasowanie
close-search = Zamknij wyszukiwanie
replace = Zamień
replace-all = Zamień wszystko
case-sensitive = Rozróżniaj wielkość liter
match-case-label = Aa
no-matches = Brak dopasowań
match-of-total = { $total ->
    [one] { $current } z { $total } dopasowania
    [few] { $current } z { $total } dopasowań
    [many] { $current } z { $total } dopasowań
   *[other] { $current } z { $total } dopasowań
}
matches-replaced = { $count ->
    [one] Zastąpiono { $count } dopasowanie
    [few] Zastąpiono { $count } dopasowania
    [many] Zastąpiono { $count } dopasowań
   *[other] Zastąpiono { $count } dopasowań
}

word-count = { $count ->
    [one] { $count } słowo
    [few] { $count } słowa
    [many] { $count } słów
   *[other] { $count } słów
}
char-count = { $count ->
    [one] { $count } znak
    [few] { $count } znaki
    [many] { $count } znaków
   *[other] { $count } znaków
}
cursor-position = Wrs { $line }, Kol { $col }

prefs-appearance = Wygląd
prefs-style = Styl
style-system = Systemowy
style-light = Jasny
style-dark = Ciemny
prefs-content-width-desc = Maksymalna szerokość edytora i podglądu
prefs-text-font = Czcionka tekstu
prefs-text-font-desc = Do podglądu i eksportowanych dokumentów
prefs-monospace-font = Czcionka o stałej szerokości
prefs-monospace-font-desc = Do edytora i kodu
prefs-use-system-font = Użyj czcionki systemowej
prefs-windows = Okna
prefs-open-in-tabs = Otwieraj dokumenty w kartach
prefs-open-in-tabs-desc = W przeciwnym razie każdy dokument otwiera się w osobnym oknie
prefs-editor = Edytor
prefs-wrap-text = Zawijaj tekst
prefs-line-numbers = Numery wierszy
prefs-highlight-current-line = Wyróżnij bieżący wiersz
prefs-shade-alternate-lines = Cieniuj co drugi wiersz
prefs-tab-width = Szerokość tabulatora

unsaved-changes-title = Niezapisane zmiany
unsaved-changes-body = „{ $name }” ma niezapisane zmiany. Czy chcesz zamknąć bez zapisywania?
unsaved-changes-many-body = { $others ->
    [one] „{ $first }” oraz { $others } inny dokument mają niezapisane zmiany. Czy chcesz zamknąć bez zapisywania?
    [few] „{ $first }” oraz { $others } inne dokumenty mają niezapisane zmiany. Czy chcesz zamknąć bez zapisywania?
    [many] „{ $first }” oraz { $others } innych dokumentów ma niezapisane zmiany. Czy chcesz zamknąć bez zapisywania?
   *[other] „{ $first }” oraz { $others } innych dokumentów ma niezapisane zmiany. Czy chcesz zamknąć bez zapisywania?
}
cancel = Anuluj
save = Zapisz
recover-title = Odzyskać niezapisany dokument?
recover-body = Znaleziono niezapisane zmiany w „{ $name }” z poprzedniej sesji.
discard = Odrzuć
restore = Przywróć
conflict-banner-modified = „{ $name }” zmienił się na dysku: wstrzymano autozapis
conflict-banner-deleted = „{ $name }” został usunięty z dysku: zapisz, aby zachować zmiany
reload = Wczytaj ponownie
overwrite = Nadpisz

markdown-files = Pliki Markdown
all-files = Wszystkie pliki
html-files = Pliki HTML
pdf-files = Pliki PDF
error-open-file = Nie udało się otworzyć „{ $name }”: { $reason }
error-file-too-large = „{ $name }” jest zbyt duży, aby go otworzyć
error-save-file = Nie udało się zapisać „{ $name }”: { $reason }
error-save-already-open = „{ $name }” jest już otwarty w innej karcie
error-file-dialog = Nie udało się otworzyć okna dialogowego plików: { $error }
error-export = Nie udało się wyeksportować pliku: { $reason }
exported-file = Wyeksportowano „{ $name }”
saved-file = Zapisano „{ $name }”
autosave-failed = Autozapis „{ $name }” nie powiódł się: { $reason }
folder-missing = Folder „{ $name }” już nie istnieje
unsaved-tabs-kept = { $count ->
    [one] Pozostawiono otwartą { $count } niezapisaną kartę
    [few] Pozostawiono otwarte { $count } niezapisane karty
    [many] Pozostawiono otwartych { $count } niezapisanych kart
   *[other] Pozostawiono otwartych { $count } niezapisanych kart
}

shortcuts-documents = Dokumenty
shortcuts-editing = Edycja
shortcuts-view = Widok
shortcut-bold = Pogrubienie
shortcut-italic = Kursywa
shortcut-link = Odnośnik
shortcut-zoom-in = Powiększ
shortcut-zoom-out = Pomniejsz
shortcut-zoom-reset = Przywróć powiększenie
shortcut-next-tab = Następna karta
shortcut-prev-tab = Poprzednia karta
