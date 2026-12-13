//! Pure-Rust syntax highlighting via `syntect` for the Markdown source editor,
//! live-preview fenced code blocks, and HTML/PDF exports.

use std::{
    cell::{Cell, RefCell},
    collections::{HashMap, hash_map::DefaultHasher},
    hash::{Hash, Hasher},
    ops::Range,
    rc::Rc,
    sync::LazyLock,
};

use meridian_toolkit::{CodeBuffer, CodeSpan, SyntaxHighlighter};
use pulldown_cmark::{CodeBlockKind, Event, Tag, TagEnd};
use syntect::{
    easy::HighlightLines,
    highlighting::{
        FontStyle, HighlightState, Highlighter, Style as SyntectStyle, Theme, ThemeSet,
    },
    parsing::{ParseState, ScopeStack, SyntaxReference, SyntaxSet},
    util::LinesWithEndings,
};

use crate::markdown::{self, CodeRun, CodeStyle};

const LIGHT_THEME: &str = "InspiredGitHub";
const DARK_THEME: &str = "base16-ocean.dark";
const CHECKPOINT_STRIDE: usize = 32;
const MAX_CODE_BLOCK_CACHE: usize = 256;

static SYNTAX_SET: LazyLock<SyntaxSet> = LazyLock::new(SyntaxSet::load_defaults_newlines);
static THEME_SET: LazyLock<ThemeSet> = LazyLock::new(ThemeSet::load_defaults);

fn theme_for(dark: bool) -> &'static Theme {
    let name = if dark { DARK_THEME } else { LIGHT_THEME };
    THEME_SET
        .themes
        .get(name)
        .or_else(|| THEME_SET.themes.values().next())
        .expect("syntect default themes are compiled in")
}

/// Ordered candidate syntax tokens for a fenced-code info string.
/// The raw token is tried first, followed by common aliases.
pub fn lang_candidates(info: &str) -> Vec<String> {
    let token = info
        .split_whitespace()
        .next()
        .unwrap_or("")
        .to_ascii_lowercase();
    if token.is_empty() {
        return Vec::new();
    }

    let alias = match token.as_str() {
        "js" | "node" | "nodejs" | "javascript" => Some("js"),
        "ts" => Some("typescript"),
        "c++" | "cxx" | "cc" => Some("cpp"),
        "c#" | "csharp" | "cs" => Some("cs"),
        "sh" | "shell" | "zsh" | "fish" | "bash" => Some("sh"),
        "py" | "python3" | "python" => Some("py"),
        "rb" => Some("rb"),
        "yml" => Some("yaml"),
        "rs" => Some("rust"),
        "md" => Some("markdown"),
        "htm" => Some("html"),
        "ps1" | "powershell" => Some("ps1"),
        _ => None,
    };

    let mut candidates = vec![token.clone()];
    if let Some(alias) = alias
        && alias != token
    {
        candidates.push(alias.to_owned());
    }
    candidates
}

/// Resolves a `syntect` syntax definition for a fenced-code info string.
pub fn resolve_syntax(info: &str) -> Option<&'static SyntaxReference> {
    lang_candidates(info).into_iter().find_map(|token| {
        SYNTAX_SET
            .find_syntax_by_token(&token)
            .or_else(|| SYNTAX_SET.find_syntax_by_extension(&token))
            .or_else(|| SYNTAX_SET.find_syntax_by_name(&token))
    })
}

fn markdown_syntax() -> &'static SyntaxReference {
    SYNTAX_SET
        .find_syntax_by_extension("md")
        .or_else(|| SYNTAX_SET.find_syntax_by_token("markdown"))
        .unwrap_or_else(|| SYNTAX_SET.find_syntax_plain_text())
}

fn style_to_code_span(range: Range<usize>, style: SyntectStyle) -> CodeSpan {
    let color = [
        f32::from(style.foreground.r) / 255.0,
        f32::from(style.foreground.g) / 255.0,
        f32::from(style.foreground.b) / 255.0,
        f32::from(style.foreground.a) / 255.0,
    ];
    let mut span = CodeSpan::new(range).color(color);
    if style.font_style.contains(FontStyle::BOLD) {
        span = span.bold();
    }
    if style.font_style.contains(FontStyle::ITALIC) {
        span = span.italic();
    }
    if style.font_style.contains(FontStyle::UNDERLINE) {
        span = span.underline();
    }
    span
}

