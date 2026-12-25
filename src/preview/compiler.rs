use std::{collections::HashSet, ops::Range, path::PathBuf};

use meridian_toolkit::prelude::*;
use pulldown_cmark::{Alignment, BlockQuoteKind, CodeBlockKind, Event, Tag, TagEnd};

use super::{
    PreviewBlock, PreviewStyle, TableCell, TaskBox, alert_color_rgba, build_code_rich_runs,
    formula_inline_run, render::cached_image_dimensions,
};
use crate::{
    markdown::{
        self,
        html::{self, HtmlAlign, HtmlBlock, HtmlPart, HtmlStyle, OpenHtml},
    },
    math, syntax,
};

#[derive(Clone, Copy, Debug, Default)]
struct InlineState {
    bold: bool,
    italic: bool,
    strikethrough: bool,
    underline: bool,
    code: bool,
    superscript: bool,
    subscript: bool,
    mark: bool,
    footnote: bool,
    alert: Option<BlockQuoteKind>,
}

enum Container {
    Root(Vec<PreviewBlock>),
    BlockQuote {
        alert: Option<BlockQuoteKind>,
        blocks: Vec<PreviewBlock>,
    },
    ListItem {
        depth: usize,
        marker: String,
        task: Option<TaskBox>,
        blocks: Vec<PreviewBlock>,
    },
    Details {
        id: usize,
        summary: String,
        default_open: bool,
        reading_summary: bool,
        summary_rich_id: usize,
        blocks: Vec<PreviewBlock>,
    },
    DefinitionDesc(Vec<PreviewBlock>),
}

impl Container {
    fn blocks_mut(&mut self) -> &mut Vec<PreviewBlock> {
        match self {
            Self::Root(blocks)
            | Self::BlockQuote { blocks, .. }
            | Self::ListItem { blocks, .. }
            | Self::Details { blocks, .. }
            | Self::DefinitionDesc(blocks) => blocks,
        }
    }
}

struct TableBuild {
    alignments: Vec<Alignment>,
    rows: Vec<Vec<TableCell>>,
    current_row: Vec<TableCell>,
    in_head: bool,
}

enum CanonicalBase {
    Pending,
    Resolved(Option<PathBuf>),
}

pub(super) struct Compiler<'a> {
    style: &'a PreviewStyle<'a>,
    canonical_base: CanonicalBase,
    stack: Vec<Container>,
    runs: Vec<RichRun>,
    anchors: Vec<String>,
    heading: Option<(u8, Option<String>)>,
    in_def_term: bool,
    inline: InlineState,
    bold_depth: u16,
    italic_depth: u16,
    strikethrough_depth: u16,
    html_styles: Vec<HtmlStyle>,
    html_blocks: OpenHtml<HtmlBlock>,
    links: Vec<String>,
    lists: Vec<Option<u64>>,
    code: Option<(String, String)>,
    table: Option<TableBuild>,
    image: Option<(Option<PathBuf>, Option<i32>, String)>,
    footnotes: Vec<String>,
    referenced_footnotes: HashSet<String>,
    next_rich_id: usize,
    next_details_id: usize,
}

impl<'a> Compiler<'a> {
    pub(super) fn new(style: &'a PreviewStyle<'a>) -> Self {
        Self {
            style,
            canonical_base: CanonicalBase::Pending,
            stack: vec![Container::Root(Vec::new())],
            runs: Vec::new(),
            anchors: Vec::new(),
            heading: None,
            in_def_term: false,
            inline: InlineState::default(),
            bold_depth: 0,
            italic_depth: 0,
            strikethrough_depth: 0,
            html_styles: Vec::new(),
            html_blocks: OpenHtml::default(),
            links: Vec::new(),
            lists: Vec::new(),
            code: None,
            table: None,
            image: None,
            footnotes: Vec::new(),
            referenced_footnotes: HashSet::new(),
            next_rich_id: 1,
            next_details_id: 1,
        }
    }

    fn set_bold(&mut self, enter: bool) {
        if enter {
            self.bold_depth = self.bold_depth.saturating_add(1);
        } else {
            self.bold_depth = self.bold_depth.saturating_sub(1);
        }
        self.inline.bold = self.bold_depth > 0;
    }

    fn set_italic(&mut self, enter: bool) {
        if enter {
            self.italic_depth = self.italic_depth.saturating_add(1);
        } else {
            self.italic_depth = self.italic_depth.saturating_sub(1);
        }
        self.inline.italic = self.italic_depth > 0;
    }

