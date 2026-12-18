//! Live rendered Markdown preview built on `meridian-toolkit`'s `RichText`,
//! `RichRun::inline_box` (for `KaTeX` math), `callout_box`, `syntect` code blocks,
//! interactive task lists, collapsible `<details>`, tables, footnotes, and images.

use std::{
    cell::RefCell,
    collections::{HashMap, HashSet},
    ops::Range,
    path::{Path, PathBuf},
    rc::Rc,
};

use meridian_toolkit::prelude::*;
use pulldown_cmark::{Alignment, BlockQuoteKind, CodeBlockKind, Event, Tag, TagEnd};

use crate::{
    conflict::FileFingerprint,
    markdown::{self, CodeRun, HtmlAlign, HtmlBlock, HtmlPart, HtmlStyle, OpenHtml},
    math, syntax,
};

/// Scale multipliers for Markdown heading levels H1 through H6.
const HEADING_SCALES: [f32; 6] = [1.85, 1.55, 1.32, 1.15, 1.05, 1.0];

/// Interactive task-list checkbox metadata linking back to its Markdown source offset.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TaskBox {
    pub checked: bool,
    pub source_offset: usize,
}

/// One cell of a rendered Markdown table.
#[derive(Debug, Clone)]
pub struct TableCell {
    pub runs: Vec<RichRun>,
    pub rich_id: usize,
}

/// A structured block produced from Markdown source for the live preview.
#[derive(Debug, Clone)]
pub enum PreviewBlock {
    Heading {
        level: u8,
        id: Option<String>,
        runs: Vec<RichRun>,
        align: Option<HtmlAlign>,
        rich_id: usize,
    },
    Paragraph {
        runs: Vec<RichRun>,
        align: Option<HtmlAlign>,
        anchors: Vec<String>,
        rich_id: usize,
    },
    DisplayMath {
        latex: String,
        formula: Rc<math::Formula>,
        rich_id: usize,
    },
    CodeBlock {
        language: String,
        code: String,
        runs: Vec<RichRun>,
        rich_id: usize,
    },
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
    Table {
        alignments: Vec<Alignment>,
        rows: Vec<Vec<TableCell>>,
    },
    Details {
        id: usize,
        summary: String,
        default_open: bool,
        blocks: Vec<PreviewBlock>,
        summary_rich_id: usize,
    },
    Image {
        path: PathBuf,
        alt: String,
        width: Option<i32>,
        align: Option<HtmlAlign>,
        dimensions: Option<(u32, u32)>,
    },
    DefinitionTerm {
        runs: Vec<RichRun>,
        rich_id: usize,
    },
    DefinitionDesc {
        blocks: Vec<PreviewBlock>,
    },
    Rule,
}

/// Compiled Markdown preview document ready for rendering and search.
#[derive(Debug, Clone, Default)]
pub struct PreviewDoc {
    pub blocks: Vec<PreviewBlock>,
}

/// Find-in-preview match locations indexed by `rich_id`.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct PreviewSearch {
    pub per_rich: HashMap<usize, Vec<Range<usize>>>,
    /// Ordered global matches as `(rich_id, local_match_index)`.
    pub locations: Vec<(usize, usize)>,
}

impl PreviewSearch {
    pub fn total(&self) -> usize {
        self.locations.len()
    }

    pub fn active_rich_id(&self, active: Option<usize>) -> Option<usize> {
        active.and_then(|idx| self.locations.get(idx).map(|(id, _)| *id))
    }

    fn highlights_for(
        &self,
        rich_id: usize,
        active: Option<usize>,
    ) -> (Vec<Range<usize>>, Option<usize>) {
        let Some(ranges) = self.per_rich.get(&rich_id) else {
            return (Vec::new(), None);
        };
        let active_local = active.and_then(|idx| {
            self.locations
                .get(idx)
                .filter(|(id, _)| *id == rich_id)
                .map(|(_, local)| *local)
        });
        (ranges.clone(), active_local)
    }
}

/// Styling parameters passed when compiling a Markdown document into [`PreviewDoc`].
#[derive(Debug, Clone)]
pub struct PreviewStyle<'a> {
    pub base_dir: Option<&'a Path>,
    pub dark_mode: bool,
    pub font_size: f32,
    pub text_font: Option<&'a str>,
    pub monospace_font: Option<&'a str>,
}

impl PreviewDoc {
    /// Parses `source` into structured [`PreviewBlock`]s ready for rendering and search.
    pub fn compile(source: &str, style: &PreviewStyle<'_>) -> Self {
        let mut compiler = Compiler::new(style);
        compiler.compile(source);
        Self {
            blocks: compiler.finish(),
        }
    }

    /// Searches all visible text runs in document order using `meridian_toolkit::find_matches`.
    pub fn search(
        &self,
        query: &str,
        details_open: &HashMap<usize, bool>,
        case_sensitive: bool,
    ) -> PreviewSearch {
        let mut out = PreviewSearch::default();
        if query.is_empty() {
            return out;
        }
        collect_search_blocks(&self.blocks, query, details_open, case_sensitive, &mut out);
        out
    }

    /// Looks up a compiled fenced code block's source text by its `rich_id`.
    pub fn code_block_text(&self, target_rich_id: usize) -> Option<&str> {
        find_code_block_text(&self.blocks, target_rich_id)
    }

    /// Returns all heading and footnote anchor IDs present in this document.
    #[cfg(test)]
    pub fn anchors(&self) -> Vec<String> {
        let mut ids = Vec::new();
        collect_anchors(&self.blocks, &mut ids);
        ids
    }
}