/// Highlights a fenced code block for live preview or HTML/PDF export.
pub fn highlight_code_runs(code: &str, info: &str, dark: bool) -> Vec<CodeRun> {
    highlight_code_runs_cached(code, info, dark)
        .as_ref()
        .clone()
}

type CodeBlockCache = HashMap<(u64, String, bool), (String, Rc<Vec<CodeRun>>)>;

/// Highlights a fenced code block using a bounded thread-local cache so
/// editing prose elsewhere in a document skips re-running `syntect` on
/// unchanged code fences.
pub fn highlight_code_runs_cached(code: &str, info: &str, dark: bool) -> Rc<Vec<CodeRun>> {
    thread_local! {
        static CACHE: RefCell<CodeBlockCache> = RefCell::new(HashMap::new());
    }
    let hash = text_hash(code);
    let key = (hash, info.to_owned(), dark);
    CACHE.with_borrow_mut(|cache| {
        if let Some((cached_code, runs)) = cache.get(&key)
            && cached_code == code
        {
            return Rc::clone(runs);
        }
        let runs = Rc::new(compute_code_runs(code, info, dark));
        if cache.len() >= MAX_CODE_BLOCK_CACHE {
            cache.clear();
        }
        cache.insert(key, (code.to_owned(), Rc::clone(&runs)));
        runs
    })
}

fn compute_code_runs(code: &str, info: &str, dark: bool) -> Vec<CodeRun> {
    let Some(syntax) = resolve_syntax(info) else {
        return Vec::new();
    };
    let theme = theme_for(dark);
    let mut highlighter = HighlightLines::new(syntax, theme);
    let mut runs = Vec::new();
    let mut offset = 0usize;

    for line in LinesWithEndings::from(code) {
        let Ok(regions) = highlighter.highlight_line(line, &SYNTAX_SET) else {
            offset += line.len();
            continue;
        };
        for (style, piece) in regions {
            let end = offset + piece.len();
            if !piece.is_empty() {
                runs.push(CodeRun {
                    range: offset..end,
                    style: CodeStyle {
                        color: Some((style.foreground.r, style.foreground.g, style.foreground.b)),
                        bold: style.font_style.contains(FontStyle::BOLD),
                        italic: style.font_style.contains(FontStyle::ITALIC),
                    },
                });
            }
            offset = end;
        }
    }
    runs
}

fn text_hash(text: &str) -> u64 {
    let mut hasher = DefaultHasher::new();
    text.hash(&mut hasher);
    hasher.finish()
}

/// Syntax highlights every code block in `text` in document order for HTML/PDF export.
pub fn code_highlights_for_document(text: &str, dark: bool) -> Vec<Vec<CodeRun>> {
    let mut blocks = Vec::new();
    let mut active: Option<(String, String)> = None;
    for (event, _) in markdown::events(text) {
        match event {
            Event::Start(Tag::CodeBlock(kind)) => {
                let info = match kind {
                    CodeBlockKind::Fenced(info) => info.to_string(),
                    CodeBlockKind::Indented => String::new(),
                };
                active = Some((info, String::new()));
            }
            Event::Text(chunk) => {
                if let Some((_, code)) = active.as_mut() {
                    code.push_str(&chunk);
                }
            }
            Event::End(TagEnd::CodeBlock) => {
                if let Some((info, code)) = active.take() {
                    blocks.push(highlight_code_runs(
                        markdown::shown_code(&code),
                        &info,
                        dark,
                    ));
                }
            }
            _ => {}
        }
    }
    blocks
}

#[derive(Clone)]
struct LineCheckpoint {
    parse: ParseState,
    highlight: HighlightState,
}

#[derive(Default)]
struct HighlighterCache {
    buffer_version: u64,
    line_count: usize,
    dark_mode: bool,
    line_versions: Vec<u64>,
    checkpoints: Vec<LineCheckpoint>,
    window_start: usize,
    window_spans: Vec<Vec<CodeSpan>>,
    end_state: Option<(usize, LineCheckpoint)>,
    #[cfg(test)]
    parsed_lines: usize,
}

impl HighlighterCache {
    fn reset(&mut self, dark_mode: bool) {
        self.buffer_version = 0;
        self.line_count = 0;
        self.dark_mode = dark_mode;
        self.line_versions.clear();
        self.checkpoints.clear();
        self.window_start = 0;
        self.window_spans.clear();
        self.end_state = None;
    }

