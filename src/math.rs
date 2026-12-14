//! Math written in LaTeX, typeset with `KaTeX` metrics into vector outlines for
//! the live preview (`RichDrawContext`), PDF export (`cairo`), and HTML export (SVG).

use std::{borrow::Cow, cell::RefCell, collections::HashMap, fmt::Write, rc::Rc};

use ab_glyph::{Font, FontRef, OutlineCurve};
use meridian_toolkit::{
    RichDrawContext,
    canvas::{Cap, FillRule, Join, PathElement, Point, Rect, Stroke},
};
use pangocairo::{cairo, pango};
use ratex_font::FontId;
use ratex_types::{Color, DisplayItem, MathStyle, PathCommand};

/// How much larger math is set than the text around it, matching `KaTeX`.
const MATH_SCALE: f64 = 1.21;

/// A piece of a path, in ems of the text around it, with y growing downwards from the
/// baseline.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Segment {
    Move(f64, f64),
    Line(f64, f64),
    Quad(f64, f64, f64, f64),
    Cubic(f64, f64, f64, f64, f64, f64),
    Close,
}

/// A filled or stroked path, in the color the formula gives it, or else in the color of
/// the text.
#[derive(Debug)]
struct Shape {
    path: Vec<Segment>,
    /// The width of the line of a stroked path, in ems.
    stroke: Option<f64>,
    color: Option<(f64, f64, f64)>,
}

/// A typeset formula: how wide it is and how far it reaches above and below the baseline, in
/// ems, and its shapes.
#[derive(Debug)]
pub struct Formula {
    pub width: f64,
    pub ascent: f64,
    pub descent: f64,
    shapes: Vec<Shape>,
}

#[derive(Default)]
struct TypesetCache {
    inline: HashMap<String, Option<Rc<Formula>>>,
    display: HashMap<String, Option<Rc<Formula>>>,
}

/// `latex` typeset in display style, as a block of its own, or in text style, in a line.
/// `None` if it does not parse, or holds a character no font has, so that it is shown as its
/// source instead. Formulas are kept once typeset.
pub fn typeset(latex: &str, display: bool) -> Option<Rc<Formula>> {
    thread_local! {
        static TYPESET: RefCell<TypesetCache> = RefCell::new(TypesetCache::default());
    }
    TYPESET.with_borrow_mut(|cache| {
        let map = if display {
            &mut cache.display
        } else {
            &mut cache.inline
        };
        if let Some(hit) = map.get(latex) {
            return hit.clone();
        }
        if map.len() > 1000 {
            map.clear();
        }
        // The layout of formulas it was not tested on can panic; fall back to source.
        let computed = std::panic::catch_unwind(|| layout(latex, display))
            .ok()
            .flatten()
            .map(Rc::new);
        map.insert(latex.to_owned(), computed.clone());
        computed
    })
}

fn parse_math(latex: &str) -> Option<Vec<ratex_parser::ParseNode>> {
    let kerned = kern_missing_characters(latex);
    ratex_parser::parse(&kerned)
        .or_else(|_| match &kerned {
            Cow::Borrowed(_) => Err(()),
            Cow::Owned(_) => ratex_parser::parse(latex).map_err(|_| ()),
        })
        .ok()
}