    fn set_strikethrough(&mut self, enter: bool) {
        if enter {
            self.strikethrough_depth = self.strikethrough_depth.saturating_add(1);
        } else {
            self.strikethrough_depth = self.strikethrough_depth.saturating_sub(1);
        }
        self.inline.strikethrough = self.strikethrough_depth > 0;
    }

    fn alloc_rich_id(&mut self) -> usize {
        let id = self.next_rich_id;
        self.next_rich_id += 1;
        id
    }

    fn push_block(&mut self, block: PreviewBlock) {
        if let Some(top) = self.stack.last_mut() {
            top.blocks_mut().push(block);
        }
    }

    fn html_align(&self) -> Option<HtmlAlign> {
        self.html_blocks.iter().rev().find_map(|block| block.align)
    }

    fn effective_inline(&self) -> InlineState {
        let mut st = self.inline;
        for html_style in &self.html_styles {
            match html_style {
                HtmlStyle::Bold => st.bold = true,
                HtmlStyle::Italic => st.italic = true,
                HtmlStyle::Strikethrough => st.strikethrough = true,
                HtmlStyle::Underline => st.underline = true,
                HtmlStyle::Code | HtmlStyle::Keyboard => st.code = true,
                HtmlStyle::Superscript => st.superscript = true,
                HtmlStyle::Subscript => st.subscript = true,
                HtmlStyle::Mark => st.mark = true,
            }
        }
        st
    }

    fn make_text_run(&self, text: &str, inline: InlineState) -> RichRun {
        let mut run = RichRun::text(text);
        if inline.bold || inline.footnote {
            run = run.bold();
        }
        if inline.italic {
            run = run.italic();
        }
        if inline.underline {
            run = run.underline();
        }
        if inline.strikethrough {
            run = run.strikethrough();
        }
        if inline.code {
            run = run.code();
            if let Some(mono) = self.style.monospace_font {
                run = run.font_family(mono);
            }
        } else if let Some(text_font) = self.style.text_font {
            run = run.font_family(text_font);
        }
        if inline.superscript || inline.subscript || inline.footnote {
            run = run.size((self.style.font_size * 0.8).max(9.0));
        }
        if inline.mark {
            run = run.background([1.0, 0.78, 0.0, 0.30]);
        }
        if let Some(kind) = inline.alert {
            run = run.color(alert_color_rgba(kind, self.style.dark_mode));
        }
        if let Some(href) = self.links.last() {
            run = run.link(href.clone());
        }
        run
    }

    fn push_text(&mut self, text: &str) {
        if text.is_empty() {
            return;
        }
        if let Some(Container::Details {
            summary,
            reading_summary: true,
            ..
        }) = self.stack.last_mut()
        {
            summary.push_str(text);
            return;
        }
        if let Some((_, _, alt)) = self.image.as_mut() {
            alt.push_str(text);
            return;
        }
        let inline = self.effective_inline();
        let run = self.make_text_run(text, inline);
        self.runs.push(run);
    }

    fn flush_runs(&mut self) {
        if self.runs.is_empty() && self.anchors.is_empty() {
            return;
        }
        let runs = std::mem::take(&mut self.runs);
        let anchors = std::mem::take(&mut self.anchors);
        let align = self.html_align();
        let rich_id = self.alloc_rich_id();
        if let Some((level, id)) = self.heading.take() {
            self.push_block(PreviewBlock::Heading {
                level,
                id,
                runs,
                align,
                rich_id,
            });
            return;
        }
        if self.in_def_term {
            self.push_block(PreviewBlock::DefinitionTerm { runs, rich_id });
            return;
        }
        self.push_block(PreviewBlock::Paragraph {
            runs,
            align,
            anchors,
            rich_id,
        });
    }

    pub(super) fn compile(&mut self, source: &str) {
        for (event, range) in markdown::events_with_emoji(source, markdown::font_has_emoji) {
            self.handle_event(event, range);
        }
        self.flush_runs();
        while self.stack.len() > 1 {
            self.pop_container();
        }
    }

    pub(super) fn finish(mut self) -> Vec<PreviewBlock> {
        match self.stack.pop() {
            Some(Container::Root(blocks)) => blocks,
            _ => Vec::new(),
        }
    }

