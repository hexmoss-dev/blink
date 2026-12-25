use std::cell::RefCell;
use std::collections::HashSet;
use std::ops::Range;
#[cfg(test)]
use std::path::PathBuf;

use pango::prelude::*;
use pangocairo::{cairo, pango};

use super::elements::{
    alert_color, block_quote, corner_path, link_attribute, no_hyphens, rounded_path,
    saturating_i32, saturating_i32_points, saturating_u32, tag_string,
};
use super::{
    ALERT_BAR_WIDTH, BODY_SIZE, Block, CODE_LINE_SPACING, CODE_PADDING, CODE_SIZE, COLUMN_WIDTH,
    CORNER_RADIUS, DIM_COLOR, FOOTER_SIZE, HEADING_SCALES, LINE_COLOR, LINE_SPACING, LINK_COLOR,
    LINK_TAG, Line, MARGIN, Object, PAGE_HEIGHT, PAGE_WIDTH, PARAGRAPH_GAP, Paragraph,
    QUOTE_PADDING, QUOTE_RADIUS, QUOTE_RIGHT_PADDING, QUOTE_TINT, Quote, QuoteBox, Rgb, TEXT_COLOR,
    lines,
};
use crate::export::Options;
use crate::markdown::{CodeRun, html::HtmlAlign};

/// Sets blocks on pages.
pub(super) struct Typesetter<'a> {
    pub(super) options: &'a Options,
    pub(super) surface: cairo::PdfSurface,
    pub(super) cr: cairo::Context,
    pub(super) context: pango::Context,
    pub(super) y: f64,
    pub(super) page: u32,
    /// The open headings, by level, as outline entries.
    pub(super) outline: Vec<(usize, i32)>,
    /// The identifiers of the headings of the document.
    pub(super) headings: HashSet<String>,
    /// The box of each level of blockquote as far as it is painted.
    pub(super) quote_boxes: RefCell<Vec<QuoteBox>>,
    /// The outermost level of blockquote that ends with the block being set.
    pub(super) quote_ending: usize,
    #[cfg(test)]
    pub(super) loader_override: Option<PathBuf>,
}

impl<'a> Typesetter<'a> {
    pub(super) fn new(options: &'a Options) -> Result<Self, cairo::Error> {
        let surface = cairo::PdfSurface::for_stream(PAGE_WIDTH, PAGE_HEIGHT, Vec::<u8>::new())?;
        surface.set_metadata(cairo::PdfMetadata::Title, &options.title)?;
        surface.set_metadata(cairo::PdfMetadata::Creator, "Blink")?;
        let cr = cairo::Context::new(&surface)?;
        let context = pangocairo::functions::create_context(&cr);
        // Sizes are in points, which are the units of the page.
        pangocairo::functions::context_set_resolution(&context, 72.0);
        let mut font_options = cairo::FontOptions::new()?;
        font_options.set_hint_metrics(cairo::HintMetrics::Off);
        font_options.set_hint_style(cairo::HintStyle::None);
        pangocairo::functions::context_set_font_options(&context, Some(&font_options));
        Ok(Self {
            options,
            surface,
            cr,
            context,
            y: MARGIN,
            page: 1,
            outline: Vec::new(),
            headings: HashSet::new(),
            quote_boxes: RefCell::new(Vec::new()),
            quote_ending: 0,
            #[cfg(test)]
            loader_override: None,
        })
    }

    pub(super) fn bottom() -> f64 {
        PAGE_HEIGHT - MARGIN
    }

    pub(super) fn at_top(&self) -> bool {
        self.y <= MARGIN
    }

    pub(super) fn layout(&self, family: &str, size: f64) -> pango::Layout {
        let layout = pango::Layout::new(&self.context);
        let mut description = pango::FontDescription::new();
        description.set_family(family);
        description.set_absolute_size(size * f64::from(pango::SCALE));
        layout.set_font_description(Some(&description));
        layout
    }

    pub(super) fn set_color(&self, (red, green, blue): Rgb) {
        self.cr.set_source_rgb(red, green, blue);
    }

    fn footer(&self) -> Result<(), cairo::Error> {
        let layout = self.layout(&self.options.text_font, FOOTER_SIZE);
        layout.set_text(&self.page.to_string());
        let (_, logical) = layout.pixel_extents();
        self.set_color(DIM_COLOR);
        self.cr.move_to(
            (PAGE_WIDTH - f64::from(logical.width())) / 2.0,
            PAGE_HEIGHT - MARGIN / 2.0 - f64::from(logical.height()) / 2.0,
        );
        pangocairo::functions::show_layout(&self.cr, &layout);
        self.cr.status()
    }

