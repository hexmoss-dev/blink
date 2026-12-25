use std::collections::HashSet;

use super::{elements::*, reader::Reader, typesetter::Typesetter, *};

fn options() -> Options {
    Options {
        title: String::from("doc"),
        base_dir: None,
        text_font: String::from("Sans"),
        monospace_font: String::from("Monospace"),
        width: 900,
        light: Vec::new(),
        dark: Vec::new(),
    }
}

fn blocks(text: &str) -> Vec<Block> {
    Reader::new(&options()).read(text)
}

#[test]
fn list_items_hang_after_their_markers() {
    let blocks = blocks("- one\n- two\n  1. nested");
    let texts: Vec<(&str, f64, usize)> = blocks
        .iter()
        .filter_map(|block| match block {
            Block::Text {
                paragraph,
                indent,
                marker,
                ..
            } => Some((paragraph.text.as_str(), *indent, *marker)),
            _ => None,
        })
        .collect();
    assert_eq!(
        texts,
        [
            ("• one", 0.0, "• ".len()),
            ("• two", 0.0, "• ".len()),
            ("1. nested", LIST_INDENT, "1. ".len()),
        ]
    );
}

#[test]
fn links_are_kept_only_for_web_and_mail() {
    let blocks = blocks("[web](https://example.com) [bad](javascript:x) [mail](mailto:a@b)");
    let Some(Block::Text { paragraph, .. }) = blocks.first() else {
        panic!("a paragraph");
    };
    let links: Vec<(&str, &str)> = paragraph
        .links
        .iter()
        .map(|(range, url)| (&paragraph.text[range.clone()], url.as_str()))
        .collect();
    assert_eq!(
        links,
        [("web", "https://example.com"), ("mail", "mailto:a@b")]
    );
}

#[test]
fn images_outside_the_document_folder_leave_their_text() {
    let blocks = blocks("![a picture](/etc/hostname)");
    let Some(Block::Text { paragraph, .. }) = blocks.first() else {
        panic!("a paragraph");
    };
    assert_eq!(paragraph.text, "a picture");
}

#[test]
fn alerts_are_set_off_the_main_thread() {
    // Tests run on threads of their own, as the export sets a PDF on one.
    let (pdf, _) = typeset("> [!WARNING]\n> Careful\n", &options()).expect("a PDF");
    assert!(pdf.starts_with(b"%PDF-"));
}

#[test]
fn raw_html_sets_no_empty_lines() {
    let texts: Vec<String> = blocks(
        "<div>\n  <b>Bold</b><br>\n  next\n</div>\n\n<details>\n<summary>More</summary>\n\nInside\n\n</details>\n",
    )
    .into_iter()
    .filter_map(|block| match block {
        Block::Text { paragraph, .. } => Some(paragraph.text),
        _ => None,
    })
    .collect();
    assert_eq!(texts, ["Bold\nnext", "More", "Inside"]);
}

#[test]
fn blocks_of_raw_html_are_paragraphs_aligned_as_they_say() {
    let texts: Vec<(String, Option<HtmlAlign>)> =
        blocks("<p align=\"center\">One</p><p>Two</p>\n\n<div align=\"right\">\nThree\n")
            .into_iter()
            .filter_map(|block| match block {
                Block::Text { paragraph, .. } => Some((paragraph.text, paragraph.align)),
                _ => None,
            })
            .collect();
    assert_eq!(
        texts,
        [
            (String::from("One"), Some(HtmlAlign::Center)),
            (String::from("Two"), None),
            (String::from("Three"), Some(HtmlAlign::Right)),
        ]
    );
    // A `<div>` aligns the Markdown blocks up to its end, and a quote it is opened in.
    let aligns: Vec<Option<HtmlAlign>> = blocks(
        "<div align=\"center\">\n\n# Title\n\nText\n\n</div>\n\nAfter\n\n> <div align=\"right\">\n>\n> In\n\nOut\n",
    )
    .into_iter()
    .filter_map(|block| match block {
        Block::Text { paragraph, .. } => Some(paragraph.align),
        _ => None,
    })
    .collect();
    assert_eq!(
        aligns,
        [
            Some(HtmlAlign::Center),
            Some(HtmlAlign::Center),
            None,
            Some(HtmlAlign::Right),
            None
        ]
    );
}