    fn pop_container(&mut self) {
        self.flush_runs();
        let Some(container) = self.stack.pop() else {
            return;
        };
        let block = match container {
            Container::Root(blocks) => {
                self.stack.push(Container::Root(blocks));
                return;
            }
            Container::BlockQuote { alert, blocks } => PreviewBlock::BlockQuote { alert, blocks },
            Container::ListItem {
                depth,
                marker,
                task,
                blocks,
            } => PreviewBlock::ListItem {
                depth,
                marker,
                task,
                blocks,
            },
            Container::Details {
                id,
                summary,
                default_open,
                summary_rich_id,
                blocks,
                ..
            } => {
                let summary = if summary.trim().is_empty() {
                    crate::tr!("details-summary")
                } else {
                    summary.trim().to_owned()
                };
                PreviewBlock::Details {
                    id,
                    summary,
                    default_open,
                    blocks,
                    summary_rich_id,
                }
            }
            Container::DefinitionDesc(blocks) => PreviewBlock::DefinitionDesc { blocks },
        };
        self.push_block(block);
    }

    fn handle_event(&mut self, event: Event<'_>, range: Range<usize>) {
        if let Some((_, code)) = self.code.as_mut() {
            match event {
                Event::Text(text) => code.push_str(&text),
                Event::End(TagEnd::CodeBlock) => self.finish_code_block(),
                _ => {}
            }
            return;
        }
        if matches!(event, Event::Start(_)) {
            self.html_blocks.follow(&event);
        }
        match event {
            Event::Start(tag) => self.handle_start(tag),
            Event::End(tag) => {
                self.handle_end(tag);
                self.html_blocks.follow(&Event::End(tag));
            }
            Event::Text(text) => self.push_text(&text),
            Event::Code(code) => {
                let prev = self.inline.code;
                self.inline.code = true;
                self.push_text(&code);
                self.inline.code = prev;
            }
            Event::InlineMath(latex) => self.handle_inline_math(&latex),
            Event::DisplayMath(latex) => self.handle_display_math(&latex),
            Event::Html(chunk) => self.handle_html(&chunk, true),
            Event::InlineHtml(chunk) => self.handle_html(&chunk, false),
            Event::SoftBreak => {
                if !self.runs.is_empty() {
                    self.push_text(" ");
                }
            }
            Event::HardBreak => self.push_text("\n"),
            Event::Rule => {
                self.flush_runs();
                self.push_block(PreviewBlock::Rule);
            }
            Event::TaskListMarker(checked) => {
                if let Some(Container::ListItem { task, .. }) = self.stack.last_mut() {
                    *task = Some(TaskBox {
                        checked,
                        source_offset: range.start,
                    });
                }
            }
            Event::FootnoteReference(name) => self.handle_footnote_ref(&name),
        }
    }

    fn handle_start(&mut self, tag: Tag<'_>) {
        match tag {
            Tag::Paragraph => self.flush_runs(),
            Tag::Heading { level, id, .. } => {
                self.flush_runs();
                self.heading = Some((level as u8, id.map(|s| s.to_string())));
            }
            Tag::BlockQuote(alert) => {
                self.flush_runs();
                self.inline.alert = alert;
                self.stack.push(Container::BlockQuote {
                    alert,
                    blocks: Vec::new(),
                });
            }
            Tag::CodeBlock(kind) => {
                self.flush_runs();
                let info = match kind {
                    CodeBlockKind::Fenced(info) => info.to_string(),
                    CodeBlockKind::Indented => String::new(),
                };
                self.code = Some((info, String::new()));
            }
            Tag::List(first) => {
                self.flush_runs();
                self.lists.push(first);
            }
            Tag::Item => {
                self.flush_runs();
                let depth = self.lists.len().saturating_sub(1);
                let marker = markdown::list_marker(&mut self.lists);
                self.stack.push(Container::ListItem {
                    depth,
                    marker,
                    task: None,
                    blocks: Vec::new(),
                });
            }
            Tag::Table(alignments) => {
                self.flush_runs();
                self.table = Some(TableBuild {
                    alignments,
                    rows: Vec::new(),
                    current_row: Vec::new(),
                    in_head: false,
                });
            }
            Tag::TableHead => {
                if let Some(table) = self.table.as_mut() {
                    table.in_head = true;
                    table.current_row.clear();
                }
            }
            Tag::TableRow => {
                if let Some(table) = self.table.as_mut() {
                    table.in_head = false;
                    table.current_row.clear();
                }
            }
            Tag::TableCell => {
                self.runs.clear();
                if self.table.as_ref().is_some_and(|t| t.in_head) {
                    self.set_bold(true);
                }
            }
            Tag::Emphasis => self.set_italic(true),
            Tag::Strong => self.set_bold(true),
            Tag::Strikethrough => self.set_strikethrough(true),
            Tag::Link { dest_url, .. } => self.links.push(dest_url.to_string()),
            Tag::Image {
                link_type,
                dest_url,
                id,
                ..
            } => {
                let path = self.resolve_local_image(&dest_url);
                let width = markdown::image_width(link_type, &id);
                self.image = Some((path, width, String::new()));
            }
            Tag::FootnoteDefinition(label) => {
                self.flush_runs();
                self.anchors.push(markdown::footnote_id(&label));
                self.footnotes.push(label.to_string());
                let prev = self.inline.bold;
                self.inline.bold = true;
                self.push_text(&format!("[{label}]: "));
                self.inline.bold = prev;
            }
            Tag::DefinitionListTitle => {
                self.flush_runs();
                self.in_def_term = true;
                self.set_bold(true);
            }
            Tag::DefinitionListDefinition => {
                self.flush_runs();
                self.stack.push(Container::DefinitionDesc(Vec::new()));
            }
            _ => {}
        }
    }