    pub(super) fn new_page(&mut self) -> Result<(), cairo::Error> {
        self.break_quote_boxes();
        self.footer()?;
        self.cr.show_page()?;
        self.page += 1;
        self.y = MARGIN;
        Ok(())
    }

    /// Make room for `height` points, on a new page if this one has too little left.
    pub(super) fn reserve(&mut self, height: f64) -> Result<(), cairo::Error> {
        if self.y + height > Self::bottom() && !self.at_top() {
            self.new_page()?;
        }
        Ok(())
    }

    pub(super) fn finish(self) -> Result<Vec<u8>, cairo::Error> {
        self.footer()?;
        drop(self.cr);
        let stream = self
            .surface
            .finish_output_stream()
            .map_err(|_| cairo::Error::WriteError)?;
        stream
            .downcast::<Vec<u8>>()
            .map(|bytes| *bytes)
            .map_err(|_| cairo::Error::WriteError)
    }

    /// The Pango attributes of `paragraph`'s styles.
    pub(super) fn attributes(&self, paragraph: &Paragraph, size: f64) -> pango::AttrList {
        let list = no_hyphens();
        let units = |points: f64| (points * f64::from(pango::SCALE)).round() as i32;
        for (index, object) in &paragraph.objects {
            let (width, ascent, descent) = object.extents(size);
            let rectangle =
                pango::Rectangle::new(0, units(-ascent), units(width), units(ascent + descent));
            let mut shape: pango::Attribute =
                pango::AttrShape::new(&rectangle, &rectangle).upcast();
            shape.set_start_index(saturating_u32(*index));
            shape.set_end_index(saturating_u32(index + '\u{FFFC}'.len_utf8()));
            list.insert(shape);
        }
        let channel = |value: f64| (value * 65535.0).round() as u16;
        for (range, style) in &paragraph.styles {
            let mut attributes: Vec<pango::Attribute> = Vec::new();
            if style.bold || style.footnote {
                attributes.push(pango::AttrInt::new_weight(pango::Weight::Bold).upcast());
            }
            if style.italic {
                attributes.push(pango::AttrInt::new_style(pango::Style::Italic).upcast());
            }
            if style.strikethrough {
                attributes.push(pango::AttrInt::new_strikethrough(true).upcast());
            }
            if style.underline {
                attributes.push(pango::AttrInt::new_underline(pango::Underline::Single).upcast());
            }
            if style.superscript || style.subscript {
                let rise = if style.superscript { 0.35 } else { -0.18 };
                attributes.push(pango::AttrInt::new_rise(units(rise * size)).upcast());
                attributes.push(pango::AttrFloat::new_scale(0.8).upcast());
            }
            if style.mark {
                attributes.push(pango::AttrColor::new_background(0xffff, 0xc8c8, 0).upcast());
                attributes.push(pango::AttrInt::new_background_alpha(channel(0.3)).upcast());
            }
            if style.code {
                attributes
                    .push(pango::AttrString::new_family(&self.options.monospace_font).upcast());
                attributes.push(pango::AttrFloat::new_scale(0.9).upcast());
                attributes.push(pango::AttrColor::new_background(0x8000, 0x8000, 0x8000).upcast());
                attributes.push(pango::AttrInt::new_background_alpha(channel(0.15)).upcast());
            }
            if style.link {
                let (red, green, blue) = LINK_COLOR;
                attributes.push(
                    pango::AttrColor::new_foreground(channel(red), channel(green), channel(blue))
                        .upcast(),
                );
                attributes.push(pango::AttrInt::new_underline(pango::Underline::Single).upcast());
            }
            if let Some(kind) = style.alert {
                let (red, green, blue) = alert_color(kind);
                attributes.push(
                    pango::AttrColor::new_foreground(channel(red), channel(green), channel(blue))
                        .upcast(),
                );
            }
            if style.footnote {
                attributes.push(pango::AttrInt::new_rise(4 * pango::SCALE).upcast());
                attributes.push(pango::AttrFloat::new_scale(0.8).upcast());
            }
            for mut attribute in attributes {
                attribute.set_start_index(saturating_u32(range.start));
                attribute.set_end_index(saturating_u32(range.end));
                list.insert(attribute);
            }
        }
        list
    }

