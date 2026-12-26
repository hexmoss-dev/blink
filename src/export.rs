//! HTML export. The document may come from anyone and the file may be opened in a browser,
//! so raw HTML is written again only as its text, its `<details>` elements and the styles it
//! gives text, and link and image addresses are limited to safe schemes.

use base64ct::{Base64, Encoding};
use pulldown_cmark::{CodeBlockKind, Event, Tag, TagEnd};
use std::collections::{HashMap, HashSet};
use std::fmt::Write as _;
use std::io::Read as _;
#[cfg(target_os = "linux")]
use std::os::unix::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};

use crate::markdown::{
    self, CodeRun, CodeStyle,
    html::{HtmlAlign, HtmlPart, HtmlStyle, OpenHtml, html_parts},
    url_has_scheme,
};
use crate::math;

/// Whether a link/image URL is safe to emit into exported HTML. Allows the web
/// and mail schemes plus any scheme-less (relative/anchor) reference; everything
/// else — notably `javascript:`, `data:`, `file:`, `vbscript:` — is rejected so
/// exported documents cannot execute script when opened in a browser.
fn is_safe_export_url(url: &str) -> bool {
    if markdown::has_control_chars(url) {
        return false;
    }
    let url = url.trim();
    if url.is_empty() {
        return true;
    }
    let lower = url.to_ascii_lowercase();
    lower.starts_with("http://")
        || lower.starts_with("https://")
        || lower.starts_with("mailto:")
        || !url_has_scheme(&lower)
}

fn sanitize_export_url(url: pulldown_cmark::CowStr<'_>) -> pulldown_cmark::CowStr<'static> {
    if is_safe_export_url(&url) {
        pulldown_cmark::CowStr::from(url.into_string())
    } else {
        pulldown_cmark::CowStr::from("")
    }
}

/// Escape text for an HTML element or a quoted attribute.
fn escape_html(text: &str) -> String {
    text.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}

/// An element of raw HTML the export writes again, other than a style.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Opened {
    /// A `<div>`, for a `<p>` if `paragraph`.
    Block {
        paragraph: bool,
    },
    Details,
}

/// The end tags of `elements`, in their order.
fn end_tags(elements: Vec<Opened>) -> String {
    elements
        .into_iter()
        .map(|element| match element {
            Opened::Block { .. } => "</div>",
            Opened::Details => "</details>",
        })
        .collect()
}

/// The end tags of the styles raw HTML left open, innermost first.
fn close_styles(styles: &mut Vec<HtmlStyle>) -> String {
    let mut out = String::new();
    for style in styles.drain(..).rev() {
        let _ = write!(out, "</{}>", style.element());
    }
    out
}

/// `text` as a quoted CSS string, which cannot end the string or the stylesheet around it.
fn css_string(text: &str) -> String {
    let mut out = String::from("\"");
    for c in text.chars() {
        match c {
            '"' | '\\' | '<' | '>' | '\n' | '\r' => {
                let _ = write!(out, "\\{:x} ", u32::from(c));
            }
            _ => out.push(c),
        }
    }
    out.push('"');
    out
}

/// What an export takes besides the Markdown text.
pub struct Options {
    pub title: String,
    /// The document's folder, which images are taken from; `None` for an untitled document.
    pub base_dir: Option<PathBuf>,
    pub text_font: String,
    pub monospace_font: String,
    /// The width of the reading column, in pixels.
    pub width: i32,
    /// The syntax colours of the code blocks in the light style, from
    /// [`markdown::code_highlights`].
    pub light: Vec<Vec<CodeRun>>,
    /// The same in the dark style.
    pub dark: Vec<Vec<CodeRun>>,
}

/// Largest image file embedded as a base64 `data:` URI during HTML export.
const MAX_EXPORT_IMAGE_BYTES: u64 = 16 * 1024 * 1024;
#[cfg(target_os = "linux")]
const O_NONBLOCK: i32 = 0o4000;

/// An image file as a `data:` URI, when it is a recognized image format.
fn image_data_uri(path: &Path) -> Option<String> {
    image_data_uri_with_limit(path, MAX_EXPORT_IMAGE_BYTES)
}

