use std::collections::HashSet;

use pulldown_cmark::{Alignment, CodeBlockKind, Event, Tag, TagEnd};

use super::{
    Block, ITEM_GAP, Inline, LIST_INDENT, Object, PARAGRAPH_GAP, Paragraph, QUOTE_INDENT, Quote,
    Row,
};
use crate::export::Options;
use crate::markdown::{
    self,
    html::{self, HtmlAlign, HtmlBlock, HtmlPart, HtmlStyle, OpenHtml},
};
use crate::math;

/// The blocks of a document, in the order they are set, read from its Markdown events the
/// way the preview reads them.
pub(super) struct Reader<'a> {
    options: &'a Options,
    blocks: Vec<Block>,
    paragraph: Paragraph,
    /// The length of what opens the paragraph, a list marker or a footnote label, which does
    /// not make it worth setting on its own.
    prefix: usize,
    /// Whether the prefix is a list marker, which wrapped lines hang after.
    hanging: bool,
    heading: Option<usize>,
    heading_id: Option<String>,
    style: Inline,
    bold_depth: u16,
    italic_depth: u16,
    strikethrough_depth: u16,
    /// The styles raw HTML opened, which it may never close, and the blocks it opened, with
    /// how each aligns its content.
    html_styles: Vec<HtmlStyle>,
    html_blocks: OpenHtml<HtmlBlock>,
    lists: Vec<Option<u64>>,
    /// How many definitions of definition lists are open.
    definitions: usize,
    quote: Quote,
    /// How many blockquotes have started.
    quotes: usize,
    links: Vec<(String, usize)>,
    /// Whether each open image is shown, which hides its alternative text.
    images: Vec<bool>,
    /// The labels of the open footnotes.
    footnotes: Vec<String>,
    /// The labels of the footnotes referred to so far.
    referenced: HashSet<String>,
    code: Option<(String, String)>,
    code_blocks: usize,
    /// The open table: its alignments, its rows and the row being read.
    table: Option<(Vec<Alignment>, Vec<Row>, Row)>,
}

impl<'a> Reader<'a> {
    pub(super) fn new(options: &'a Options) -> Self {
        Self {
            options,
            blocks: Vec::new(),
            paragraph: Paragraph::default(),
            prefix: 0,
            hanging: false,
            heading: None,
            heading_id: None,
            style: Inline::default(),
            bold_depth: 0,
            italic_depth: 0,
            strikethrough_depth: 0,
            html_styles: Vec::new(),
            html_blocks: OpenHtml::default(),
            lists: Vec::new(),
            definitions: 0,
            quote: Quote::default(),
            quotes: 0,
            links: Vec::new(),
            images: Vec::new(),
            footnotes: Vec::new(),
            referenced: HashSet::new(),
            code: None,
            code_blocks: 0,
            table: None,
        }
    }

    fn set_bold(&mut self, enter: bool) {
        if enter {
            self.bold_depth = self.bold_depth.saturating_add(1);
        } else {
            self.bold_depth = self.bold_depth.saturating_sub(1);
        }
        self.style.bold = self.bold_depth > 0;
    }

    fn set_italic(&mut self, enter: bool) {
        if enter {
            self.italic_depth = self.italic_depth.saturating_add(1);
        } else {
            self.italic_depth = self.italic_depth.saturating_sub(1);
        }
        self.style.italic = self.italic_depth > 0;
    }

    fn set_strikethrough(&mut self, enter: bool) {
        if enter {
            self.strikethrough_depth = self.strikethrough_depth.saturating_add(1);
        } else {
            self.strikethrough_depth = self.strikethrough_depth.saturating_sub(1);
        }
        self.style.strikethrough = self.strikethrough_depth > 0;
    }

    fn indent(&self) -> f64 {
        (self.lists.len() + self.definitions) as f64 * LIST_INDENT
            + self.quote.shown_depth() as f64 * QUOTE_INDENT
    }

    fn has_text(&self) -> bool {
        !self.paragraph.text[self.prefix..].trim().is_empty()
    }

