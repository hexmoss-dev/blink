use std::ops::Range;

use meridian_toolkit::CodeSpan;
use syntect::{
    highlighting::{FontStyle, HighlightState, Style as SyntectStyle},
    parsing::{ParseState, ScopeStack},
};

use super::{SYNTAX_SET, cached_highlighter, resolve_syntax};

/// Caps per-line prose and syntect highlighting so multi-megabyte minified
/// lines do not stall the UI thread.
const MAX_HIGHLIGHT_LINE_BYTES: usize = 16 * 1024;

#[derive(Clone, Default, PartialEq, Eq)]
pub(super) enum BlockState {
    #[default]
    Normal,
    MathBlock,
    FencePlain {
        marker: u8,
        len: usize,
    },
    FenceCode {
        marker: u8,
        len: usize,
        parse: ParseState,
        scopes: ScopeStack,
    },
}

#[derive(Clone, Copy)]
struct MarkdownPalette {
    heading: [f32; 4],
    fence: [f32; 4],
    code: [f32; 4],
    quote: [f32; 4],
    marker: [f32; 4],
    link_text: [f32; 4],
    link_url: [f32; 4],
    math: [f32; 4],
    rule: [f32; 4],
    strike: [f32; 4],
}

const LIGHT_PALETTE: MarkdownPalette = MarkdownPalette {
    heading: [0.10, 0.36, 0.56, 1.0],
    fence: [0.46, 0.32, 0.56, 1.0],
    code: [0.58, 0.27, 0.16, 1.0],
    quote: [0.34, 0.45, 0.38, 1.0],
    marker: [0.09, 0.46, 0.49, 1.0],
    link_text: [0.08, 0.46, 0.50, 1.0],
    link_url: [0.42, 0.47, 0.54, 1.0],
    math: [0.48, 0.28, 0.50, 1.0],
    rule: [0.50, 0.54, 0.58, 1.0],
    strike: [0.48, 0.51, 0.55, 1.0],
};

const DARK_PALETTE: MarkdownPalette = MarkdownPalette {
    heading: [0.53, 0.76, 0.94, 1.0],
    fence: [0.76, 0.62, 0.85, 1.0],
    code: [0.90, 0.68, 0.50, 1.0],
    quote: [0.60, 0.74, 0.64, 1.0],
    marker: [0.44, 0.78, 0.80, 1.0],
    link_text: [0.44, 0.78, 0.82, 1.0],
    link_url: [0.62, 0.68, 0.74, 1.0],
    math: [0.80, 0.64, 0.84, 1.0],
    rule: [0.54, 0.58, 0.64, 1.0],
    strike: [0.58, 0.62, 0.67, 1.0],
};

fn palette_for(dark: bool) -> &'static MarkdownPalette {
    if dark { &DARK_PALETTE } else { &LIGHT_PALETTE }
}

fn leading_spaces(bytes: &[u8]) -> usize {
    bytes.iter().take(4).take_while(|&&b| b == b' ').count()
}

fn parse_fence_open(line: &str) -> Option<(u8, usize, &str)> {
    let bytes = line.as_bytes();
    let indent = leading_spaces(bytes);
    if indent > 3 || indent >= bytes.len() {
        return None;
    }
    let marker = bytes[indent];
    if marker != b'`' && marker != b'~' {
        return None;
    }
    let len = bytes[indent..].iter().take_while(|&&b| b == marker).count();
    if len < 3 {
        return None;
    }
    let info = line[indent + len..].trim();
    if marker == b'`' && info.contains('`') {
        return None;
    }
    Some((marker, len, info))
}

fn is_fence_close(line: &str, marker: u8, min_len: usize) -> bool {
    let bytes = line.as_bytes();
    let indent = leading_spaces(bytes);
    if indent > 3 || indent >= bytes.len() || bytes[indent] != marker {
        return false;
    }
    let count = bytes[indent..].iter().take_while(|&&b| b == marker).count();
    count >= min_len && line[indent + count..].trim().is_empty()
}

fn is_thematic_break(line: &str) -> bool {
    let trimmed = line.trim();
    let mut marker: Option<u8> = None;
    let mut count = 0usize;
    for &b in trimmed.as_bytes() {
        if b == b' ' || b == b'\t' {
            continue;
        }
        if matches!(b, b'-' | b'*' | b'_') && marker.is_none_or(|m| m == b) {
            marker = Some(b);
            count += 1;
        } else {
            return false;
        }
    }
    count >= 3
}

