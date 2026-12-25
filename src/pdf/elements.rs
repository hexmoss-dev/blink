use std::collections::HashSet;

use pango::prelude::*;
use pangocairo::{cairo, pango};
use pulldown_cmark::{Alignment, BlockQuoteKind};

use super::typesetter::Typesetter;
use super::{
    BODY_SIZE, Block, CELL_PADDING_X, CELL_PADDING_Y, CELL_WRAP_CHARS, COLUMN_WIDTH, CORNER_RADIUS,
    DECODED_PIXELS_PER_POINT, Inline, LINE_COLOR, LINE_SPACING, Line, MARGIN, MAX_PDF_IMAGE_BYTES,
    MAX_PDF_IMAGE_PIXELS, MIN_TABLE_SIZE, PARAGRAPH_GAP, POINTS_PER_PIXEL, Paragraph, Quote, Rgb,
    TEXT_COLOR, TINT_COLOR, lines,
};
use crate::markdown::{self, html::HtmlAlign};

impl Typesetter<'_> {
    #[expect(clippy::too_many_lines, reason = "paginated PDF table layout")]
    pub(super) fn table(
        &mut self,
        rows: &[Vec<Paragraph>],
        alignments: &[Alignment],
        indent: f64,
        quote: Quote,
    ) -> Result<(), cairo::Error> {
        let columns = rows.iter().map(Vec::len).max().unwrap_or(0);
        if columns == 0 {
            return Ok(());
        }
        let available = COLUMN_WIDTH - indent - quote.right();
        let cell_layout = |row: usize, column: usize, size: f64| {
            let layout = self.layout(&self.options.text_font, size);
            layout.set_wrap(pango::WrapMode::WordChar);
            layout.set_line_spacing(LINE_SPACING);
            let paragraph = rows[row].get(column);
            layout.set_text(paragraph.map_or("", |paragraph| paragraph.text.as_str()));
            if let Some(paragraph) = paragraph {
                let attributes = self.attributes(paragraph, size);
                // The first row is the header, bold as in the preview.
                if row == 0 {
                    let mut bold: pango::Attribute =
                        pango::AttrInt::new_weight(pango::Weight::Bold).upcast();
                    bold.set_start_index(0);
                    bold.set_end_index(saturating_u32(paragraph.text.len()));
                    attributes.insert(bold);
                }
                layout.set_attributes(Some(&attributes));
            }
            layout.set_alignment(match alignments.get(column) {
                Some(Alignment::Center) => pango::Alignment::Center,
                Some(Alignment::Right) => pango::Alignment::Right,
                _ => pango::Alignment::Left,
            });
            layout
        };

        // Each column is at least as wide as its longest word, and would like to be as wide
        // as its widest cell, a cell wrapping, as in the preview, after about forty
        // characters.
        let scale = f64::from(pango::SCALE);
        let measure = |size: f64| -> (Vec<f64>, Vec<f64>) {
            let wrap_width = {
                let layout = cell_layout(0, 0, size);
                let metrics = layout
                    .context()
                    .metrics(layout.font_description().as_ref(), None);
                f64::from(metrics.approximate_char_width()) / scale * CELL_WRAP_CHARS
            };
            (0..columns)
                .map(|column| {
                    (0..rows.len())
                        .map(|row| {
                            let layout = cell_layout(row, column, size);
                            let natural = f64::from(layout.extents().1.width()) / scale;
                            // And a point more, for the rounding of the widths of glyphs.
                            let minimum = longest_word(&layout) + 1.0;
                            (minimum, natural.min(wrap_width).max(minimum))
                        })
                        .fold(
                            (0.0, 0.0),
                            |(minimum, natural), (cell_minimum, cell_natural)| {
                                (
                                    f64::max(minimum, cell_minimum),
                                    f64::max(natural, cell_natural),
                                )
                            },
                        )
                })
                .map(|(minimum, natural)| {
                    (
                        minimum + 2.0 * cell_padding(size),
                        natural + 2.0 * cell_padding(size),
                    )
                })
                .unzip()
        };
        // A table too wide for its longest words is set smaller, and its cells padded less,
        // down to a size still easy to read, before words break.
        let mut size = BODY_SIZE;
        let (mut minimum, mut natural) = measure(size);
        while minimum.iter().sum::<f64>() > available && size > MIN_TABLE_SIZE {
            size = (size - 0.5).max(MIN_TABLE_SIZE);
            (minimum, natural) = measure(size);
        }
        let widths = column_widths(&minimum, &natural, available);

        let x = MARGIN + indent;
        let layouts: Vec<Vec<pango::Layout>> = (0..rows.len())
            .map(|row| {
                (0..columns)
                    .map(|column| {
                        let layout = cell_layout(row, column, size);
                        layout.set_width(saturating_i32_points(
                            widths[column] - 2.0 * cell_padding(size),
                        ));
                        layout
                    })
                    .collect()
            })
            .collect();
        // The lines of each cell, moved down so that the first lines of a row share a
        // baseline, and the height of each row.
        let cells: Vec<Vec<(f64, Vec<Line>)>> = layouts
            .iter()
            .map(|row| {
                let lines: Vec<Vec<Line>> = row.iter().map(lines).collect();
                let first_baseline =
                    |lines: &[Line]| lines.first().map_or(0.0, |line| line.baseline - line.top);
                let baseline = lines
                    .iter()
                    .map(|lines| first_baseline(lines))
                    .fold(0.0, f64::max);
                lines
                    .into_iter()
                    .map(|lines| (baseline - first_baseline(&lines), lines))
                    .collect()
            })
            .collect();
        let heights: Vec<f64> = cells
            .iter()
            .map(|row| {
                row.iter()
                    .map(|(shift, lines)| {
                        let (Some(first), Some(last)) = (lines.first(), lines.last()) else {
                            return 0.0;
                        };
                        shift + last.top + last.height - first.top
                    })
                    .fold(0.0, f64::max)
                    + 2.0 * CELL_PADDING_Y
            })
            .collect();

        self.y += 4.0;
        self.reserve(heights.iter().take(2).sum())?;
        let mut top = self.y;
        let mut row = 0;
        let mut drew_body = false;
        while row < rows.len() {
            let repeat_header =
                row > 0 && (self.y - top).abs() < f64::EPSILON && top <= MARGIN && rows.len() > 1;
            if repeat_header {
                self.table_row(0, &cells[0], &widths, heights[0], x, rows, size, quote)?;
            }
            if self.y + heights[row] > Self::bottom() && drew_body {
                self.table_frame(x, top, &widths);
                self.new_page()?;
                top = self.y;
                drew_body = false;
                continue;
            }
            self.table_row(
                row,
                &cells[row],
                &widths,
                heights[row],
                x,
                rows,
                size,
                quote,
            )?;
            if row > 0 {
                drew_body = true;
            }
            row += 1;
        }
        self.table_frame(x, top, &widths);
        self.y += PARAGRAPH_GAP + 6.0;
        Ok(())
    }

    #[expect(
        clippy::too_many_arguments,
        reason = "internal paginated table row helper"
    )]
    fn table_row(
        &mut self,
        row: usize,
        cells: &[(f64, Vec<Line>)],
        widths: &[f64],
        height: f64,
        x: f64,
        rows: &[Vec<Paragraph>],
        size: f64,
        quote: Quote,
    ) -> Result<(), cairo::Error> {
        let top = self.y;
        self.quote_boxes(quote, top, top + height, row + 1 == rows.len());
        if row == 0 {
            // The header opens each part of the table, so its tint follows the rounded
            // top corners of the frame.
            let width: f64 = widths.iter().sum();
            self.cr.save()?;
            self.rounded_rectangle(x, top, width, height + 2.0 * CORNER_RADIUS);
            self.cr.clip();
            self.set_color(TINT_COLOR);
            self.cr.rectangle(x, top, width, height);
            self.cr.fill()?;
            self.cr.restore()?;
        } else {
            self.set_color(LINE_COLOR);
            self.cr.set_line_width(0.6);
            self.cr.move_to(x, top);
            self.cr.line_to(x + widths.iter().sum::<f64>(), top);
            self.cr.stroke()?;
        }
        let mut left = x;
        for (column, (shift, lines)) in cells.iter().enumerate() {
            let cell_x = left + cell_padding(size);
            let cell_top =
                top + CELL_PADDING_Y + shift - lines.first().map_or(0.0, |line| line.top);
            let paragraph = rows[row].get(column);
            let links = paragraph.map_or(&[][..], |paragraph| paragraph.links.as_slice());
            for line in lines {
                self.set_color(TEXT_COLOR);
                self.cr.move_to(cell_x + line.x, cell_top + line.baseline);
                pangocairo::functions::show_layout_line(&self.cr, &line.pango);
                if let Some(paragraph) = paragraph {
                    self.draw_objects(line, cell_x, cell_top + line.top, paragraph, size);
                }
                self.link_line(line, cell_x, cell_top + line.top, links);
            }
            left += widths[column];
        }
        self.y += height;
        Ok(())
    }

    /// The border of the part of a table from `top` to the current position.
    fn table_frame(&self, x: f64, top: f64, widths: &[f64]) {
        let width: f64 = widths.iter().sum();
        self.set_color(LINE_COLOR);
        self.cr.set_line_width(0.6);
        let mut left = x;
        for column_width in &widths[..widths.len() - 1] {
            left += column_width;
            self.cr.move_to(left, top);
            self.cr.line_to(left, self.y);
        }
        let _ = self.cr.stroke();
        self.rounded_rectangle(x, top, width, self.y - top);
        let _ = self.cr.stroke();
    }

    pub(super) fn image(
        &mut self,
        path: &std::path::Path,
        alt: &str,
        (shown_width, align): (Option<i32>, Option<HtmlAlign>),
        indent: f64,
        quote: Quote,
    ) -> Result<(), cairo::Error> {
        let available = COLUMN_WIDTH - indent - quote.right();
        let within_byte_limit =
            std::fs::metadata(path).is_ok_and(|meta| meta.len() <= MAX_PDF_IMAGE_BYTES);
        if !within_byte_limit {
            return self.image_alt(alt, indent, quote);
        }
        let Some((raw_w, raw_h)) = crate::picture::dimensions(path) else {
            return self.image_alt(alt, indent, quote);
        };
        if u64::from(raw_w).saturating_mul(u64::from(raw_h)) > MAX_PDF_IMAGE_PIXELS {
            return self.image_alt(alt, indent, quote);
        }
        let (pixel_width, pixel_height) = (
            i32::try_from(raw_w).unwrap_or(i32::MAX),
            i32::try_from(raw_h).unwrap_or(i32::MAX),
        );
        let (shown_width, shown_height) =
            markdown::shown_size((pixel_width, pixel_height), shown_width);
        let (px_width, px_height) = (
            f64::from(pixel_width.max(1)),
            f64::from(pixel_height.max(1)),
        );
        let mut width = (f64::from(shown_width.max(1)) * POINTS_PER_PIXEL).min(available);
        let mut height = width * f64::from(shown_height.max(1)) / f64::from(shown_width.max(1));
        let page_height = Self::bottom() - MARGIN;
        if height > page_height {
            height = page_height;
            width = height * px_width / px_height;
        }
        let decode_longest = (width.max(height) * DECODED_PIXELS_PER_POINT)
            .ceil()
            .clamp(1.0, 4096.0) as u32;
        #[cfg(test)]
        let loader_override = self.loader_override.as_deref();
        #[cfg(not(test))]
        let loader_override = None;
        let Some(decoded) = crate::picture::decode_for_pdf(
            path,
            decode_longest,
            MAX_PDF_IMAGE_PIXELS,
            loader_override,
        ) else {
            return self.image_alt(alt, indent, quote);
        };
        let (surf_w, surf_h) = (decoded.width.cast_signed(), decoded.height.cast_signed());
        // Preserve the decoded bitmap's aspect ratio when header dimensions were estimated (e.g. SVGZ).
        height = width * f64::from(surf_h.max(1)) / f64::from(surf_w.max(1));
        if height > page_height {
            height = page_height;
            width = height * f64::from(surf_w.max(1)) / f64::from(surf_h.max(1));
        }
        let Ok(surface) = rgba_to_cairo_surface(&decoded.pixels, surf_w, surf_h) else {
            return self.image_alt(alt, indent, quote);
        };

        self.y += 4.0;
        self.reserve(height)?;
        let x = MARGIN
            + indent
            + match align {
                Some(HtmlAlign::Right) => available - width,
                _ => (available - width) / 2.0,
            };
        self.quote_boxes(quote, self.y, self.y + height, true);
        self.cr.save()?;
        self.cr.translate(x, self.y);
        self.cr.scale(
            width / f64::from(surf_w.max(1)),
            height / f64::from(surf_h.max(1)),
        );
        self.cr.set_source_surface(&surface, 0.0, 0.0)?;
        self.cr.paint()?;
        self.cr.restore()?;
        self.y += height + PARAGRAPH_GAP + 4.0;
        Ok(())
    }

    /// The alternative text of an image that could not be decoded.
    fn image_alt(&mut self, alt: &str, indent: f64, quote: Quote) -> Result<(), cairo::Error> {
        if alt.is_empty() {
            return Ok(());
        }
        let mut paragraph = Paragraph::default();
        paragraph.push(
            alt,
            Inline {
                italic: true,
                ..Inline::default()
            },
        );
        self.text(&paragraph, None, indent, 0, quote, PARAGRAPH_GAP)
    }
}

