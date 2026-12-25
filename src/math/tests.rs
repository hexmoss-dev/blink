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