fn find_code_block_text(blocks: &[PreviewBlock], target_rich_id: usize) -> Option<&str> {
    for block in blocks {
        match block {
            PreviewBlock::CodeBlock { code, rich_id, .. } if *rich_id == target_rich_id => {
                return Some(code.as_str());
            }
            PreviewBlock::BlockQuote { blocks, .. }
            | PreviewBlock::ListItem { blocks, .. }
            | PreviewBlock::Details { blocks, .. }
            | PreviewBlock::DefinitionDesc { blocks } => {
                if let Some(found) = find_code_block_text(blocks, target_rich_id) {
                    return Some(found);
                }
            }
            _ => {}
        }
    }
    None
}

#[cfg(test)]
fn collect_anchors(blocks: &[PreviewBlock], ids: &mut Vec<String>) {
    for block in blocks {
        match block {
            PreviewBlock::Heading { id: Some(id), .. } => ids.push(id.clone()),
            PreviewBlock::Paragraph { anchors, .. } => ids.extend(anchors.iter().cloned()),
            PreviewBlock::BlockQuote { blocks, .. }
            | PreviewBlock::ListItem { blocks, .. }
            | PreviewBlock::Details { blocks, .. }
            | PreviewBlock::DefinitionDesc { blocks } => collect_anchors(blocks, ids),
            _ => {}
        }
    }
}

fn collect_search_blocks(
    blocks: &[PreviewBlock],
    query: &str,
    details_open: &HashMap<usize, bool>,
    case_sensitive: bool,
    out: &mut PreviewSearch,
) {
    for block in blocks {
        match block {
            PreviewBlock::Heading { runs, rich_id, .. }
            | PreviewBlock::Paragraph { runs, rich_id, .. }
            | PreviewBlock::CodeBlock { runs, rich_id, .. }
            | PreviewBlock::DefinitionTerm { runs, rich_id } => {
                record_matches(*rich_id, runs, query, case_sensitive, out);
            }
            PreviewBlock::DisplayMath { latex, rich_id, .. } => {
                let run = [RichRun::text(latex.clone())];
                record_matches(*rich_id, &run, query, case_sensitive, out);
            }
            PreviewBlock::BlockQuote { blocks, .. }
            | PreviewBlock::ListItem { blocks, .. }
            | PreviewBlock::DefinitionDesc { blocks } => {
                collect_search_blocks(blocks, query, details_open, case_sensitive, out);
            }
            PreviewBlock::Table { rows, .. } => {
                for row in rows {
                    for cell in row {
                        record_matches(cell.rich_id, &cell.runs, query, case_sensitive, out);
                    }
                }
            }
            PreviewBlock::Details {
                id,
                summary,
                default_open,
                blocks,
                summary_rich_id,
            } => {
                let run = [RichRun::text(summary.clone())];
                record_matches(*summary_rich_id, &run, query, case_sensitive, out);
                let is_open = details_open.get(id).copied().unwrap_or(*default_open);
                if is_open {
                    collect_search_blocks(blocks, query, details_open, case_sensitive, out);
                }
            }
            PreviewBlock::Image { .. } | PreviewBlock::Rule => {}
        }
    }
}

fn record_matches(
    rich_id: usize,
    runs: &[RichRun],
    query: &str,
    case_sensitive: bool,
    out: &mut PreviewSearch,
) {
    let matches = find_matches(runs, query, case_sensitive);
    if matches.is_empty() {
        return;
    }
    for local_idx in 0..matches.len() {
        out.locations.push((rich_id, local_idx));
    }
    out.per_rich.insert(rich_id, matches);
}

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