    fn ensure_root_checkpoint(
        &mut self,
        syntax: &'static SyntaxReference,
        highlighter: &Highlighter<'_>,
    ) {
        if self.checkpoints.is_empty() {
            self.checkpoints.push(LineCheckpoint {
                parse: ParseState::new(syntax),
                highlight: HighlightState::new(highlighter, ScopeStack::new()),
            });
        }
    }

    fn first_dirty_line(&self, buffer: &CodeBuffer, limit: usize) -> usize {
        let shared = self.line_versions.len().min(limit);
        for idx in 0..shared {
            if buffer.line_version(idx).unwrap_or(0) != self.line_versions[idx] {
                return idx;
            }
        }
        shared
    }

    fn rewind_for_edit(
        &mut self,
        dirty_from: usize,
        start_visible: usize,
        syntax: &'static SyntaxReference,
        highlighter: &Highlighter<'_>,
    ) -> usize {
        let keep = (dirty_from / CHECKPOINT_STRIDE) + 1;
        self.checkpoints.truncate(keep);
        self.ensure_root_checkpoint(syntax, highlighter);
        let resume_line = (self.checkpoints.len() - 1) * CHECKPOINT_STRIDE;
        resume_line.min(start_visible) / CHECKPOINT_STRIDE
    }

    fn downstream_spans_changed(
        &self,
        dirty_from: usize,
        prev_start: usize,
        prev_spans: &[Vec<CodeSpan>],
    ) -> bool {
        let prev_end = prev_start + prev_spans.len();
        let cur_end = self.window_start + self.window_spans.len();
        let overlap_start = (dirty_from + 1).max(self.window_start).max(prev_start);
        let overlap_end = cur_end.min(prev_end);
        for idx in overlap_start..overlap_end {
            if self.window_spans[idx - self.window_start] != prev_spans[idx - prev_start] {
                return true;
            }
        }
        false
    }

    fn parse_range(
        &mut self,
        buffer: &CodeBuffer,
        lines: Range<usize>,
        collect_from: usize,
        state: &mut LineCheckpoint,
        highlighter: &Highlighter<'_>,
        out_spans: &mut Vec<Vec<CodeSpan>>,
    ) {
        let mut line_buf = String::new();
        for idx in lines {
            let text = buffer.line(idx).unwrap_or("");
            let spans = MarkdownHighlighter::highlight_with_states(
                text,
                &mut line_buf,
                &mut state.parse,
                &mut state.highlight,
                highlighter,
                idx >= collect_from,
            );
            #[cfg(test)]
            {
                self.parsed_lines += 1;
            }
            let next_line = idx + 1;
            if next_line.is_multiple_of(CHECKPOINT_STRIDE) {
                self.store_checkpoint(
                    next_line / CHECKPOINT_STRIDE,
                    &state.parse,
                    &state.highlight,
                );
            }
            if idx >= self.line_versions.len() {
                self.line_versions
                    .push(buffer.line_version(idx).unwrap_or(0));
            }
            if idx >= collect_from {
                out_spans.push(spans);
            }
        }
    }

    fn advance_window(
        &mut self,
        buffer: &CodeBuffer,
        anchor_idx: usize,
        visible: Range<usize>,
        highlighter: &Highlighter<'_>,
    ) {
        let anchor_line = anchor_idx * CHECKPOINT_STRIDE;
        let mut state = self.checkpoints[anchor_idx].clone();
        let mut spans = Vec::with_capacity(visible.end.saturating_sub(visible.start));
        self.parse_range(
            buffer,
            anchor_line..visible.end,
            visible.start,
            &mut state,
            highlighter,
            &mut spans,
        );
        self.window_start = visible.start;
        self.window_spans = spans;
        self.end_state = Some((visible.end, state));
    }

