//! Markdown parsing extensions, raw HTML extraction, emoji shortcodes, link/image
//! safety checks, and shared document helpers used by the live preview and exports.

pub mod html;

use std::{
    cell::RefCell,
    collections::HashMap,
    ops::Range,
    path::{Path, PathBuf},
};

use pangocairo::pango::{self, prelude::*};
use pulldown_cmark::{
    BlockQuoteKind, CodeBlockKind, CowStr, Event, LinkType, MetadataBlockKind, Parser, Tag, TagEnd,
};

use self::html::{html_tags, replace_shortcodes};
use crate::math;

/// Whether an emoji is shown for its shortcode.
pub type EmojiFilter = fn(&str) -> bool;

/// What ends a footnote: a non-breaking space and an up arrow linking back to the reference.
pub const FOOTNOTE_BACKLINK: &str = "\u{a0}\u{2191}";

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

/// Whether `url` contains ASCII control characters (`< 0x20` or `0x7f`), which
/// browsers strip or normalize during scheme parsing.
pub fn has_control_chars(url: &str) -> bool {
    url.bytes().any(|byte| byte < 0x20 || byte == 0x7f)
}

/// True when `url` carries an explicit RFC 3986 URI scheme (`scheme:`).
pub fn url_has_scheme(url: &str) -> bool {
    let mut saw_alpha = false;
    for byte in url.bytes() {
        if byte <= 0x20 || byte == 0x7f {
            continue;
        }
        if !saw_alpha {
            if !byte.is_ascii_alphabetic() {
                return false;
            }
            saw_alpha = true;
            continue;
        }
        if byte == b':' {
            return true;
        }
        if !(byte.is_ascii_alphanumeric() || matches!(byte, b'+' | b'-' | b'.')) {
            return false;
        }
    }
    false
}

/// Whether a link may be handed to the system URI launcher.
pub fn is_safe_link(url: &str) -> bool {
    !has_control_chars(url)
        && (url.starts_with("http://") || url.starts_with("https://") || url.starts_with("mailto:"))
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
    if has_control_chars(url) {
        return None;
    }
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
    if decoded.contains('\0') {
        return None;
    }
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
mod tests;