    /// Draw `lines` of a layout whose left edge is at `x`, turning the page before a line
    /// that does not fit. `padding` is kept above the first line and below the last, and
    /// `decorate` paints under each page's part, given its top and bottom.
    fn set_lines(
        &mut self,
        lines: &[Line],
        x: f64,
        padding: f64,
        paragraph: &Paragraph,
        size: f64,
        decorate: &dyn Fn(&Self, f64, f64, bool),
    ) -> Result<(), cairo::Error> {
        let mut start = 0;
        while start < lines.len() {
            // The lines that fit on this page, at least one.
            let offset = lines[start].top;
            let room = Self::bottom() - self.y - 2.0 * padding;
            let mut end = start + 1;
            while end < lines.len() && lines[end].top + lines[end].height - offset <= room {
                end += 1;
            }
            // A part of a paragraph or a code block is not one line alone at the end or the start
            // of a page, where it reads as a line of something else.
            if end < lines.len() && lines.len() - end == 1 && end - start > 2 {
                end -= 1;
            }
            let first_fits = lines[start].height <= room;
            let orphan = end < lines.len() && end - start < 2;
            if (!first_fits || orphan) && !self.at_top() {
                self.new_page()?;
                continue;
            }
            let height = lines[end - 1].top + lines[end - 1].height - offset;
            let top = self.y;
            decorate(self, top, top + height + 2.0 * padding, end == lines.len());
            for line in &lines[start..end] {
                let line_top = top + padding + line.top - offset;
                self.set_color(TEXT_COLOR);
                self.cr
                    .move_to(x + line.x, line_top + line.baseline - line.top);
                pangocairo::functions::show_layout_line(&self.cr, &line.pango);
                self.draw_objects(line, x, line_top, paragraph, size);
                self.anchor_line(line, x, line_top, paragraph);
                self.link_line(line, x, line_top, &paragraph.links);
            }
            self.y = top + height + 2.0 * padding;
            start = end;
            if start < lines.len() {
                self.new_page()?;
            }
        }
        self.cr.status()
    }

    /// Draw the objects of `paragraph` on `line`, set at `x` and `top` in text of `size` points.
    pub(super) fn draw_objects(
        &self,
        line: &Line,
        x: f64,
        top: f64,
        paragraph: &Paragraph,
        size: f64,
    ) {
        let scale = f64::from(pango::SCALE);
        for (index, object) in &paragraph.objects {
            if !line.range.contains(index) {
                continue;
            }
            let left = line.pango.index_to_x(saturating_i32(*index), false);
            object.draw(
                &self.cr,
                x + line.x + f64::from(left) / scale,
                top + line.baseline - line.top,
                size,
            );
        }
    }

    /// Make the destinations of `paragraph` on `line`, set at `x` and `top`.
    pub(super) fn anchor_line(&self, line: &Line, x: f64, top: f64, paragraph: &Paragraph) {
        let scale = f64::from(pango::SCALE);
        for (index, name) in &paragraph.anchors {
            if !line.range.contains(index) {
                continue;
            }
            let left = x
                + line.x
                + f64::from(line.pango.index_to_x(saturating_i32(*index), false)) / scale;
            self.cr.tag_begin(
                cairo::CAIRO_TAG_DEST,
                &format!("name='{}' x={left:.2} y={top:.2}", tag_string(name)),
            );
            self.cr.tag_end(cairo::CAIRO_TAG_DEST);
        }
    }

    /// Make the parts of `links` on `line`, set at `x` and `top`, follow their address.
    pub(super) fn link_line(
        &self,
        line: &Line,
        x: f64,
        top: f64,
        links: &[(Range<usize>, String)],
    ) {
        let scale = f64::from(pango::SCALE);
        for (range, url) in links {
            let start = range.start.max(line.range.start);
            let end = range.end.min(line.range.end);
            if start >= end {
                continue;
            }
            let bounds = line
                .pango
                .x_ranges(saturating_i32(start), saturating_i32(end));
            for [from, to] in bounds.as_chunks::<2>().0 {
                let left = x + f64::from(*from) / scale;
                let width = f64::from(to - from) / scale;
                let Some(target) = link_attribute(url, &self.headings) else {
                    continue;
                };
                self.cr.tag_begin(
                    LINK_TAG,
                    &format!(
                        "rect=[{left:.2} {top:.2} {width:.2} {:.2}] {target}",
                        line.height
                    ),
                );
                self.cr.tag_end(LINK_TAG);
            }
        }
    }