    fn scroll_window(
        &mut self,
        buffer: &CodeBuffer,
        visible: Range<usize>,
        highlighter: &Highlighter<'_>,
    ) {
        let prev_start = self.window_start;
        let prev_end = prev_start + self.window_spans.len();
        if visible.start >= prev_start && visible.end <= prev_end {
            return;
        }
        if visible.start >= prev_start
            && visible.start <= prev_end
            && visible.end > prev_end
            && let Some((_, mut state)) = self.end_state.take_if(|(line, _)| *line == prev_end)
        {
            let mut spans = std::mem::take(&mut self.window_spans);
            spans.drain(..(visible.start - prev_start));
            spans.reserve(visible.end - prev_end);
            self.parse_range(
                buffer,
                prev_end..visible.end,
                prev_end,
                &mut state,
                highlighter,
                &mut spans,
            );
            self.window_start = visible.start;
            self.window_spans = spans;
            self.end_state = Some((visible.end, state));
            return;
        }
        if visible.start < prev_start && visible.end > prev_start && visible.end <= prev_end {
            let anchor_idx = (visible.start / CHECKPOINT_STRIDE).min(self.checkpoints.len() - 1);
            let anchor_line = anchor_idx * CHECKPOINT_STRIDE;
            let mut state = self.checkpoints[anchor_idx].clone();
            let mut spans = Vec::with_capacity(visible.end - visible.start);
            self.parse_range(
                buffer,
                anchor_line..prev_start,
                visible.start,
                &mut state,
                highlighter,
                &mut spans,
            );
            let overlap = visible.end - prev_start;
            spans.extend(self.window_spans.drain(..overlap));
            self.window_start = visible.start;
            self.window_spans = spans;
            if visible.end < prev_end {
                self.end_state = None;
            }
            return;
        }
        let anchor_idx = (visible.start / CHECKPOINT_STRIDE).min(self.checkpoints.len() - 1);
        self.advance_window(buffer, anchor_idx, visible, highlighter);
    }

    fn store_checkpoint(&mut self, slot: usize, parse: &ParseState, highlight: &HighlightState) {
        let snap = LineCheckpoint {
            parse: parse.clone(),
            highlight: highlight.clone(),
        };
        if slot < self.checkpoints.len() {
            self.checkpoints[slot] = snap;
        } else {
            debug_assert_eq!(slot, self.checkpoints.len());
            self.checkpoints.push(snap);
        }
    }
}

/// Markdown syntax highlighter for `meridian_toolkit::CodeEditor`.
pub struct MarkdownHighlighter {
    syntax: &'static SyntaxReference,
    generation: Cell<u64>,
    cache: RefCell<HighlighterCache>,
}

impl Default for MarkdownHighlighter {
    fn default() -> Self {
        Self::new()
    }
}

impl MarkdownHighlighter {
    pub fn new() -> Self {
        Self {
            syntax: markdown_syntax(),
            generation: Cell::new(0),
            cache: RefCell::new(HighlighterCache::default()),
        }
    }

    fn highlight_with_states(
        line_text: &str,
        with_nl: &mut String,
        parse: &mut ParseState,
        highlight: &mut HighlightState,
        highlighter: &Highlighter<'_>,
        collect_spans: bool,
    ) -> Vec<CodeSpan> {
        with_nl.clear();
        with_nl.push_str(line_text);
        with_nl.push('\n');
        let Ok(ops) = parse.parse_line(with_nl, &SYNTAX_SET) else {
            return Vec::new();
        };
        let iter =
            syntect::highlighting::HighlightIterator::new(highlight, &ops, with_nl, highlighter);
        if !collect_spans {
            for _ in iter {}
            return Vec::new();
        }
        let mut spans = Vec::new();
        let mut offset = 0usize;
        let max_len = line_text.len();
        for (style, piece) in iter {
            let start = offset.min(max_len);
            let end = (offset + piece.len()).min(max_len);
            offset += piece.len();
            if start < end {
                spans.push(style_to_code_span(start..end, style));
            }
        }
        spans
    }

    fn prepare_after_edit(
        &self,
        cache: &mut HighlighterCache,
        buffer: &CodeBuffer,
        visible: Range<usize>,
        highlighter: &Highlighter<'_>,
    ) -> bool {
        let prev_start = cache.window_start;
        let prev_spans = std::mem::take(&mut cache.window_spans);
        let prev_line_count = cache.line_count;
        let prev_versions_len = cache.line_versions.len();
        let line_count = buffer.line_count();

        let dirty_from = cache.first_dirty_line(buffer, visible.end);
        let anchor_idx = cache.rewind_for_edit(dirty_from, visible.start, self.syntax, highlighter);
        cache.line_versions.truncate(dirty_from);
        cache.buffer_version = buffer.version();
        cache.line_count = line_count;
        cache.advance_window(buffer, anchor_idx, visible.clone(), highlighter);

        prev_line_count != line_count
            || (dirty_from + 1 >= visible.end && prev_versions_len > visible.end)
            || (dirty_from < prev_versions_len
                && cache.downstream_spans_changed(dirty_from, prev_start, &prev_spans))
    }
}