fn layout(latex: &str, display: bool) -> Option<Formula> {
    let nodes = parse_math(latex)?;
    let options = ratex_layout::LayoutOptions {
        style: if display {
            MathStyle::Display
        } else {
            MathStyle::Text
        },
        ..Default::default()
    };
    let list = ratex_layout::to_display_list(&ratex_layout::layout(&nodes, &options));
    let top = list.height;
    let mut shapes = Vec::new();
    let (mut above, mut below) = (list.height, list.depth);
    for item in &list.items {
        let shape = match item {
            DisplayItem::GlyphPath {
                x,
                y,
                scale,
                font,
                char_code,
                color,
            } => Shape {
                path: if let Some(path) = glyph(*x, y - top, *scale, font, *char_code) {
                    path
                } else {
                    let path = system_glyph(*x, y - top, *scale, font, *char_code)?;
                    for segment in &path {
                        let (Segment::Move(_, py)
                        | Segment::Line(_, py)
                        | Segment::Quad(_, _, _, py)
                        | Segment::Cubic(_, _, _, _, _, py)) = *segment
                        else {
                            continue;
                        };
                        above = above.max(-py);
                        below = below.max(py);
                    }
                    path
                },
                stroke: None,
                color: own_color(color),
            },
            DisplayItem::Line {
                x,
                y,
                width,
                thickness,
                color,
                ..
            } => Shape {
                path: rectangle(*x, y - top - thickness / 2.0, *width, *thickness),
                stroke: None,
                color: own_color(color),
            },
            DisplayItem::Rect {
                x,
                y,
                width,
                height,
                color,
            } => Shape {
                path: rectangle(*x, y - top, *width, *height),
                stroke: None,
                color: own_color(color),
            },
            DisplayItem::Path {
                x,
                y,
                commands,
                fill,
                color,
            } => Shape {
                path: commands
                    .iter()
                    .map(|command| path_segment(*command, *x, y - top))
                    .collect(),
                stroke: (!fill).then_some(0.04),
                color: own_color(color),
            },
        };
        shapes.push(shape);
    }
    for shape in &mut shapes {
        for segment in &mut shape.path {
            *segment = scaled(*segment);
        }
        shape.stroke = shape.stroke.map(|width| width * MATH_SCALE);
    }
    Some(Formula {
        width: list.width * MATH_SCALE,
        ascent: above * MATH_SCALE,
        descent: below * MATH_SCALE,
        shapes,
    })
}

fn scaled(segment: Segment) -> Segment {
    let s = MATH_SCALE;
    match segment {
        Segment::Move(x, y) => Segment::Move(x * s, y * s),
        Segment::Line(x, y) => Segment::Line(x * s, y * s),
        Segment::Quad(cx, cy, x, y) => Segment::Quad(cx * s, cy * s, x * s, y * s),
        Segment::Cubic(ax, ay, bx, by, x, y) => {
            Segment::Cubic(ax * s, ay * s, bx * s, by * s, x * s, y * s)
        }
        Segment::Close => Segment::Close,
    }
}

fn own_color(color: &Color) -> Option<(f64, f64, f64)> {
    (*color != Color::BLACK).then(|| (f64::from(color.r), f64::from(color.g), f64::from(color.b)))
}

fn rectangle(x: f64, y: f64, width: f64, height: f64) -> Vec<Segment> {
    vec![
        Segment::Move(x, y),
        Segment::Line(x + width, y),
        Segment::Line(x + width, y + height),
        Segment::Line(x, y + height),
        Segment::Close,
    ]
}

fn path_segment(command: PathCommand, x: f64, y: f64) -> Segment {
    match command {
        PathCommand::MoveTo { x: px, y: py } => Segment::Move(x + px, y + py),
        PathCommand::LineTo { x: px, y: py } => Segment::Line(x + px, y + py),
        PathCommand::QuadTo {
            x1,
            y1,
            x: px,
            y: py,
        } => Segment::Quad(x + x1, y + y1, x + px, y + py),
        PathCommand::CubicTo {
            x1,
            y1,
            x2,
            y2,
            x: px,
            y: py,
        } => Segment::Cubic(x + x1, y + y1, x + x2, y + y2, x + px, y + py),
        PathCommand::Close => Segment::Close,
    }
}

fn katex_face(id: FontId) -> Option<FontRef<'static>> {
    thread_local! {
        static FACES: RefCell<HashMap<&'static str, Option<FontRef<'static>>>> =
            RefCell::new(HashMap::new());
    }
    let key = id.as_str();
    FACES.with_borrow_mut(|faces| {
        if let Some(face) = faces.get(key) {
            return face.clone();
        }
        let face = match ratex_katex_fonts::ttf_bytes(&format!("KaTeX_{key}.ttf")) {
            Some(Cow::Borrowed(bytes)) => FontRef::try_from_slice(bytes).ok(),
            _ => None,
        };
        faces.insert(key, face.clone());
        face
    })
}