    /// Set the paragraph read so far, if it has more than its prefix, followed by `gap`.
    fn flush(&mut self, gap: f64) {
        let mut paragraph = std::mem::take(&mut self.paragraph);
        // Line breaks at the end, as raw HTML leaves, would set empty lines.
        let end = paragraph.text.trim_end_matches('\n').len();
        if paragraph.styles.iter().all(|(range, _)| range.end <= end)
            && paragraph.links.iter().all(|(range, _)| range.end <= end)
            && paragraph.objects.iter().all(|(index, _)| *index < end)
            && paragraph.anchors.iter().all(|(index, _)| *index <= end)
        {
            paragraph.text.truncate(end);
        }
        paragraph.align = self.html_align();
        let marker = if self.hanging { self.prefix } else { 0 };
        let has_text = !paragraph.text[self.prefix..].trim().is_empty();
        self.prefix = 0;
        self.hanging = false;
        if !has_text {
            return;
        }
        // An item's marker sits one step out from the text of the list.
        let indent = if marker > 0 {
            self.indent() - LIST_INDENT
        } else {
            self.indent()
        };
        self.blocks.push(Block::Text {
            paragraph,
            heading: self.heading,
            id: self.heading.and(self.heading_id.clone()),
            indent,
            marker,
            quote: self.quote,
            gap,
        });
    }

    /// How the innermost block of raw HTML that aligns its content aligns it.
    fn html_align(&self) -> Option<HtmlAlign> {
        self.html_blocks.iter().rev().find_map(|block| block.align)
    }

    /// Leave at least `gap` after the last block.
    fn widen_gap(&mut self, gap: f64) {
        if let Some(Block::Text { gap: last, .. }) = self.blocks.last_mut() {
            *last = last.max(gap);
        }
    }

    /// The style of text read now: that of the Markdown around it, and of the raw HTML.
    fn text_style(&self) -> Inline {
        let mut style = self.style;
        for html_style in &self.html_styles {
            match html_style {
                HtmlStyle::Bold => style.bold = true,
                HtmlStyle::Italic => style.italic = true,
                HtmlStyle::Strikethrough => style.strikethrough = true,
                HtmlStyle::Underline => style.underline = true,
                HtmlStyle::Code | HtmlStyle::Keyboard => style.code = true,
                HtmlStyle::Superscript => style.superscript = true,
                HtmlStyle::Subscript => style.subscript = true,
                HtmlStyle::Mark => style.mark = true,
            }
        }
        style
    }

    fn push_text(&mut self, text: &str) {
        if let Some(shown) = self.images.last() {
            // Kept for an image that turns out not to decode.
            if *shown {
                if let Some(Block::Image { alt, .. }) = self.blocks.last_mut() {
                    alt.push_str(text);
                }
                return;
            }
            let style = Inline {
                italic: true,
                ..self.text_style()
            };
            self.paragraph.push(text, style);
            return;
        }
        self.paragraph.push(text, self.text_style());
    }

    pub(super) fn read(mut self, text: &str) -> Vec<Block> {
        for (event, _) in markdown::events_with_emoji(text, markdown::font_has_emoji) {
            self.event(event);
        }
        self.flush(PARAGRAPH_GAP);
        self.blocks
    }