impl SyntaxHighlighter for MarkdownHighlighter {
    fn generation(&self) -> u64 {
        self.generation.get()
    }

    fn prepare(&self, buffer: &CodeBuffer, visible_lines: Range<usize>, dark_mode: bool) {
        let line_count = buffer.line_count();
        let end_line = visible_lines.end.min(line_count);
        let start_visible = visible_lines.start.min(end_line);
        let visible = start_visible..end_line;

        let mut cache = self.cache.borrow_mut();
        let theme_changed = cache.dark_mode != dark_mode || cache.checkpoints.is_empty();
        let buffer_changed = cache.buffer_version != buffer.version();
        if !theme_changed
            && !buffer_changed
            && start_visible >= cache.window_start
            && end_line <= cache.window_start + cache.window_spans.len()
        {
            return;
        }

        let theme = theme_for(dark_mode);
        let highlighter = Highlighter::new(theme);

        if theme_changed {
            cache.reset(dark_mode);
            cache.ensure_root_checkpoint(self.syntax, &highlighter);
            cache.buffer_version = buffer.version();
            cache.line_count = line_count;
            cache.advance_window(buffer, 0, visible, &highlighter);
        } else if !buffer_changed {
            cache.scroll_window(buffer, visible, &highlighter);
        } else if self.prepare_after_edit(&mut cache, buffer, visible, &highlighter) {
            self.generation.set(self.generation.get().wrapping_add(1));
        }
    }