/// Attributes that break a word without a hyphen, which would read as part of code or of
/// an address.
pub(super) fn no_hyphens() -> pango::AttrList {
    let list = pango::AttrList::new();
    list.insert(pango::AttrInt::new_insert_hyphens(false));
    list
}

/// The space at either side of the text of a table cell whose text is `size` points.
fn cell_padding(size: f64) -> f64 {
    CELL_PADDING_X * size / BODY_SIZE
}

fn rgba_to_cairo_surface(
    rgba: &[u8],
    width: i32,
    height: i32,
) -> Result<cairo::ImageSurface, cairo::Error> {
    let stride = cairo::Format::ARgb32.stride_for_width(width as u32)?;
    let mut premul = vec![0u8; (stride as usize) * (height as usize)];
    let row_bytes = (width as usize) * 4;
    for y in 0..(height as usize) {
        let src_row = &rgba[y * row_bytes..(y + 1) * row_bytes];
        let dst_row = &mut premul[y * (stride as usize)..y * (stride as usize) + row_bytes];
        for (src, dst) in src_row
            .as_chunks::<4>()
            .0
            .iter()
            .zip(dst_row.as_chunks_mut::<4>().0.iter_mut())
        {
            let a = u32::from(src[3]);
            let r = (u32::from(src[0]) * a + 127) / 255;
            let g = (u32::from(src[1]) * a + 127) / 255;
            let b = (u32::from(src[2]) * a + 127) / 255;
            let pixel = (a << 24) | (r << 16) | (g << 8) | b;
            dst.copy_from_slice(&pixel.to_ne_bytes());
        }
    }
    cairo::ImageSurface::create_for_data(premul, cairo::Format::ARgb32, width, height, stride)
}