pub(super) fn highlight_markdown_line(
    line: &str,
    with_nl: &mut String,
    state: &mut BlockState,
    hl_state: &mut Option<HighlightState>,
    dark_mode: bool,
    collect_spans: bool,
) -> Vec<CodeSpan> {
    let palette = palette_for(dark_mode);
    match state {
        BlockState::Normal => {
            *hl_state = None;
            highlight_normal_line(line, state, palette, collect_spans)
        }
        BlockState::MathBlock => {
            *hl_state = None;
            if line.trim() == "$$" {
                *state = BlockState::Normal;
            }
            if collect_spans && !line.is_empty() {
                vec![CodeSpan::new(0..line.len()).color(palette.math)]
            } else {
                Vec::new()
            }
        }
        BlockState::FencePlain { marker, len } => {
            *hl_state = None;
            if is_fence_close(line, *marker, *len) {
                *state = BlockState::Normal;
                return if collect_spans && !line.is_empty() {
                    vec![CodeSpan::new(0..line.len()).color(palette.fence)]
                } else {
                    Vec::new()
                };
            }
            if collect_spans && !line.is_empty() {
                vec![CodeSpan::new(0..line.len()).color(palette.code)]
            } else {
                Vec::new()
            }
        }
        BlockState::FenceCode {
            marker,
            len,
            parse,
            scopes,
        } => {
            if is_fence_close(line, *marker, *len) {
                *state = BlockState::Normal;
                *hl_state = None;
                return if collect_spans && !line.is_empty() {
                    vec![CodeSpan::new(0..line.len()).color(palette.fence)]
                } else {
                    Vec::new()
                };
            }
            highlight_syntect_line(
                line,
                with_nl,
                parse,
                scopes,
                hl_state,
                dark_mode,
                collect_spans,
            )
        }
    }
}

fn highlight_normal_line(
    line: &str,
    state: &mut BlockState,
    palette: &MarkdownPalette,
    collect_spans: bool,
) -> Vec<CodeSpan> {
    if let Some((marker, len, info)) = parse_fence_open(line) {
        *state = match resolve_syntax(info) {
            Some(syntax) => BlockState::FenceCode {
                marker,
                len,
                parse: ParseState::new(syntax),
                scopes: ScopeStack::new(),
            },
            None => BlockState::FencePlain { marker, len },
        };
        return if collect_spans && !line.is_empty() {
            vec![CodeSpan::new(0..line.len()).color(palette.fence)]
        } else {
            Vec::new()
        };
    }
    if line.trim() == "$$" {
        *state = BlockState::MathBlock;
        return if collect_spans && !line.is_empty() {
            vec![CodeSpan::new(0..line.len()).color(palette.math)]
        } else {
            Vec::new()
        };
    }
    if !collect_spans || line.is_empty() {
        return Vec::new();
    }
    scan_markdown_prose(line, palette)
}

fn scan_markdown_prose(line: &str, palette: &MarkdownPalette) -> Vec<CodeSpan> {
    if line.len() > MAX_HIGHLIGHT_LINE_BYTES {
        return Vec::new();
    }
    let bytes = line.as_bytes();
    let indent = leading_spaces(bytes);
    if indent <= 3 && indent < bytes.len() && bytes[indent] == b'#' {
        let hashes = bytes[indent..].iter().take_while(|&&b| b == b'#').count();
        if (1..=6).contains(&hashes)
            && bytes
                .get(indent + hashes)
                .is_none_or(|&b| b == b' ' || b == b'\t')
        {
            return vec![CodeSpan::new(0..line.len()).color(palette.heading).bold()];
        }
    }
    if is_thematic_break(line) {
        return vec![CodeSpan::new(0..line.len()).color(palette.rule)];
    }

    let mut spans = Vec::new();
    let body_start = scan_line_prefix(line, palette, &mut spans);
    scan_inline(line, body_start, palette, &mut spans);
    spans
}

fn scan_line_prefix(line: &str, palette: &MarkdownPalette, spans: &mut Vec<CodeSpan>) -> usize {
    let bytes = line.as_bytes();
    let mut pos = bytes
        .iter()
        .take_while(|&&b| b == b' ' || b == b'\t')
        .count();
    if pos < bytes.len() && bytes[pos] == b'>' {
        let end = (pos + 1).min(bytes.len());
        spans.push(CodeSpan::new(pos..end).color(palette.quote).bold());
        pos = end;
        if bytes.get(pos) == Some(&b' ') {
            pos += 1;
        }
        if pos < line.len() {
            spans.push(CodeSpan::new(pos..line.len()).color(palette.quote).italic());
        }
        return line.len();
    }
    if let Some(marker_end) = scan_list_marker(bytes, pos) {
        spans.push(CodeSpan::new(pos..marker_end).color(palette.marker).bold());
        return marker_end;
    }
    pos
}

