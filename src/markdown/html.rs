use std::{borrow::Cow, fmt::Write as _, ops::Range};

use pulldown_cmark::{Event, Tag, TagEnd};

use super::EmojiFilter;

/// What stands in the text of a raw HTML chunk for a tag that [`html_parts`] keeps, and for
/// a `<br>`, until the text is cut at it.
const TAG_MARK: char = '\u{FDD0}';
const BREAK_MARK: char = '\u{FDD1}';

/// The most characters an emoji sequence can span.
const EMOJI_MAX_CHARS: usize = 10;

type Attributes = Vec<(String, String)>;

pub(super) fn html_tags(chunk: &str, name: &str) -> Vec<(Range<usize>, Attributes)> {
    let lower = chunk.to_ascii_lowercase();
    let opening = format!("<{name}");
    let mut tags = Vec::new();
    let mut from = 0;
    while let Some(at) = lower[from..].find(&opening) {
        let start = from + at;
        from = start + opening.len();
        if !lower[from..].starts_with(|c: char| c.is_ascii_whitespace() || c == '/' || c == '>') {
            continue;
        }
        let mut attributes = Vec::new();
        let mut rest = &chunk[from..];
        let end = loop {
            rest = rest.trim_start_matches(|c: char| c.is_ascii_whitespace() || c == '/');
            if rest.is_empty() {
                break None;
            }
            if let Some(after) = rest.strip_prefix('>') {
                break Some(chunk.len() - after.len());
            }
            let name_length = rest
                .find(|c: char| c.is_ascii_whitespace() || matches!(c, '=' | '>' | '/'))
                .unwrap_or(rest.len());
            let attr_name = rest[..name_length].to_ascii_lowercase();
            rest = rest[name_length..].trim_start();
            let mut value = String::new();
            if let Some(after) = rest.strip_prefix('=') {
                rest = after.trim_start();
                let (raw, remainder) = if let Some(quote @ ('"' | '\'')) = rest.chars().next() {
                    match rest[1..].find(quote) {
                        Some(length) => (&rest[1..=length], &rest[length + 2..]),
                        None => (&rest[1..], ""),
                    }
                } else {
                    let length = rest
                        .find(|c: char| c.is_ascii_whitespace() || c == '>')
                        .unwrap_or(rest.len());
                    (&rest[..length], &rest[length..])
                };
                value = decode_entities(raw);
                rest = remainder;
            }
            attributes.push((attr_name, value));
        };
        let Some(end) = end else {
            break;
        };
        tags.push((start..end, attributes));
        from = end;
    }
    tags
}

/// A piece of a raw HTML chunk understood by the preview and exports.
#[derive(Debug, PartialEq, Eq)]
pub enum HtmlPart {
    Text(String),
    DetailsStart { open: bool },
    DetailsEnd,
    SummaryStart,
    SummaryEnd,
    StyleStart(HtmlStyle),
    StyleEnd(HtmlStyle),
    BlockStart(HtmlBlock),
    BlockEnd { paragraph: bool },
}

/// A `<p>`, `<div>`, or `<center>` element.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct HtmlBlock {
    pub align: Option<HtmlAlign>,
    pub paragraph: bool,
}

/// Horizontal alignment set by raw HTML.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HtmlAlign {
    Center,
    Right,
}

impl HtmlAlign {
    fn from_attribute(value: &str) -> Option<Self> {
        match value.trim().to_ascii_lowercase().as_str() {
            "center" | "middle" => Some(Self::Center),
            "right" => Some(Self::Right),
            _ => None,
        }
    }
}

/// Tracks raw HTML elements opened across Markdown blocks, scoping closures to containers.
#[derive(Debug)]
pub struct OpenHtml<T> {
    open: Vec<(T, usize)>,
    depth: usize,
}

impl<T> Default for OpenHtml<T> {
    fn default() -> Self {
        Self {
            open: Vec::new(),
            depth: 0,
        }
    }
}

impl<T> OpenHtml<T> {
    pub fn iter(&self) -> impl DoubleEndedIterator<Item = &T> {
        self.open.iter().map(|(element, _)| element)
    }

    pub fn open(&mut self, element: T) {
        self.open.push((element, self.depth));
    }

    pub fn close(&mut self, innermost: bool, is: impl Fn(&T) -> bool) -> Vec<T> {
        let accepted = |(element, depth): &(T, usize)| *depth == self.depth && is(element);
        let index = if innermost {
            self.open.iter().rposition(accepted)
        } else {
            self.open.iter().position(accepted)
        };
        index.map_or_else(Vec::new, |index| self.close_from(index))
    }