struct Compiler<'a> {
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
    fn new(style: &'a PreviewStyle<'a>) -> Self {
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

    fn compile(&mut self, source: &str) {
        for (event, range) in markdown::events_with_emoji(source, markdown::font_has_emoji) {
            self.handle_event(event, range);
        }
        self.flush_runs();
        while self.stack.len() > 1 {
            self.pop_container();
        }
    }

    fn finish(mut self) -> Vec<PreviewBlock> {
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
        for part in markdown::html_parts_with_emoji(chunk, markdown::font_has_emoji) {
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

fn formula_inline_run(
    formula: Rc<math::Formula>,
    latex: &str,
    font_size: f32,
    link: Option<String>,
) -> RichRun {
    let width = (formula.width as f32 * font_size).max(1.0);
    let ascent = (formula.ascent as f32 * font_size).max(1.0);
    let descent = (formula.descent as f32 * font_size).max(0.0);
    let mut run = RichRun::inline_box(
        width,
        ascent,
        descent,
        latex.to_owned(),
        move |draw, rect| {
            formula.paint_rich(draw, rect, font_size);
        },
    );
    if let Some(href) = link {
        run = run.link(href);
    }
    run
}

fn build_code_rich_runs(
    code: &str,
    code_runs: &[CodeRun],
    mono_font: Option<&str>,
) -> Vec<RichRun> {
    if code.is_empty() {
        return vec![RichRun::text(" ")];
    }
    if code_runs.is_empty() {
        let mut run = RichRun::text(code);
        if let Some(mono) = mono_font {
            run = run.font_family(mono);
        }
        return vec![run];
    }
    let mut runs = Vec::with_capacity(code_runs.len() + 2);
    let mut cursor = 0usize;
    for cr in code_runs {
        let start = cr.range.start.min(code.len());
        let end = cr.range.end.min(code.len());
        if !code.is_char_boundary(start) || !code.is_char_boundary(end) || start >= end {
            continue;
        }
        if start > cursor {
            let mut plain = RichRun::text(&code[cursor..start]);
            if let Some(mono) = mono_font {
                plain = plain.font_family(mono);
            }
            runs.push(plain);
        }
        let mut styled = RichRun::text(&code[start..end]);
        if let Some(mono) = mono_font {
            styled = styled.font_family(mono);
        }
        if let Some((r, g, b)) = cr.style.color {
            styled = styled.color([
                f32::from(r) / 255.0,
                f32::from(g) / 255.0,
                f32::from(b) / 255.0,
                1.0,
            ]);
        }
        if cr.style.bold {
            styled = styled.bold();
        }
        if cr.style.italic {
            styled = styled.italic();
        }
        runs.push(styled);
        cursor = end;
    }
    if cursor < code.len() {
        let mut tail = RichRun::text(&code[cursor..]);
        if let Some(mono) = mono_font {
            tail = tail.font_family(mono);
        }
        runs.push(tail);
    }
    runs
}

/// Alert accent RGBA color matching light or dark appearance.
pub fn alert_color_rgba(kind: BlockQuoteKind, dark: bool) -> [f32; 4] {
    let (r, g, b): (u8, u8, u8) = match (kind, dark) {
        (BlockQuoteKind::Note, false) => (0x04, 0x61, 0xbe),
        (BlockQuoteKind::Note, true) => (0x81, 0xd0, 0xff),
        (BlockQuoteKind::Tip, false) => (0x15, 0x77, 0x2e),
        (BlockQuoteKind::Tip, true) => (0x8d, 0xe6, 0x98),
        (BlockQuoteKind::Important, false) => (0x89, 0x39, 0xa4),
        (BlockQuoteKind::Important, true) => (0xfb, 0xa7, 0xff),
        (BlockQuoteKind::Warning, false) => (0x90, 0x53, 0x00),
        (BlockQuoteKind::Warning, true) => (0xff, 0xc0, 0x57),
        (BlockQuoteKind::Caution, false) => (0xc0, 0x00, 0x23),
        (BlockQuoteKind::Caution, true) => (0xff, 0x88, 0x8c),
    };
    [
        f32::from(r) / 255.0,
        f32::from(g) / 255.0,
        f32::from(b) / 255.0,
        1.0,
    ]
}

/// Callbacks and rendering parameters for turning a [`PreviewDoc`] into views.
pub struct PreviewViewOpts<'a, M> {
    pub tab_id: u64,
    pub dark_mode: bool,
    pub font_size: f32,
    pub content_width: f32,
    pub text_font: Option<&'a str>,
    pub monospace_font: Option<&'a str>,
    pub details_open: &'a HashMap<usize, bool>,
    pub search: &'a PreviewSearch,
    pub active_match: Option<usize>,
    pub on_link: Rc<dyn Fn(String) -> M>,
    pub on_toggle_task: Rc<dyn Fn(usize) -> M>,
    pub on_toggle_details: Rc<dyn Fn(usize, bool) -> M>,
    pub on_copy_code: Rc<dyn Fn(usize) -> M>,
}

const MAX_IMAGE_DIM_CACHE: usize = 256;

fn cached_image_dimensions(path: &Path) -> Option<(u32, u32)> {
    type ImageDimCache = HashMap<PathBuf, (FileFingerprint, Option<(u32, u32)>)>;
    thread_local! {
        static CACHE: RefCell<ImageDimCache> = RefCell::new(HashMap::new());
    }
    let fp = FileFingerprint::read_from_path(path).ok()?;
    CACHE.with_borrow_mut(|cache| {
        if let Some((cached_fp, dims)) = cache.get(path)
            && *cached_fp == fp
        {
            return *dims;
        }
        let dims = crate::picture::dimensions(path);
        if cache.len() >= MAX_IMAGE_DIM_CACHE {
            cache.clear();
        }
        cache.insert(path.to_path_buf(), (fp, dims));
        dims
    })
}

/// Renders a compiled [`PreviewDoc`] into a column view ready to place in a scroll container.
pub fn render_preview<M: Clone + 'static>(
    doc: &PreviewDoc,
    opts: &PreviewViewOpts<'_, M>,
) -> View<M> {
    let body = render_blocks(&doc.blocks, opts);
    col![body]
        .clamp(opts.content_width, opts.content_width)
        .align(Align::Fill, Align::Start)
        .margin(Insets::xy(28.0, 20.0))
        .expand_width()
        .into()
}

fn body_font(opts: &PreviewViewOpts<'_, impl Clone>) -> Font {
    let base = Font::BODY.size(opts.font_size);
    match opts.text_font {
        Some(family) => base.family(family),
        None => base,
    }
}

fn code_font(opts: &PreviewViewOpts<'_, impl Clone>) -> Font {
    let base = Font::MONOSPACE.size((opts.font_size * 0.88).max(9.0));
    match opts.monospace_font {
        Some(family) => base.family(family),
        None => base,
    }
}

fn render_blocks<M: Clone + 'static>(
    blocks: &[PreviewBlock],
    opts: &PreviewViewOpts<'_, M>,
) -> View<M> {
    let views: Vec<View<M>> = blocks
        .iter()
        .map(|block| render_block(block, opts))
        .collect();
    column(views)
        .spacing(12.0)
        .align(Align::Fill, Align::Start)
        .expand_width()
        .into()
}