fn is_cjk_break_char(c: char) -> bool {
    matches!(
        u32::from(c),
        0x3040..=0x30FF
            | 0x31F0..=0x31FF
            | 0x3400..=0x4DBF
            | 0x4E00..=0x9FFF
            | 0xF900..=0xFAFF
            | 0xFF00..=0xFFEF
            | 0x20000..=0x2CEAF
    )
}

/// The width of the widest word of the text of `layout`, which is not wrapped, in points.
/// Words are what lies between spaces, where lines of a table cell mostly break, and each
/// ideograph or kana is a word of its own, as lines of Chinese and Japanese break between
/// any two of them.
pub(super) fn longest_word(layout: &pango::Layout) -> f64 {
    let text = layout.text();
    let edges = |index: usize| {
        let position = layout.index_to_pos(saturating_i32(index));
        let scale = f64::from(pango::SCALE);
        let (x, width) = (f64::from(position.x()), f64::from(position.width()));
        ((x + width.min(0.0)) / scale, (x + width.max(0.0)) / scale)
    };
    let width = |(first, last): (usize, usize)| {
        let ((first_left, first_right), (last_left, last_right)) = (edges(first), edges(last));
        last_right.max(first_right) - first_left.min(last_left)
    };
    let mut widest = 0.0_f64;
    let mut word: Option<(usize, usize)> = None;
    for (index, c) in text.char_indices().chain([(text.len(), ' ')]) {
        let alone = is_cjk_break_char(c);
        if c.is_whitespace() || c == '\u{200B}' || alone {
            if let Some(read) = word.take() {
                widest = widest.max(width(read));
            }
            if alone {
                widest = widest.max(width((index, index)));
            }
        } else {
            word = Some((word.map_or(index, |(first, _)| first), index));
        }
    }
    widest
}

