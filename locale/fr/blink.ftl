translator-credits = sachesi <xsachesi@pm.me>
app-summary = Modifier du Markdown avec aperçu en direct
app-title = Éditeur Markdown
menu-file = Fichier
menu-edit = Édition
menu-view = Affichage
menu-window = Fenêtre
close-active-tab = Fermer l’onglet
close-window = Fermer la fenêtre
undo = Annuler
redo = Rétablir
cut = Couper
copy = Copier
paste = Coller
select-all = Tout sélectionner
sidebar = Barre latérale
window-title = { $name } — Éditeur Markdown
window-title-modified = • { $name } — Éditeur Markdown
untitled-document = Document sans titre
untitled-filename = Sans titre.md
untitled-stem = Sans titre
no-document-open = Aucun document ouvert
pick-file-sidebar = Choisissez un fichier dans la barre latérale

mode-edit = Éditer
mode-preview = Aperçu
mode-split = Scindé
mode-edit-tooltip = Modifier le document
mode-preview-tooltip = Aperçu du document
mode-split-tooltip = Vue scindée

open-document = Ouvrir un document
save-document = Enregistrer le document
new-document = Nouveau document
open-folder = Ouvrir un dossier…
open-recent = Ouvrir un élément récent
no-recent-items = Aucun fichier ni dossier récent
recent-folders = Dossiers
recent-files = Fichiers
save-as = Enregistrer sous…
export-html = Exporter en HTML…
export-pdf = Exporter en PDF…
focus-mode = Mode concentration
exit-focus-mode = Quitter le mode concentration
preferences = Préférences
content-width = Largeur du contenu
content-width-px = { $width } px

move-to-new-window = Déplacer dans une nouvelle fenêtre
close-other-tabs = Fermer les autres
close-tab = Fermer

search-files = Rechercher des fichiers
no-markdown-files = Aucun fichier Markdown
no-markdown-files-desc = Il n’y a aucun fichier Markdown dans ce dossier ni dans ses sous-dossiers
no-results-found = Aucun résultat trouvé
try-different-search = Essayez une autre recherche
folder-truncated = { $count ->
    [one] Seul le premier { $count } fichier est affiché
   *[other] Seuls les { $count } premiers fichiers sont affichés
}
open-in-new-window = Ouvrir dans une nouvelle fenêtre
copy-path = Copier le chemin
show-in-files = Afficher dans Fichiers
path-copied = Chemin copié

alert-note = Note
alert-tip = Conseil
alert-important = Important
alert-warning = Avertissement
alert-caution = Attention
copy-code = Copier le code
code-copied = Code copié
details-summary = Détails
task-checked = Tâche terminée
task-unchecked = Tâche incomplète
linked-file-missing = Le fichier lié n’existe pas

find = Rechercher
find-replace = Rechercher et remplacer
search-placeholder = Rechercher
replace-placeholder = Remplacer
previous-match = Occurrence précédente
next-match = Occurrence suivante
close-search = Fermer la recherche
replace = Remplacer
replace-all = Tout remplacer
case-sensitive = Respecter la casse
match-case-label = Aa
no-matches = Aucune occurrence
match-of-total = { $total ->
    [one] { $current } sur { $total } occurrence
   *[other] { $current } sur { $total } occurrences
}
matches-replaced = { $count ->
    [one] { $count } occurrence remplacée
   *[other] { $count } occurrences remplacées
}

word-count = { $count ->
    [one] { $count } mot
   *[other] { $count } mots
}
char-count = { $count ->
    [one] { $count } caractère
   *[other] { $count } caractères
}
cursor-position = Ln { $line }, Col { $col }

prefs-appearance = Apparence
prefs-style = Style
style-system = Système
style-light = Clair
style-dark = Sombre
prefs-content-width-desc = Largeur maximale de l’éditeur et de l’aperçu
prefs-text-font = Police de texte
prefs-text-font-desc = Pour l’aperçu et les documents exportés
prefs-monospace-font = Police à chasse fixe
prefs-monospace-font-desc = Pour l’éditeur et le code
prefs-use-system-font = Utiliser la police système
prefs-windows = Fenêtres
prefs-open-in-tabs = Ouvrir les documents dans des onglets
prefs-open-in-tabs-desc = Sinon chaque document s’ouvre dans sa propre fenêtre
prefs-editor = Éditeur
prefs-wrap-text = Retour à la ligne
prefs-line-numbers = Numéros de ligne
prefs-highlight-current-line = Mettre en évidence la ligne actuelle
prefs-shade-alternate-lines = Griser une ligne sur deux
prefs-tab-width = Largeur de tabulation

unsaved-changes-title = Modifications non enregistrées
unsaved-changes-body = « { $name } » contient des modifications non enregistrées. Voulez-vous fermer sans enregistrer ?
unsaved-changes-many-body = { $others ->
    [one] « { $first } » et { $others } autre document contiennent des modifications non enregistrées. Voulez-vous fermer sans enregistrer ?
   *[other] « { $first } » et { $others } autres documents contiennent des modifications non enregistrées. Voulez-vous fermer sans enregistrer ?
}
cancel = Annuler
save = Enregistrer
recover-title = Récupérer le document non enregistré ?
recover-body = Des modifications non enregistrées pour « { $name } » ont été trouvées depuis une session précédente.
discard = Ignorer
restore = Restaurer
conflict-banner-modified = « { $name } » a été modifié sur le disque : sauvegarde automatique en pause
conflict-banner-deleted = « { $name } » a été supprimé sur le disque : enregistrez pour conserver vos modifications
reload = Recharger
overwrite = Écraser

markdown-files = Fichiers Markdown
all-files = Tous les fichiers
html-files = Fichiers HTML
pdf-files = Fichiers PDF
error-open-file = Impossible d’ouvrir « { $name } » : { $reason }
error-file-too-large = « { $name } » est trop volumineux pour être ouvert
error-save-file = Impossible d’enregistrer « { $name } » : { $reason }
error-save-already-open = « { $name } » est déjà ouvert dans un autre onglet
error-file-dialog = Impossible d’ouvrir la boîte de dialogue de fichiers : { $error }
error-export = Impossible d’exporter le fichier : { $reason }
exported-file = « { $name } » exporté
saved-file = « { $name } » enregistré
autosave-failed = Échec de la sauvegarde automatique de « { $name } » : { $reason }
folder-missing = Le dossier « { $name } » n’existe plus
unsaved-tabs-kept = { $count ->
    [one] { $count } onglet non enregistré gardé ouvert
   *[other] { $count } onglets non enregistrés gardés ouverts
}

shortcuts-documents = Documents
shortcuts-editing = Édition
shortcuts-view = Affichage
shortcut-bold = Gras
shortcut-italic = Italique
shortcut-link = Lien
shortcut-zoom-in = Zoom avant
shortcut-zoom-out = Zoom arrière
shortcut-zoom-reset = Réinitialiser le zoom
shortcut-next-tab = Onglet suivant
shortcut-prev-tab = Onglet précédent