    /// Paint the boxes of the `quote` levels of blockquote behind a part of a block from `top`
    /// to `bottom`, the `last` part of the block or not, and the bar of an alert in its colour.
    /// A box goes on from where it last ended on the page, so that it runs past the gaps
    /// between the blocks of its quote. It reaches past the text with rounded corners where
    /// its quote starts and ends, and where a page breaks it, the farther for each quote in it
    /// that starts or ends there too.
    pub(super) fn quote_boxes(&self, quote: Quote, top: f64, bottom: f64, last: bool) {
        let depth = quote.shown_depth();
        let mut boxes = self.quote_boxes.borrow_mut();
        boxes.truncate(depth);
        // A block that goes on on the next page ends every box on this one.
        let ending = if last { self.quote_ending } else { 0 };
        for level in 0..depth {
            let number = quote.numbers[level];
            let padding = QUOTE_PADDING * (depth - level) as f64;
            let (from, starts) = match boxes.get(level) {
                Some(open)
                    if open.number == number
                        && open.page == self.page
                        && !open.ended
                        && open.end <= top =>
                {
                    (open.end, false)
                }
                _ => (top - padding, true),
            };
            let ends = level >= ending;
            // Around the boxes in it that end here, with their padding.
            let end = bottom + QUOTE_PADDING * (depth - level.max(ending)) as f64;
            let part = QuoteBox {
                number,
                page: self.page,
                end,
                x: MARGIN + quote.indents[level],
                width: COLUMN_WIDTH - quote.indents[level] - level as f64 * QUOTE_RIGHT_PADDING,
                alert: quote.alerts[level],
                ended: ends,
                level,
            };
            self.quote_box_part(&part, from, starts);
            if let Some(open) = boxes.get_mut(level) {
                *open = part;
            } else {
                boxes.push(part);
            }
        }
    }

    /// End the boxes of the quotes the page breaks, below where they last ended on it.
    fn break_quote_boxes(&self) {
        let boxes = self.quote_boxes.borrow();
        let broken = boxes
            .iter()
            .take_while(|open| open.page == self.page && !open.ended)
            .count();
        for (level, open) in boxes.iter().take(broken).enumerate() {
            let end = QuoteBox {
                end: open.end + QUOTE_PADDING * (broken - level) as f64,
                ended: true,
                ..*open
            };
            self.quote_box_part(&end, open.end, false);
        }
    }

    /// Paint the part of the box `part` from `from` to its end, with rounded top corners if it
    /// `starts` there and rounded bottom corners if the box ends.
    /// A part that does not end the box reaches a point further, into the space the next part
    /// paints over, so that no seam shows between them.
    fn quote_box_part(&self, part: &QuoteBox, from: f64, starts: bool) {
        let to = if part.ended { part.end } else { part.end + 1.0 };
        // Solid, so that the parts of a box can overlap.
        let ((red, green, blue), alpha) = QUOTE_TINT;
        let mut color = (1.0, 1.0, 1.0);
        for _ in 0..=part.level {
            color = (
                color.0 + (red - color.0) * alpha,
                color.1 + (green - color.1) * alpha,
                color.2 + (blue - color.2) * alpha,
            );
        }
        self.set_color(color);
        let bounds = (part.x, from, part.width, to - from);
        corner_path(&self.cr, bounds, QUOTE_RADIUS, starts, part.ended);
        let _ = self.cr.fill();
        if let Some(kind) = part.alert {
            let _ = self.cr.save();
            corner_path(&self.cr, bounds, QUOTE_RADIUS, starts, part.ended);
            self.cr.clip();
            self.set_color(alert_color(kind));
            self.cr.rectangle(part.x, from, ALERT_BAR_WIDTH, to - from);
            let _ = self.cr.fill();
            let _ = self.cr.restore();
        }
    }

    pub(super) fn rounded_rectangle(&self, x: f64, y: f64, width: f64, height: f64) {
        rounded_path(&self.cr, x, y, width, height, CORNER_RADIUS);
    }