fn image_data_uri_with_limit(path: &Path, max_bytes: u64) -> Option<String> {
    let mut opts = std::fs::OpenOptions::new();
    opts.read(true);
    #[cfg(target_os = "linux")]
    opts.custom_flags(O_NONBLOCK);
    let file = opts.open(path).ok()?;
    let meta = file.metadata().ok()?;
    if !meta.is_file() || meta.len() > max_bytes {
        return None;
    }
    let mut bytes = Vec::new();
    file.take(max_bytes.saturating_add(1))
        .read_to_end(&mut bytes)
        .ok()?;
    if bytes.len() as u64 > max_bytes {
        return None;
    }
    let mime = crate::picture::mime_type(&bytes)?;
    Some(format!(
        "data:{mime};base64,{}",
        Base64::encode_string(&bytes)
    ))
}

/// The style of the run of `runs` that holds byte `offset`.
fn style_at(runs: &[CodeRun], offset: usize) -> Option<CodeStyle> {
    let index = runs.partition_point(|run| run.range.end <= offset);
    runs.get(index)
        .filter(|run| run.range.start <= offset)
        .map(|run| run.style)
}

/// A code block, coloured with the light and the dark runs. Each span carries both
/// colours, and the stylesheet picks one for the reader's appearance.
fn code_block_html(code: &str, info: &str, light: &[CodeRun], dark: &[CodeRun]) -> String {
    let mut bounds: Vec<usize> = light
        .iter()
        .chain(dark)
        .flat_map(|run| [run.range.start, run.range.end])
        .chain([0, code.len()])
        .filter(|offset| *offset <= code.len() && code.is_char_boundary(*offset))
        .collect();
    bounds.sort_unstable();
    bounds.dedup();

    let language = info.split_whitespace().next().unwrap_or_default();
    let mut html = if language.is_empty() {
        String::from("<pre><code>")
    } else {
        format!("<pre><code class=\"language-{}\">", escape_html(language))
    };
    for pair in bounds.windows(2) {
        let text = escape_html(&code[pair[0]..pair[1]]);
        let (light, dark) = (style_at(light, pair[0]), style_at(dark, pair[0]));
        let mut style = String::new();
        for (name, run) in [("--light", light), ("--dark", dark)] {
            if let Some((red, green, blue)) = run.and_then(|run| run.color) {
                let _ = write!(style, "{name}:#{red:02x}{green:02x}{blue:02x};");
            }
        }
        if light.is_some_and(|run| run.bold) {
            style.push_str("font-weight:bold;");
        }
        if light.is_some_and(|run| run.italic) {
            style.push_str("font-style:italic;");
        }
        if style.is_empty() {
            html.push_str(&text);
        } else {
            let _ = write!(html, "<span style=\"{style}\">{text}</span>");
        }
    }
    html.push_str("</code></pre>\n");
    html
}

