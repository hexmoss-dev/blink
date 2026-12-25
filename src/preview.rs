//! Live rendered Markdown preview built on `meridian-toolkit`'s `RichText`,
//! `RichRun::inline_box` (for `KaTeX` math), `callout_box`, `syntect` code blocks,
//! interactive task lists, collapsible `<details>`, tables, footnotes, and images.

mod compiler;
pub mod render;

use std::{
    collections::HashMap,
    ops::Range,
    path::{Path, PathBuf},
    rc::Rc,
};

use meridian_toolkit::prelude::*;
use pulldown_cmark::{Alignment, BlockQuoteKind};

use self::compiler::Compiler;
use crate::{
    markdown::{CodeRun, html::HtmlAlign},
    math,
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

#[cfg(test)]
pub(crate) fn png_bytes(width: u32, height: u32) -> Vec<u8> {
    let img = image::RgbaImage::from_pixel(width, height, image::Rgba([40, 100, 200, 255]));
    let mut buf = Vec::new();
    img.write_to(&mut std::io::Cursor::new(&mut buf), image::ImageFormat::Png)
        .expect("encode PNG");
    buf
}

#[cfg(test)]
mod tests;
