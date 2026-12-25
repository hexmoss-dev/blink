//! PDF export. The document is set on A4 pages with Pango and written by cairo, so the text
//! stays text, web links can be followed and the headings make the outline. Like the
//! preview, it shows only images of the document's folder and follows only web and mail
//! links.

mod elements;
mod reader;
mod typesetter;

use std::ops::Range;
use std::path::PathBuf;
use std::rc::Rc;

use pangocairo::{cairo, pango};
use pulldown_cmark::{Alignment, BlockQuoteKind};

use self::elements::rounded_path;
use self::reader::Reader;
use self::typesetter::Typesetter;
use crate::export::Options;
use crate::markdown::{CodeRun, html::HtmlAlign};
use crate::math;

/// A4, in points.
const PAGE_WIDTH: f64 = 595.276;
const PAGE_HEIGHT: f64 = 841.89;
const MARGIN: f64 = 64.0;
const COLUMN_WIDTH: f64 = PAGE_WIDTH - 2.0 * MARGIN;

const BODY_SIZE: f64 = 11.0;
const CODE_SIZE: f64 = 9.5;
const FOOTER_SIZE: f64 = 9.0;
/// Sizes of the headings of levels 1 to 4 and below, relative to the body, as in the preview.
const HEADING_SCALES: [f64; 4] = [2.0, 1.75, 1.5, 1.2];
const LINE_SPACING: f32 = 1.3;
const CODE_LINE_SPACING: f32 = 1.15;

/// Space after a paragraph, and after a list item.
const PARAGRAPH_GAP: f64 = 8.0;
const ITEM_GAP: f64 = 3.0;
const LIST_INDENT: f64 = 16.0;
const QUOTE_INDENT: f64 = 16.0;
/// How far the text of a quote, and the box of a quote in it, keep from the right of its box.
const QUOTE_RIGHT_PADDING: f64 = 10.0;
/// How far the box of a quote reaches above its first line and below its last.
const QUOTE_PADDING: f64 = 6.0;
/// How rounded the corners of the box of a quote are, as those of a code block's.
const QUOTE_RADIUS: f64 = CORNER_RADIUS;
/// The bar at the left of the box of an alert.
const ALERT_BAR_WIDTH: f64 = 3.0;
const CODE_PADDING: f64 = 10.0;
/// Padding of a table cell, as in the preview.
const CELL_PADDING_X: f64 = 9.0;
const CELL_PADDING_Y: f64 = 7.5;
const CORNER_RADIUS: f64 = 6.0;
/// Characters after which the text of a table cell wraps, as in the preview.
const CELL_WRAP_CHARS: f64 = 40.0;
/// The smallest size the text of a table too wide for the page is set at.
const MIN_TABLE_SIZE: f64 = 8.0;
/// Pixels are shown at 96 per inch, as on screen.
const POINTS_PER_PIXEL: f64 = 0.75;
/// Images are decoded at up to 192 pixels per inch, for print.
const DECODED_PIXELS_PER_POINT: f64 = 192.0 / 72.0;
/// The cairo tag of a link.
const LINK_TAG: &str = "Link";

type Rgb = (f64, f64, f64);
const TEXT_COLOR: Rgb = (0.13, 0.13, 0.14);
const DIM_COLOR: Rgb = (0.4, 0.4, 0.42);
const LINK_COLOR: Rgb = (0.11, 0.44, 0.85);
const LINE_COLOR: Rgb = (0.82, 0.82, 0.84);
const TINT_COLOR: Rgb = (0.955, 0.955, 0.96);
/// The grey of the box of a quote, and how much of it covers the page: the box of a quote in a
/// quote is covered once more, so it is darker.
const QUOTE_TINT: (Rgb, f64) = ((0.45, 0.45, 0.48), 0.08);

const MAX_QUOTE_DEPTH: usize = 8;
/// Upper bounds on embedded raster images during PDF export to prevent
/// unbounded memory allocation on huge or crafted files.
const MAX_PDF_IMAGE_BYTES: u64 = 32 * 1024 * 1024;
const MAX_PDF_IMAGE_PIXELS: u64 = 32_000_000;

/// The blockquotes a block is in: how many, and for each of them, from the outermost, which
/// quote of the document it is, whether it is an alert of some kind and how far its box is
/// indented.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct Quote {
    depth: usize,
    numbers: [usize; MAX_QUOTE_DEPTH],
    alerts: [Option<BlockQuoteKind>; MAX_QUOTE_DEPTH],
    indents: [f64; MAX_QUOTE_DEPTH],
}

impl Quote {
    fn shown_depth(self) -> usize {
        self.depth.min(MAX_QUOTE_DEPTH)
    }