/// A standalone HTML page of the document: images from its folder embedded, code coloured
/// as in the preview, and a stylesheet of its own for the light and the dark appearance.
#[expect(clippy::too_many_lines, reason = "stateful HTML exporter pass")]
pub fn render_html(text: &str, options: &Options) -> String {
    let mut events = Vec::new();
    let mut code: Option<(String, String)> = None;
    let mut code_blocks = 0;
    // Whether each open image is kept; one that is not leaves its text behind.
    let mut images: Vec<bool> = Vec::new();
    // Footnotes are numbered in the order they first come in, as pulldown-cmark numbers
    // them, and the first reference to each is the one its note links back to.
    let mut footnote_numbers: HashMap<String, usize> = HashMap::new();
    let mut referenced: HashSet<String> = HashSet::new();
    let mut footnotes: Vec<String> = Vec::new();
    // The styles raw HTML opened and has not closed, and its other elements.
    let mut html_styles: Vec<HtmlStyle> = Vec::new();
    let mut html_open: OpenHtml<Opened> = OpenHtml::default();
    // An image an `<img>` tag gave a width: its address, its width and its alternative text.
    let mut sized_image: Option<(String, i32, String)> = None;
    for (event, _) in markdown::events(text) {
        let closed = html_open.follow(&event);
        if !closed.is_empty() {
            let close = close_styles(&mut html_styles) + &end_tags(closed);
            events.push(Event::Html(format!("{close}\n").into()));
        }
        if let Some((source, width, alt)) = sized_image.as_mut() {
            match event {
                Event::Text(text) | Event::Code(text) => alt.push_str(&text),
                Event::End(TagEnd::Image) => {
                    images.pop();
                    events.push(Event::InlineHtml(
                        format!(
                            "<img src=\"{}\" alt=\"{}\" width=\"{width}\" />",
                            escape_html(source),
                            escape_html(alt)
                        )
                        .into(),
                    ));
                    sized_image = None;
                }
                _ => {}
            }
            continue;
        }
        if let Some((info, block)) = code.as_mut() {
            match event {
                Event::Text(text) => block.push_str(&text),
                Event::End(TagEnd::CodeBlock) => {
                    let empty = Vec::new();
                    events.push(Event::Html(
                        code_block_html(
                            markdown::shown_code(block),
                            info,
                            options.light.get(code_blocks).unwrap_or(&empty),
                            options.dark.get(code_blocks).unwrap_or(&empty),
                        )
                        .into(),
                    ));
                    code_blocks += 1;
                    code = None;
                }
                _ => {}
            }
            continue;
        }
        match event {
            // Untrusted document content is exported to a file that may be opened in a
            // browser. Raw HTML is not passed through (no `<script>`/`onerror=`), and link and
            // image URLs are scheme-filtered, mirroring the in-app preview's own allow-list.
            // pulldown-cmark performs no sanitization of its own. The text of raw HTML is
            // written escaped, and only `<details>`, `<summary>`, the elements of text styles
            // and blocks, as `<div>`, are written again, without their attributes but `open`
            // and alignment, which is written as a class.
            Event::Html(ref chunk) | Event::InlineHtml(ref chunk) => {
                let block = matches!(event, Event::Html(_));
                let parts = html_parts(chunk);
                let mut html = String::new();
                for part in &parts {
                    match part {
                        HtmlPart::Text(text) => {
                            html.push_str(&escape_html(text).replace('\n', "<br>\n"));
                        }
                        HtmlPart::DetailsStart { open } => {
                            html.push_str(if *open { "<details open>" } else { "<details>" });
                            html_open.open(Opened::Details);
                        }
                        HtmlPart::DetailsEnd => {
                            let closed = html_open.close(true, |open| *open == Opened::Details);
                            if !closed.is_empty() {
                                html.push_str(&close_styles(&mut html_styles));
                                html.push_str(&end_tags(closed));
                            }
                        }
                        HtmlPart::SummaryStart => html.push_str("<summary>"),
                        HtmlPart::SummaryEnd => html.push_str("</summary>"),
                        // A block written inside the text of a paragraph would end the paragraph.
                        HtmlPart::BlockStart(opened) if block => {
                            html.push_str(&close_styles(&mut html_styles));
                            html.push_str(match opened.align {
                                Some(HtmlAlign::Center) => "<div class=\"align-center\">",
                                Some(HtmlAlign::Right) => "<div class=\"align-right\">",
                                None => "<div>",
                            });
                            html_open.open(Opened::Block {
                                paragraph: opened.paragraph,
                            });
                        }
                        HtmlPart::BlockEnd { paragraph } if block => {
                            let closed = html_open.close(true, |open| {
                                *open
                                    == Opened::Block {
                                        paragraph: *paragraph,
                                    }
                            });
                            if !closed.is_empty() {
                                html.push_str(&close_styles(&mut html_styles));
                                html.push_str(&end_tags(closed));
                            }
                        }
                        HtmlPart::BlockStart(_) | HtmlPart::BlockEnd { .. } => {}
                        HtmlPart::StyleStart(style) => {
                            let _ = write!(html, "<{}>", style.element());
                            html_styles.push(*style);
                        }
                        // Elements have to nest: the styles opened inside the one that ends
                        // are ended with it and started again.
                        HtmlPart::StyleEnd(style) => {
                            if let Some(index) = html_styles.iter().rposition(|open| open == style)
                            {
                                let inner = html_styles.split_off(index);
                                for open in inner.iter().rev() {
                                    let _ = write!(html, "</{}>", open.element());
                                }
                                for open in &inner[1..] {
                                    let _ = write!(html, "<{}>", open.element());
                                    html_styles.push(*open);
                                }
                            }
                        }
                    }
                }
                if block {
                    html.push_str(&close_styles(&mut html_styles));
                    // The text of a block of its own is a paragraph, as in the preview.
                    let text = parts.iter().any(
                        |part| matches!(part, HtmlPart::Text(text) if !text.trim().is_empty()),
                    );
                    let structure = parts.iter().any(|part| {
                        !matches!(
                            part,
                            HtmlPart::Text(_) | HtmlPart::StyleStart(_) | HtmlPart::StyleEnd(_)
                        )
                    });
                    if text && !structure {
                        html = format!("<p>{html}</p>");
                    }
                }
                if !html.is_empty() {
                    events.push(if block {
                        Event::Html(format!("{html}\n").into())
                    } else {
                        Event::InlineHtml(html.into())
                    });
                }
            }
            // The paragraphs of raw HTML it leaves open end with it.
            Event::End(TagEnd::HtmlBlock) => {
                let closed =
                    html_open.close(false, |open| *open == Opened::Block { paragraph: true });
                if !closed.is_empty() {
                    let close = close_styles(&mut html_styles) + &end_tags(closed);
                    events.push(Event::Html(format!("{close}\n").into()));
                }
                events.push(Event::End(TagEnd::HtmlBlock));
            }
            // As the end of a paragraph closes them in a browser.
            Event::End(
                end @ (TagEnd::Paragraph | TagEnd::Heading(_) | TagEnd::TableCell | TagEnd::Item),
            ) => {
                let close = close_styles(&mut html_styles);
                if !close.is_empty() {
                    events.push(Event::InlineHtml(close.into()));
                }
                events.push(Event::End(end));
            }
            Event::Start(Tag::CodeBlock(kind)) => {
                let info = match kind {
                    CodeBlockKind::Fenced(info) => info.to_string(),
                    CodeBlockKind::Indented => String::new(),
                };
                code = Some((info, String::new()));
            }
            // A wide table scrolls sideways in its own box, as in the preview.
            Event::Start(Tag::Table(alignments)) => {
                events.push(Event::Html("<div class=\"table\">\n".into()));
                events.push(Event::Start(Tag::Table(alignments)));
            }
            Event::End(TagEnd::Table) => {
                events.push(Event::End(TagEnd::Table));
                events.push(Event::Html("</div>\n".into()));
            }
            Event::Start(Tag::Link {
                link_type,
                dest_url,
                title,
                id,
            }) => events.push(Event::Start(Tag::Link {
                link_type,
                dest_url: sanitize_export_url(dest_url),
                title,
                id,
            })),
            // An image of the document's folder is embedded, a web image stays a link to
            // it, and anything else, as in the preview, shows its alternative text.
            Event::Start(Tag::Image {
                link_type,
                dest_url,
                title,
                id,
            }) => {
                let lower = dest_url.trim().to_ascii_lowercase();
                let source = if lower.starts_with("http://") || lower.starts_with("https://") {
                    Some(dest_url.to_string())
                } else {
                    markdown::local_image_path(&dest_url, options.base_dir.as_deref())
                        .and_then(|path| image_data_uri(&path))
                };
                images.push(source.is_some());
                if let Some(source) = source {
                    match markdown::image_width(link_type, &id) {
                        Some(width) => sized_image = Some((source, width, String::new())),
                        None => events.push(Event::Start(Tag::Image {
                            link_type,
                            dest_url: source.into(),
                            title,
                            id,
                        })),
                    }
                }
            }
            Event::End(TagEnd::Image) => {
                if images.pop().unwrap_or(false) {
                    events.push(Event::End(TagEnd::Image));
                }
            }
            // Math that typesets is drawn in SVG, which every browser shows without a script
            // or a font; math that does not has been made code already.
            Event::InlineMath(ref latex) | Event::DisplayMath(ref latex) => {
                let display = matches!(event, Event::DisplayMath(_));
                if let Some(formula) = math::typeset(latex, display) {
                    let svg = formula.svg(latex);
                    events.push(Event::InlineHtml(
                        if display {
                            format!("<span class=\"math-display\">{svg}</span>")
                        } else {
                            svg
                        }
                        .into(),
                    ));
                }
            }
            Event::FootnoteReference(name) => {
                let next = footnote_numbers.len() + 1;
                let number = *footnote_numbers.entry(name.to_string()).or_insert(next);
                let id = if referenced.insert(name.to_string()) {
                    format!(
                        " id=\"{}\"",
                        escape_html(&markdown::footnote_reference_id(&name))
                    )
                } else {
                    String::new()
                };
                events.push(Event::InlineHtml(
                    format!(
                        "<sup class=\"footnote-reference\"{id}><a href=\"#{}\">{number}</a></sup>",
                        escape_html(&markdown::footnote_id(&name))
                    )
                    .into(),
                ));
            }
            Event::Start(Tag::FootnoteDefinition(name)) => {
                let next = footnote_numbers.len() + 1;
                let number = *footnote_numbers.entry(name.to_string()).or_insert(next);
                events.push(Event::Html(
                    format!(
                        "<div class=\"footnote-definition\" id=\"{}\"><sup class=\"footnote-definition-label\">{number}</sup>\n",
                        escape_html(&markdown::footnote_id(&name))
                    )
                    .into(),
                ));
                footnotes.push(name.to_string());
            }
            Event::End(TagEnd::FootnoteDefinition) => {
                let name = footnotes.pop().unwrap_or_default();
                events.push(Event::Html(
                    format!(
                        "<a href=\"#{}\" class=\"footnote-backref\">{}</a></div>\n",
                        escape_html(&markdown::footnote_reference_id(&name)),
                        markdown::FOOTNOTE_BACKLINK.trim_start_matches('\u{a0}')
                    )
                    .into(),
                ));
            }
            other => events.push(other),
        }
    }
    let closed = html_open.close_all();
    if !closed.is_empty() {
        let close = close_styles(&mut html_styles) + &end_tags(closed);
        events.push(Event::Html(format!("{close}\n").into()));
    }
    let mut body = String::new();
    pulldown_cmark::html::push_html(&mut body, events.into_iter());

    let text_font = css_string(&options.text_font);
    let monospace_font = css_string(&options.monospace_font);
    let width = options.width;
    let css = format!(
        r#"
:root {{ color-scheme: light dark; }}
* {{ box-sizing: border-box; }}
body {{ margin: 0; padding: 32px 16px; background: #ffffff; color: rgba(0, 0, 6, 0.8); font-family: {text_font}, sans-serif; line-height: 1.6; overflow-wrap: break-word; }}
main {{ max-width: {width}px; margin: 0 auto; padding: 0 16px; }}
a {{ color: #1c71d8; }}
h1 {{ font-size: 2em; }}
h2 {{ font-size: 1.75em; }}
h3 {{ font-size: 1.5em; }}
h4, h5, h6 {{ font-size: 1.2em; }}
h1, h2, h3, h4, h5, h6 {{ line-height: 1.25; }}
code, pre {{ font-family: {monospace_font}, monospace; }}
code {{ font-size: 0.9em; padding: 0.1em 0.3em; border-radius: 4px; background: rgba(128, 128, 128, 0.15); }}
pre {{ padding: 12px; border: 1px solid rgba(128, 128, 128, 0.25); border-radius: 12px; overflow-x: auto; line-height: 1.4; }}
pre code {{ padding: 0; background: none; }}
pre span {{ color: var(--light); }}
blockquote {{ margin: 1em 0; padding: 0.75em 1.25em; border-radius: 12px; background: rgba(128, 128, 128, 0.1); color: rgba(0, 0, 0, 0.6); font-style: italic; }}
blockquote > :first-child {{ margin-top: 0; }}
blockquote > :last-child {{ margin-bottom: 0; }}
.table {{ margin: 1em 0; overflow-x: auto; border: 1px solid rgba(128, 128, 128, 0.25); border-radius: 12px; }}
table {{ min-width: 100%; border-collapse: collapse; }}
th, td {{ padding: 10px 12px; border-top: 1px solid rgba(128, 128, 128, 0.25); border-left: 1px solid rgba(128, 128, 128, 0.25); text-align: left; vertical-align: top; }}
thead th {{ border-top: none; background: rgba(128, 128, 128, 0.08); }}
th:first-child, td:first-child {{ border-left: none; }}
img {{ display: block; max-width: 100%; height: auto; margin: 12px auto; }}
.align-center {{ text-align: center; }}
.align-right {{ text-align: right; }}
.align-right img {{ margin-right: 0; }}
hr {{ margin: 1.5em 0; border: none; border-top: 1px solid rgba(128, 128, 128, 0.3); }}
li > input[type="checkbox"], li > p > input[type="checkbox"] {{ margin: 0 0.4em 0 0; }}
ul > li:has(> input[type="checkbox"]), ul > li:has(> p > input[type="checkbox"]) {{ list-style: none; }}
dt {{ font-weight: bold; }}
dd {{ margin: 0 0 0.5em 20px; }}
.markdown-alert-note > p:first-child {{ color: #0461be; }}
.markdown-alert-tip > p:first-child {{ color: #15772e; }}
.markdown-alert-important > p:first-child {{ color: #8939a4; }}
.markdown-alert-warning > p:first-child {{ color: #905300; }}
.markdown-alert-caution > p:first-child {{ color: #c00023; }}
.markdown-alert-note {{ border-left: 4px solid #0461be; }}
.markdown-alert-tip {{ border-left: 4px solid #15772e; }}
.markdown-alert-important {{ border-left: 4px solid #8939a4; }}
.markdown-alert-warning {{ border-left: 4px solid #905300; }}
.markdown-alert-caution {{ border-left: 4px solid #c00023; }}
.footnote-definition {{ margin: 0.5em 0; }}
.footnote-definition p {{ display: inline; }}
svg.math {{ overflow: visible; }}
.math-display {{ display: block; margin: 0.5em 0; text-align: center; }}
.footnote-backref {{ margin-left: 0.25em; text-decoration: none; }}
@media (prefers-color-scheme: dark) {{
  body {{ background: #1d1d20; color: #ffffff; }}
  a {{ color: #78aeed; }}
  pre span {{ color: var(--dark); }}
  blockquote {{ color: rgba(255, 255, 255, 0.7); }}
  .markdown-alert-note > p:first-child {{ color: #81d0ff; }}
  .markdown-alert-tip > p:first-child {{ color: #8de698; }}
  .markdown-alert-important > p:first-child {{ color: #fba7ff; }}
  .markdown-alert-warning > p:first-child {{ color: #ffc057; }}
  .markdown-alert-caution > p:first-child {{ color: #ff888c; }}
  .markdown-alert-note {{ border-left-color: #81d0ff; }}
  .markdown-alert-tip {{ border-left-color: #8de698; }}
  .markdown-alert-important {{ border-left-color: #fba7ff; }}
  .markdown-alert-warning {{ border-left-color: #ffc057; }}
  .markdown-alert-caution {{ border-left-color: #ff888c; }}
}}
@media print {{
  body {{ padding: 0; }}
  main {{ max-width: none; }}
  pre, .table {{ overflow: visible; }}
  pre {{ white-space: pre-wrap; }}
}}"#
    );
    let title = escape_html(&options.title);
    format!(
        "<!DOCTYPE html>\n<html>\n<head>\n<meta charset=\"utf-8\">\n<meta name=\"viewport\" content=\"width=device-width, initial-scale=1\">\n<title>{title}</title>\n<style>{css}\n</style>\n</head>\n<body>\n<main>\n{body}</main>\n</body>\n</html>\n"
    )
}

#[cfg(test)]
mod tests;