fn glyph(x: f64, y: f64, scale: f64, font: &str, char_code: u32) -> Option<Vec<Segment>> {
    let id = FontId::parse(font)?;
    let face = katex_face(id)?;
    let glyph_id = face.glyph_id(ratex_font::katex_ttf_glyph_char(id, char_code));
    if glyph_id.0 == 0 {
        return None;
    }
    let units = f64::from(face.units_per_em()?);
    let point = |p: ab_glyph::Point| {
        (
            x + f64::from(p.x) * scale / units,
            y - f64::from(p.y) * scale / units,
        )
    };
    let mut path = Vec::new();
    let mut last: Option<(f64, f64)> = None;
    let Some(outline) = face.outline(glyph_id) else {
        return Some(path);
    };
    for curve in &outline.curves {
        let (start, end) = match curve {
            OutlineCurve::Line(from, to)
            | OutlineCurve::Quad(from, _, to)
            | OutlineCurve::Cubic(from, _, _, to) => (point(*from), point(*to)),
        };
        if last.is_none_or(|last| distance(last, start) > 1e-9) {
            if last.is_some() {
                path.push(Segment::Close);
            }
            path.push(Segment::Move(start.0, start.1));
        }
        path.push(match curve {
            OutlineCurve::Line(..) => Segment::Line(end.0, end.1),
            OutlineCurve::Quad(_, control, _) => {
                let control = point(*control);
                Segment::Quad(control.0, control.1, end.0, end.1)
            }
            OutlineCurve::Cubic(_, first, second, _) => {
                let (first, second) = (point(*first), point(*second));
                Segment::Cubic(first.0, first.1, second.0, second.1, end.0, end.1)
            }
        });
        last = Some(end);
    }
    if last.is_some() {
        path.push(Segment::Close);
    }
    Some(path)
}

const SYSTEM_GLYPH_SIZE: f64 = 1000.0;

fn measure_missing_char_kern(character: char) -> Option<f64> {
    let options = ratex_layout::LayoutOptions::default();
    let text = format!("\\text{{{character}}}");
    let nodes = ratex_parser::parse(character.encode_utf8(&mut [0; 4]))
        .or_else(|_| ratex_parser::parse(&text))
        .ok()?;
    let alone = ratex_layout::layout(&nodes, &options);
    let drawn = ratex_layout::to_display_list(&alone)
        .items
        .iter()
        .all(|item| match item {
            DisplayItem::GlyphPath {
                font, char_code, ..
            } => glyph(0.0, 0.0, 1.0, font, *char_code).is_some(),
            _ => true,
        });
    if drawn {
        return None;
    }
    let (layout, _) = system_layout(character, "Serif", false, false)?;
    let natural =
        f64::from(layout.extents().1.width()) / f64::from(pango::SCALE) / SYSTEM_GLYPH_SIZE;
    let nodes = ratex_parser::parse(&text).ok()?;
    let guessed = ratex_layout::layout(&nodes, &options).width;
    Some(natural - guessed).filter(|kern| kern.abs() > 0.005)
}

fn kern_missing_characters(latex: &str) -> Cow<'_, str> {
    if latex.is_ascii() {
        return Cow::Borrowed(latex);
    }
    thread_local! {
        static KERNS: RefCell<HashMap<char, Option<f64>>> = RefCell::new(HashMap::new());
    }
    let mut kerned = String::with_capacity(latex.len());
    let mut changed = false;
    for character in latex.chars() {
        kerned.push(character);
        if !character.is_ascii() {
            let kern = KERNS.with_borrow_mut(|kerns| {
                *kerns
                    .entry(character)
                    .or_insert_with(|| measure_missing_char_kern(character))
            });
            if let Some(kern) = kern {
                changed = true;
                let _ = write!(kerned, "\\kern{{{kern:.3}em}}");
            }
        }
    }
    if changed {
        Cow::Owned(kerned)
    } else {
        Cow::Borrowed(latex)
    }
}