#[test]
fn task_boxes_take_the_place_of_bullets() {
    let texts: Vec<String> = blocks("- [x] done\n- [ ] to do\n\n1. [ ] first\n")
        .into_iter()
        .filter_map(|block| match block {
            Block::Text { paragraph, .. } => Some(paragraph.text),
            _ => None,
        })
        .collect();
    assert_eq!(
        texts,
        ["\u{FFFC} done", "\u{FFFC} to do", "1. \u{FFFC} first"]
    );
}

#[test]
fn links_to_headings_that_exist_are_kept() {
    let headings = HashSet::from([String::from("top")]);
    assert_eq!(
        link_attribute("#top", &headings).as_deref(),
        Some("dest='top'")
    );
    assert_eq!(link_attribute("#missing", &headings), None);
    assert_eq!(
        link_attribute("https://a.example/it's", &headings).as_deref(),
        Some("uri='https://a.example/it\\'s'")
    );
    let (pdf, _) = typeset("# Top\n\n[up](#top)\n", &options()).expect("a PDF");
    assert!(pdf.starts_with(b"%PDF-"));
}

#[test]
fn columns_fill_the_width_or_share_it() {
    assert_eq!(
        column_widths(&[5.0, 5.0], &[10.0, 30.0], 80.0),
        [20.0, 60.0]
    );
    // A column that wants little keeps its longest word whole while a long one wraps.
    let widths = column_widths(&[20.0, 60.0, 40.0], &[20.0, 300.0, 100.0], 200.0);
    assert!((widths[0] - 20.0).abs() < 1e-9);
    assert!(widths[1] > 60.0 && widths[2] > 40.0);
    assert!((widths.iter().sum::<f64>() - 200.0).abs() < 1e-9);
    assert_eq!(
        column_widths(&[100.0, 300.0], &[200.0, 400.0], 200.0),
        [50.0, 150.0]
    );
}

#[test]
fn quotes_end_where_the_next_block_leaves_them() {
    let mut outer = Quote::default();
    outer.enter(1, None, 0.0);
    let mut inner = outer;
    inner.enter(2, None, QUOTE_INDENT);
    let mut other = Quote::default();
    other.enter(3, None, 0.0);
    assert_eq!(inner.ending(Some(inner)), 2);
    assert_eq!(inner.ending(Some(outer)), 1);
    assert_eq!(inner.ending(Some(other)), 0);
    assert_eq!(outer.ending(None), 0);
    assert_eq!(Quote::default().ending(None), 0);
    assert!((inner.right() - 2.0 * QUOTE_RIGHT_PADDING).abs() < f64::EPSILON);
}

#[test]
fn ideographs_are_words_of_their_own() {
    let options = options();
    let setter = Typesetter::new(&options).expect("a typesetter");
    let layout = setter.layout("Sans", BODY_SIZE);
    layout.set_text("日本語のテキスト");
    let sentence = f64::from(layout.extents().1.width()) / f64::from(pango::SCALE);
    assert!(longest_word(&layout) < sentence / 4.0);
    layout.set_text("a longword b");
    let widest = longest_word(&layout);
    layout.set_text("longword");
    let word = f64::from(layout.extents().1.width()) / f64::from(pango::SCALE);
    assert!((widest - word).abs() < 1.0);
}

#[test]
fn renders_a_pdf_of_several_pages() {
    use std::fmt::Write as _;
    let mut text = String::from("# Title\n\n| a | b |\n|---|---|\n| 1 | 2 |\n\n```\ncode\n```\n\n");
    for index in 0..200 {
        let _ = write!(
            text,
            "Paragraph {index} with [a link](https://example.com).\n\n"
        );
    }
    let (pdf, pages) = typeset(&text, &options()).expect("a PDF");
    assert!(pdf.starts_with(b"%PDF-"));
    assert!(pages > 1, "{pages} pages");
}