fn render_block<M: Clone + 'static>(
    block: &PreviewBlock,
    opts: &PreviewViewOpts<'_, M>,
) -> View<M> {
    match block {
        PreviewBlock::Heading {
            level,
            id,
            runs,
            align,
            rich_id,
        } => render_heading(*level, id.as_deref(), runs, *align, *rich_id, opts),
        PreviewBlock::Paragraph {
            runs,
            align,
            anchors,
            rich_id,
        } => render_paragraph(runs, *align, anchors, *rich_id, opts),
        PreviewBlock::DisplayMath {
            latex,
            formula,
            rich_id,
        } => render_display_math(latex, formula, *rich_id, opts),
        PreviewBlock::CodeBlock {
            language,
            runs,
            rich_id,
            ..
        } => render_code_block(language, runs, *rich_id, opts),
        PreviewBlock::BlockQuote { alert, blocks } => {
            let accent = Some(match alert {
                Some(kind) => Paint::Color(alert_color_rgba(*kind, opts.dark_mode)),
                None => Paint::Foreground(0.32),
            });
            callout_box(accent, render_blocks(blocks, opts))
        }
        PreviewBlock::ListItem {
            depth,
            marker,
            task,
            blocks,
        } => render_list_item(*depth, marker, task.as_ref(), blocks, opts),
        PreviewBlock::Table { alignments, rows } => render_table(alignments, rows, opts),
        PreviewBlock::Details {
            id,
            summary,
            default_open,
            blocks,
            summary_rich_id,
        } => render_details(*id, summary, *default_open, blocks, *summary_rich_id, opts),
        PreviewBlock::Image {
            path,
            alt,
            width,
            align,
            dimensions,
        } => render_image(path, alt, *width, *align, *dimensions, opts),
        PreviewBlock::DefinitionTerm { runs, rich_id } => {
            make_rich_view(runs.clone(), body_font(opts).bold(), None, *rich_id, opts)
        }
        PreviewBlock::DefinitionDesc { blocks } => col![render_blocks(blocks, opts)]
            .margin(Insets {
                left: 20.0,
                ..Insets::default()
            })
            .expand_width()
            .into(),
        PreviewBlock::Rule => empty()
            .min_size(0.0, 1.0)
            .background(Paint::Foreground(0.18))
            .margin(Insets::y(6.0))
            .expand_width()
            .hidden_from_access(),
    }
}

fn make_rich_view<M: Clone + 'static>(
    runs: Vec<RichRun>,
    font: Font,
    align: Option<HtmlAlign>,
    rich_id: usize,
    opts: &PreviewViewOpts<'_, M>,
) -> View<M> {
    let (highlights, active) = opts.search.highlights_for(rich_id, opts.active_match);
    let on_link = Rc::clone(&opts.on_link);
    let mut rt = rich_text(runs)
        .font(font)
        .highlights(highlights, active)
        .on_link(move |href| on_link(href));
    if align == Some(HtmlAlign::Center) {
        rt = rt.centred();
    }
    let view: View<M> = rt
        .expand_width()
        .key(("preview-rich", opts.tab_id, rich_id))
        .into();
    match align {
        Some(HtmlAlign::Center) => col![view.align(Align::Center, Align::Start)]
            .expand_width()
            .into(),
        Some(HtmlAlign::Right) => col![view.align(Align::End, Align::Start)]
            .expand_width()
            .into(),
        _ => view,
    }
}

fn render_heading<M: Clone + 'static>(
    level: u8,
    id: Option<&str>,
    runs: &[RichRun],
    align: Option<HtmlAlign>,
    rich_id: usize,
    opts: &PreviewViewOpts<'_, M>,
) -> View<M> {
    let idx = usize::from(level.clamp(1, 6) - 1);
    let scale = HEADING_SCALES[idx];
    let font = body_font(opts).size(opts.font_size * scale).bold();
    let top_margin = if level <= 2 { 10.0 } else { 6.0 };
    let mut view = make_rich_view(runs.to_vec(), font, align, rich_id, opts).margin(Insets {
        top: top_margin,
        ..Insets::default()
    });
    if let Some(anchor) = id {
        view = col![view]
            .expand_width()
            .key(("anchor", opts.tab_id, anchor.to_owned()))
            .into();
    }
    view
}

fn render_paragraph<M: Clone + 'static>(
    runs: &[RichRun],
    align: Option<HtmlAlign>,
    anchors: &[String],
    rich_id: usize,
    opts: &PreviewViewOpts<'_, M>,
) -> View<M> {
    let mut view = make_rich_view(runs.to_vec(), body_font(opts), align, rich_id, opts);
    for anchor in anchors {
        view = col![view]
            .expand_width()
            .key(("anchor", opts.tab_id, anchor.clone()))
            .into();
    }
    view
}

fn render_display_math<M: Clone + 'static>(
    latex: &str,
    formula: &Rc<math::Formula>,
    rich_id: usize,
    opts: &PreviewViewOpts<'_, M>,
) -> View<M> {
    let run = formula_inline_run(Rc::clone(formula), latex, opts.font_size, None);
    let (highlights, active) = opts.search.highlights_for(rich_id, opts.active_match);
    rich_text([run])
        .font(body_font(opts))
        .centred()
        .highlights(highlights, active)
        .expand_width()
        .margin(Insets::y(6.0))
        .key(("preview-rich", opts.tab_id, rich_id))
        .into()
}