/// Widths of columns that need at least `minimum` points and would like `natural`, to fill
/// `available`. Past their minimums, columns share the width in proportion to how much
/// more they would like, and fill what is left over the same way.
pub(super) fn column_widths(minimum: &[f64], natural: &[f64], available: f64) -> Vec<f64> {
    let total_natural: f64 = natural.iter().sum();
    if total_natural <= available {
        return natural
            .iter()
            .map(|width| width + (available - total_natural) * width / total_natural.max(1.0))
            .collect();
    }
    let total_minimum: f64 = minimum.iter().sum();
    if total_minimum >= available {
        // Not even the longest words fit: words break, in proportion.
        return minimum
            .iter()
            .map(|width| available * width / total_minimum.max(1.0))
            .collect();
    }
    let wanted = total_natural - total_minimum;
    minimum
        .iter()
        .zip(natural)
        .map(|(minimum, natural)| {
            minimum + (available - total_minimum) * (natural - minimum) / wanted.max(1.0)
        })
        .collect()
}

pub(super) fn saturating_u32(value: usize) -> u32 {
    u32::try_from(value).unwrap_or(u32::MAX)
}

pub(super) fn saturating_i32(value: usize) -> i32 {
    i32::try_from(value).unwrap_or(i32::MAX)
}

/// A length in points as Pango units.
pub(super) fn saturating_i32_points(points: f64) -> i32 {
    (points.max(1.0) * f64::from(pango::SCALE)) as i32
}