#[test]
fn deeply_nested_blockquotes_beyond_eight_levels_do_not_panic() {
    let md = "> > > > > > > > > > ten levels deep\n";
    let (pdf, pages) = typeset(md, &options()).expect("a PDF");
    assert!(pdf.starts_with(b"%PDF-"));
    assert!(pages >= 1);
}

#[test]
fn nested_strong_inside_definition_title_keeps_bold() {
    let opts = options();
    let blocks = Reader::new(&opts).read("Term **bold** tail\n: Definition\n");
    let Block::Text { paragraph, .. } = &blocks[0] else {
        panic!("expected definition title text block");
    };
    let tail_start = paragraph.text.find(" tail").expect("tail text");
    let tail_bold = paragraph
        .styles
        .iter()
        .any(|(range, style)| range.contains(&tail_start) && style.bold);
    assert!(
        tail_bold,
        "closing nested **bold** inside a bold definition title must keep trailing text bold"
    );
}

#[test]
fn table_with_tall_body_row_terminates_without_infinite_loop() {
    let tall_cell = "word ".repeat(2500);
    let md = format!("| Header |\n|---|\n| {tall_cell} |\n| Second row |\n");
    let (pdf, pages) = typeset(&md, &options()).expect("a PDF");
    assert!(pdf.starts_with(b"%PDF-"));
    assert!(pages <= 5, "expected bounded page count, got {pages}");
}

#[test]
fn pdf_embeds_local_svg_image_instead_of_dropping_to_alt_text() {
    use std::os::unix::fs::PermissionsExt;
    use std::time::{SystemTime, UNIX_EPOCH};

    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .expect("time")
        .as_nanos();
    let dir = std::env::temp_dir().join(format!("blink-pdf-svg-{}-{nanos}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("temp dir");
    std::fs::write(
        dir.join("diagram.svg"),
        "<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 120 60\"><rect width=\"120\" height=\"60\" fill=\"#2266cc\"/></svg>",
    )
    .expect("write svg");

    // Stub picture loader returning a 4x2 drawing frame (12-byte LE header + 32 RGBA bytes)
    // so the test stays deterministic when the host lacks meridian-picture-loader.
    let stub = dir.join("stub-picture-loader");
    std::fs::write(
        &stub,
        "#!/bin/sh\nprintf '\\004\\000\\000\\000\\002\\000\\000\\000\\001\\000\\000\\000'\nprintf '\\042\\146\\314\\377\\042\\146\\314\\377\\042\\146\\314\\377\\042\\146\\314\\377\\042\\146\\314\\377\\042\\146\\314\\377\\042\\146\\314\\377\\042\\146\\314\\377'\n",
    )
    .expect("write stub loader");
    std::fs::set_permissions(&stub, std::fs::Permissions::from_mode(0o755))
        .expect("chmod stub loader");

    let mut opts = options();
    opts.base_dir = Some(dir.clone());
    let has_image = |pdf: &[u8]| {
        pdf.windows(b"/Subtype /Image".len())
            .any(|window| window == b"/Subtype /Image")
    };

    let (pdf, pages) =
        typeset_with_loader("![Vector Diagram](diagram.svg)\n", &opts, Some(&stub)).expect("a PDF");
    assert!(pdf.starts_with(b"%PDF-"));
    assert!(pages >= 1);
    assert!(
        has_image(&pdf),
        "PDF export dropped local SVG instead of embedding an image XObject"
    );

    let (fallback, _) = typeset_with_loader(
        "![Vector Diagram](diagram.svg)\n",
        &opts,
        Some(std::path::Path::new("/nonexistent/meridian-picture-loader")),
    )
    .expect("fallback PDF");
    assert!(fallback.starts_with(b"%PDF-"));
    assert!(
        !has_image(&fallback),
        "missing loader should fall back cleanly to alt text"
    );

    if crate::picture::has_picture_loader() {
        let (real_pdf, _) = typeset("![Vector Diagram](diagram.svg)\n", &opts).expect("a PDF");
        assert!(
            has_image(&real_pdf),
            "real meridian-picture-loader failed to embed local SVG in PDF"
        );
    }

    let _ = std::fs::remove_dir_all(&dir);
}