fn render_code_block<M: Clone + 'static>(
    language: &str,
    runs: &[RichRun],
    rich_id: usize,
    opts: &PreviewViewOpts<'_, M>,
) -> View<M> {
    let (highlights, active) = opts.search.highlights_for(rich_id, opts.active_match);
    let code_view = rich_text(runs.to_vec())
        .font(code_font(opts))
        .wrap(false)
        .highlights(highlights, active)
        .key(("preview-rich", opts.tab_id, rich_id));

    let copy_msg = (opts.on_copy_code)(rich_id);
    let copy_btn = icon_button("edit-copy-symbolic", crate::tr!("copy-code"))
        .on_press(copy_msg)
        .align(Align::End, Align::Start);

    let header: Option<View<M>> = (!language.is_empty()).then(|| {
        label(language.to_owned())
            .font(Font::SMALL)
            .opacity(0.62)
            .align(Align::Start, Align::Center)
            .into()
    });

    let top_row = row![..header, empty().expand_width(), copy_btn]
        .spacing(8.0)
        .align(Align::Fill, Align::Center);

    let scrolled_code = scroll(Axis::Across, code_view)
        .max_content_size(f32::INFINITY)
        .expand_width();

    col![top_row, scrolled_code]
        .spacing(4.0)
        .padding(Insets::xy(14.0, 10.0))
        .background(Paint::Foreground(0.045))
        .border(1.0, Paint::Foreground(0.12))
        .radius(10.0)
        .expand_width()
        .into()
}

fn render_list_item<M: Clone + 'static>(
    depth: usize,
    marker: &str,
    task: Option<&TaskBox>,
    blocks: &[PreviewBlock],
    opts: &PreviewViewOpts<'_, M>,
) -> View<M> {
    let indent = (depth as f32) * 20.0;
    let leading: View<M> = match task {
        Some(task_box) => {
            let toggle = (opts.on_toggle_task)(task_box.source_offset);
            let task_label = if task_box.checked {
                crate::tr!("task-checked")
            } else {
                crate::tr!("task-unchecked")
            };
            check(task_box.checked)
                .on_press(toggle)
                .accessible_name(task_label)
                .align(Align::Start, Align::Start)
                .margin(Insets {
                    top: 2.0,
                    ..Insets::default()
                })
                .key(("task", task_box.source_offset))
        }
        None => label(marker.to_owned())
            .font(body_font(opts).bold())
            .align(Align::Start, Align::Start)
            .into(),
    };
    let content = render_blocks(blocks, opts);
    row![leading, content]
        .spacing(8.0)
        .align(Align::Fill, Align::Start)
        .margin(Insets {
            left: indent,
            ..Insets::default()
        })
        .expand_width()
        .into()
}

fn render_table_row<M: Clone + 'static>(
    alignments: &[Alignment],
    cells: &[TableCell],
    row_font: &Font,
    is_header: bool,
    opts: &PreviewViewOpts<'_, M>,
) -> View<M> {
    let cell_views: Vec<View<M>> = cells
        .iter()
        .enumerate()
        .map(|(col_idx, cell)| {
            let align = match alignments.get(col_idx) {
                Some(Alignment::Center) => Some(HtmlAlign::Center),
                Some(Alignment::Right) => Some(HtmlAlign::Right),
                _ => None,
            };
            make_rich_view(
                cell.runs.clone(),
                row_font.clone(),
                align,
                cell.rich_id,
                opts,
            )
            .margin(Insets::xy(10.0, 8.0))
            .min_size(88.0, 0.0)
            .expand_width()
        })
        .collect();
    let mut table_row = row(cell_views)
        .homogeneous()
        .align(Align::Fill, Align::Start)
        .expand_width();
    if is_header {
        table_row = table_row.background(Paint::Foreground(0.06));
    }
    table_row.into()
}

fn render_table<M: Clone + 'static>(
    alignments: &[Alignment],
    rows: &[Vec<TableCell>],
    opts: &PreviewViewOpts<'_, M>,
) -> View<M> {
    let regular_font = body_font(opts);
    let header_font = regular_font.clone().bold();
    let mut row_views = Vec::with_capacity(rows.len() * 2);
    for (row_idx, cells) in rows.iter().enumerate() {
        if row_idx > 0 {
            row_views.push(
                empty()
                    .min_size(0.0, 1.0)
                    .background(Paint::Foreground(0.14))
                    .expand_width()
                    .hidden_from_access(),
            );
        }
        let font = if row_idx == 0 {
            &header_font
        } else {
            &regular_font
        };
        row_views.push(render_table_row(
            alignments,
            cells,
            font,
            row_idx == 0,
            opts,
        ));
    }
    let table_box = column(row_views)
        .background(Paint::Foreground(0.02))
        .border(1.0, Paint::Foreground(0.16))
        .radius(10.0)
        .clip()
        .expand_width();
    scroll(Axis::Across, table_box)
        .max_content_size(f32::INFINITY)
        .expand_width()
        .into()
}

fn render_details<M: Clone + 'static>(
    id: usize,
    summary: &str,
    default_open: bool,
    blocks: &[PreviewBlock],
    summary_rich_id: usize,
    opts: &PreviewViewOpts<'_, M>,
) -> View<M> {
    let is_open = opts.details_open.get(&id).copied().unwrap_or(default_open);
    let icon_name = if is_open {
        "pan-down-symbolic"
    } else {
        "pan-end-symbolic"
    };
    let toggle_msg = (opts.on_toggle_details)(id, !is_open);
    let (highlights, active) = opts
        .search
        .highlights_for(summary_rich_id, opts.active_match);
    let header_label = rich_text([RichRun::text(summary.to_owned()).bold()])
        .font(body_font(opts))
        .selectable(false)
        .highlights(highlights, active)
        .key(("preview-rich", opts.tab_id, summary_rich_id));
    let header = row![
        icon(icon_name, 14.0).align(Align::Center, Align::Center),
        header_label.expand_width(),
    ]
    .spacing(8.0)
    .padding(Insets::xy(12.0, 8.0))
    .hover_background(Paint::Foreground(0.05))
    .on_press(toggle_msg)
    .role(Role::Button)
    .accessible_name(summary.to_owned())
    .key(("details", id));

    let body = is_open.then(|| {
        col![render_blocks(blocks, opts)]
            .padding(Insets::new(4.0, 14.0, 12.0, 26.0))
            .expand_width()
    });

    col![header, ..body]
        .background(Paint::Foreground(0.03))
        .border(1.0, Paint::Foreground(0.12))
        .radius(10.0)
        .clip()
        .expand_width()
        .into()
}

