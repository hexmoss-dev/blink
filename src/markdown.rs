//! Markdown parsing extensions, raw HTML extraction, emoji shortcodes, link/image
//! safety checks, and shared document helpers used by the live preview and exports.

use std::{
    borrow::Cow,
    cell::RefCell,
    collections::HashMap,
    fmt::Write as _,
    ops::Range,
    path::{Path, PathBuf},
};

use pangocairo::pango::{self, prelude::*};
use pulldown_cmark::{
    BlockQuoteKind, CodeBlockKind, CowStr, Event, LinkType, MetadataBlockKind, Parser, Tag, TagEnd,
};

use crate::math;

/// Whether an emoji is shown for its shortcode.
pub type EmojiFilter = fn(&str) -> bool;

/// What ends a footnote: a non-breaking space and an up arrow linking back to the reference.
pub const FOOTNOTE_BACKLINK: &str = "\u{a0}\u{2191}";

/// What stands in the text of a raw HTML chunk for a tag that [`html_parts`] keeps, and for
/// a `<br>`, until the text is cut at it.
const TAG_MARK: char = '\u{FDD0}';
const BREAK_MARK: char = '\u{FDD1}';

/// The most characters an emoji sequence can span.
const EMOJI_MAX_CHARS: usize = 10;

/// How a stretch of highlighted code looks.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct CodeStyle {
    /// Red, green and blue.
    pub color: Option<(u8, u8, u8)>,
    pub bold: bool,
    pub italic: bool,
}

/// A stretch of highlighted code, as a byte range of the code.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CodeRun {
    pub range: Range<usize>,
    pub style: CodeStyle,
}

/// The size an image of `size` is shown at: `width` wide if given, in proportion.
pub fn shown_size((image_width, image_height): (i32, i32), width: Option<i32>) -> (i32, i32) {
    match width {
        Some(width) => (
            width,
            (f64::from(width) * f64::from(image_height) / f64::from(image_width.max(1))).round()
                as i32,
        ),
        None => (image_width, image_height),
    }
}

/// The code of a code block as it is shown, without trailing newlines.
pub fn shown_code(code: &str) -> &str {
    code.trim_end_matches('\n')
}

/// The Markdown options understood by both the live preview and exports.
pub fn parser_options() -> pulldown_cmark::Options {
    let mut options = pulldown_cmark::Options::empty();
    options.insert(pulldown_cmark::Options::ENABLE_TABLES);
    options.insert(pulldown_cmark::Options::ENABLE_STRIKETHROUGH);
    options.insert(pulldown_cmark::Options::ENABLE_TASKLISTS);
    options.insert(pulldown_cmark::Options::ENABLE_FOOTNOTES);
    options.insert(pulldown_cmark::Options::ENABLE_GFM);
    options.insert(pulldown_cmark::Options::ENABLE_YAML_STYLE_METADATA_BLOCKS);
    options.insert(pulldown_cmark::Options::ENABLE_PLUSES_DELIMITED_METADATA_BLOCKS);
    options.insert(pulldown_cmark::Options::ENABLE_MATH);
    options.insert(pulldown_cmark::Options::ENABLE_DEFINITION_LIST);
    options.insert(pulldown_cmark::Options::ENABLE_WIKILINKS);
    options
}

/// The events of `text` as the exports read them, with source ranges and all emoji shortcodes
/// expanded.
pub fn events(text: &str) -> Vec<(Event<'_>, Range<usize>)> {
    events_with_emoji(text, |_| true)
}

/// The events of `text`, expanding emoji shortcodes that `emoji` accepts.
pub fn events_with_emoji(text: &str, emoji: EmojiFilter) -> Vec<(Event<'_>, Range<usize>)> {
    extend_events(
        text,
        Parser::new_ext(text, parser_options())
            .into_offset_iter()
            .collect(),
        emoji,
    )
}

enum CachedFontset {
    Unloaded,
    Loaded(Option<pango::Fontset>),
}

