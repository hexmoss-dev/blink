# Contributing

Report bugs and ideas on the [issue tracker](https://github.com/meridian-de/blink/issues); for security issues see [SECURITY.md](SECURITY.md).

Before submitting a change:

- `just check`, `just test`, and `just deny` pass.
- Commit messages follow [Conventional Commits](https://www.conventionalcommits.org/).
- Every user-visible string goes through `tr!` backed by `locale/en-US/blink.ftl` and `locale/uk/blink.ftl`, verified by `tests/catalog.rs`.
- Documentation in `docs/` stays in sync with behavior changes.

## Source layout

```text
src/main.rs         program entry point, shortcuts, about metadata, backup lock
src/app.rs          BlinkApp state, message dispatch, file I/O, autosave, recovery
src/app/views.rs    declarative views for toolbar, tabs, sidebar, search, preferences
src/doc.rs          per-tab document state, search, formatting, task toggling
src/preview.rs      Markdown-to-RichText compiler, math inline boxes, preview search
src/syntax.rs       syntect Markdown editor highlighter and fenced code highlighting
src/markdown.rs     pulldown-cmark extensions, raw HTML handling, link/image checks
src/math.rs         KaTeX math layout and vector painting for preview, PDF, and SVG
src/export.rs       standalone HTML export
src/pdf.rs          A4 PDF export via cairo and pangocairo
src/folder.rs       recursive Markdown folder scanner and filter
src/backup.rs       crash-recovery backups and per-process lockfiles
src/conflict.rs     atomic file writes and external modification fingerprints
src/config.rs       TOML settings persistence and defaults
src/i18n.rs         Fluent catalog loading and tr! macro
src/ui_tests.rs     headless UI integration tests
tests/catalog.rs    Fluent catalog key, variable, and plural verification
```

## Running

```bash
just run [FILE]     # run debug build uninstalled
just check          # fmt, clippy, desktop entry, and pedantic metainfo check
just test           # unit, catalog, and headless UI tests
just deny           # advisory, license, and source checks
```