struct ScratchLayout {
    _surface: cairo::ImageSurface,
    cr: cairo::Context,
    layout: pango::Layout,
}

fn system_layout(
    character: char,
    family: &str,
    bold: bool,
    italic: bool,
) -> Option<(pango::Layout, cairo::Context)> {
    thread_local! {
        static SCRATCH: RefCell<Option<ScratchLayout>> = const { RefCell::new(None) };
    }
    SCRATCH.with_borrow_mut(|slot| {
        if slot.is_none() {
            let surface = cairo::ImageSurface::create(cairo::Format::A8, 1, 1).ok()?;
            let cr = cairo::Context::new(&surface).ok()?;
            let layout = pangocairo::functions::create_layout(&cr);
            *slot = Some(ScratchLayout {
                _surface: surface,
                cr,
                layout,
            });
        }
        let scratch = slot.as_ref()?;
        scratch.cr.new_path();
        let mut description = pango::FontDescription::new();
        description.set_family(family);
        description.set_absolute_size(SYSTEM_GLYPH_SIZE * f64::from(pango::SCALE));
        if bold {
            description.set_weight(pango::Weight::Bold);
        }
        if italic {
            description.set_style(pango::Style::Italic);
        }
        scratch.layout.set_font_description(Some(&description));
        scratch.layout.set_text(character.encode_utf8(&mut [0; 4]));
        (scratch.layout.unknown_glyphs_count() == 0)
            .then(|| (scratch.layout.clone(), scratch.cr.clone()))
    })
}

fn system_glyph(x: f64, y: f64, scale: f64, font: &str, char_code: u32) -> Option<Vec<Segment>> {
    let character = char::from_u32(char_code)?;
    let id = FontId::parse(font)?;
    let name = id.as_str();
    let family = if name.starts_with("SansSerif") {
        "Sans"
    } else if name.starts_with("Typewriter") {
        "Monospace"
    } else {
        "Serif"
    };
    let (layout, cr) = system_layout(
        character,
        family,
        name.contains("Bold"),
        name.contains("Italic"),
    )?;
    let baseline = f64::from(layout.baseline()) / f64::from(pango::SCALE);
    pangocairo::functions::layout_path(&cr, &layout);
    let factor = scale / SYSTEM_GLYPH_SIZE;
    let at = |(px, py): (f64, f64)| (x + px * factor, y + (py - baseline) * factor);
    let path = cr.copy_path().ok()?;
    Some(
        path.iter()
            .map(|segment| match segment {
                cairo::PathSegment::MoveTo(point) => {
                    let (px, py) = at(point);
                    Segment::Move(px, py)
                }
                cairo::PathSegment::LineTo(point) => {
                    let (px, py) = at(point);
                    Segment::Line(px, py)
                }
                cairo::PathSegment::CurveTo(first, second, end) => {
                    let ((ax, ay), (bx, by), (px, py)) = (at(first), at(second), at(end));
                    Segment::Cubic(ax, ay, bx, by, px, py)
                }
                cairo::PathSegment::ClosePath => Segment::Close,
            })
            .collect(),
    )
}

fn distance(a: (f64, f64), b: (f64, f64)) -> f64 {
    (a.0 - b.0).hypot(a.1 - b.1)
}

