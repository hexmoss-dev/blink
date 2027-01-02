translator-credits = sachesi <xsachesi@pm.me>
app-summary = Editar Markdown con vista previa en vivo
app-title = Editor Markdown
menu-file = Archivo
menu-edit = Editar
menu-view = Ver
menu-window = Ventana
close-active-tab = Cerrar pestaña
close-window = Cerrar ventana
undo = Deshacer
redo = Rehacer
cut = Cortar
copy = Copiar
paste = Pegar
select-all = Seleccionar todo
sidebar = Barra lateral
window-title = { $name } — Editor Markdown
window-title-modified = • { $name } — Editor Markdown
untitled-document = Documento sin título
untitled-filename = Sin título.md
untitled-stem = Sin título
no-document-open = Ningún documento abierto
pick-file-sidebar = Elija un archivo en la barra lateral

mode-edit = Editar
mode-preview = Vista previa
mode-split = Dividida
mode-edit-tooltip = Editar documento
mode-preview-tooltip = Vista previa del documento
mode-split-tooltip = Vista dividida

open-document = Abrir documento
save-document = Guardar documento
new-document = Nuevo documento
open-folder = Abrir carpeta…
open-recent = Abrir reciente
no-recent-items = No hay archivos ni carpetas recientes
recent-folders = Carpetas
recent-files = Archivos
save-as = Guardar como…
export-html = Exportar como HTML…
export-pdf = Exportar como PDF…
focus-mode = Modo enfoque
exit-focus-mode = Salir del modo enfoque
preferences = Preferencias
content-width = Ancho del contenido
content-width-px = { $width } px

move-to-new-window = Mover a una ventana nueva
close-other-tabs = Cerrar otras
close-tab = Cerrar

search-files = Buscar archivos
no-markdown-files = No hay archivos Markdown
no-markdown-files-desc = No hay archivos Markdown en esta carpeta ni en sus subcarpetas
no-results-found = No se encontraron resultados
try-different-search = Pruebe con otra búsqueda
folder-truncated = { $count ->
    [one] Solo se muestra el primer { $count } archivo
   *[other] Solo se muestran los primeros { $count } archivos
}
open-in-new-window = Abrir en una ventana nueva
copy-path = Copiar ruta
show-in-files = Mostrar en Archivos
path-copied = Ruta copiada

alert-note = Nota
alert-tip = Consejo
alert-important = Importante
alert-warning = Advertencia
alert-caution = Precaución
copy-code = Copiar código
code-copied = Código copiado
details-summary = Detalles
task-checked = Tarea completada
task-unchecked = Tarea pendiente
linked-file-missing = El archivo enlazado no existe

find = Buscar
find-replace = Buscar y reemplazar
search-placeholder = Buscar
replace-placeholder = Reemplazar
previous-match = Coincidencia anterior
next-match = Coincidencia siguiente
close-search = Cerrar búsqueda
replace = Reemplazar
replace-all = Reemplazar todo
case-sensitive = Distinguir mayúsculas
match-case-label = Aa
no-matches = Sin coincidencias
match-of-total = { $total ->
    [one] { $current } de { $total } coincidencia
   *[other] { $current } de { $total } coincidencias
}
matches-replaced = { $count ->
    [one] { $count } coincidencia reemplazada
   *[other] { $count } coincidencias reemplazadas
}

word-count = { $count ->
    [one] { $count } palabra
   *[other] { $count } palabras
}
char-count = { $count ->
    [one] { $count } carácter
   *[other] { $count } caracteres
}
cursor-position = Lín { $line }, Col { $col }

prefs-appearance = Apariencia
prefs-style = Estilo
style-system = Sistema
style-light = Claro
style-dark = Oscuro
prefs-content-width-desc = Ancho máximo del editor y la vista previa
prefs-text-font = Tipografía de texto
prefs-text-font-desc = Para la vista previa y los documentos exportados
prefs-monospace-font = Tipografía monoespaciada
prefs-monospace-font-desc = Para el editor y el código
prefs-use-system-font = Usar tipografía del sistema
prefs-windows = Ventanas
prefs-open-in-tabs = Abrir documentos en pestañas
prefs-open-in-tabs-desc = De lo contrario, cada documento tendrá su propia ventana
prefs-editor = Editor
prefs-wrap-text = Ajustar texto
prefs-line-numbers = Números de línea
prefs-highlight-current-line = Resaltar línea actual
prefs-shade-alternate-lines = Sombrear líneas alternas
prefs-tab-width = Ancho de tabulación

unsaved-changes-title = Cambios sin guardar
unsaved-changes-body = «{ $name }» tiene cambios sin guardar. ¿Desea cerrar sin guardar?
unsaved-changes-many-body = { $others ->
    [one] «{ $first }» y { $others } documento más tienen cambios sin guardar. ¿Desea cerrar sin guardar?
   *[other] «{ $first }» y { $others } documentos más tienen cambios sin guardar. ¿Desea cerrar sin guardar?
}
cancel = Cancelar
save = Guardar
recover-title = ¿Recuperar documento sin guardar?
recover-body = Se encontraron cambios sin guardar en «{ $name }» de una sesión anterior.
discard = Descartar
restore = Restaurar
conflict-banner-modified = «{ $name }» cambió en el disco: autoguardado en pausa
conflict-banner-deleted = «{ $name }» se eliminó del disco: guarde para conservar sus cambios
reload = Recargar
overwrite = Sobrescribir

markdown-files = Archivos Markdown
all-files = Todos los archivos
html-files = Archivos HTML
pdf-files = Archivos PDF
error-open-file = No se pudo abrir «{ $name }»: { $reason }
error-file-too-large = «{ $name }» es demasiado grande para abrirlo
error-save-file = No se pudo guardar «{ $name }»: { $reason }
error-save-already-open = «{ $name }» ya está abierto en otra pestaña
error-file-dialog = No se pudo abrir el diálogo de archivos: { $error }
error-export = No se pudo exportar el archivo: { $reason }
exported-file = «{ $name }» exportado
saved-file = «{ $name }» guardado
autosave-failed = Error en el autoguardado de «{ $name }»: { $reason }
folder-missing = La carpeta «{ $name }» ya no existe
unsaved-tabs-kept = { $count ->
    [one] Se mantuvo abierta { $count } pestaña sin guardar
   *[other] Se mantuvieron abiertas { $count } pestañas sin guardar
}

shortcuts-documents = Documentos
shortcuts-editing = Edición
shortcuts-view = Ver
shortcut-bold = Negrita
shortcut-italic = Cursiva
shortcut-link = Enlace
shortcut-zoom-in = Acercar
shortcut-zoom-out = Alejar
shortcut-zoom-reset = Restablecer zum
shortcut-next-tab = Pestaña siguiente
shortcut-prev-tab = Pestaña anterior