    /// Enter the quote numbered `number`, an alert of `kind` or not, with its box `indent`
    /// points in.
    fn enter(&mut self, number: usize, kind: Option<BlockQuoteKind>, indent: f64) {
        if let (Some(slot), Some(alert), Some(slot_indent)) = (
            self.numbers.get_mut(self.depth),
            self.alerts.get_mut(self.depth),
            self.indents.get_mut(self.depth),
        ) {
            *slot = number;
            *alert = kind;
            *slot_indent = indent;
        }
        self.depth += 1;
    }

    /// How far the text in the quotes keeps from the right of the column.
    fn right(self) -> f64 {
        self.shown_depth() as f64 * QUOTE_RIGHT_PADDING
    }

    /// The outermost level of these quotes that `next`, the quotes of the block after, is not
    /// in, or the depth if it is in all of them.
    fn ending(self, next: Option<Self>) -> usize {
        let depth = self.shown_depth();
        (0..depth)
            .find(|&level| {
                next.is_none_or(|next| {
                    next.shown_depth() <= level || next.numbers[level] != self.numbers[level]
                })
            })
            .unwrap_or(depth)
    }

    fn leave(&mut self) {
        self.depth = self.depth.saturating_sub(1);
        if let Some(alert) = self.alerts.get_mut(self.depth) {
            *alert = None;
        }
    }
}

/// The box of a level of blockquote, as far as it is painted: which quote it is, the page and
/// the bottom it last reached, where it is across the page, its kind of alert, and whether
/// it ended on the page, rounded, as where its quote ends.
#[derive(Clone, Copy, Debug)]
struct QuoteBox {
    number: usize,
    page: u32,
    end: f64,
    x: f64,
    width: f64,
    alert: Option<BlockQuoteKind>,
    ended: bool,
    level: usize,
}

/// How a stretch of text looks.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct Inline {
    bold: bool,
    italic: bool,
    strikethrough: bool,
    underline: bool,
    code: bool,
    superscript: bool,
    subscript: bool,
    mark: bool,
    link: bool,
    footnote: bool,
    /// The kind of the alert whose title the text is.
    alert: Option<BlockQuoteKind>,
}

/// Text with its styled stretches and links, as byte ranges of the text, and what is drawn
/// in it, at the byte offset of the character it takes the place of.
#[derive(Debug, Default)]
struct Paragraph {
    text: String,
    styles: Vec<(Range<usize>, Inline)>,
    links: Vec<(Range<usize>, String)>,
    objects: Vec<(usize, Object)>,
    /// The destinations of links in the paragraph, by name.
    anchors: Vec<(usize, String)>,
    /// How the block of raw HTML the paragraph is in aligns it.
    align: Option<HtmlAlign>,
}

impl Paragraph {
    fn push(&mut self, text: &str, style: Inline) {
        let start = self.text.len();
        self.text.push_str(text);
        if style != Inline::default() && !text.is_empty() {
            self.styles.push((start..self.text.len(), style));
        }
    }

    /// Hold the place of `object` with an object replacement character, which it is drawn
    /// over.
    fn push_object(&mut self, object: Object) {
        self.objects.push((self.text.len(), object));
        self.text.push('\u{FFFC}');
    }
}

/// Something drawn in a paragraph rather than set in a font.
#[derive(Debug)]
enum Object {
    /// The box of a task list item, ticked or not. Drawn, as the box glyphs of the fonts
    /// that have them differ in size from each other.
    Task(bool),
    /// A formula, set on a line of its own if it is displayed.
    Math {
        formula: Rc<math::Formula>,
        display: bool,
    },
}

impl Object {
    /// How wide the object is, and how far it reaches above and below the baseline, in text
    /// of `size` points.
    fn extents(&self, size: f64) -> (f64, f64, f64) {
        match self {
            // About as tall as a capital letter, and centred on the lower-case letters.
            Self::Task(_) => {
                let box_dim = 0.8 * size;
                let middle = 0.28 * size;
                (box_dim, middle + box_dim / 2.0, box_dim / 2.0 - middle)
            }
            Self::Math { formula, .. } => (
                formula.width * size,
                formula.ascent * size,
                formula.descent * size,
            ),
        }
    }