/// Whether an installed font covers `emoji`. Cached per thread so repeated renders stay fast.
pub fn font_has_emoji(emoji: &str) -> bool {
    thread_local! {
        static COVERED: RefCell<HashMap<String, bool>> = RefCell::new(HashMap::new());
        static FONTSET: RefCell<CachedFontset> = const { RefCell::new(CachedFontset::Unloaded) };
    }
    COVERED.with_borrow_mut(|covered| {
        if let Some(&hit) = covered.get(emoji) {
            return hit;
        }
        let has = FONTSET.with_borrow_mut(|slot| {
            if matches!(slot, CachedFontset::Unloaded) {
                let context = pangocairo::FontMap::default().create_context();
                let description = pango::FontDescription::from_string("sans 12");
                let loaded = context.load_fontset(&description, &pango::Language::default());
                *slot = CachedFontset::Loaded(loaded);
            }
            let CachedFontset::Loaded(Some(fontset)) = slot else {
                return false;
            };
            emoji
                .chars()
                .filter(|c| !matches!(c, '\u{200d}' | '\u{fe0e}' | '\u{fe0f}'))
                .all(|c| fontset.font(u32::from(c)).has_char(c))
        });
        covered.insert(emoji.to_owned(), has);
        has
    })
}

/// Localized alert title for `kind`.
pub fn alert_title(kind: BlockQuoteKind) -> String {
    match kind {
        BlockQuoteKind::Note => crate::tr!("alert-note"),
        BlockQuoteKind::Tip => crate::tr!("alert-tip"),
        BlockQuoteKind::Important => crate::tr!("alert-important"),
        BlockQuoteKind::Warning => crate::tr!("alert-warning"),
        BlockQuoteKind::Caution => crate::tr!("alert-caution"),
    }
}

#[expect(
    clippy::too_many_lines,
    reason = "single-pass markdown event extension"
)]
fn extend_events<'a>(
    text: &'a str,
    events: Vec<(Event<'a>, Range<usize>)>,
    emoji: EmojiFilter,
) -> Vec<(Event<'a>, Range<usize>)> {
    let mut events = join_html_blocks(events);
    let mut out = Vec::with_capacity(events.len());
    let mut in_link = 0usize;
    let mut in_code = false;
    let mut slugs: HashMap<String, usize> = HashMap::new();
    let mut index = 0;
    while index < events.len() {
        let (event, range) = std::mem::replace(&mut events[index], (Event::Rule, 0..0));
        index += 1;
        match event {
            Event::Start(Tag::MetadataBlock(kind)) => {
                in_code = true;
                let language = match kind {
                    MetadataBlockKind::YamlStyle => "yaml",
                    MetadataBlockKind::PlusesStyle => "toml",
                };
                out.push((
                    Event::Start(Tag::CodeBlock(CodeBlockKind::Fenced(language.into()))),
                    range,
                ));
            }
            Event::End(TagEnd::MetadataBlock(_)) => {
                in_code = false;
                out.push((Event::End(TagEnd::CodeBlock), range));
            }
            Event::Start(Tag::CodeBlock(_)) => {
                in_code = true;
                out.push((event, range));
            }
            Event::End(TagEnd::CodeBlock) => {
                in_code = false;
                out.push((event, range));
            }
            Event::Start(Tag::Paragraph)
                if matches!(
                    (events.get(index), events.get(index + 1)),
                    (
                        Some((Event::DisplayMath(math), _)),
                        Some((Event::End(TagEnd::Paragraph), _))
                    ) if math::typeset(math, true).is_none()
                ) =>
            {
                if let Event::DisplayMath(math) = &events[index].0 {
                    let fence = CodeBlockKind::Fenced("latex".into());
                    out.push((Event::Start(Tag::CodeBlock(fence)), range.clone()));
                    let code = format!("{}\n", math.trim_matches('\n'));
                    out.push((Event::Text(code.into()), events[index].1.clone()));
                    out.push((Event::End(TagEnd::CodeBlock), range));
                }
                index += 2;
            }
            Event::InlineMath(ref math) if math::typeset(math, false).is_some() => {
                out.push((event, range));
            }
            Event::DisplayMath(ref math) if math::typeset(math, true).is_some() => {
                out.push((event, range));
            }
            Event::InlineMath(math) | Event::DisplayMath(math) => {
                out.push((Event::Code(math), range));
            }
            Event::Start(Tag::Link {
                link_type: link_type @ LinkType::WikiLink { .. },
                dest_url,
                title,
                id,
            }) => {
                in_link += 1;
                let tag = Tag::Link {
                    link_type,
                    dest_url: wiki_destination(&dest_url).into(),
                    title,
                    id,
                };
                out.push((Event::Start(tag), range));
            }
            Event::Start(Tag::Link { .. } | Tag::Image { .. }) => {
                in_link += 1;
                out.push((event, range));
            }
            Event::End(TagEnd::Link | TagEnd::Image) => {
                in_link = in_link.saturating_sub(1);
                out.push((event, range));
            }
            Event::Start(Tag::BlockQuote(Some(kind))) => {
                out.push((event, range.clone()));
                out.push((Event::Start(Tag::Paragraph), range.clone()));
                out.push((Event::Start(Tag::Strong), range.clone()));
                out.push((Event::Text(alert_title(kind).into()), range.clone()));
                out.push((Event::End(TagEnd::Strong), range.clone()));
                out.push((Event::End(TagEnd::Paragraph), range));
            }
            Event::Start(Tag::Heading {
                level,
                id: None,
                classes,
                attrs,
            }) => {
                let mut title = String::new();
                for (ev, _) in &events[index..] {
                    match ev {
                        Event::End(TagEnd::Heading(_)) => break,
                        Event::Text(t) | Event::Code(t) | Event::InlineMath(t) => {
                            title.push_str(t);
                        }
                        _ => {}
                    }
                }
                let slug = heading_slug(&title);
                let count = slugs.entry(slug.clone()).or_default();
                let id = if *count == 0 {
                    slug
                } else {
                    format!("{slug}-{count}")
                };
                *count += 1;
                let tag = Tag::Heading {
                    level,
                    id: Some(id.into()),
                    classes,
                    attrs,
                };
                out.push((Event::Start(tag), range));
            }
            Event::Text(first) => {
                let mut merged = first.to_string();
                let mut source = range;
                while let Some((Event::Text(next), next_range)) = events.get(index) {
                    merged.push_str(next);
                    source.end = next_range.end;
                    index += 1;
                }
                if in_code {
                    out.push((Event::Text(merged.into()), source));
                    continue;
                }
                if in_link > 0 {
                    out.push((
                        Event::Text(replace_shortcodes(&merged, emoji).into_owned().into()),
                        source,
                    ));
                    continue;
                }
                expand_text_with_bare_links(text, &merged, &source, emoji, &mut out);
            }
            Event::Html(ref chunk) | Event::InlineHtml(ref chunk) if in_link == 0 => {
                expand_html_images(chunk, matches!(event, Event::Html(_)), &range, &mut out);
            }
            _ => out.push((event, range)),
        }
    }
    out
}