fn preview_image_box(raw_w: u32, raw_h: u32, width: Option<i32>, content_width: f32) -> (f32, f32) {
    let (shown_w, shown_h) =
        markdown::shown_size((raw_w.cast_signed(), raw_h.cast_signed()), width);
    let max_w = (content_width - 56.0).max(120.0);
    let target_w = (shown_w.max(1) as f32).min(max_w);
    let target_h = (target_w * (shown_h.max(1) as f32) / (shown_w.max(1) as f32)).max(1.0);
    (target_w, target_h)
}

fn render_image<M: Clone + 'static>(
    path: &Path,
    alt: &str,
    width: Option<i32>,
    align: Option<HtmlAlign>,
    dimensions: Option<(u32, u32)>,
    opts: &PreviewViewOpts<'_, M>,
) -> View<M> {
    let Some((raw_w, raw_h)) = dimensions else {
        return label(alt.to_owned())
            .font(body_font(opts).italic())
            .wrap()
            .into();
    };
    let (target_w, target_h) = preview_image_box(raw_w, raw_h, width, opts.content_width);

    let horizontal = match align {
        Some(HtmlAlign::Right) => Align::End,
        _ => Align::Center,
    };
    let pic = fitted_picture(path.to_path_buf())
        .aspect_fit(target_w, target_h)
        .radius(6.0)
        .accessible_name(alt.to_owned())
        .align(horizontal, Align::Start);
    col![pic].expand_width().into()
}

#[cfg(test)]
pub(crate) fn png_bytes(width: u32, height: u32) -> Vec<u8> {
    let img = image::RgbaImage::from_pixel(width, height, image::Rgba([40, 100, 200, 255]));
    let mut buf = Vec::new();
    img.write_to(&mut std::io::Cursor::new(&mut buf), image::ImageFormat::Png)
        .expect("encode PNG");
    buf
}

#[cfg(test)]
mod tests {
    use super::*;
    use meridian_toolkit::RichSegment;

