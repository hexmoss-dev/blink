//! Pure-Rust syntax highlighting via `syntect` for the Markdown source editor,
//! live-preview fenced code blocks, and HTML/PDF exports.

mod cache;
mod markdown;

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
    highlighting::{FontStyle, Highlighter, Theme, ThemeSet},
    parsing::{SyntaxReference, SyntaxSet},
    util::LinesWithEndings,
};

use self::{
    cache::HighlighterCache,
    markdown::{BlockState, highlight_markdown_line},
};
use crate::markdown::{self as md, CodeRun, CodeStyle};

const LIGHT_THEME: &str = "InspiredGitHub";
const DARK_THEME: &str = "base16-ocean.dark";
const MAX_CODE_BLOCK_CACHE: usize = 512;

static SYNTAX_SET: LazyLock<SyntaxSet> = LazyLock::new(SyntaxSet::load_defaults_newlines);
static THEME_SET: LazyLock<ThemeSet> = LazyLock::new(ThemeSet::load_defaults);
static LIGHT_HIGHLIGHTER: LazyLock<Highlighter<'static>> =
    LazyLock::new(|| Highlighter::new(theme_for(false)));
static DARK_HIGHLIGHTER: LazyLock<Highlighter<'static>> =
    LazyLock::new(|| Highlighter::new(theme_for(true)));

fn theme_for(dark: bool) -> &'static Theme {
    let name = if dark { DARK_THEME } else { LIGHT_THEME };
    THEME_SET
        .themes
        .get(name)
        .or_else(|| THEME_SET.themes.values().next())
        .expect("syntect default themes are compiled in")
}

fn cached_highlighter(dark: bool) -> &'static Highlighter<'static> {
    if dark {
        &DARK_HIGHLIGHTER
    } else {
        &LIGHT_HIGHLIGHTER
    }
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

/// Highlights a fenced code block for live preview or HTML/PDF export.
pub fn highlight_code_runs(code: &str, info: &str, dark: bool) -> Vec<CodeRun> {
    highlight_code_runs_cached(code, info, dark)
        .as_ref()
        .clone()
}

type CodeBlockCache = HashMap<(u64, bool), (String, String, Rc<Vec<CodeRun>>)>;

/// Highlights a fenced code block using a bounded thread-local cache so
/// editing prose elsewhere in a document skips re-running `syntect` on
/// unchanged code fences.
pub fn highlight_code_runs_cached(code: &str, info: &str, dark: bool) -> Rc<Vec<CodeRun>> {
    thread_local! {
        static CACHE: RefCell<CodeBlockCache> = RefCell::new(HashMap::new());
    }
    let key = (code_info_hash(code, info), dark);
    CACHE.with_borrow_mut(|cache| {
        if let Some((cached_info, cached_code, runs)) = cache.get(&key)
            && cached_info == info
            && cached_code == code
        {
            return Rc::clone(runs);
        }
        let runs = Rc::new(compute_code_runs(code, info, dark));
        if cache.len() >= MAX_CODE_BLOCK_CACHE {
            cache.clear();
        }
        cache.insert(key, (info.to_owned(), code.to_owned(), Rc::clone(&runs)));
        runs
    })
}

fn compute_code_runs(code: &str, info: &str, dark: bool) -> Vec<CodeRun> {
    let Some(syntax) = resolve_syntax(info) else {
        return Vec::new();
    };
    let theme = theme_for(dark);
    let mut highlighter = HighlightLines::new(syntax, theme);
    let mut runs: Vec<CodeRun> = Vec::new();
    let mut offset = 0usize;

    for line in LinesWithEndings::from(code) {
        let Ok(regions) = highlighter.highlight_line(line, &SYNTAX_SET) else {
            offset += line.len();
            continue;
        };
        for (style, piece) in regions {
            let end = offset + piece.len();
            if !piece.is_empty() {
                let code_style = CodeStyle {
                    color: Some((style.foreground.r, style.foreground.g, style.foreground.b)),
                    bold: style.font_style.contains(FontStyle::BOLD),
                    italic: style.font_style.contains(FontStyle::ITALIC),
                };
                if let Some(last) = runs.last_mut()
                    && last.range.end == offset
                    && last.style == code_style
                {
                    last.range.end = end;
                } else {
                    runs.push(CodeRun {
                        range: offset..end,
                        style: code_style,
                    });
                }
            }
            offset = end;
        }
    }
    runs
}

fn code_info_hash(code: &str, info: &str) -> u64 {
    let mut hasher = DefaultHasher::new();
    info.hash(&mut hasher);
    code.hash(&mut hasher);
    hasher.finish()
}

/// Syntax highlights every code block in `text` in document order for HTML/PDF export.
pub fn code_highlights_for_document(text: &str, dark: bool) -> Vec<Vec<CodeRun>> {
    let mut blocks = Vec::new();
    let mut active: Option<(String, String)> = None;
    for (event, _) in md::events(text) {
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
                    blocks.push(highlight_code_runs(md::shown_code(&code), &info, dark));
                }
            }
            _ => {}
        }
    }
    blocks
}

/// Markdown syntax highlighter for `meridian_toolkit::CodeEditor`.
pub struct MarkdownHighlighter {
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
            generation: Cell::new(0),
            cache: RefCell::new(HighlighterCache::default()),
        }
    }

    fn prepare_after_edit(
        cache: &mut HighlighterCache,
        buffer: &CodeBuffer,
        visible: Range<usize>,
        dark_mode: bool,
    ) -> bool {
        let mut prev = cache.take_window();
        let prev_line_count = cache.line_count;
        let prev_versions_len = cache.line_versions.len();
        let line_count = buffer.line_count();

        let dirty_from = cache.first_dirty_line(buffer, visible.end);
        cache.buffer_version = buffer.version();
        cache.line_count = line_count;
        if prev_line_count == line_count
            && let Some(downstream) =
                cache.try_converging_edit(buffer, visible.clone(), dirty_from, &mut prev, dark_mode)
        {
            return downstream;
        }
        let anchor_idx = cache.rewind_for_edit(dirty_from, visible.start);
        cache.line_versions.truncate(dirty_from);
        cache.advance_window(buffer, anchor_idx, visible.clone(), dark_mode);

        prev_line_count != line_count
            || (dirty_from + 1 >= visible.end && prev_versions_len > visible.end)
            || (dirty_from < prev_versions_len
                && cache.downstream_spans_changed(dirty_from, prev.start, &prev.spans))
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

        if theme_changed {
            cache.reset(dark_mode);
            cache.ensure_root_checkpoint();
            cache.buffer_version = buffer.version();
            cache.line_count = line_count;
            cache.advance_window(buffer, 0, visible, dark_mode);
        } else if !buffer_changed {
            cache.scroll_window(buffer, visible, dark_mode);
        } else if Self::prepare_after_edit(&mut cache, buffer, visible, dark_mode) {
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
        let mut state = BlockState::Normal;
        let mut buf = String::new();
        let mut hl_state = None;
        highlight_markdown_line(
            line_text,
            &mut buf,
            &mut state,
            &mut hl_state,
            dark_mode,
            true,
        )
    }
}

#[cfg(test)]
mod tests;