    fn handle_end(&mut self, tag: TagEnd) {
        match tag {
            TagEnd::Paragraph => {
                self.inline.alert = None;
                self.html_styles.clear();
                self.flush_runs();
            }
            TagEnd::Heading(_) => {
                self.html_styles.clear();
                self.flush_runs();
            }
            TagEnd::BlockQuote(_) => {
                self.inline.alert = None;
                self.pop_container();
            }
            TagEnd::List(_) => {
                self.flush_runs();
                self.lists.pop();
            }
            TagEnd::Item | TagEnd::DefinitionListDefinition => self.pop_container(),
            TagEnd::TableCell => {
                self.html_styles.clear();
                let is_head = self.table.as_ref().is_some_and(|t| t.in_head);
                if is_head {
                    self.set_bold(false);
                }
                let runs = std::mem::take(&mut self.runs);
                let rich_id = self.alloc_rich_id();
                if let Some(table) = self.table.as_mut() {
                    table.current_row.push(TableCell { runs, rich_id });
                }
            }
            TagEnd::TableHead | TagEnd::TableRow => {
                if let Some(table) = self.table.as_mut() {
                    let row = std::mem::take(&mut table.current_row);
                    if !row.is_empty() {
                        table.rows.push(row);
                    }
                    table.in_head = false;
                }
            }
            TagEnd::Table => {
                if let Some(table) = self.table.take() {
                    self.push_block(PreviewBlock::Table {
                        alignments: table.alignments,
                        rows: table.rows,
                    });
                }
            }
            TagEnd::Emphasis => self.set_italic(false),
            TagEnd::Strong => self.set_bold(false),
            TagEnd::Strikethrough => self.set_strikethrough(false),
            TagEnd::Link => {
                self.links.pop();
            }
            TagEnd::Image => self.finish_image(),
            TagEnd::FootnoteDefinition => {
                if let Some(label) = self.footnotes.pop() {
                    let href = format!("#{}", markdown::footnote_reference_id(&label));
                    self.runs.push(RichRun::text("\u{a0}"));
                    self.runs.push(
                        RichRun::text(markdown::FOOTNOTE_BACKLINK.trim_start_matches('\u{a0}'))
                            .link(href),
                    );
                }
                self.flush_runs();
            }
            TagEnd::DefinitionListTitle => {
                self.flush_runs();
                self.in_def_term = false;
                self.set_bold(false);
            }
            TagEnd::HtmlBlock => {
                self.flush_runs();
                self.html_blocks.close(false, |block| block.paragraph);
            }
            _ => {}
        }
    }

    fn finish_code_block(&mut self) {
        let Some((info, raw)) = self.code.take() else {
            return;
        };
        let code = markdown::shown_code(&raw).to_owned();
        let code_runs = syntax::highlight_code_runs_cached(&code, &info, self.style.dark_mode);
        let runs = build_code_rich_runs(&code, &code_runs, self.style.monospace_font);
        let rich_id = self.alloc_rich_id();
        self.push_block(PreviewBlock::CodeBlock {
            language: info.split_whitespace().next().unwrap_or("").to_owned(),
            code,
            runs,
            rich_id,
        });
    }

