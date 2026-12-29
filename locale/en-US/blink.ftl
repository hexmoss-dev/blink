translator-credits = translator-credits
app-summary = Edit Markdown with a live preview
app-title = Markdown Editor
menu-file = File
menu-edit = Edit
menu-view = View
menu-window = Window
close-active-tab = Close Tab
close-window = Close Window
undo = Undo
redo = Redo
cut = Cut
copy = Copy
paste = Paste
select-all = Select All
sidebar = Sidebar
window-title = { $name } — Markdown Editor
window-title-modified = • { $name } — Markdown Editor
untitled-document = Untitled Document
untitled-filename = Untitled.md
untitled-stem = Untitled
no-document-open = No Document Open
pick-file-sidebar = Pick a file in the sidebar

mode-edit = Edit
mode-preview = Preview
mode-split = Split
mode-edit-tooltip = Edit Document
mode-preview-tooltip = Preview Document
mode-split-tooltip = Split View

open-document = Open Document
save-document = Save Document
new-document = New Document
open-folder = Open Folder…
open-recent = Open Recent
no-recent-items = No recent files or folders
recent-folders = Folders
recent-files = Files
save-as = Save As…
export-html = Export as HTML…
export-pdf = Export as PDF…
focus-mode = Focus Mode
exit-focus-mode = Exit Focus Mode
preferences = Preferences
content-width = Content Width
content-width-px = { $width } px

move-to-new-window = Move to New Window
close-other-tabs = Close Others
close-tab = Close

search-files = Search Files
no-markdown-files = No Markdown Files
no-markdown-files-desc = There are no Markdown files in this folder or the folders in it
no-results-found = No Results Found
try-different-search = Try a different search
folder-truncated = { $count ->
    [one] Only the first { $count } file is listed
   *[other] Only the first { $count } files are listed
}
open-in-new-window = Open in New Window
copy-path = Copy Path
show-in-files = Show in Files
path-copied = Path copied

alert-note = Note
alert-tip = Tip
alert-important = Important
alert-warning = Warning
alert-caution = Caution
copy-code = Copy Code
code-copied = Code copied
details-summary = Details
task-checked = Completed task
task-unchecked = Incomplete task
linked-file-missing = The linked file does not exist

find = Find
find-replace = Find and Replace
search-placeholder = Search
replace-placeholder = Replace
previous-match = Previous Match
next-match = Next Match
close-search = Close Search
replace = Replace
replace-all = Replace All
case-sensitive = Match Case
match-case-label = Aa
no-matches = No matches
match-of-total = { $total ->
    [one] { $current } of { $total } match
   *[other] { $current } of { $total } matches
}
matches-replaced = { $count ->
    [one] { $count } match replaced
   *[other] { $count } matches replaced
}

word-count = { $count ->
    [one] { $count } word
   *[other] { $count } words
}
char-count = { $count ->
    [one] { $count } character
   *[other] { $count } characters
}
cursor-position = Ln { $line }, Col { $col }

prefs-appearance = Appearance
prefs-style = Style
style-system = System
style-light = Light
style-dark = Dark
prefs-content-width-desc = The widest the editor and the preview get
prefs-text-font = Text Font
prefs-text-font-desc = The preview and exported documents
prefs-monospace-font = Monospace Font
prefs-monospace-font-desc = The editor and code
prefs-use-system-font = Use System Font
prefs-windows = Windows
prefs-open-in-tabs = Open Documents in Tabs
prefs-open-in-tabs-desc = Otherwise each document gets a window of its own
prefs-editor = Editor
prefs-wrap-text = Wrap Text
prefs-line-numbers = Line Numbers
prefs-highlight-current-line = Highlight Current Line
prefs-shade-alternate-lines = Shade Alternate Lines
prefs-tab-width = Tab Width

unsaved-changes-title = Unsaved Changes
unsaved-changes-body = “{ $name }” has unsaved changes. Do you want to close without saving?
unsaved-changes-many-body = { $others ->
    [one] “{ $first }” and { $others } other document have unsaved changes. Do you want to close without saving?
   *[other] “{ $first }” and { $others } other documents have unsaved changes. Do you want to close without saving?
}
cancel = Cancel
save = Save
recover-title = Recover Unsaved Document?
recover-body = Unsaved changes to “{ $name }” were found from a previous session.
discard = Discard
restore = Restore
conflict-banner-modified = “{ $name }” changed on disk: autosave paused
conflict-banner-deleted = “{ $name }” was deleted on disk: save to keep your changes
reload = Reload
overwrite = Overwrite

markdown-files = Markdown Files
all-files = All Files
html-files = HTML Files
pdf-files = PDF Files
error-open-file = Could not open “{ $name }”: { $reason }
error-file-too-large = “{ $name }” is too large to open
error-save-file = Could not save “{ $name }”: { $reason }
error-save-already-open = “{ $name }” is already open in another tab
error-file-dialog = Could not open file dialog: { $error }
error-export = Could not export the file: { $reason }
exported-file = Exported “{ $name }”
saved-file = Saved “{ $name }”
autosave-failed = Autosave of “{ $name }” failed: { $reason }
folder-missing = The folder “{ $name }” no longer exists
unsaved-tabs-kept = { $count ->
    [one] Kept { $count } unsaved tab open
   *[other] Kept { $count } unsaved tabs open
}

shortcuts-documents = Documents
shortcuts-editing = Editing
shortcuts-view = View
shortcut-bold = Bold
shortcut-italic = Italic
shortcut-link = Link
shortcut-zoom-in = Zoom In
shortcut-zoom-out = Zoom Out
shortcut-zoom-reset = Reset Zoom
shortcut-next-tab = Next Tab
shortcut-prev-tab = Previous Tab