    pub fn follow(&mut self, event: &Event) -> Vec<T> {
        match event {
            Event::Start(
                Tag::BlockQuote(_)
                | Tag::Item
                | Tag::FootnoteDefinition(_)
                | Tag::DefinitionListDefinition,
            ) => {
                self.depth += 1;
                Vec::new()
            }
            Event::End(
                TagEnd::BlockQuote(_)
                | TagEnd::Item
                | TagEnd::FootnoteDefinition
                | TagEnd::DefinitionListDefinition,
            ) => {
                let depth = self.depth;
                self.depth = depth.saturating_sub(1);
                let index = self
                    .open
                    .iter()
                    .position(|(_, opened)| *opened >= depth)
                    .unwrap_or(self.open.len());
                self.close_from(index)
            }
            _ => Vec::new(),
        }
    }

    pub fn close_all(&mut self) -> Vec<T> {
        self.close_from(0)
    }

    fn close_from(&mut self, index: usize) -> Vec<T> {
        let mut closed: Vec<T> = self
            .open
            .split_off(index)
            .into_iter()
            .map(|(element, _)| element)
            .collect();
        closed.reverse();
        closed
    }
}

/// Inline text styles recognized from raw HTML tags.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HtmlStyle {
    Bold,
    Italic,
    Strikethrough,
    Underline,
    Code,
    Keyboard,
    Superscript,
    Subscript,
    Mark,
}

impl HtmlStyle {
    fn named(name: &str) -> Option<Self> {
        Some(match name {
            "b" | "strong" => Self::Bold,
            "i" | "em" => Self::Italic,
            "s" | "del" | "strike" => Self::Strikethrough,
            "u" | "ins" => Self::Underline,
            "code" | "tt" | "samp" => Self::Code,
            "kbd" => Self::Keyboard,
            "sup" => Self::Superscript,
            "sub" => Self::Subscript,
            "mark" => Self::Mark,
            _ => return None,
        })
    }

    pub fn element(self) -> &'static str {
        match self {
            Self::Bold => "strong",
            Self::Italic => "em",
            Self::Strikethrough => "del",
            Self::Underline => "u",
            Self::Code => "code",
            Self::Keyboard => "kbd",
            Self::Superscript => "sup",
            Self::Subscript => "sub",
            Self::Mark => "mark",
        }
    }
}

/// Parses a raw HTML chunk into recognized structural/style tags and text.
pub fn html_parts(chunk: &str) -> Vec<HtmlPart> {
    html_parts_with_emoji(chunk, |_| true)
}

/// Parses a raw HTML chunk with emoji shortcode filtering.
pub fn html_parts_with_emoji(chunk: &str, emoji: EmojiFilter) -> Vec<HtmlPart> {
    let mut tags = Vec::new();
    let text = collapse_spaces(&tag_text(chunk, &mut tags));
    let mut tags = tags.into_iter();
    let mut parts = Vec::new();
    for (index, piece) in text.split(TAG_MARK).enumerate() {
        if index > 0
            && let Some(tag) = tags.next()
        {
            parts.push(tag);
        }
        if !piece.is_empty() {
            parts.push(HtmlPart::Text(
                replace_shortcodes(piece, emoji).into_owned(),
            ));
        }
    }
    parts
}

/// Readable plain text of a raw HTML chunk with tags, comments, scripts, and styles removed.
#[cfg(test)]
pub fn strip_html(chunk: &str) -> String {
    collapse_spaces(&tag_text(chunk, &mut Vec::new())).replace(TAG_MARK, "")
}

fn tag_text(chunk: &str, tags: &mut Vec<HtmlPart>) -> String {
    let chunk = chunk.replace([TAG_MARK, BREAK_MARK], "");
    let mut out = String::new();
    let mut rest = chunk.as_str();
    while let Some(start) = rest.find('<') {
        out.push_str(&rest[..start]);
        if rest[start..].starts_with("<!--") {
            match rest[start..].find("-->") {
                Some(end) => {
                    rest = &rest[start + end + 3..];
                    continue;
                }
                None => return out,
            }
        }
        let Some(end) = rest[start..].find('>') else {
            out.push_str(&rest[start..]);
            return out;
        };
        let tag = &rest[start..=start + end];
        let name = tag[1..tag.len() - 1]
            .trim_matches('/')
            .trim()
            .to_ascii_lowercase();
        let name = name.split_whitespace().next().unwrap_or_default();
        let opening = !tag[1..].starts_with('/');
        rest = &rest[start + end + 1..];
        let part = parse_html_tag_part(tag, name, opening);
        if let Some(part) = part {
            out.push(TAG_MARK);
            tags.push(part);
        } else if name == "br" {
            out.push(BREAK_MARK);
            rest = rest.trim_start_matches([' ', '\t']);
            rest = rest.strip_prefix('\n').unwrap_or(rest);
        } else if opening && matches!(name, "script" | "style") {
            let closing = format!("</{name}");
            match rest.to_ascii_lowercase().find(&closing) {
                Some(at) => rest = &rest[at..],
                None => return out,
            }
        }
    }
    out.push_str(rest);
    out
}