    fn resolve_local_image(&mut self, dest_url: &str) -> Option<PathBuf> {
        let base_dir = self.style.base_dir?;
        if matches!(self.canonical_base, CanonicalBase::Pending) {
            self.canonical_base = CanonicalBase::Resolved(base_dir.canonicalize().ok());
        }
        let CanonicalBase::Resolved(Some(canonical)) = &self.canonical_base else {
            return None;
        };
        markdown::local_image_path_in_canonical_base(dest_url, canonical)
    }

    fn finish_image(&mut self) {
        let Some((path, width, alt)) = self.image.take() else {
            return;
        };
        match path {
            Some(path) => {
                self.flush_runs();
                let align = self.html_align();
                let dimensions = cached_image_dimensions(&path);
                self.push_block(PreviewBlock::Image {
                    path,
                    alt,
                    width,
                    align,
                    dimensions,
                });
            }
            None if !alt.is_empty() => {
                let mut st = self.effective_inline();
                st.italic = true;
                let run = self.make_text_run(&alt, st);
                self.runs.push(run);
            }
            None => {}
        }
    }

    fn handle_inline_math(&mut self, latex: &str) {
        let Some(formula) = math::typeset(latex, false) else {
            let prev = self.inline.code;
            self.inline.code = true;
            self.push_text(latex);
            self.inline.code = prev;
            return;
        };
        let font_size = self.style.font_size;
        let run = formula_inline_run(formula, latex, font_size, self.links.last().cloned());
        self.runs.push(run);
    }

    fn handle_display_math(&mut self, latex: &str) {
        let Some(formula) = math::typeset(latex, true) else {
            let prev = self.inline.code;
            self.inline.code = true;
            self.push_text(latex);
            self.inline.code = prev;
            return;
        };
        self.flush_runs();
        let rich_id = self.alloc_rich_id();
        self.push_block(PreviewBlock::DisplayMath {
            latex: latex.trim().to_owned(),
            formula,
            rich_id,
        });
    }

    fn handle_footnote_ref(&mut self, name: &str) {
        if self.referenced_footnotes.insert(name.to_owned()) {
            self.anchors.push(markdown::footnote_reference_id(name));
        }
        let href = format!("#{}", markdown::footnote_id(name));
        let mut st = self.effective_inline();
        st.footnote = true;
        let mut run = self.make_text_run(&format!("[{name}]"), st);
        run = run.link(href);
        self.runs.push(run);
    }

    fn handle_html(&mut self, chunk: &str, is_block: bool) {
        for part in html::html_parts_with_emoji(chunk, markdown::font_has_emoji) {
            match part {
                HtmlPart::Text(text) => self.push_text(&text),
                HtmlPart::DetailsStart { open } => {
                    self.flush_runs();
                    let id = self.next_details_id;
                    self.next_details_id += 1;
                    let summary_rich_id = self.alloc_rich_id();
                    self.stack.push(Container::Details {
                        id,
                        summary: String::new(),
                        default_open: open,
                        reading_summary: false,
                        summary_rich_id,
                        blocks: Vec::new(),
                    });
                }
                HtmlPart::DetailsEnd => {
                    if matches!(self.stack.last(), Some(Container::Details { .. })) {
                        self.pop_container();
                    }
                }
                HtmlPart::SummaryStart => {
                    if let Some(Container::Details {
                        reading_summary, ..
                    }) = self.stack.last_mut()
                    {
                        *reading_summary = true;
                    }
                }
                HtmlPart::SummaryEnd => {
                    if let Some(Container::Details {
                        reading_summary, ..
                    }) = self.stack.last_mut()
                    {
                        *reading_summary = false;
                    }
                }
                HtmlPart::BlockStart(block) if is_block => {
                    self.flush_runs();
                    self.html_blocks.open(block);
                }
                HtmlPart::BlockEnd { paragraph } if is_block => {
                    self.flush_runs();
                    self.html_blocks.close(true, |b| b.paragraph == paragraph);
                }
                HtmlPart::BlockStart(_) | HtmlPart::BlockEnd { .. } => {}
                HtmlPart::StyleStart(style) => self.html_styles.push(style),
                HtmlPart::StyleEnd(style) => {
                    if let Some(pos) = self.html_styles.iter().rposition(|s| *s == style) {
                        self.html_styles.remove(pos);
                    }
                }
            }
        }
        if is_block {
            self.html_styles.clear();
        }
    }
}