fn expand_text_with_bare_links<'a>(
    text: &'a str,
    merged: &str,
    source: &Range<usize>,
    emoji: EmojiFilter,
    out: &mut Vec<(Event<'a>, Range<usize>)>,
) {
    let exact = text.get(source.clone()) == Some(merged);
    let part = |part: Range<usize>| {
        if exact {
            source.start + part.start..source.start + part.end
        } else {
            source.clone()
        }
    };
    let mut last = 0;
    for (link, url) in bare_links(merged) {
        if link.start > last {
            let before = replace_shortcodes(&merged[last..link.start], emoji).into_owned();
            out.push((Event::Text(before.into()), part(last..link.start)));
        }
        let tag = Tag::Link {
            link_type: LinkType::Autolink,
            dest_url: url.into(),
            title: "".into(),
            id: "".into(),
        };
        out.push((Event::Start(tag), part(link.clone())));
        let shown = merged[link.clone()].to_owned();
        out.push((Event::Text(shown.into()), part(link.clone())));
        out.push((Event::End(TagEnd::Link), part(link.clone())));
        last = link.end;
    }
    if last < merged.len() {
        let rest = replace_shortcodes(&merged[last..], emoji).into_owned();
        out.push((Event::Text(rest.into()), part(last..merged.len())));
    }
}