    fn sample_style() -> PreviewStyle<'static> {
        PreviewStyle {
            base_dir: None,
            dark_mode: false,
            font_size: 15.0,
            text_font: None,
            monospace_font: None,
        }
    }

    #[test]
    fn compiles_headings_alerts_tables_and_footnotes() {
        let md = "\
# Main Title

> [!TIP]
> Helpful hint

| Col A | Col B |
| ----- | ----: |
| one   | two   |

Body[^1].

[^1]: Footnote text.
";
        let doc = PreviewDoc::compile(md, &sample_style());
        assert!(doc.blocks.iter().any(|b| matches!(
            b,
            PreviewBlock::Heading { level: 1, id: Some(id), .. } if id == "main-title"
        )));
        assert!(doc.blocks.iter().any(|b| matches!(
            b,
            PreviewBlock::BlockQuote {
                alert: Some(BlockQuoteKind::Tip),
                ..
            }
        )));
        assert!(doc.blocks.iter().any(|b| matches!(
            b,
            PreviewBlock::Table { rows, .. } if rows.len() == 2 && rows[0].len() == 2
        )));
        let anchors = doc.anchors();
        assert!(anchors.contains(&"main-title".to_owned()));
        assert!(anchors.contains(&"fn:1".to_owned()));
        assert!(anchors.contains(&"fnref:1".to_owned()));
    }

    #[test]
    fn compiles_inline_and_display_math_as_inline_boxes() {
        let md = "Energy $E = mc^2$ here.\n\n$$\n\\frac{a}{b}\n$$\n";
        let doc = PreviewDoc::compile(md, &sample_style());
        let has_inline_math = doc.blocks.iter().any(|block| match block {
            PreviewBlock::Paragraph { runs, .. } => runs
                .iter()
                .any(|run| matches!(run.segment(), RichSegment::InlineBox { alt_text, .. } if alt_text == "E = mc^2")),
            _ => false,
        });
        assert!(
            has_inline_math,
            "inline math must emit RichSegment::InlineBox"
        );
        assert!(doc.blocks.iter().any(|block| matches!(
            block,
            PreviewBlock::DisplayMath { latex, .. } if latex == r"\frac{a}{b}"
        )));
    }

    #[test]
    fn compiles_task_list_offsets_and_collapsible_details() {
        let md = "- [ ] todo\n- [x] done\n\n<details>\n<summary>Expand me</summary>\n\nSecret body\n\n</details>\n";
        let doc = PreviewDoc::compile(md, &sample_style());
        let tasks: Vec<&TaskBox> = doc
            .blocks
            .iter()
            .filter_map(|b| match b {
                PreviewBlock::ListItem { task: Some(t), .. } => Some(t),
                _ => None,
            })
            .collect();
        assert_eq!(tasks.len(), 2);
        assert!(!tasks[0].checked);
        assert!(tasks[1].checked);
        assert_eq!(
            markdown::toggle_task_range(md, tasks[0].source_offset),
            Some((2..5, "[x]"))
        );

        let details = doc.blocks.iter().find_map(|b| match b {
            PreviewBlock::Details {
                id,
                summary,
                default_open,
                ..
            } => Some((*id, summary.as_str(), *default_open)),
            _ => None,
        });
        assert_eq!(details, Some((1, "Expand me", false)));
    }

    #[test]
    fn preview_search_finds_matches_and_respects_details_visibility() {
        let md = "# Alpha\n\nAlpha beta.\n\n<details>\n<summary>Info</summary>\n\nAlpha hidden.\n\n</details>\n";
        let doc = PreviewDoc::compile(md, &sample_style());
        let closed = HashMap::new();
        let search_closed = doc.search("alpha", &closed, false);
        assert_eq!(search_closed.total(), 2);

        let open = HashMap::from([(1usize, true)]);
        let search_open = doc.search("alpha", &open, false);
        assert_eq!(search_open.total(), 3);
    }

    #[test]
    fn fenced_code_block_produces_syntax_colored_runs() {
        let md = "```rust\nfn main() {}\n```\n";
        let doc = PreviewDoc::compile(md, &sample_style());
        let code_runs = doc.blocks.iter().find_map(|b| match b {
            PreviewBlock::CodeBlock { language, runs, .. } => Some((language.as_str(), runs)),
            _ => None,
        });
        let (lang, runs) = code_runs.expect("code block");
        assert_eq!(lang, "rust");
        assert!(runs.iter().any(|r| matches!(
            r.segment(),
            RichSegment::Text { style, .. } if style.color.is_some()
        )));
    }

    #[test]
    fn nested_strong_inside_table_header_keeps_trailing_header_text_bold() {
        let doc = PreviewDoc::compile(
            "| Head **strong** tail |\n|---|\n| cell |\n",
            &sample_style(),
        );
        let Some(PreviewBlock::Table { rows, .. }) = doc.blocks.first() else {
            panic!("expected table block");
        };
        let tail_bold = rows[0][0].runs.iter().any(|run| {
            matches!(
                run.segment(),
                RichSegment::Text { text, style } if text.contains("tail") && style.bold
            )
        });
        assert!(
            tail_bold,
            "closing nested **strong** inside a bold table header cell must keep trailing text bold"
        );
    }

    #[test]
    fn preview_image_box_caps_by_content_width_and_explicit_width() {
        let (w, h) = preview_image_box(1600, 800, None, 900.0);
        assert!((w - 844.0).abs() < 1e-3, "expected 900 - 56 = 844, got {w}");
        assert!(
            (h - 422.0).abs() < 1e-3,
            "expected aspect height 422, got {h}"
        );

        let (narrow_w, narrow_h) = preview_image_box(1600, 800, Some(300), 900.0);
        assert!((narrow_w - 300.0).abs() < 1e-3, "{narrow_w}");
        assert!((narrow_h - 150.0).abs() < 1e-3, "{narrow_h}");
    }

    struct ImageProbeApp {
        path: PathBuf,
        placed: Rc<std::cell::Cell<(f32, f32)>>,
    }

    impl meridian_toolkit::App for ImageProbeApp {
        type Message = ();
        fn update(&mut self, (): ()) {}
        fn body(&self, _cx: &meridian_toolkit::Context) -> meridian_toolkit::Body<()> {
            let placed = Rc::clone(&self.placed);
            let details = HashMap::new();
            let search = PreviewSearch::default();
            let opts = PreviewViewOpts {
                tab_id: 1,
                dark_mode: false,
                font_size: 15.0,
                content_width: 900.0,
                text_font: None,
                monospace_font: None,
                details_open: &details,
                search: &search,
                active_match: None,
                on_link: Rc::new(|_| ()),
                on_toggle_task: Rc::new(|_| ()),
                on_toggle_details: Rc::new(|_, _| ()),
                on_copy_code: Rc::new(|_| ()),
            };
            let image = render_image(&self.path, "Banner", None, None, Some((1600, 800)), &opts)
                .on_placed(move |rect| placed.set((rect.width, rect.height)));
            meridian_toolkit::Body::page(meridian_toolkit::Page::new(col![image].expand_width()))
        }
    }

    #[test]
    fn render_image_scales_with_aspect_fit_in_narrow_pane() {
        let dir = std::env::temp_dir().join(format!(
            "blink-aspect-fit-{}",
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("banner.png");
        std::fs::write(&path, png_bytes(1600, 800)).unwrap();

        let placed = Rc::new(std::cell::Cell::new((0.0, 0.0)));
        let placed_ref = Rc::clone(&placed);
        let mut driver =
            meridian_toolkit::testing::AppDriver::with_size(900.0, 700.0, move |_| ImageProbeApp {
                path,
                placed: placed_ref,
            });
        let (wide_w, wide_h) = placed.get();
        assert!(
            (wide_h - 422.0).abs() <= 1.0 && wide_w >= 844.0,
            "wide pane should cap image at 844x422, got {wide_w}x{wide_h}"
        );

        driver.resize(360.0, 700.0);
        let (narrow_w, narrow_h) = placed.get();
        assert!(
            (narrow_w - 360.0).abs() <= 1.0 && (narrow_h - 180.0).abs() <= 1.0,
            "narrow 360px pane should scale 2:1 image to 360x180, got {narrow_w}x{narrow_h}"
        );

        let _ = std::fs::remove_dir_all(dir);
    }

    fn isobmff_box(kind: [u8; 4], body: &[u8]) -> Vec<u8> {
        let len = u32::try_from(8 + body.len()).expect("box fits u32");
        let mut out = Vec::with_capacity(8 + body.len());
        out.extend_from_slice(&len.to_be_bytes());
        out.extend_from_slice(&kind);
        out.extend_from_slice(body);
        out
    }

    fn synthetic_heif(brand: [u8; 4], width: u32, height: u32, rotation: Option<u8>) -> Vec<u8> {
        let mut ftyp_body = Vec::new();
        ftyp_body.extend_from_slice(&brand);
        ftyp_body.extend_from_slice(&0u32.to_be_bytes());
        ftyp_body.extend_from_slice(b"mif1");
        let ftyp = isobmff_box(*b"ftyp", &ftyp_body);

        let pitm = isobmff_box(*b"pitm", &[0, 0, 0, 0, 0, 1]);
        let mut ispe_body = vec![0, 0, 0, 0];
        ispe_body.extend_from_slice(&width.to_be_bytes());
        ispe_body.extend_from_slice(&height.to_be_bytes());
        let mut ipco_body = isobmff_box(*b"ispe", &ispe_body);
        let mut ipma_body = vec![0, 0, 0, 0, 0, 0, 0, 1, 0, 1];
        if let Some(angle) = rotation {
            ipco_body.extend_from_slice(&isobmff_box(*b"irot", &[angle]));
            ipma_body.extend_from_slice(&[2, 1, 2]);
        } else {
            ipma_body.extend_from_slice(&[1, 1]);
        }
        let mut iprp_body = isobmff_box(*b"ipco", &ipco_body);
        iprp_body.extend_from_slice(&isobmff_box(*b"ipma", &ipma_body));

        let mut meta_body = vec![0, 0, 0, 0];
        meta_body.extend_from_slice(&pitm);
        meta_body.extend_from_slice(&isobmff_box(*b"iprp", &iprp_body));

        let mut file = ftyp;
        file.extend_from_slice(&isobmff_box(*b"meta", &meta_body));
        file
    }

    #[test]
    fn preview_compiles_svg_avif_heic_jxl_and_mismatched_extension_images_with_dimensions() {
        use std::time::{SystemTime, UNIX_EPOCH};

        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .expect("time")
            .as_nanos();
        let dir =
            std::env::temp_dir().join(format!("blink-preview-img-{}-{nanos}", std::process::id()));
        std::fs::create_dir_all(&dir).expect("temp dir");

        std::fs::write(
            dir.join("diagram.svg"),
            "<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 240 120\"><rect width=\"240\" height=\"120\"/></svg>",
        )
        .expect("write svg");
        std::fs::write(
            dir.join("sized.svg"),
            "<?xml version=\"1.0\"?><svg xmlns=\"http://www.w3.org/2000/svg\" width=\"160pt\" height=\"80pt\"/>",
        )
        .expect("write sized svg");
        std::fs::write(
            dir.join("photo.avif"),
            synthetic_heif(*b"avif", 640, 480, None),
        )
        .expect("write avif");
        std::fs::write(
            dir.join("portrait.heic"),
            synthetic_heif(*b"heic", 800, 600, Some(1)),
        )
        .expect("write heic");
        // Naked JXL codestream: small=1, height=(19+1)*8=160, ratio=7 (2:1 => width=320), all_default=1.
        std::fs::write(dir.join("wide.jxl"), [0xFF, 0x0A, 0xE7, 0x03]).expect("write raw jxl");
        // ISOBMFF JXL container with jxlc codestream: height=(15+1)*8=128, ratio=7 => width=256.
        let mut jxl_box = Vec::from(*b"\0\0\0\x0cJXL \r\n\x87\n");
        jxl_box.extend_from_slice(&isobmff_box(*b"jxlc", &[0xFF, 0x0A, 0xDF, 0x03]));
        std::fs::write(dir.join("box.jxl"), jxl_box).expect("write container jxl");
        std::fs::write(dir.join("mismatched.jpg"), png_bytes(40, 20)).expect("write mismatched");
        std::fs::write(dir.join("noext"), png_bytes(30, 15)).expect("write noext");
        std::fs::write(dir.join("plain.txt"), b"not an image").expect("write txt");

        let md = "\
![svg](diagram.svg)
![sized](sized.svg)
![avif](photo.avif)
![heic](portrait.heic)
![jxl](wide.jxl)
![jxlbox](box.jxl)
![mismatch](mismatched.jpg)
![noext](noext)
![text](plain.txt)
";
        let style = PreviewStyle {
            base_dir: Some(&dir),
            ..sample_style()
        };
        let doc = PreviewDoc::compile(md, &style);
        let found: Vec<(&str, Option<(u32, u32)>)> = doc
            .blocks
            .iter()
            .filter_map(|block| match block {
                PreviewBlock::Image {
                    alt, dimensions, ..
                } => Some((alt.as_str(), *dimensions)),
                _ => None,
            })
            .collect();
        let _ = std::fs::remove_dir_all(&dir);

        assert_eq!(
            found,
            vec![
                ("svg", Some((240, 120))),
                ("sized", Some((213, 107))),
                ("avif", Some((640, 480))),
                ("heic", Some((600, 800))),
                ("jxl", Some((320, 160))),
                ("jxlbox", Some((256, 128))),
                ("mismatch", Some((40, 20))),
                ("noext", Some((30, 15))),
                ("text", None),
            ]
        );
    }
}