    pub(super) fn set(&mut self, blocks: &[Block]) -> Result<(), cairo::Error> {
        self.headings = blocks
            .iter()
            .filter_map(|block| match block {
                Block::Text { id, paragraph, .. } => Some(
                    id.iter()
                        .cloned()
                        .chain(paragraph.anchors.iter().map(|(_, name)| name.clone()))
                        .collect::<Vec<_>>(),
                ),
                _ => None,
            })
            .flatten()
            .collect();
        for (index, block) in blocks.iter().enumerate() {
            let quote = block_quote(block).unwrap_or_default();
            let previous = index.checked_sub(1).and_then(|index| blocks.get(index));
            // Room for the boxes of quotes, which reach above and below their text.
            let starting = quote.ending(previous.and_then(block_quote));
            self.y += QUOTE_PADDING * (quote.depth - starting) as f64;
            self.quote_ending = quote.ending(blocks.get(index + 1).and_then(block_quote));
            match block {
                Block::Text {
                    paragraph,
                    heading,
                    id,
                    indent,
                    marker,
                    quote,
                    gap,
                } => {
                    let heading = heading.map(|level| (level, id.as_deref()));
                    self.text(paragraph, heading, *indent, *marker, *quote, *gap)?;
                }
                Block::Code {
                    code,
                    runs,
                    indent,
                    quote,
                } => self.code(code, runs, *indent, *quote)?,
                Block::Table {
                    rows,
                    alignments,
                    indent,
                    quote,
                } => self.table(rows, alignments, *indent, *quote)?,
                Block::Image {
                    path,
                    alt,
                    width,
                    align,
                    indent,
                    quote,
                } => self.image(path, alt, (*width, *align), *indent, *quote)?,
                Block::Rule => self.rule()?,
            }
            self.y += QUOTE_PADDING * (quote.depth - self.quote_ending) as f64;
        }
        Ok(())
    }

    pub(super) fn text(
        &mut self,
        paragraph: &Paragraph,
        heading: Option<(usize, Option<&str>)>,
        indent: f64,
        marker: usize,
        quote: Quote,
        gap: f64,
    ) -> Result<(), cairo::Error> {
        let (heading, id) = heading.unzip();
        let scale = heading.map_or(1.0, |level| {
            HEADING_SCALES[level.clamp(1, HEADING_SCALES.len()) - 1]
        });
        let layout = self.layout(&self.options.text_font, BODY_SIZE * scale);
        layout.set_width(saturating_i32_points(COLUMN_WIDTH - indent - quote.right()));
        layout.set_wrap(pango::WrapMode::WordChar);
        layout.set_line_spacing(LINE_SPACING);
        layout.set_text(&paragraph.text);
        // A displayed formula alone in its paragraph is centred, as in the preview.
        if paragraph.text == "\u{FFFC}"
            && matches!(
                paragraph.objects.first(),
                Some((_, Object::Math { display: true, .. }))
            )
        {
            layout.set_alignment(pango::Alignment::Center);
        }
        match paragraph.align {
            Some(HtmlAlign::Center) => layout.set_alignment(pango::Alignment::Center),
            Some(HtmlAlign::Right) => layout.set_alignment(pango::Alignment::Right),
            None => {}
        }
        let attributes = self.attributes(paragraph, BODY_SIZE * scale);
        if heading.is_some() {
            let mut bold: pango::Attribute =
                pango::AttrInt::new_weight(pango::Weight::Bold).upcast();
            bold.set_start_index(0);
            bold.set_end_index(saturating_u32(paragraph.text.len()));
            attributes.insert(bold);
        }
        if quote.depth > 0 {
            // Dim and italic as in the preview; a link or a style inside keeps its own.
            let channel = |value: f64| (value * 65535.0).round() as u16;
            let (red, green, blue) = DIM_COLOR;
            let quoted: [pango::Attribute; 2] = [
                pango::AttrInt::new_style(pango::Style::Italic).upcast(),
                pango::AttrColor::new_foreground(channel(red), channel(green), channel(blue))
                    .upcast(),
            ];
            for mut attribute in quoted {
                attribute.set_start_index(0);
                attribute.set_end_index(saturating_u32(paragraph.text.len()));
                attributes.insert_before(attribute);
            }
        }
        layout.set_attributes(Some(&attributes));
        if marker > 0 {
            // Wrapped lines of an item line up with its text rather than its marker.
            let position = layout.index_to_pos(saturating_i32(marker));
            layout.set_indent(-position.x());
        }
        let lines = lines(&layout);

        if let Some(level) = heading {
            let before = [18.0, 14.0, 12.0, 10.0][level.clamp(1, 4) - 1];
            if !self.at_top() {
                self.y += before;
            }
            // A heading does not end a page: it keeps a few lines of what follows with it, as
            // many as the first part of a code block is at least.
            let height = lines.iter().map(|line| line.height).sum::<f64>();
            self.reserve(height + 4.0 * BODY_SIZE * f64::from(LINE_SPACING))?;
            self.add_outline(level, &paragraph.text)?;
            if let Some(id) = id.flatten() {
                self.cr.tag_begin(
                    cairo::CAIRO_TAG_DEST,
                    &format!("name='{}' x={MARGIN:.2} y={:.2}", tag_string(id), self.y),
                );
                self.cr.tag_end(cairo::CAIRO_TAG_DEST);
            }
        }

        self.set_lines(
            &lines,
            MARGIN + indent,
            0.0,
            paragraph,
            BODY_SIZE * scale,
            &|setter, top, bottom, last| setter.quote_boxes(quote, top, bottom, last),
        )?;
        self.y += gap;
        Ok(())
    }