impl Formula {
    /// Paints the formula directly onto a `RichText` inline box draw context,
    /// anchored at `rect.x` and `draw.baseline()` scaled by `font_size`.
    pub fn paint_rich(&self, draw: &mut RichDrawContext<'_>, rect: Rect, font_size: f32) {
        let origin_x = rect.x;
        let baseline_y = draw.baseline();
        let default_color = draw.foreground();
        let pt = |px: f64, py: f64| Point {
            x: origin_x + px as f32 * font_size,
            y: baseline_y + py as f32 * font_size,
        };

        for shape in &self.shapes {
            if shape.path.is_empty() {
                continue;
            }
            let elements: Vec<PathElement> = shape
                .path
                .iter()
                .map(|segment| match *segment {
                    Segment::Move(px, py) => PathElement::Move(pt(px, py)),
                    Segment::Line(px, py) => PathElement::Line(pt(px, py)),
                    Segment::Quad(cx, cy, px, py) => PathElement::Quadratic(pt(cx, cy), pt(px, py)),
                    Segment::Cubic(ax, ay, bx, by, px, py) => {
                        PathElement::Cubic(pt(ax, ay), pt(bx, by), pt(px, py))
                    }
                    Segment::Close => PathElement::Close,
                })
                .collect();
            let color = shape.color.map_or(default_color, |(r, g, b)| {
                [r as f32, g as f32, b as f32, default_color[3]]
            });
            match shape.stroke {
                Some(width) => {
                    draw.stroke_path(
                        elements,
                        Stroke {
                            width: (width as f32 * font_size).max(0.5),
                            cap: Cap::Butt,
                            join: Join::Miter,
                            miter_limit: 4.0,
                            dashes: Vec::new(),
                            dash_offset: 0.0,
                            color,
                        },
                    );
                }
                None => {
                    draw.fill_path(elements, FillRule::NonZero, color);
                }
            }
        }
    }

    /// Draw the formula on `cr` with the left end of its baseline at `(x, y)`, in text of
    /// `size` units and of `color`.
    pub fn draw(&self, cr: &cairo::Context, x: f64, y: f64, size: f64, color: (f64, f64, f64)) {
        for shape in &self.shapes {
            let current = cr.current_point().ok();
            cr.new_path();
            let at = |px: f64, py: f64| (x + px * size, y + py * size);
            let mut pen = (0.0, 0.0);
            for segment in &shape.path {
                match *segment {
                    Segment::Move(px, py) => {
                        pen = at(px, py);
                        cr.move_to(pen.0, pen.1);
                    }
                    Segment::Line(px, py) => {
                        pen = at(px, py);
                        cr.line_to(pen.0, pen.1);
                    }
                    Segment::Quad(cx, cy, px, py) => {
                        let control = at(cx, cy);
                        let end = at(px, py);
                        cr.curve_to(
                            pen.0 + 2.0 / 3.0 * (control.0 - pen.0),
                            pen.1 + 2.0 / 3.0 * (control.1 - pen.1),
                            end.0 + 2.0 / 3.0 * (control.0 - end.0),
                            end.1 + 2.0 / 3.0 * (control.1 - end.1),
                            end.0,
                            end.1,
                        );
                        pen = end;
                    }
                    Segment::Cubic(ax, ay, bx, by, px, py) => {
                        let (a, b) = (at(ax, ay), at(bx, by));
                        pen = at(px, py);
                        cr.curve_to(a.0, a.1, b.0, b.1, pen.0, pen.1);
                    }
                    Segment::Close => cr.close_path(),
                }
            }
            let (red, green, blue) = shape.color.unwrap_or(color);
            cr.set_source_rgb(red, green, blue);
            let _ = if let Some(width) = shape.stroke {
                cr.set_line_width(width * size);
                cr.stroke()
            } else {
                cr.set_fill_rule(cairo::FillRule::Winding);
                cr.fill()
            };
            if let Some((px, py)) = current {
                cr.move_to(px, py);
            }
        }
    }