    #[expect(
        clippy::too_many_lines,
        reason = "markdown-to-PDF block builder dispatch"
    )]
    fn event(&mut self, event: Event) {
        if let Some((_, code)) = self.code.as_mut() {
            match event {
                Event::Text(text) => code.push_str(&text),
                Event::End(TagEnd::CodeBlock) => {
                    let (_, code) = self.code.take().unwrap_or_default();
                    self.blocks.push(Block::Code {
                        code: markdown::shown_code(&code).to_owned(),
                        runs: self
                            .options
                            .light
                            .get(self.code_blocks)
                            .cloned()
                            .unwrap_or_default(),
                        indent: self.indent(),
                        quote: self.quote,
                    });
                    self.code_blocks += 1;
                }
                _ => {}
            }
            return;
        }

        if let Event::Start(_) = event {
            self.html_blocks.follow(&event);
        }
        match event {
            Event::Start(tag) => self.start(tag),
            // The blocks of raw HTML opened in a container end after what it holds is set.
            Event::End(tag) => {
                self.end(tag);
                self.html_blocks.follow(&Event::End(tag));
            }
            Event::Text(text) => self.push_text(&text),
            Event::Code(code) => {
                let style = self.style;
                self.style.code = true;
                self.push_text(&code);
                self.style = style;
            }
            // A `<details>` element is set open, its summary in bold on a line of its own.
            Event::Html(ref html) | Event::InlineHtml(ref html) => {
                for part in html::html_parts_with_emoji(html, markdown::font_has_emoji) {
                    match part {
                        HtmlPart::Text(text) => {
                            // A line break is not set at the start of a line, nor twice.
                            let mut text = text.as_str();
                            if !self.has_text() || self.paragraph.text.ends_with('\n') {
                                text = text.trim_start_matches('\n');
                            }
                            let mut collapsed = String::with_capacity(text.len());
                            for c in text.chars() {
                                if !(c == '\n' && collapsed.ends_with('\n')) {
                                    collapsed.push(c);
                                }
                            }
                            self.push_text(&collapsed);
                        }
                        HtmlPart::SummaryStart => {
                            self.flush(PARAGRAPH_GAP);
                            self.style.bold = true;
                        }
                        HtmlPart::SummaryEnd => {
                            self.flush(ITEM_GAP);
                            self.style.bold = false;
                        }
                        HtmlPart::DetailsStart { .. } | HtmlPart::DetailsEnd => {
                            self.flush(PARAGRAPH_GAP);
                        }
                        // A block is a paragraph of its own; blocks inside text are not laid
                        // out.
                        HtmlPart::BlockStart(block) if matches!(event, Event::Html(_)) => {
                            self.flush(PARAGRAPH_GAP);
                            self.html_blocks.open(block);
                        }
                        HtmlPart::BlockEnd { paragraph } if matches!(event, Event::Html(_)) => {
                            self.flush(PARAGRAPH_GAP);
                            self.html_blocks
                                .close(true, |block| block.paragraph == paragraph);
                        }
                        HtmlPart::BlockStart(_) | HtmlPart::BlockEnd { .. } => {}
                        HtmlPart::StyleStart(style) => self.html_styles.push(style),
                        HtmlPart::StyleEnd(style) => {
                            if let Some(index) = self.html_styles.iter().rposition(|s| *s == style)
                            {
                                self.html_styles.remove(index);
                            }
                        }
                    }
                }
                // As the end of a paragraph closes them in a browser.
                if matches!(event, Event::Html(_)) {
                    self.html_styles.clear();
                }
            }
            Event::InlineMath(ref latex) | Event::DisplayMath(ref latex) => {
                let display = matches!(event, Event::DisplayMath(_));
                // Math that does not typeset has been made code already.
                if let Some(formula) = math::typeset(latex, display) {
                    // A displayed formula is a centred paragraph of its own, as in the preview.
                    if display && self.has_text() {
                        self.flush(PARAGRAPH_GAP);
                    }
                    self.paragraph
                        .push_object(Object::Math { formula, display });
                    if display {
                        self.flush(PARAGRAPH_GAP);
                    }
                }
            }
            // Not at the start of the paragraph after a displayed formula.
            Event::SoftBreak if !self.has_text() && self.table.is_none() => {}
            Event::SoftBreak => self.push_text(" "),
            Event::HardBreak => self.push_text("\n"),
            // A reference links to its note, and the first one is where the note links back to.
            Event::FootnoteReference(name) => {
                let style = Inline {
                    footnote: true,
                    ..self.style
                };
                let start = self.paragraph.text.len();
                if self.referenced.insert(name.to_string()) {
                    self.paragraph
                        .anchors
                        .push((start, markdown::footnote_reference_id(&name)));
                }
                self.paragraph.push(&format!("[{name}]"), style);
                let end = self.paragraph.text.len();
                self.paragraph
                    .links
                    .push((start..end, format!("#{}", markdown::footnote_id(&name))));
            }
            Event::TaskListMarker(checked) => {
                // The box takes the place of a bullet, as in the preview.
                if self.hanging
                    && self.lists.last() == Some(&None)
                    && self.paragraph.text.len() == self.prefix
                {
                    self.paragraph = Paragraph::default();
                }
                self.paragraph.push_object(Object::Task(checked));
                self.paragraph.push(" ", self.style);
                self.prefix = self.paragraph.text.len();
            }
            Event::Rule => {
                self.flush(PARAGRAPH_GAP);
                self.blocks.push(Block::Rule);
            }
        }
    }

    #[expect(clippy::too_many_lines, reason = "markdown tag start dispatch")]
    fn start(&mut self, tag: Tag) {
        match tag {
            Tag::Paragraph => {
                if self.has_text() {
                    self.flush(PARAGRAPH_GAP);
                }
            }
            Tag::Heading { level, id, .. } => {
                self.flush(PARAGRAPH_GAP);
                self.heading = Some(level as usize);
                self.heading_id = id.map(|id| id.to_string());
            }
            Tag::DefinitionListTitle => {
                self.flush(PARAGRAPH_GAP);
                self.set_bold(true);
            }
            Tag::DefinitionListDefinition => {
                self.flush(ITEM_GAP);
                self.definitions += 1;
            }
            Tag::BlockQuote(kind) => {
                self.flush(PARAGRAPH_GAP);
                self.quotes += 1;
                let indent = self.indent();
                self.quote.enter(self.quotes, kind, indent);
                // The title of an alert is in its colour.
                self.style.alert = kind;
            }
            Tag::CodeBlock(kind) => {
                self.flush(PARAGRAPH_GAP);
                let info = match kind {
                    CodeBlockKind::Fenced(info) => info.to_string(),
                    CodeBlockKind::Indented => String::new(),
                };
                self.code = Some((info, String::new()));
            }
            Tag::List(first) => {
                if self.has_text() {
                    self.flush(ITEM_GAP);
                }
                self.lists.push(first);
            }
            Tag::Item => {
                if self.has_text() {
                    self.flush(ITEM_GAP);
                }
                let marker = markdown::list_marker(&mut self.lists);
                let style = Inline {
                    bold: true,
                    ..Inline::default()
                };
                self.paragraph.push(&marker, style);
                self.prefix = self.paragraph.text.len();
                self.hanging = true;
            }
            Tag::FootnoteDefinition(label) => {
                self.flush(PARAGRAPH_GAP);
                self.paragraph
                    .anchors
                    .push((0, markdown::footnote_id(&label)));
                self.footnotes.push(label.to_string());
                let style = Inline {
                    bold: true,
                    ..Inline::default()
                };
                self.paragraph.push(&format!("[{label}]: "), style);
                self.prefix = self.paragraph.text.len();
            }
            Tag::Table(alignments) => {
                self.flush(PARAGRAPH_GAP);
                self.table = Some((alignments, Vec::new(), Vec::new()));
            }
            Tag::TableHead | Tag::TableRow | Tag::TableCell => {
                self.paragraph = Paragraph::default();
            }
            Tag::Emphasis => self.set_italic(true),
            Tag::Strong => self.set_bold(true),
            Tag::Strikethrough => self.set_strikethrough(true),
            Tag::Link { dest_url, .. } => {
                self.links
                    .push((dest_url.to_string(), self.paragraph.text.len()));
                self.style.link = true;
            }
            Tag::Image {
                link_type,
                dest_url,
                id,
                ..
            } => {
                let path = markdown::local_image_path(&dest_url, self.options.base_dir.as_deref());
                self.images.push(path.is_some());
                if let Some(path) = path {
                    self.flush(PARAGRAPH_GAP);
                    self.blocks.push(Block::Image {
                        path,
                        alt: String::new(),
                        width: markdown::image_width(link_type, &id),
                        align: self.html_align(),
                        indent: self.indent(),
                        quote: self.quote,
                    });
                }
            }
            _ => {}
        }
    }

    fn end(&mut self, tag: TagEnd) {
        match tag {
            // The title of an alert sits right over its text, as in the preview.
            TagEnd::Paragraph if self.style.alert.is_some() => {
                self.style.alert = None;
                self.html_styles.clear();
                self.flush(ITEM_GAP);
            }
            TagEnd::Paragraph => {
                self.html_styles.clear();
                self.flush(PARAGRAPH_GAP);
            }
            TagEnd::Heading(_) => {
                self.html_styles.clear();
                self.flush(PARAGRAPH_GAP);
                self.heading = None;
                self.heading_id = None;
            }
            TagEnd::DefinitionListTitle => {
                self.flush(ITEM_GAP);
                self.set_bold(false);
            }
            TagEnd::DefinitionListDefinition => {
                self.flush(ITEM_GAP);
                self.definitions = self.definitions.saturating_sub(1);
            }
            TagEnd::DefinitionList => self.widen_gap(PARAGRAPH_GAP),
            TagEnd::BlockQuote(_) => {
                self.flush(PARAGRAPH_GAP);
                self.quote.leave();
                self.widen_gap(PARAGRAPH_GAP);
            }
            TagEnd::List(_) => {
                self.flush(ITEM_GAP);
                self.lists.pop();
                if self.lists.is_empty() {
                    self.widen_gap(PARAGRAPH_GAP);
                }
            }
            TagEnd::Item => self.flush(ITEM_GAP),
            TagEnd::FootnoteDefinition => {
                self.flush(PARAGRAPH_GAP);
                // After the last word of the note, whose paragraph is set by now.
                let label = self.footnotes.pop().unwrap_or_default();
                if let Some(Block::Text { paragraph, .. }) = self.blocks.last_mut() {
                    let start = paragraph.text.len() + '\u{a0}'.len_utf8();
                    paragraph.push(markdown::FOOTNOTE_BACKLINK, Inline::default());
                    let end = paragraph.text.len();
                    let url = format!("#{}", markdown::footnote_reference_id(&label));
                    paragraph.styles.push((
                        start..end,
                        Inline {
                            link: true,
                            ..Inline::default()
                        },
                    ));
                    paragraph.links.push((start..end, url));
                }
            }
            // The paragraphs of raw HTML it leaves open end with it.
            TagEnd::HtmlBlock => {
                self.flush(PARAGRAPH_GAP);
                self.html_blocks.close(false, |block| block.paragraph);
            }
            TagEnd::TableCell => {
                self.html_styles.clear();
                let cell = std::mem::take(&mut self.paragraph);
                if let Some((_, _, row)) = self.table.as_mut() {
                    row.push(cell);
                }
            }
            TagEnd::TableHead | TagEnd::TableRow => {
                if let Some((_, rows, row)) = self.table.as_mut() {
                    rows.push(std::mem::take(row));
                }
            }
            TagEnd::Table => {
                if let Some((alignments, rows, _)) = self.table.take() {
                    self.blocks.push(Block::Table {
                        rows,
                        alignments,
                        indent: self.indent(),
                        quote: self.quote,
                    });
                }
            }
            TagEnd::Emphasis => self.set_italic(false),
            TagEnd::Strong => self.set_bold(false),
            TagEnd::Strikethrough => self.set_strikethrough(false),
            TagEnd::Link => {
                if let Some((url, start)) = self.links.pop()
                    && (markdown::is_safe_link(&url) || url.starts_with('#'))
                {
                    let end = self.paragraph.text.len();
                    self.paragraph.links.push((start..end, url));
                }
                self.style.link = !self.links.is_empty();
            }
            TagEnd::Image => {
                self.images.pop();
            }
            _ => {}
        }
    }
}
