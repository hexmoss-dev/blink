# Using Blink

## Tabs and windows

Documents open as tabs of the active window: new documents, files from the Open dialog or Open Recent, and files passed to `blink` on the command line (including from a second invocation). The tab bar appears when a window holds more than one tab. A file that is already open is brought forward instead of opening a second copy, and opening a file replaces a single untouched untitled tab. When two tabs share the same filename, each tab shows its parent folder as a subtitle.

Right-clicking a tab opens a menu to move it to a new window, close other tabs, or close the tab. Dragging a tab reorders it within the window, moves it onto another Blink window's tab bar, or detaches it into a new independent window when dragged outside the bar. Middle-clicking a tab closes it. Closing a modified tab or window prompts to cancel, discard changes, or save.

When "Open Documents in Tabs" is turned off in Preferences, new and opened documents open in independent windows instead.

## Folders

"Open Folder…" (`Ctrl+Shift+O`) or passing a directory to `blink` scans the folder recursively for Markdown files and lists them in a collapsible sidebar. Hidden files and folders, `node_modules`, `target`, and symlinked directories are skipped. The sidebar supports live filename filtering and a context menu on each file to open in a new window, copy its path, or show it in the file manager.

## Views

Existing files open in Preview mode by default, both when replacing an empty untitled tab and when opening in a separate window. New untitled documents start in Split mode. Opening additional tabs into a window that already holds documents, or detaching a tab into a new window, preserves that window's current view mode.

The toolbar switches between Edit (`Ctrl+1`), Preview (`Ctrl+2`), and Split (`Ctrl+3`) modes. Content width can be set to 700, 800, 900, or 1000 px from the window menu or Preferences.

Focus mode (`F11`) hides chrome and enters fullscreen; press `F11` or `Escape` to leave.

## Live preview

The preview renders CommonMark with tables, strikethrough, task lists, footnotes, callout alerts (`NOTE`, `TIP`, `IMPORTANT`, `WARNING`, `CAUTION`), YAML/TOML front matter, emoji shortcodes, definition lists, wiki links, collapsible `<details>` disclosures, inline and display KaTeX math, local images inside the document's folder, and syntax-highlighted fenced code blocks.

Ticking a task checkbox in the preview updates `[ ]` or `[x]` directly in the Markdown source as an undoable edit. Text in the preview can be selected and copied with `Ctrl+C`, and Find highlights matches across headings, paragraphs, code blocks, tables, and open details sections.

## Saving and crash recovery

Changes to a saved file autosave safely after a short pause without overwriting external disk edits. Unsaved work is mirrored to owner-only backups under `~/.local/state/blink/backups/` and offered for recovery on startup after a crash. If another program edits or deletes an open file on disk, Blink pauses autosave and displays a conflict banner offering Reload, Overwrite, or Save As.

## Export

"Export as HTML…" writes a standalone HTML file with embedded local images, light and dark code syntax styles, sanitized HTML/URLs, and inline SVG math.

"Export as PDF…" typesets the document on A4 pages with page numbers, clickable links, heading outline, embedded local images, and vector math.

## Settings

Preferences (`Ctrl+,`) stores appearance (System, Light, or Dark), content width, proportional and monospace font pickers, tab vs. window behavior, word wrap, line numbers, current-line highlight, alternate-line shading, and tab width in `~/.config/blink/settings.toml`.

## Keyboard shortcuts

| Shortcut | Action |
| --- | --- |
| `Ctrl+N` | New document |
| `Ctrl+O` | Open file |
| `Ctrl+Shift+O` | Open folder |
| `Ctrl+S` | Save |
| `Ctrl+Shift+S` | Save As |
| `Ctrl+W` | Close tab |
| `Ctrl+B` | Bold |
| `Ctrl+I` | Italic |
| `Ctrl+K` | Insert link |
| `Ctrl+F` | Find |
| `Ctrl+H` | Find and Replace |
| `Ctrl+G` / `Ctrl+Shift+G` | Next / previous match |
| `Ctrl+1` | Edit mode |
| `Ctrl+2` | Preview mode |
| `Ctrl+3` | Split mode |
| `Ctrl+Tab` / `Ctrl+Page Down` | Next tab |
| `Ctrl+Shift+Tab` / `Ctrl+Page Up` | Previous tab |
| `Ctrl++` or `Ctrl+=` | Zoom in |
| `Ctrl+-` | Zoom out |
| `Ctrl+0` | Reset zoom |
| `F11` | Toggle focus mode |
| `Escape` | Close search bar or exit focus mode |
| `Ctrl+,` | Preferences |