    /// The formula as an inline SVG element in ems, drawn in the color of the text around it,
    /// and read out as its source, `latex`.
    pub fn svg(&self, latex: &str) -> String {
        let height = self.ascent + self.descent;
        let mut svg = format!(
            "<svg xmlns=\"http://www.w3.org/2000/svg\" class=\"math\" role=\"img\" \
             aria-label=\"{}\" viewBox=\"0 {} {} {}\" style=\"width: {}em; height: {}em; \
             vertical-align: {}em\">",
            escape_attribute(latex),
            number(-self.ascent),
            number(self.width),
            number(height),
            number(self.width),
            number(height),
            number(-self.descent),
        );
        for shape in &self.shapes {
            let mut path_data = String::new();
            for segment in &shape.path {
                let _ = match *segment {
                    Segment::Move(x, y) => write!(path_data, "M{} {}", number(x), number(y)),
                    Segment::Line(x, y) => write!(path_data, "L{} {}", number(x), number(y)),
                    Segment::Quad(cx, cy, x, y) => write!(
                        path_data,
                        "Q{} {} {} {}",
                        number(cx),
                        number(cy),
                        number(x),
                        number(y)
                    ),
                    Segment::Cubic(ax, ay, bx, by, x, y) => write!(
                        path_data,
                        "C{} {} {} {} {} {}",
                        number(ax),
                        number(ay),
                        number(bx),
                        number(by),
                        number(x),
                        number(y)
                    ),
                    Segment::Close => write!(path_data, "Z"),
                };
            }
            let paint = shape.color.map_or_else(
                || String::from("currentColor"),
                |(red, green, blue)| {
                    let channel = |value: f64| (value.clamp(0.0, 1.0) * 255.0).round() as u8;
                    format!(
                        "rgb({}, {}, {})",
                        channel(red),
                        channel(green),
                        channel(blue)
                    )
                },
            );
            let _ = match shape.stroke {
                Some(width) => write!(
                    svg,
                    "<path d=\"{path_data}\" fill=\"none\" stroke=\"{paint}\" stroke-width=\"{}\"/>",
                    number(width)
                ),
                None => write!(svg, "<path d=\"{path_data}\" fill=\"{paint}\"/>"),
            };
        }
        svg.push_str("</svg>");
        svg
    }
}

fn number(value: f64) -> String {
    let text = format!("{value:.4}");
    let text = text.trim_end_matches('0').trim_end_matches('.');
    if text == "-0" || text.is_empty() {
        String::from("0")
    } else {
        text.to_owned()
    }
}

fn escape_attribute(text: &str) -> String {
    text.replace('&', "&amp;")
        .replace('"', "&quot;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
}

#[cfg(test)]
mod tests {
    use super::{
        MATH_SCALE, SYSTEM_GLYPH_SIZE, kern_missing_characters, number, system_layout, typeset,
    };
    use pangocairo::pango;

    #[test]
    fn formulas_are_typeset_or_left_as_their_source() {
        let fraction = typeset(r"\frac{a}{b}", true).expect("a fraction");
        assert!(fraction.width > 0.0 && fraction.ascent > 0.5 && fraction.descent > 0.3);
        let inline = typeset(r"\frac{a}{b}", false).expect("a fraction");
        assert!(inline.ascent < fraction.ascent);
        assert!(typeset(r"\frac{a}{", false).is_none());
        assert!(typeset(r"\notacommand", false).is_none());
        let cyrillic = typeset(r"\text{П}", true).expect("Cyrillic text");
        let (layout, _) = system_layout('П', "Serif", false, false).expect("a Cyrillic font");
        let natural =
            f64::from(layout.extents().1.width()) / f64::from(pango::SCALE) / SYSTEM_GLYPH_SIZE;
        assert!((cyrillic.width - natural * MATH_SCALE).abs() < 0.01);
        assert!(cyrillic.shapes.iter().all(|shape| !shape.path.is_empty()));
        let small = typeset(r"\text{x}", true).expect("Latin text");
        assert!(cyrillic.ascent > small.ascent);
        assert_eq!(kern_missing_characters("x ∈ ℕ, é"), "x ∈ ℕ, é");
        assert!(kern_missing_characters("П").starts_with("П\\kern{"));
    }

    #[test]
    fn svg_draws_in_the_color_of_the_text_and_reads_as_the_source() {
        let svg = typeset("x^2", false).expect("a formula").svg("x^2 < \"y\"");
        assert!(svg.starts_with("<svg xmlns=\"http://www.w3.org/2000/svg\" class=\"math\""));
        assert!(svg.contains("aria-label=\"x^2 &lt; &quot;y&quot;\""));
        assert!(svg.contains("fill=\"currentColor\""));
        assert_eq!(number(-0.00001), "0");
        assert_eq!(number(1.5), "1.5");
    }
}