fn scan_list_marker(bytes: &[u8], pos: usize) -> Option<usize> {
    let first = *bytes.get(pos)?;
    if matches!(first, b'-' | b'*' | b'+') && matches!(bytes.get(pos + 1), Some(b' ' | b'\t')) {
        let after = pos + 2;
        if bytes.get(after..after + 4).is_some_and(|box_s| {
            box_s[0] == b'['
                && matches!(box_s[1], b' ' | b'x' | b'X')
                && box_s[2] == b']'
                && box_s[3] == b' '
        }) {
            return Some(after + 3);
        }
        return Some(pos + 1);
    }
    if first.is_ascii_digit() {
        let mut end = pos;
        while end < bytes.len() && bytes[end].is_ascii_digit() {
            end += 1;
        }
        if matches!(bytes.get(end), Some(b'.' | b')'))
            && matches!(bytes.get(end + 1), Some(b' ' | b'\t'))
        {
            return Some(end + 1);
        }
    }
    None
}

#[derive(Default)]
struct InlineMissMask(u16);

impl InlineMissMask {
    const SINGLE_TICK: u16 = 1 << 0;
    const SINGLE_DOLLAR: u16 = 1 << 1;
    const DOUBLE_DOLLAR: u16 = 1 << 2;
    const CLOSE_BRACKET: u16 = 1 << 3;
    const CLOSE_PAREN: u16 = 1 << 4;
    const STAR: u16 = 1 << 5;
    const DOUBLE_STAR: u16 = 1 << 6;
    const UNDERSCORE: u16 = 1 << 7;
    const DOUBLE_UNDERSCORE: u16 = 1 << 8;
    const DOUBLE_TILDE: u16 = 1 << 9;

    fn has(&self, bit: u16) -> bool {
        (self.0 & bit) != 0
    }

    fn set(&mut self, bit: u16) {
        self.0 |= bit;
    }
}

fn scan_inline(line: &str, mut pos: usize, palette: &MarkdownPalette, spans: &mut Vec<CodeSpan>) {
    let bytes = line.as_bytes();
    let len = bytes.len();
    let mut miss = InlineMissMask::default();
    while pos < len {
        match bytes[pos] {
            b'\\' => pos = (pos + 2).min(len),
            b'`' => pos = scan_code_span(bytes, pos, palette, spans, &mut miss),
            b'$' => pos = scan_math_span(bytes, pos, palette, spans, &mut miss),
            b'[' | b'!' => pos = scan_link_span(bytes, pos, palette, spans, &mut miss),
            b'*' | b'_' | b'~' => pos = scan_delim_span(bytes, pos, palette, spans, &mut miss),
            _ => pos += 1,
        }
    }
}

fn scan_code_span(
    bytes: &[u8],
    start: usize,
    palette: &MarkdownPalette,
    spans: &mut Vec<CodeSpan>,
    miss: &mut InlineMissMask,
) -> usize {
    let ticks = bytes[start..].iter().take_while(|&&b| b == b'`').count();
    if ticks == 1 && miss.has(InlineMissMask::SINGLE_TICK) {
        return start + 1;
    }
    let mut cur = start + ticks;
    while cur < bytes.len() {
        if bytes[cur] == b'`' {
            let run = bytes[cur..].iter().take_while(|&&b| b == b'`').count();
            if run == ticks {
                let end = cur + run;
                spans.push(CodeSpan::new(start..end).color(palette.code));
                return end;
            }
            cur += run;
        } else {
            cur += 1;
        }
    }
    if ticks == 1 {
        miss.set(InlineMissMask::SINGLE_TICK);
    }
    start + ticks
}

fn scan_math_span(
    bytes: &[u8],
    start: usize,
    palette: &MarkdownPalette,
    spans: &mut Vec<CodeSpan>,
    miss: &mut InlineMissMask,
) -> usize {
    let double = bytes.get(start + 1) == Some(&b'$');
    let delim = if double { 2 } else { 1 };
    let bit = if double {
        InlineMissMask::DOUBLE_DOLLAR
    } else {
        InlineMissMask::SINGLE_DOLLAR
    };
    if miss.has(bit) || miss.has(InlineMissMask::SINGLE_DOLLAR) {
        return start + delim;
    }
    let mut cur = start + delim;
    while cur < bytes.len() {
        if bytes[cur] == b'\\' {
            cur += 2;
            continue;
        }
        if bytes[cur] == b'$' && (!double || bytes.get(cur + 1) == Some(&b'$')) {
            let end = cur + delim;
            spans.push(CodeSpan::new(start..end).color(palette.math));
            return end;
        }
        cur += 1;
    }
    miss.set(bit);
    start + delim
}