    fn highlight_line(&self, line_idx: usize, line_text: &str, dark_mode: bool) -> Vec<CodeSpan> {
        {
            let cache = self.cache.borrow();
            if cache.dark_mode == dark_mode
                && line_idx >= cache.window_start
                && let Some(spans) = cache.window_spans.get(line_idx - cache.window_start)
            {
                return spans.clone();
            }
        }
        let theme = theme_for(dark_mode);
        let highlighter = Highlighter::new(theme);
        let mut parse = ParseState::new(self.syntax);
        let mut highlight = HighlightState::new(&highlighter, ScopeStack::new());
        let mut buf = String::new();
        Self::highlight_with_states(
            line_text,
            &mut buf,
            &mut parse,
            &mut highlight,
            &highlighter,
            true,
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lang_candidates_maps_aliases() {
        assert_eq!(lang_candidates("rust"), vec!["rust"]);
        assert_eq!(lang_candidates("rs"), vec!["rs", "rust"]);
        assert_eq!(lang_candidates("JavaScript"), vec!["javascript", "js"]);
        assert_eq!(lang_candidates("python extra-flag"), vec!["python", "py"]);
        assert_eq!(lang_candidates("bash"), vec!["bash", "sh"]);
        assert_eq!(lang_candidates("c++"), vec!["c++", "cpp"]);
        assert!(lang_candidates("").is_empty());
        assert!(lang_candidates("   ").is_empty());
    }

    #[test]
    fn markdown_highlighter_produces_spans_for_headings_and_code() {
        let hl = MarkdownHighlighter::new();
        let buffer = CodeBuffer::from_str("# Heading\n\n**bold** and `code`\n");
        hl.prepare(&buffer, 0..3, false);
        let heading = hl.highlight_line(0, "# Heading", false);
        assert!(!heading.is_empty());
        let body = hl.highlight_line(2, "**bold** and `code`", false);
        assert!(!body.is_empty());
        assert!(
            body.iter()
                .all(|span| span.range.end <= "**bold** and `code`".len())
        );
    }

    #[test]
    fn fenced_code_highlighting_covers_rust_in_light_and_dark() {
        let code = "fn main() {\n    let x = 42;\n}";
        let light = highlight_code_runs(code, "rust", false);
        let dark = highlight_code_runs(code, "rust", true);
        assert!(!light.is_empty());
        assert!(!dark.is_empty());
        assert_ne!(light[0].style.color, dark[0].style.color);
    }

    #[test]
    fn document_code_highlights_match_fenced_blocks_in_order() {
        let doc = "Intro\n\n```rust\nfn a() {}\n```\n\n```json\n{\"k\": 1}\n```\n";
        let runs = code_highlights_for_document(doc, false);
        assert_eq!(runs.len(), 2);
        assert!(!runs[0].is_empty());
        assert!(!runs[1].is_empty());
    }

    #[test]
    fn fenced_code_edit_updates_downstream_lines_and_scroll_preserves_checkpoints() {
        use std::fmt::Write;
        let mut src = String::from("Intro line\n# Heading\n**bold text**\n");
        for idx in 0..140 {
            let _ = writeln!(src, "Paragraph line {idx} with **bold**.");
        }
        let mut buffer = CodeBuffer::from_str(&src);
        let hl = MarkdownHighlighter::new();

        hl.prepare(&buffer, 96..130, false);
        let checkpoints_deep = hl.cache.borrow().checkpoints.len();
        let gen_before = hl.generation();
        assert!(checkpoints_deep >= 4);

        hl.prepare(&buffer, 0..10, false);
        assert_eq!(hl.generation(), gen_before);
        assert_eq!(hl.cache.borrow().checkpoints.len(), checkpoints_deep);

        let heading_before = hl.highlight_line(1, buffer.line(1).unwrap(), false);
        buffer.set_cursor(0, 0);
        buffer.insert("```\n");
        hl.prepare(&buffer, 0..10, false);
        assert!(hl.generation() > gen_before);
        let heading_in_fence = hl.highlight_line(2, buffer.line(2).unwrap(), false);
        assert_ne!(heading_before, heading_in_fence);
    }

    #[test]
    fn cached_code_runs_return_shared_rc_for_identical_blocks() {
        let code = "pub fn cached() -> usize { 42 }";
        let first = highlight_code_runs_cached(code, "rust", false);
        let second = highlight_code_runs_cached(code, "rust", false);
        assert!(Rc::ptr_eq(&first, &second));
    }

    fn assert_window_matches_cold(
        hl: &MarkdownHighlighter,
        buffer: &CodeBuffer,
        window: Range<usize>,
        dark: bool,
    ) {
        let cold = MarkdownHighlighter::new();
        cold.prepare(buffer, window.clone(), dark);
        for line_idx in window {
            let text = buffer.line(line_idx).unwrap();
            assert_eq!(
                hl.highlight_line(line_idx, text, dark),
                cold.highlight_line(line_idx, text, dark),
                "span mismatch on line {line_idx}"
            );
        }
    }

    #[test]
    fn incremental_forward_scroll_matches_cold_and_skips_overlapping_lines() {
        use std::fmt::Write;
        let mut src = String::new();
        for idx in 0..180 {
            if idx % 24 == 4 {
                src.push_str("```rust\n");
            } else if idx % 24 == 9 {
                src.push_str("```\n");
            } else if (5..9).contains(&(idx % 24)) {
                let _ = writeln!(src, "pub fn line_{idx}() -> usize {{ {idx} }}");
            } else {
                let _ = writeln!(src, "Paragraph {idx} with **bold** and `code`.");
            }
        }
        let buffer = CodeBuffer::from_str(&src);
        let hl = MarkdownHighlighter::new();

        hl.prepare(&buffer, 10..50, true);
        assert_window_matches_cold(&hl, &buffer, 10..50, true);

        let before = hl.cache.borrow().parsed_lines;
        hl.prepare(&buffer, 15..55, true);
        assert_eq!(hl.cache.borrow().parsed_lines - before, 5);
        assert_window_matches_cold(&hl, &buffer, 15..55, true);

        let before = hl.cache.borrow().parsed_lines;
        hl.prepare(&buffer, 20..60, true);
        assert_eq!(hl.cache.borrow().parsed_lines - before, 5);
        assert_window_matches_cold(&hl, &buffer, 20..60, true);

        let before = hl.cache.borrow().parsed_lines;
        hl.prepare(&buffer, 25..50, true);
        assert_eq!(hl.cache.borrow().parsed_lines - before, 0);
        assert_window_matches_cold(&hl, &buffer, 25..50, true);

        let before = hl.cache.borrow().parsed_lines;
        hl.prepare(&buffer, 60..100, true);
        assert_eq!(hl.cache.borrow().parsed_lines - before, 40);
        assert_window_matches_cold(&hl, &buffer, 60..100, true);

        let before = hl.cache.borrow().parsed_lines;
        hl.prepare(&buffer, 56..96, true);
        assert!(hl.cache.borrow().parsed_lines - before < 32);
        assert_window_matches_cold(&hl, &buffer, 56..96, true);
    }
}