    fn add_outline(&mut self, level: usize, title: &str) -> Result<(), cairo::Error> {
        while self.outline.last().is_some_and(|(open, _)| *open >= level) {
            self.outline.pop();
        }
        let parent = self
            .outline
            .last()
            .map_or(cairo::PDF_OUTLINE_ROOT, |(_, id)| *id);
        let id = self.surface.add_outline(
            parent,
            title.trim(),
            &format!("page={} pos=[{:.2} {:.2}]", self.page, MARGIN, self.y),
            cairo::PdfOutline::OPEN,
        )?;
        self.outline.push((level, id));
        Ok(())
    }

    fn code(
        &mut self,
        code: &str,
        runs: &[CodeRun],
        indent: f64,
        quote: Quote,
    ) -> Result<(), cairo::Error> {
        let width = COLUMN_WIDTH - indent - quote.right();
        let layout = self.layout(&self.options.monospace_font, CODE_SIZE);
        layout.set_width(saturating_i32_points(width - 2.0 * CODE_PADDING));
        // Code cannot scroll on paper, so a long line wraps wherever it has to.
        layout.set_wrap(pango::WrapMode::Char);
        // The rest of a wrapped line is indented, so it does not read as a line of its own.
        layout.set_indent(-saturating_i32_points(2.0 * CODE_SIZE * 0.6));
        layout.set_line_spacing(CODE_LINE_SPACING);
        layout.set_text(code);
        let attributes = no_hyphens();
        let channel = |value: u8| u16::from(value) * 257;
        for run in runs {
            let mut run_attributes: Vec<pango::Attribute> = Vec::new();
            if let Some((red, green, blue)) = run.style.color {
                run_attributes.push(
                    pango::AttrColor::new_foreground(channel(red), channel(green), channel(blue))
                        .upcast(),
                );
            }
            if run.style.bold {
                run_attributes.push(pango::AttrInt::new_weight(pango::Weight::Bold).upcast());
            }
            if run.style.italic {
                run_attributes.push(pango::AttrInt::new_style(pango::Style::Italic).upcast());
            }
            for mut attribute in run_attributes {
                attribute.set_start_index(saturating_u32(run.range.start));
                attribute.set_end_index(saturating_u32(run.range.end));
                attributes.insert(attribute);
            }
        }
        layout.set_attributes(Some(&attributes));
        let lines = lines(&layout);

        let x = MARGIN + indent;
        self.set_lines(
            &lines,
            x + CODE_PADDING,
            CODE_PADDING,
            &Paragraph::default(),
            CODE_SIZE,
            // Framed like a table, as the preview frames code blocks.
            &|setter, top, bottom, last| {
                setter.quote_boxes(quote, top, bottom, last);
                setter.set_color(LINE_COLOR);
                setter.cr.set_line_width(0.6);
                setter.rounded_rectangle(x, top, width, bottom - top);
                let _ = setter.cr.stroke();
            },
        )?;
        self.y += PARAGRAPH_GAP + 2.0;
        Ok(())
    }

    fn rule(&mut self) -> Result<(), cairo::Error> {
        self.reserve(12.0)?;
        self.y += 6.0;
        self.set_color(LINE_COLOR);
        self.cr.set_line_width(0.8);
        self.cr.move_to(MARGIN, self.y);
        self.cr.line_to(MARGIN + COLUMN_WIDTH, self.y);
        self.cr.stroke()?;
        self.y += 6.0 + PARAGRAPH_GAP;
        Ok(())
    }
}
