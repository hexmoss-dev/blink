use std::path::PathBuf;

use meridian_toolkit::RichSegment;

use super::{render::*, *};
use crate::markdown;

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
