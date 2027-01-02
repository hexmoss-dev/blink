translator-credits = sachesi <xsachesi@pm.me>
app-summary = Modifica Markdown con anteprima dal vivo
app-title = Editor Markdown
menu-file = File
menu-edit = Modifica
menu-view = Visualizza
menu-window = Finestra
close-active-tab = Chiudi scheda
close-window = Chiudi finestra
undo = Annulla
redo = Ripeti
cut = Taglia
copy = Copia
paste = Incolla
select-all = Seleziona tutto
sidebar = Barra laterale
window-title = { $name } — Editor Markdown
window-title-modified = • { $name } — Editor Markdown
untitled-document = Documento senza titolo
untitled-filename = Senza titolo.md
untitled-stem = Senza titolo
no-document-open = Nessun documento aperto
pick-file-sidebar = Scegli un file nella barra laterale

mode-edit = Modifica
mode-preview = Anteprima
mode-split = Divisa
mode-edit-tooltip = Modifica documento
mode-preview-tooltip = Anteprima documento
mode-split-tooltip = Vista divisa

open-document = Apri documento
save-document = Salva documento
new-document = Nuovo documento
open-folder = Apri cartella…
open-recent = Apri recenti
no-recent-items = Nessun file o cartella recente
recent-folders = Cartelle
recent-files = File
save-as = Salva con nome…
export-html = Esporta come HTML…
export-pdf = Esporta come PDF…
focus-mode = Modalità concentrazione
exit-focus-mode = Esci da modalità concentrazione
preferences = Preferenze
content-width = Larghezza contenuto
content-width-px = { $width } px

move-to-new-window = Sposta in una nuova finestra
close-other-tabs = Chiudi altre
close-tab = Chiudi

search-files = Cerca file
no-markdown-files = Nessun file Markdown
no-markdown-files-desc = Non ci sono file Markdown in questa cartella o nelle sottocartelle
no-results-found = Nessun risultato trovato
try-different-search = Prova una ricerca diversa
folder-truncated = { $count ->
    [one] Viene mostrato solo il primo { $count } file
   *[other] Vengono mostrati solo i primi { $count } file
}
open-in-new-window = Apri in una nuova finestra
copy-path = Copia percorso
show-in-files = Mostra in File
path-copied = Percorso copiato

alert-note = Nota
alert-tip = Suggerimento
alert-important = Importante
alert-warning = Avviso
alert-caution = Attenzione
copy-code = Copia codice
code-copied = Codice copiato
details-summary = Dettagli
task-checked = Attività completata
task-unchecked = Attività incompleta
linked-file-missing = Il file collegato non esiste

find = Trova
find-replace = Trova e sostituisci
search-placeholder = Cerca
replace-placeholder = Sostituisci
previous-match = Corrispondenza precedente
next-match = Corrispondenza successiva
close-search = Chiudi ricerca
replace = Sostituisci
replace-all = Sostituisci tutto
case-sensitive = Maiuscole/minuscole
match-case-label = Aa
no-matches = Nessuna corrispondenza
match-of-total = { $total ->
    [one] { $current } di { $total } corrispondenza
   *[other] { $current } di { $total } corrispondenze
}
matches-replaced = { $count ->
    [one] { $count } corrispondenza sostituita
   *[other] { $count } corrispondenze sostituite
}

word-count = { $count ->
    [one] { $count } parola
   *[other] { $count } parole
}
char-count = { $count ->
    [one] { $count } carattere
   *[other] { $count } caratteri
}
cursor-position = Riga { $line }, Col { $col }

prefs-appearance = Aspetto
prefs-style = Stile
style-system = Sistema
style-light = Chiaro
style-dark = Scuro
prefs-content-width-desc = Larghezza massima dell’editor e dell’anteprima
prefs-text-font = Carattere del testo
prefs-text-font-desc = Per l’anteprima e i documenti esportati
prefs-monospace-font = Carattere a spaziatura fissa
prefs-monospace-font-desc = Per l’editor e il codice
prefs-use-system-font = Usa carattere di sistema
prefs-windows = Finestre
prefs-open-in-tabs = Apri documenti in schede
prefs-open-in-tabs-desc = Altrimenti ogni documento si apre in una propria finestra
prefs-editor = Editor
prefs-wrap-text = A capo automatico
prefs-line-numbers = Numeri di riga
prefs-highlight-current-line = Evidenzia riga corrente
prefs-shade-alternate-lines = Sfuma righe alternate
prefs-tab-width = Larghezza tabulazione

unsaved-changes-title = Modifiche non salvate
unsaved-changes-body = «{ $name }» contiene modifiche non salvate. Vuoi chiudere senza salvare?
unsaved-changes-many-body = { $others ->
    [one] «{ $first }» e { $others } altro documento contengono modifiche non salvate. Vuoi chiudere senza salvare?
   *[other] «{ $first }» e altri { $others } documenti contengono modifiche non salvate. Vuoi chiudere senza salvare?
}
cancel = Annulla
save = Salva
recover-title = Ripristinare il documento non salvato?
recover-body = Sono state trovate modifiche non salvate a «{ $name }» da una sessione precedente.
discard = Scarta
restore = Ripristina
conflict-banner-modified = «{ $name }» è cambiato su disco: salvataggio automatico in pausa
conflict-banner-deleted = «{ $name }» è stato eliminato dal disco: salva per conservare le modifiche
reload = Ricarica
overwrite = Sovrascrivi

markdown-files = File Markdown
all-files = Tutti i file
html-files = File HTML
pdf-files = File PDF
error-open-file = Impossibile aprire «{ $name }»: { $reason }
error-file-too-large = «{ $name }» è troppo grande per essere aperto
error-save-file = Impossibile salvare «{ $name }»: { $reason }
error-save-already-open = «{ $name }» è già aperto in un’altra scheda
error-file-dialog = Impossibile aprire la finestra di selezione file: { $error }
error-export = Impossibile esportare il file: { $reason }
exported-file = «{ $name }» esportato
saved-file = «{ $name }» salvato
autosave-failed = Salvataggio automatico di «{ $name }» non riuscito: { $reason }
folder-missing = La cartella «{ $name }» non esiste più
unsaved-tabs-kept = { $count ->
    [one] { $count } scheda non salvata mantenuta aperta
   *[other] { $count } schede non salvate mantenute aperte
}

shortcuts-documents = Documenti
shortcuts-editing = Modifica
shortcuts-view = Visualizza
shortcut-bold = Grassetto
shortcut-italic = Corsivo
shortcut-link = Collegamento
shortcut-zoom-in = Ingrandisci
shortcut-zoom-out = Riduci
shortcut-zoom-reset = Ripristina zoom
shortcut-next-tab = Scheda successiva
shortcut-prev-tab = Scheda precedente