fn scan_link_span(
    bytes: &[u8],
    start: usize,
    palette: &MarkdownPalette,
    spans: &mut Vec<CodeSpan>,
    miss: &mut InlineMissMask,
) -> usize {
    let open_bracket = if bytes[start] == b'!' {
        if bytes.get(start + 1) != Some(&b'[') {
            return start + 1;
        }
        start + 1
    } else {
        start
    };
    if miss.has(InlineMissMask::CLOSE_BRACKET) {
        return open_bracket + 1;
    }
    let Some(rel_close) = bytes[open_bracket + 1..].iter().position(|&b| b == b']') else {
        miss.set(InlineMissMask::CLOSE_BRACKET);
        return open_bracket + 1;
    };
    let close_bracket = open_bracket + 1 + rel_close;
    if bytes.get(close_bracket + 1) != Some(&b'(') {
        return open_bracket + 1;
    }
    if miss.has(InlineMissMask::CLOSE_PAREN) {
        return open_bracket + 1;
    }
    let Some(rel_paren) = bytes[close_bracket + 2..].iter().position(|&b| b == b')') else {
        miss.set(InlineMissMask::CLOSE_PAREN);
        return open_bracket + 1;
    };
    let close_paren = close_bracket + 2 + rel_paren;
    spans.push(CodeSpan::new(start..close_bracket + 1).color(palette.link_text));
    spans.push(
        CodeSpan::new(close_bracket + 1..close_paren + 1)
            .color(palette.link_url)
            .italic(),
    );
    close_paren + 1
}

fn scan_delim_span(
    bytes: &[u8],
    start: usize,
    palette: &MarkdownPalette,
    spans: &mut Vec<CodeSpan>,
    miss: &mut InlineMissMask,
) -> usize {
    let ch = bytes[start];
    let doubled = bytes.get(start + 1) == Some(&ch);
    let width = if doubled { 2 } else { 1 };
    if ch == b'~' && !doubled {
        return start + 1;
    }
    let bit = match (ch, doubled) {
        (b'*', false) => InlineMissMask::STAR,
        (b'*', true) => InlineMissMask::DOUBLE_STAR,
        (b'_', false) => InlineMissMask::UNDERSCORE,
        (b'_', true) => InlineMissMask::DOUBLE_UNDERSCORE,
        _ => InlineMissMask::DOUBLE_TILDE,
    };
    if miss.has(bit) {
        return start + width;
    }
    let mut cur = start + width;
    if cur >= bytes.len() || bytes[cur] == b' ' {
        return start + width;
    }
    while cur + width <= bytes.len() {
        if bytes[cur] == b'\\' {
            cur += 2;
            continue;
        }
        if bytes[cur] == ch && (!doubled || bytes[cur + 1] == ch) && bytes[cur - 1] != b' ' {
            let end = cur + width;
            let span = if ch == b'~' {
                CodeSpan::new(start..end).color(palette.strike)
            } else if doubled {
                CodeSpan::new(start..end).bold()
            } else {
                CodeSpan::new(start..end).italic()
            };
            spans.push(span);
            return end;
        }
        cur += 1;
    }
    miss.set(bit);
    start + width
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

fn highlight_syntect_line(
    line_text: &str,
    with_nl: &mut String,
    parse: &mut ParseState,
    scopes: &mut ScopeStack,
    hl_state: &mut Option<HighlightState>,
    dark_mode: bool,
    collect_spans: bool,
) -> Vec<CodeSpan> {
    if line_text.len() > MAX_HIGHLIGHT_LINE_BYTES {
        return Vec::new();
    }
    with_nl.clear();
    with_nl.push_str(line_text);
    with_nl.push('\n');
    let Ok(ops) = parse.parse_line(with_nl, &SYNTAX_SET) else {
        return Vec::new();
    };
    if !collect_spans {
        *hl_state = None;
        for (_, op) in ops {
            let _ = scopes.apply(&op);
        }
        return Vec::new();
    }
    let highlighter = cached_highlighter(dark_mode);
    let active = hl_state.get_or_insert_with(|| HighlightState::new(highlighter, scopes.clone()));
    let iter = syntect::highlighting::HighlightIterator::new(active, &ops, with_nl, highlighter);
    let mut spans = Vec::new();
    let mut pending: Option<(Range<usize>, SyntectStyle)> = None;
    let mut offset = 0usize;
    let max_len = line_text.len();
    for (style, piece) in iter {
        let start = offset.min(max_len);
        let end = (offset + piece.len()).min(max_len);
        offset += piece.len();
        if start >= end {
            continue;
        }
        if let Some((range, prev_style)) = pending.as_mut()
            && range.end == start
            && prev_style.foreground == style.foreground
            && prev_style.font_style == style.font_style
        {
            range.end = end;
        } else if let Some((range, prev_style)) = pending.replace((start..end, style)) {
            spans.push(style_to_code_span(range, prev_style));
        }
    }
    if let Some((range, prev_style)) = pending {
        spans.push(style_to_code_span(range, prev_style));
    }
    *scopes = active.path.clone();
    spans
}