/// The color of the title and the bar of an alert of `kind`, matching the light style of the
/// HTML export and computed independently of the UI thread.
pub(super) fn alert_color(kind: BlockQuoteKind) -> Rgb {
    let (red, green, blue) = match kind {
        BlockQuoteKind::Note => (0x04, 0x61, 0xbe),
        BlockQuoteKind::Tip => (0x15, 0x77, 0x2e),
        BlockQuoteKind::Important => (0x89, 0x39, 0xa4),
        BlockQuoteKind::Warning => (0x90, 0x53, 0x00),
        BlockQuoteKind::Caution => (0xc0, 0x00, 0x23),
    };
    let channel = |value: u8| f64::from(value) / 255.0;
    (channel(red), channel(green), channel(blue))
}

/// Add the rectangle `(x, y, width, height)` to the path of `cr`, with its top corners rounded
/// by `radius` if `top`, and its bottom corners if `bottom`, or less for a small one.
pub(super) fn corner_path(
    cr: &cairo::Context,
    (x, y, width, height): (f64, f64, f64, f64),
    radius: f64,
    top: bool,
    bottom: bool,
) {
    // Rounded on one side only, a box can round as far as it is tall.
    let radius = radius
        .min(width / 2.0)
        .min(if top && bottom { height / 2.0 } else { height });
    let degrees = std::f64::consts::PI / 180.0;
    let (top, bottom) = (
        if top { radius } else { 0.0 },
        if bottom { radius } else { 0.0 },
    );
    cr.new_sub_path();
    cr.arc(x + width - top, y + top, top, -90.0 * degrees, 0.0);
    cr.arc(
        x + width - bottom,
        y + height - bottom,
        bottom,
        0.0,
        90.0 * degrees,
    );
    cr.arc(
        x + bottom,
        y + height - bottom,
        bottom,
        90.0 * degrees,
        180.0 * degrees,
    );
    cr.arc(x + top, y + top, top, 180.0 * degrees, 270.0 * degrees);
    cr.close_path();
}

/// The quotes `block` is in, if it can be in any.
pub(super) fn block_quote(block: &Block) -> Option<Quote> {
    match block {
        Block::Text { quote, .. }
        | Block::Code { quote, .. }
        | Block::Table { quote, .. }
        | Block::Image { quote, .. } => Some(*quote),
        Block::Rule => None,
    }
}

/// Add a rectangle with corners rounded by `radius`, or less for a small one, to the path of
/// `cr`.
pub(super) fn rounded_path(
    cr: &cairo::Context,
    x: f64,
    y: f64,
    width: f64,
    height: f64,
    radius: f64,
) {
    let radius = radius.min(width / 2.0).min(height / 2.0);
    let degrees = std::f64::consts::PI / 180.0;
    cr.new_sub_path();
    cr.arc(x + width - radius, y + radius, radius, -90.0 * degrees, 0.0);
    cr.arc(
        x + width - radius,
        y + height - radius,
        radius,
        0.0,
        90.0 * degrees,
    );
    cr.arc(
        x + radius,
        y + height - radius,
        radius,
        90.0 * degrees,
        180.0 * degrees,
    );
    cr.arc(
        x + radius,
        y + radius,
        radius,
        180.0 * degrees,
        270.0 * degrees,
    );
    cr.close_path();
}

/// `text` as a string in the attributes of a cairo tag.
pub(super) fn tag_string(text: &str) -> String {
    text.replace('\\', "\\\\").replace('\'', "\\'")
}

/// Where a cairo link to `url` goes, as a tag attribute: a web or mail address, or the
/// destination of one of `headings`. Cairo makes a link to a destination the document lacks
/// go to a page of its choosing, so such a link is left out.
pub(super) fn link_attribute(url: &str, headings: &HashSet<String>) -> Option<String> {
    match markdown::link_target(url, None)? {
        markdown::LinkTarget::Web(uri) => Some(format!("uri='{}'", tag_string(&uri))),
        markdown::LinkTarget::Heading(id) if headings.contains(&id) => {
            Some(format!("dest='{}'", tag_string(&id)))
        }
        _ => None,
    }
}