fn parse_html_tag_part(tag: &str, name: &str, opening: bool) -> Option<HtmlPart> {
    match (name, opening) {
        ("details", true) => Some(HtmlPart::DetailsStart {
            open: html_tags(tag, "details")
                .first()
                .is_some_and(|(_, attributes)| attributes.iter().any(|(n, _)| n == "open")),
        }),
        ("details", false) => Some(HtmlPart::DetailsEnd),
        ("summary", true) => Some(HtmlPart::SummaryStart),
        ("summary", false) => Some(HtmlPart::SummaryEnd),
        ("p" | "div", true) => Some(HtmlPart::BlockStart(HtmlBlock {
            align: html_tags(tag, name)
                .first()
                .and_then(|(_, attributes)| attributes.iter().find(|(attr, _)| attr == "align"))
                .and_then(|(_, value)| HtmlAlign::from_attribute(value)),
            paragraph: name == "p",
        })),
        ("center", true) => Some(HtmlPart::BlockStart(HtmlBlock {
            align: Some(HtmlAlign::Center),
            paragraph: false,
        })),
        ("p" | "div" | "center", false) => Some(HtmlPart::BlockEnd {
            paragraph: name == "p",
        }),
        (name, true) => HtmlStyle::named(name).map(HtmlPart::StyleStart),
        (name, false) => HtmlStyle::named(name).map(HtmlPart::StyleEnd),
    }
}

fn collapse_spaces(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let (mut words, mut space, mut ended) = (false, false, false);
    for c in text.chars() {
        match c {
            '\n' => {
                ended |= words;
                words = false;
                space = false;
            }
            BREAK_MARK => {
                out.push('\n');
                (words, space, ended) = (false, false, false);
            }
            TAG_MARK => {
                if space && words {
                    out.push(' ');
                    space = false;
                }
                out.push(c);
            }
            c if c.is_whitespace() => space = true,
            c => {
                if ended {
                    out.push('\n');
                } else if space && words {
                    out.push(' ');
                }
                (words, space, ended) = (true, false, false);
                out.push(c);
            }
        }
    }
    out
}

pub(super) fn replace_shortcodes(text: &str, emoji: EmojiFilter) -> Cow<'_, str> {
    if !text.contains(':') {
        return shortcodes_of_missing_emoji(Cow::Borrowed(text), emoji);
    }
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    let mut replaced = false;
    while let Some(start) = rest.find(':') {
        let after = &rest[start + 1..];
        let length = after
            .find(|c: char| !(c.is_ascii_alphanumeric() || matches!(c, '_' | '+' | '-')))
            .unwrap_or(after.len());
        if length > 0
            && after[length..].starts_with(':')
            && let Some(found) = emojis::get_by_shortcode(&after[..length])
            && emoji(found.as_str())
        {
            out.push_str(&rest[..start]);
            out.push_str(found.as_str());
            rest = &after[length + 1..];
            replaced = true;
        } else {
            out.push_str(&rest[..=start]);
            rest = after;
        }
    }
    let expanded = if replaced {
        out.push_str(rest);
        Cow::Owned(out)
    } else {
        Cow::Borrowed(text)
    };
    shortcodes_of_missing_emoji(expanded, emoji)
}

fn may_start_emoji(c: char) -> bool {
    matches!(
        u32::from(c),
        0x203c..=0x2bff | 0x3030 | 0x303d | 0x3297 | 0x3299 | 0x1f000..
    )
}

fn shortcodes_of_missing_emoji(text: Cow<'_, str>, emoji: EmojiFilter) -> Cow<'_, str> {
    if text.is_ascii() || !text.chars().any(may_start_emoji) {
        return text;
    }
    let mut out = String::with_capacity(text.len());
    let mut rest = text.as_ref();
    while let Some((start, first)) = rest.char_indices().find(|(_, c)| may_start_emoji(*c)) {
        out.push_str(&rest[..start]);
        let ends: Vec<usize> = rest[start..]
            .char_indices()
            .take(EMOJI_MAX_CHARS)
            .map(|(index, c)| start + index + c.len_utf8())
            .collect();
        let found = ends
            .iter()
            .rev()
            .find_map(|end| emojis::get(&rest[start..*end]).map(|found| (*end, found)));
        let end = if let Some((end, found)) = found {
            match found.shortcode().filter(|_| !emoji(found.as_str())) {
                Some(shortcode) => {
                    let _ = write!(out, ":{shortcode}:");
                }
                None => out.push_str(&rest[start..end]),
            }
            end
        } else {
            out.push(first);
            start + first.len_utf8()
        };
        rest = &rest[end..];
    }
    out.push_str(rest);
    Cow::Owned(out)
}

fn decode_entities(text: &str) -> String {
    text.replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&quot;", "\"")
        .replace("&#39;", "'")
        .replace("&amp;", "&")
}