    /// Draw the object with its left end at `x` on the baseline at `y`, in text of `size`
    /// points.
    fn draw(&self, cr: &cairo::Context, x: f64, y: f64, size: f64) {
        let (width, ascent, descent) = self.extents(size);
        match self {
            Self::Task(checked) => {
                let top = y - ascent;
                let box_dim = ascent + descent;
                if *checked {
                    rounded_path(cr, x, top, width, box_dim, 0.2 * box_dim);
                    let (red, green, blue) = LINK_COLOR;
                    cr.set_source_rgb(red, green, blue);
                    let _ = cr.fill();
                    cr.set_source_rgb(1.0, 1.0, 1.0);
                    cr.set_line_width(0.13 * box_dim);
                    cr.set_line_cap(cairo::LineCap::Round);
                    cr.set_line_join(cairo::LineJoin::Round);
                    cr.move_to(x + 0.24 * width, top + 0.52 * box_dim);
                    cr.line_to(x + 0.42 * width, top + 0.7 * box_dim);
                    cr.line_to(x + 0.77 * width, top + 0.3 * box_dim);
                    let _ = cr.stroke();
                } else {
                    let (red, green, blue) = DIM_COLOR;
                    cr.set_source_rgb(red, green, blue);
                    cr.set_line_width(0.08 * box_dim);
                    // Inside the box, as the ticked box is filled to its edge.
                    let inset = 0.04 * box_dim;
                    rounded_path(
                        cr,
                        x + inset,
                        top + inset,
                        width - 2.0 * inset,
                        box_dim - 2.0 * inset,
                        0.2 * box_dim - inset,
                    );
                    let _ = cr.stroke();
                }
            }
            Self::Math { formula, .. } => formula.draw(cr, x, y, size, TEXT_COLOR),
        }
    }
}

#[derive(Debug)]
enum Block {
    Text {
        paragraph: Paragraph,
        /// The heading level, from 1.
        heading: Option<usize>,
        /// The identifier of the heading, which links to it point at.
        id: Option<String>,
        indent: f64,
        /// The length of the list marker that opens the text, which wrapped lines hang
        /// after.
        marker: usize,
        quote: Quote,
        gap: f64,
    },
    Code {
        code: String,
        runs: Vec<CodeRun>,
        indent: f64,
        quote: Quote,
    },
    Table {
        rows: Vec<Vec<Paragraph>>,
        alignments: Vec<Alignment>,
        indent: f64,
        quote: Quote,
    },
    Image {
        path: PathBuf,
        alt: String,
        /// The width in pixels an `<img>` tag gave the image.
        width: Option<i32>,
        /// How the block of raw HTML the image is in aligns it, if not centred.
        align: Option<HtmlAlign>,
        indent: f64,
        quote: Quote,
    },
    Rule,
}

type Row = Vec<Paragraph>;

/// A line of a layout as it is set: its offsets in the layout, in points.
struct Line {
    pango: pango::LayoutLine,
    /// The byte range of the text it shows.
    range: Range<usize>,
    x: f64,
    top: f64,
    baseline: f64,
    height: f64,
}

fn lines(layout: &pango::Layout) -> Vec<Line> {
    let scale = f64::from(pango::SCALE);
    let text_length = layout.text().len();
    let mut lines = Vec::new();
    let mut iter = layout.iter();
    loop {
        let (top, bottom) = iter.line_yrange();
        let (_, logical) = iter.line_extents();
        let start = usize::try_from(iter.index()).unwrap_or(0);
        if let Some(pango) = iter.line_readonly() {
            lines.push(Line {
                pango,
                range: start..text_length,
                x: f64::from(logical.x()) / scale,
                top: f64::from(top) / scale,
                baseline: f64::from(iter.baseline()) / scale,
                height: f64::from(bottom - top) / scale,
            });
        }
        if !iter.next_line() {
            break;
        }
    }
    for index in 1..lines.len() {
        let next = lines[index].range.start;
        lines[index - 1].range.end = next;
    }
    lines
}

/// The document as a PDF file.
pub fn render_pdf(text: &str, options: &Options) -> Result<Vec<u8>, cairo::Error> {
    typeset(text, options).map(|(pdf, _)| pdf)
}

/// The document as a PDF file, and how many pages it has.
fn typeset(text: &str, options: &Options) -> Result<(Vec<u8>, u32), cairo::Error> {
    let blocks = Reader::new(options).read(text);
    let mut setter = Typesetter::new(options)?;
    setter.set(&blocks)?;
    let pages = setter.page;
    Ok((setter.finish()?, pages))
}

#[cfg(test)]
fn typeset_with_loader(
    text: &str,
    options: &Options,
    loader: Option<&std::path::Path>,
) -> Result<(Vec<u8>, u32), cairo::Error> {
    let blocks = Reader::new(options).read(text);
    let mut setter = Typesetter::new(options)?;
    setter.loader_override = loader.map(std::path::Path::to_path_buf);
    setter.set(&blocks)?;
    let pages = setter.page;
    Ok((setter.finish()?, pages))
}

#[cfg(test)]
mod tests;