fn expand_html_images<'a>(
    chunk: &str,
    block: bool,
    range: &Range<usize>,
    out: &mut Vec<(Event<'a>, Range<usize>)>,
) {
    let html = |part: &str| -> Event<'a> {
        if block {
            Event::Html(part.to_owned().into())
        } else {
            Event::InlineHtml(part.to_owned().into())
        }
    };
    let images = html_images(chunk);
    if images.is_empty() {
        out.push((html(chunk), range.clone()));
        return;
    }
    let mut last = 0;
    for (tag, source, alt, width) in images {
        if tag.start > last {
            out.push((html(&chunk[last..tag.start]), range.clone()));
        }
        let image = Tag::Image {
            link_type: LinkType::Inline,
            dest_url: source.into(),
            title: "".into(),
            id: width.map(|w| w.to_string()).unwrap_or_default().into(),
        };
        out.push((Event::Start(image), range.clone()));
        if !alt.is_empty() {
            out.push((Event::Text(alt.into()), range.clone()));
        }
        out.push((Event::End(TagEnd::Image), range.clone()));
        last = tag.end;
    }
    if last < chunk.len() {
        out.push((html(&chunk[last..]), range.clone()));
    }
}

fn join_html_blocks(events: Vec<(Event<'_>, Range<usize>)>) -> Vec<(Event<'_>, Range<usize>)> {
    let mut out: Vec<(Event, Range<usize>)> = Vec::with_capacity(events.len());
    let mut iter = events.into_iter().peekable();
    while let Some((event, mut range)) = iter.next() {
        if let Event::Html(first) = event {
            if matches!(iter.peek(), Some((Event::Html(_), _))) {
                let mut merged = first.into_string();
                while let Some((Event::Html(chunk), next_range)) =
                    iter.next_if(|(ev, _)| matches!(ev, Event::Html(_)))
                {
                    merged.push_str(&chunk);
                    range.end = next_range.end;
                }
                out.push((Event::Html(CowStr::from(merged)), range));
            } else {
                out.push((Event::Html(first), range));
            }
        } else {
            out.push((event, range));
        }
    }
    out
}

/// The width in pixels an image is shown at, which an `<img>` tag may give.
pub fn image_width(link_type: LinkType, id: &str) -> Option<i32> {
    (link_type == LinkType::Inline)
        .then(|| id.parse().ok())
        .flatten()
        .filter(|width| *width > 0)
}

/// Heading slug matching standard Markdown anchor rules.
pub fn heading_slug(title: &str) -> String {
    title
        .chars()
        .filter_map(|c| match c {
            ' ' => Some('-'),
            c if c.is_alphanumeric() || c == '-' || c == '_' => Some(c),
            _ => None,
        })
        .flat_map(char::to_lowercase)
        .collect()
}

fn wiki_destination(page: &str) -> String {
    let (file, section) = match page.split_once('#') {
        Some((file, section)) => (file, Some(section)),
        None => (page, None),
    };
    let mut destination = file.to_owned();
    if !file.is_empty() && Path::new(file).extension().is_none() {
        destination.push_str(".md");
    }
    if let Some(section) = section {
        destination.push('#');
        destination.push_str(&heading_slug(section));
    }
    destination
}

fn find_bare_prefix(bytes: &[u8], from: usize) -> Option<(usize, &'static str)> {
    const PREFIXES: [&str; 3] = ["https://", "http://", "www."];
    for pos in from..bytes.len() {
        if !matches!(bytes[pos], b'h' | b'H' | b'w' | b'W') {
            continue;
        }
        for prefix in PREFIXES {
            let end = pos + prefix.len();
            if end <= bytes.len() && bytes[pos..end].eq_ignore_ascii_case(prefix.as_bytes()) {
                return Some((pos, prefix));
            }
        }
    }
    None
}

fn bare_links(text: &str) -> Vec<(Range<usize>, String)> {
    let bytes = text.as_bytes();
    let mut links = Vec::new();
    let mut from = 0;
    while let Some((start, prefix)) = find_bare_prefix(bytes, from) {
        from = start + prefix.len();
        if text[..start]
            .chars()
            .next_back()
            .is_some_and(|c| !c.is_whitespace() && !matches!(c, '(' | '*' | '_' | '~'))
        {
            continue;
        }
        let end = text[start..]
            .find(|c: char| c.is_whitespace() || c == '<')
            .map_or(text.len(), |length| start + length);
        let mut address = &text[start..end];
        loop {
            if let Some(trimmed) = address.strip_suffix(|c| {
                matches!(
                    c,
                    '?' | '!' | '.' | ',' | ':' | ';' | '*' | '_' | '~' | '\'' | '"'
                )
            }) {
                address = trimmed;
            } else if address.ends_with(')')
                && address.matches(')').count() > address.matches('(').count()
            {
                address = &address[..address.len() - 1];
            } else {
                break;
            }
        }
        let Some(after_prefix) = address.get(prefix.len()..) else {
            continue;
        };
        let host = after_prefix
            .split(['/', '?', '#'])
            .next()
            .unwrap_or_default();
        let valid_host = !host.is_empty()
            && host
                .chars()
                .all(|c| c.is_alphanumeric() || matches!(c, '.' | '-' | '_' | ':'))
            && (prefix != "www." || !host.starts_with('.'));
        if !valid_host {
            continue;
        }
        let url = if prefix == "www." {
            format!("http://{address}")
        } else {
            address.to_owned()
        };
        links.push((start..start + address.len(), url));
        from = start + address.len();
    }
    links
}

fn html_images(chunk: &str) -> Vec<(Range<usize>, String, String, Option<i32>)> {
    html_tags(chunk, "img")
        .into_iter()
        .map(|(range, attributes)| {
            let attribute = |wanted: &str| {
                attributes
                    .iter()
                    .find(|(name, _)| name == wanted)
                    .map(|(_, value)| value.clone())
                    .unwrap_or_default()
            };
            let width = attribute("width");
            let width = width
                .strip_suffix("px")
                .unwrap_or(&width)
                .trim()
                .parse()
                .ok();
            (range, attribute("src"), attribute("alt"), width)
        })
        .collect()
}

type Attributes = Vec<(String, String)>;

fn html_tags(chunk: &str, name: &str) -> Vec<(Range<usize>, Attributes)> {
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

fn replace_shortcodes(text: &str, emoji: EmojiFilter) -> Cow<'_, str> {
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

/// Counts words in `text`, treating an empty task box `[ ]` as one word just like `[x]`.
pub fn word_count(text: &str) -> usize {
    let mut words = text.split_whitespace().peekable();
    let mut count = 0;
    while let Some(word) = words.next() {
        if word == "[" && words.peek() == Some(&"]") {
            words.next();
        }
        count += 1;
    }
    count
}

pub fn footnote_id(label: &str) -> String {
    format!("fn:{label}")
}

pub fn footnote_reference_id(label: &str) -> String {
    format!("fnref:{label}")
}

/// True when `url` carries an explicit RFC 3986 URI scheme (`scheme:`).
pub fn url_has_scheme(url: &str) -> bool {
    let bytes = url.as_bytes();
    if bytes.first().is_none_or(|c| !c.is_ascii_alphabetic()) {
        return false;
    }
    for &c in bytes {
        if c == b':' {
            return true;
        }
        if !(c.is_ascii_alphanumeric() || matches!(c, b'+' | b'-' | b'.')) {
            return false;
        }
    }
    false
}

/// Whether a link may be handed to the system URI launcher.
pub fn is_safe_link(url: &str) -> bool {
    url.starts_with("http://") || url.starts_with("https://") || url.starts_with("mailto:")
}

/// What a link in the preview resolves to.
#[derive(Debug, PartialEq, Eq)]
pub enum LinkTarget {
    Web(String),
    Heading(String),
    Document(PathBuf),
}

/// Resolves a link in a document located under `base_dir`.
pub fn link_target(url: &str, base_dir: Option<&Path>) -> Option<LinkTarget> {
    if is_safe_link(url) {
        return Some(LinkTarget::Web(url.to_owned()));
    }
    if let Some(id) = url.strip_prefix('#') {
        let decoded = percent_encoding::percent_decode_str(id)
            .decode_utf8()
            .map_or_else(|_| id.to_owned(), std::borrow::Cow::into_owned);
        return Some(LinkTarget::Heading(decoded));
    }
    if url_has_scheme(url) {
        return None;
    }
    let path_part = url.split(['#', '?']).next().unwrap_or_default();
    let decoded = percent_encoding::percent_decode_str(path_part)
        .decode_utf8()
        .ok()?;
    let path = Path::new(decoded.as_ref());
    let is_md = path.extension().is_some_and(|extension| {
        extension.eq_ignore_ascii_case("md") || extension.eq_ignore_ascii_case("markdown")
    });
    let base_dir = base_dir?;
    (is_md && path.is_relative()).then(|| LinkTarget::Document(base_dir.join(path)))
}

/// Resolves an image reference to a real local file contained strictly within `base_dir`.
pub fn local_image_path(dest_url: &str, base_dir: Option<&Path>) -> Option<PathBuf> {
    let base = base_dir?.canonicalize().ok()?;
    local_image_path_in_canonical_base(dest_url, &base)
}

/// Resolves an image reference against a pre-canonicalized document folder.
pub fn local_image_path_in_canonical_base(
    dest_url: &str,
    canonical_base: &Path,
) -> Option<PathBuf> {
    let dest_url = dest_url.trim();
    if dest_url.is_empty() || dest_url.starts_with("data:") {
        return None;
    }

    let candidate = if dest_url.starts_with("file://") {
        meridian_desktop::exec::path_of_uri(dest_url)?
    } else if dest_url.contains("://") {
        return None;
    } else {
        let path = Path::new(dest_url);
        if path.is_absolute() {
            path.to_path_buf()
        } else {
            canonical_base.join(path)
        }
    };

    let resolved = candidate.canonicalize().ok()?;
    (resolved.starts_with(canonical_base) && resolved.is_file()).then_some(resolved)
}

/// Visual marker for the next list item, advancing an ordered list counter.
pub fn list_marker(list_stack: &mut [Option<u64>]) -> String {
    match list_stack.last_mut() {
        Some(Some(number)) => {
            let marker = format!("{number}. ");
            *number += 1;
            marker
        }
        _ => format!(
            "{} ",
            if list_stack.len() % 2 == 1 {
                "•"
            } else {
                "◦"
            }
        ),
    }
}

/// Computes the byte range and replacement string to flip a Markdown task marker
/// (`[ ]` <-> `[x]`) starting at `source_offset` in `source`.
pub fn toggle_task_range(
    source: &str,
    source_offset: usize,
) -> Option<(Range<usize>, &'static str)> {
    let slice = source.get(source_offset..source_offset.checked_add(3)?)?;
    match slice {
        "[ ]" => Some((source_offset..source_offset + 3, "[x]")),
        "[x]" | "[X]" => Some((source_offset..source_offset + 3, "[ ]")),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    #[test]
    fn list_marker_orders_and_alternates_bullets() {
        let mut ordered = vec![Some(1u64)];
        assert_eq!(list_marker(&mut ordered), "1. ");
        assert_eq!(list_marker(&mut ordered), "2. ");
        assert_eq!(ordered, vec![Some(3)]);

        assert_eq!(list_marker(&mut [None]), "• ");
        assert_eq!(list_marker(&mut [None, None]), "◦ ");
    }

    #[test]
    fn resolves_relative_images_against_document_directory() {
        let root = std::env::temp_dir().join(format!("blink-markdown-test-{}", std::process::id()));
        let image_dir = root.join("images");
        let image = image_dir.join("photo.png");
        fs::create_dir_all(&image_dir).unwrap();
        fs::write(&image, b"").unwrap();

        assert_eq!(
            local_image_path("images/photo.png", Some(&root)),
            Some(image.canonicalize().unwrap())
        );

        let _ = fs::remove_file(image);
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn rejects_remote_images() {
        assert!(local_image_path("https://example.invalid/image.png", None).is_none());
        assert!(local_image_path("data:image/png;base64,AAAA", None).is_none());
    }

    #[test]
    fn rejects_paths_outside_document_directory() {
        let root = std::env::temp_dir().join(format!("blink-md-escape-{}", std::process::id()));
        let base = root.join("doc");
        fs::create_dir_all(&base).unwrap();
        let secret = root.join("secret.png");
        fs::write(&secret, b"top secret").unwrap();

        assert!(local_image_path("../secret.png", Some(&base)).is_none());
        assert!(local_image_path("/etc/hostname", Some(&base)).is_none());
        let secret_uri = format!("file://{}", secret.display());
        assert!(local_image_path(&secret_uri, Some(&base)).is_none());
        assert!(local_image_path("photo.png", None).is_none());

        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn strip_html_keeps_text_and_breaks() {
        assert_eq!(strip_html("<b>bold</b>"), "bold");
        assert_eq!(strip_html("a<br>b"), "a\nb");
        assert_eq!(strip_html("a<br />b"), "a\nb");
        assert_eq!(strip_html("<summary>Click</summary>"), "Click");
        assert_eq!(strip_html("plain"), "plain");
        assert_eq!(strip_html("a <b"), "a <b");
        assert_eq!(strip_html("a<!-- x > y -->b"), "ab");
        assert_eq!(strip_html("a<!-- unterminated"), "a");
        assert_eq!(
            strip_html("<div>\n  <b>Bold</b>,  <i>it</i><br>\n  next <!-- c --> word\n</div>\n"),
            "Bold, it\nnext word"
        );
        assert_eq!(strip_html("a<br><br>b<br>"), "a\n\nb\n");
        assert_eq!(strip_html("<script>alert(\"<b>\")</script>after"), "after");
        assert_eq!(strip_html("<STYLE type=x>p {}</style>"), "");
    }

    #[test]
    fn only_web_and_mail_links_are_followed() {
        assert!(is_safe_link("https://example.invalid"));
        assert!(is_safe_link("mailto:someone@example.invalid"));
        assert!(!is_safe_link("file:///etc/passwd"));
        assert!(!is_safe_link("javascript:alert(1)"));
    }

    #[test]
    fn bare_addresses_become_links_without_the_punctuation_after_them() {
        let links = |text| -> Vec<(String, String)> {
            bare_links(text)
                .into_iter()
                .map(|(range, url)| (text[range].to_owned(), url))
                .collect()
        };
        assert_eq!(
            links("See https://example.com/a_b. And www.example.com, too"),
            [
                (
                    "https://example.com/a_b".into(),
                    "https://example.com/a_b".into()
                ),
                ("www.example.com".into(), "http://www.example.com".into()),
            ]
        );
        assert_eq!(
            links("(https://en.wikipedia.org/wiki/Foo_(bar))"),
            [(
                "https://en.wikipedia.org/wiki/Foo_(bar)".into(),
                "https://en.wikipedia.org/wiki/Foo_(bar)".into()
            )]
        );
        assert_eq!(links("xhttps://example.com"), Vec::new());
        assert_eq!(links("https:// and www."), Vec::new());
    }

    #[test]
    fn img_tags_give_their_source_and_description() {
        let chunk = r#"<p align="center"><img width=200 src="logo.png" alt='A &amp; B'/></p>"#;
        let images = html_images(chunk);
        assert_eq!(images.len(), 1);
        let (range, source, alt, width) = &images[0];
        assert!(chunk[range.clone()].starts_with("<img") && chunk[range.clone()].ends_with("/>"));
        assert_eq!((source.as_str(), alt.as_str()), ("logo.png", "A & B"));
        assert_eq!(*width, Some(200));
        assert_eq!(html_images("<img src=a width='50%'>")[0].3, None);
        assert_eq!(html_images("<imgx src=a>"), Vec::new());
        assert_eq!(html_images("<img src=a"), Vec::new());
    }

    #[test]
    fn headings_get_standard_identifiers() {
        assert_eq!(heading_slug("Hello, World! 2"), "hello-world-2");
        assert_eq!(heading_slug("snake_case and-dash"), "snake_case-and-dash");
        assert_eq!(heading_slug("Привіт світ"), "привіт-світ");
        let ids: Vec<String> = events("# A\n\n## A\n\n### `b` c\n")
            .into_iter()
            .filter_map(|(event, _)| match event {
                Event::Start(Tag::Heading { id, .. }) => id.map(|id| id.to_string()),
                _ => None,
            })
            .collect();
        assert_eq!(ids, ["a", "a-1", "b-c"]);
    }

    #[test]
    fn wiki_links_point_at_markdown_files() {
        assert_eq!(wiki_destination("Other page"), "Other page.md");
        assert_eq!(wiki_destination("notes.txt"), "notes.txt");
        assert_eq!(
            wiki_destination("Page#Some Section"),
            "Page.md#some-section"
        );
        assert_eq!(wiki_destination("#Here"), "#here");
    }

    #[test]
    fn front_matter_and_math_that_does_not_typeset_read_as_code() {
        let evs = events(
            "---\ntitle: x\n---\n\n$$\na^2\n$$\n\n$$\n\\nope\n$$\n\nInline $b$ and $\\nope$.\n",
        );
        let code_blocks: Vec<String> = evs
            .iter()
            .filter_map(|(event, _)| match event {
                Event::Start(Tag::CodeBlock(CodeBlockKind::Fenced(info))) => Some(info.to_string()),
                _ => None,
            })
            .collect();
        assert_eq!(code_blocks, ["yaml", "latex"]);
        let has = |wanted: Event| evs.iter().any(|(event, _)| *event == wanted);
        assert!(has(Event::DisplayMath("\na^2\n".into())));
        assert!(has(Event::InlineMath("b".into())));
        assert!(has(Event::Text("\\nope\n".into())));
        assert!(has(Event::Code("\\nope".into())));
    }

    #[test]
    fn links_are_followed_to_the_web_headings_and_markdown_files() {
        let base = Path::new("/docs");
        assert_eq!(
            link_target("https://example.com", Some(base)),
            Some(LinkTarget::Web("https://example.com".into()))
        );
        assert_eq!(
            link_target("#caf%C3%A9", Some(base)),
            Some(LinkTarget::Heading("café".into()))
        );
        assert_eq!(
            link_target("guide/My%20Notes.md#intro", Some(base)),
            Some(LinkTarget::Document(PathBuf::from(
                "/docs/guide/My Notes.md"
            )))
        );
        assert_eq!(
            link_target("../README.MARKDOWN", Some(base)),
            Some(LinkTarget::Document(PathBuf::from(
                "/docs/../README.MARKDOWN"
            )))
        );
        assert_eq!(link_target("script.sh", Some(base)), None);
        assert_eq!(link_target("/etc/notes.md", Some(base)), None);
        assert_eq!(link_target("file:///docs/a.md", Some(base)), None);
        assert_eq!(link_target("a.md", None), None);
    }

    #[test]
    fn ticking_a_box_leaves_the_word_count() {
        assert_eq!(word_count("- [ ] buy milk\n- [x] done"), 7);
        assert_eq!(word_count("- [x] buy milk\n- [x] done"), 7);
        assert_eq!(word_count("a [ b ]"), 4);
    }

    #[test]
    fn shortcodes_become_emoji() {
        assert_eq!(
            replace_shortcodes("Done :tada: :+1:", |_| true),
            "Done 🎉 👍"
        );
        assert_eq!(
            replace_shortcodes("at 10:30:45 :nope: a:b", |_| true),
            "at 10:30:45 :nope: a:b"
        );
        assert_eq!(replace_shortcodes("::smile::", |_| true), ":😄:");
        assert_eq!(
            replace_shortcodes(":tada: :+1:", |emoji| emoji == "👍"),
            ":tada: 👍"
        );
        assert_eq!(
            replace_shortcodes("🎉 👍 👨‍👩‍👧 🇺🇦 → 日本", |emoji| emoji
                == "👍"),
            ":tada: 👍 :family_man_woman_girl: :ukraine: → 日本"
        );
    }

    #[test]
    fn toggle_task_range_flips_checkbox_in_source() {
        let src = "- [ ] first\n- [x] second\n";
        assert_eq!(toggle_task_range(src, 2), Some((2..5, "[x]")));
        assert_eq!(toggle_task_range(src, 14), Some((14..17, "[ ]")));
        assert_eq!(toggle_task_range(src, 0), None);
    }

    #[test]
    fn open_html_ends_elements_in_their_container() {
        let mut open = OpenHtml::default();
        open.open('a');
        assert_eq!(open.follow(&Event::Start(Tag::Item)), Vec::<char>::new());
        open.open('b');
        open.open('c');
        assert_eq!(
            open.close(true, |element| *element == 'a'),
            Vec::<char>::new()
        );
        assert_eq!(open.close(false, |element| *element != 'a'), ['c', 'b']);
        open.open('d');
        assert_eq!(open.follow(&Event::End(TagEnd::Item)), ['d']);
        assert_eq!(open.close_all(), ['a']);
    }

    #[test]
    fn details_and_summaries_are_found_in_html() {
        assert_eq!(
            html_parts("<DETAILS open>\n<summary class=x>Title <em>here</em></summary>\n"),
            [
                HtmlPart::DetailsStart { open: true },
                HtmlPart::SummaryStart,
                HtmlPart::Text("Title ".into()),
                HtmlPart::StyleStart(HtmlStyle::Italic),
                HtmlPart::Text("here".into()),
                HtmlPart::StyleEnd(HtmlStyle::Italic),
                HtmlPart::SummaryEnd,
            ]
        );
        assert_eq!(html_parts("</details >"), [HtmlPart::DetailsEnd]);
        assert!(
            html_parts("<detailsx>")
                .iter()
                .all(|part| matches!(part, HtmlPart::Text(_)))
        );
    }
}
