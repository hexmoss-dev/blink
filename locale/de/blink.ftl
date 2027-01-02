translator-credits = sachesi <xsachesi@pm.me>
app-summary = Markdown mit Live-Vorschau bearbeiten
app-title = Markdown-Editor
menu-file = Datei
menu-edit = Bearbeiten
menu-view = Ansicht
menu-window = Fenster
close-active-tab = Tab schließen
close-window = Fenster schließen
undo = Rückgängig
redo = Wiederholen
cut = Ausschneiden
copy = Kopieren
paste = Einfügen
select-all = Alles auswählen
sidebar = Seitenleiste
window-title = { $name } — Markdown-Editor
window-title-modified = • { $name } — Markdown-Editor
untitled-document = Unbenanntes Dokument
untitled-filename = Unbenannt.md
untitled-stem = Unbenannt
no-document-open = Kein Dokument geöffnet
pick-file-sidebar = Wählen Sie eine Datei in der Seitenleiste aus

mode-edit = Bearbeiten
mode-preview = Vorschau
mode-split = Geteilt
mode-edit-tooltip = Dokument bearbeiten
mode-preview-tooltip = Dokumentvorschau
mode-split-tooltip = Geteilte Ansicht

open-document = Dokument öffnen
save-document = Dokument speichern
new-document = Neues Dokument
open-folder = Ordner öffnen…
open-recent = Zuletzt geöffnet
no-recent-items = Keine zuletzt verwendeten Dateien oder Ordner
recent-folders = Ordner
recent-files = Dateien
save-as = Speichern unter…
export-html = Als HTML exportieren…
export-pdf = Als PDF exportieren…
focus-mode = Fokusmodus
exit-focus-mode = Fokusmodus beenden
preferences = Einstellungen
content-width = Inhaltsbreite
content-width-px = { $width } px

move-to-new-window = In neues Fenster verschieben
close-other-tabs = Andere schließen
close-tab = Schließen

search-files = Dateien durchsuchen
no-markdown-files = Keine Markdown-Dateien
no-markdown-files-desc = In diesem Ordner oder seinen Unterordnern befinden sich keine Markdown-Dateien
no-results-found = Keine Ergebnisse gefunden
try-different-search = Versuchen Sie eine andere Suche
folder-truncated = { $count ->
    [one] Es wird nur die erste { $count } Datei angezeigt
   *[other] Es werden nur die ersten { $count } Dateien angezeigt
}
open-in-new-window = In neuem Fenster öffnen
copy-path = Pfad kopieren
show-in-files = Im Dateimanager anzeigen
path-copied = Pfad kopiert

alert-note = Hinweis
alert-tip = Tipp
alert-important = Wichtig
alert-warning = Warnung
alert-caution = Achtung
copy-code = Code kopieren
code-copied = Code kopiert
details-summary = Details
task-checked = Erledigte Aufgabe
task-unchecked = Offene Aufgabe
linked-file-missing = Die verknüpfte Datei existiert nicht

find = Suchen
find-replace = Suchen und ersetzen
search-placeholder = Suchen
replace-placeholder = Ersetzen
previous-match = Vorheriger Treffer
next-match = Nächster Treffer
close-search = Suche schließen
replace = Ersetzen
replace-all = Alle ersetzen
case-sensitive = Groß-/Kleinschreibung beachten
match-case-label = Aa
no-matches = Keine Treffer
match-of-total = { $total ->
    [one] { $current } von { $total } Treffer
   *[other] { $current } von { $total } Treffern
}
matches-replaced = { $count ->
    [one] { $count } Treffer ersetzt
   *[other] { $count } Treffer ersetzt
}

word-count = { $count ->
    [one] { $count } Wort
   *[other] { $count } Wörter
}
char-count = { $count ->
    [one] { $count } Zeichen
   *[other] { $count } Zeichen
}
cursor-position = Zl { $line }, Sp { $col }

prefs-appearance = Erscheinungsbild
prefs-style = Stil
style-system = System
style-light = Hell
style-dark = Dunkel
prefs-content-width-desc = Maximale Breite von Editor und Vorschau
prefs-text-font = Textschriftart
prefs-text-font-desc = Für Vorschau und exportierte Dokumente
prefs-monospace-font = Monospace-Schriftart
prefs-monospace-font-desc = Für Editor und Code
prefs-use-system-font = Systemschriftart verwenden
prefs-windows = Fenster
prefs-open-in-tabs = Dokumente in Tabs öffnen
prefs-open-in-tabs-desc = Andernfalls erhält jedes Dokument ein eigenes Fenster
prefs-editor = Editor
prefs-wrap-text = Text umbrechen
prefs-line-numbers = Zeilennummern
prefs-highlight-current-line = Aktuelle Zeile hervorheben
prefs-shade-alternate-lines = Jede zweite Zeile schattieren
prefs-tab-width = Tabulatorbreite

unsaved-changes-title = Ungespeicherte Änderungen
unsaved-changes-body = „{ $name }“ enthält ungespeicherte Änderungen. Möchten Sie ohne Speichern schließen?
unsaved-changes-many-body = { $others ->
    [one] „{ $first }“ und { $others } weiteres Dokument enthalten ungespeicherte Änderungen. Möchten Sie ohne Speichern schließen?
   *[other] „{ $first }“ und { $others } weitere Dokumente enthalten ungespeicherte Änderungen. Möchten Sie ohne Speichern schließen?
}
cancel = Abbrechen
save = Speichern
recover-title = Ungespeichertes Dokument wiederherstellen?
recover-body = Ungespeicherte Änderungen an „{ $name }“ aus einer früheren Sitzung wurden gefunden.
discard = Verwerfen
restore = Wiederherstellen
conflict-banner-modified = „{ $name }“ wurde auf dem Datenträger geändert: automatisches Speichern pausiert
conflict-banner-deleted = „{ $name }“ wurde auf dem Datenträger gelöscht: speichern Sie, um Ihre Änderungen zu behalten
reload = Neu laden
overwrite = Überschreiben

markdown-files = Markdown-Dateien
all-files = Alle Dateien
html-files = HTML-Dateien
pdf-files = PDF-Dateien
error-open-file = „{ $name }“ konnte nicht geöffnet werden: { $reason }
error-file-too-large = „{ $name }“ ist zum Öffnen zu groß
error-save-file = „{ $name }“ konnte nicht gespeichert werden: { $reason }
error-save-already-open = „{ $name }“ ist bereits in einem anderen Tab geöffnet
error-file-dialog = Dateidialog konnte nicht geöffnet werden: { $error }
error-export = Datei konnte nicht exportiert werden: { $reason }
exported-file = „{ $name }“ exportiert
saved-file = „{ $name }“ gespeichert
autosave-failed = Automatisches Speichern von „{ $name }“ fehlgeschlagen: { $reason }
folder-missing = Der Ordner „{ $name }“ existiert nicht mehr
unsaved-tabs-kept = { $count ->
    [one] { $count } ungespeicherter Tab blieb geöffnet
   *[other] { $count } ungespeicherte Tabs blieben geöffnet
}

shortcuts-documents = Dokumente
shortcuts-editing = Bearbeiten
shortcuts-view = Ansicht
shortcut-bold = Fett
shortcut-italic = Kursiv
shortcut-link = Link
shortcut-zoom-in = Vergrößern
shortcut-zoom-out = Verkleinern
shortcut-zoom-reset = Zoom zurücksetzen
shortcut-next-tab = Nächster Tab
shortcut-prev-tab = Vorheriger Tab
