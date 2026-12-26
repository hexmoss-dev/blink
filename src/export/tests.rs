use super::*;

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

fn render(text: &str) -> String {
    render_html(text, &options())
}

#[test]
fn export_strips_raw_html_and_scripts() {
    let html = render("Hello\n\n<script>alert('xss')</script>\n\n<b>raw</b> text");
    assert!(!html.contains("<script>"));
    assert!(!html.contains("alert("));
    // The inline raw <b> tag is dropped, but its text content survives.
    assert!(html.contains("raw"));
    assert!(html.contains("Hello"));
}

#[test]
fn export_neutralizes_dangerous_link_schemes() {
    let html = render("[click](javascript:alert(1))");
    assert!(!html.contains("javascript:"));
    // The link text is preserved; only the destination is emptied.
    assert!(html.contains("click"));
}

#[test]
fn export_preserves_safe_links_and_relative_paths() {
    let html = render("[web](https://example.com) and [rel](images/a.png) and [a](#sec)");
    assert!(html.contains("https://example.com"));
    assert!(html.contains("images/a.png"));
    assert!(html.contains("#sec"));
}

#[test]
fn export_title_is_derived_and_escaped() {
    let html = render_html(
        "body",
        &Options {
            title: String::from("a & b <x>.md"),
            ..options()
        },
    );
    assert!(html.contains("<title>a &amp; b &lt;x&gt;.md</title>"));
}

#[test]
fn export_renders_footnotes() {
    let html = render("Text[^note] and[^note].\n\n[^note]: The note.");
    assert!(html.contains(
        "<sup class=\"footnote-reference\" id=\"fnref:note\"><a href=\"#fn:note\">1</a></sup> and<sup class=\"footnote-reference\"><a href=\"#fn:note\">1</a></sup>"
    ));
    assert!(html.contains("<div class=\"footnote-definition\" id=\"fn:note\">"));
    assert!(html.contains("The note.</p>\n<a href=\"#fnref:note\" class=\"footnote-backref\">"));
}

#[test]
fn export_embeds_images_of_the_document_folder_only() {
    let dir = std::env::temp_dir().join(format!("blink-export-{}", std::process::id()));
    std::fs::create_dir_all(dir.join("doc")).unwrap();
    // The smallest GIF: one transparent pixel.
    let gif = b"GIF89a\x01\x00\x01\x00\x80\x00\x00\x00\x00\x00\xff\xff\xff\x21\xf9\x04\x01\x00\x00\x00\x00\x2c\x00\x00\x00\x00\x01\x00\x01\x00\x00\x02\x02\x44\x01\x00\x3b";
    std::fs::write(dir.join("doc/pixel.gif"), gif).unwrap();
    std::fs::write(dir.join("outside.gif"), gif).unwrap();
    let html = render_html(
        "![inside](pixel.gif) ![outside](../outside.gif)",
        &Options {
            base_dir: Some(dir.join("doc")),
            ..options()
        },
    );
    assert!(html.contains("src=\"data:image/gif;base64,"));
    assert!(!html.contains("outside.gif"));
    assert!(html.contains("outside"));
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn export_colours_code_for_both_styles() {
    let style = |red| CodeStyle {
        color: Some((red, 0, 0)),
        bold: false,
        italic: false,
    };
    let html = render_html(
        "```rust\nfn main() {}\n```",
        &Options {
            light: vec![vec![CodeRun {
                range: 0..2,
                style: style(0x11),
            }]],
            dark: vec![vec![CodeRun {
                range: 0..2,
                style: style(0x22),
            }]],
            ..options()
        },
    );
    assert!(html.contains(
        "<pre><code class=\"language-rust\"><span style=\"--light:#110000;--dark:#220000;\">fn</span> main() {}</code></pre>"
    ));
}

#[test]
fn export_renders_github_markdown() {
    let html = render(
        "## Intro\n\n- [x] done, see https://example.com.\n\n> [!TIP]\n> Hint\n\n[back](#intro)\n",
    );
    assert!(html.contains("<h2 id=\"intro\">"));
    assert!(html.contains("<a href=\"https://example.com\">https://example.com</a>."));
    assert!(html.contains("checked=\"\""));
    assert!(html.contains("class=\"markdown-alert-tip\""));
    assert!(html.contains("<strong>Tip</strong>"));
    assert!(html.contains("href=\"#intro\""));
}

#[test]
fn export_draws_math() {
    let html = render("Inline $x^2$ and\n\n$$\n\\frac{a}{b}\n$$\n\nnot $\\nope$.\n");
    assert!(html.contains("<p>Inline <svg xmlns=\"http://www.w3.org/2000/svg\" class=\"math\""));
    assert!(html.contains("<p><span class=\"math-display\"><svg"));
    assert!(html.contains("aria-label=\"\n\\frac{a}{b}\n\""));
    assert!(html.contains("not <code>\\nope</code>."));
}

#[test]
fn export_keeps_the_text_and_styles_of_raw_html() {
    let html = render(
        "<div align=\"center\" onclick=\"x()\">\n  <b>Bold <i>both</b> italic</i><br>\n  next\n</div>\n\nA <sup>b</sup> <mark>c\n\n<img src=\"https://example.com/a.png\" alt=\"A\" width=\"40px\">\n",
    );
    assert!(html.contains(
        "<div class=\"align-center\"><strong>Bold <em>both</em></strong><em> italic</em><br>\nnext</div>"
    ));
    assert!(html.contains("<p>A <sup>b</sup> <mark>c</mark></p>"));
    assert!(html.contains("<img src=\"https://example.com/a.png\" alt=\"A\" width=\"40\" />"));
    assert!(!html.contains("onclick"));
    // A paragraph left open ends with the HTML block, a block left open with the document,
    // and a block in a paragraph is not written.
    let html = render("<p>\nOne\n\nTwo\n");
    assert!(html.contains("<div>One\n</div>\n<p>Two</p>"));
    let html = render("<center>\n<img src=\"https://example.com/a.png\">\n\nText <div>x</div>\n");
    assert!(html.contains("<div class=\"align-center\">"));
    assert!(html.contains("<p>Text x</p>\n</div>"));
    // A `<div>` holds the Markdown blocks up to its end, but not past the end of a quote,
    // and ends a `<details>` element opened in it.
    let html = render("<div align=\"center\">\n\n# Title\n\n</div>\n");
    assert!(html.contains("<div class=\"align-center\">\n<h1 id=\"title\">Title</h1>\n</div>"));
    let html = render("> <div>\n>\n> In\n\n</div>\n\n<div><details>\n\nx\n\n</div>\n");
    assert!(html.contains("<p>In</p>\n</div>\n</blockquote>"));
    assert!(html.contains("<p>x</p>\n</details></div>"));
    assert_eq!(html.matches("<div").count(), html.matches("</div>").count());
}

#[test]
fn export_keeps_details_and_emoji() {
    let html = render(
        "<details open onclick=\"x()\"><summary>More <b>info</b></summary>\n\nHidden :tada:\n\n</details>\n",
    );
    assert!(html.contains("<details open><summary>More <strong>info</strong></summary>"));
    assert!(html.contains("<p>Hidden 🎉</p>"));
    assert!(html.contains("</details>"));
    assert!(!html.contains("onclick"));
}

#[test]
fn export_fonts_cannot_end_the_stylesheet() {
    assert_eq!(css_string("A\"</style>"), "\"A\\22 \\3c /style\\3e \"");
}

#[test]
fn url_scheme_detection() {
    assert!(url_has_scheme("javascript:x"));
    assert!(url_has_scheme("data:text"));
    assert!(url_has_scheme("HTTP://x"));
    assert!(!url_has_scheme("images/a.png"));
    assert!(!url_has_scheme("#anchor"));
    assert!(!url_has_scheme("./rel"));
    assert!(!url_has_scheme("page.html?q=1"));
}

#[test]
fn export_embeds_svg_with_multibyte_char_straddling_byte_512() {
    let mut svg = String::from("<svg xmlns=\"http://www.w3.org/2000/svg\"><!-- ");
    while svg.len() < 511 {
        svg.push('a');
    }
    // 3-byte UTF-8 sequence straddles byte 512.
    svg.push('€');
    svg.push_str(" --></svg>");
    assert_eq!(
        crate::picture::mime_type(svg.as_bytes()),
        Some("image/svg+xml")
    );
}

#[test]
fn export_recognizes_avif_heic_jxl_and_svg_after_long_comment() {
    let mut avif = Vec::new();
    avif.extend_from_slice(&20u32.to_be_bytes());
    avif.extend_from_slice(b"ftypavif\0\0\0\0mif1");
    assert_eq!(crate::picture::mime_type(&avif), Some("image/avif"));

    let mut heic = Vec::new();
    heic.extend_from_slice(&20u32.to_be_bytes());
    heic.extend_from_slice(b"ftypheic\0\0\0\0mif1");
    assert_eq!(crate::picture::mime_type(&heic), Some("image/heic"));

    assert_eq!(
        crate::picture::mime_type(&[0xFF, 0x0A, 0xE7, 0x03]),
        Some("image/jxl")
    );

    let long_comment = format!(
        "<!-- {} --><svg xmlns=\"http://www.w3.org/2000/svg\"/>",
        "x".repeat(600)
    );
    assert_eq!(
        crate::picture::mime_type(long_comment.as_bytes()),
        Some("image/svg+xml")
    );
}

#[test]
fn export_rejects_oversized_image() {
    let dir = std::env::temp_dir().join(format!("blink-export-oversized-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("huge.gif");
    let gif = b"GIF89a\x01\x00\x01\x00\x80\x00\x00\x00\x00\x00\xff\xff\xff\x21\xf9\x04\x01\x00\x00\x00\x00\x2c\x00\x00\x00\x00\x01\x00\x01\x00\x00\x02\x02\x44\x01\x00\x3b";
    std::fs::write(&path, gif).unwrap();
    let file = std::fs::OpenOptions::new().write(true).open(&path).unwrap();
    file.set_len(MAX_EXPORT_IMAGE_BYTES + 1).unwrap();
    drop(file);

    assert_eq!(image_data_uri(&path), None);
    let small = dir.join("small.gif");
    std::fs::write(&small, gif).unwrap();
    assert!(image_data_uri_with_limit(&small, gif.len() as u64).is_some());
    assert_eq!(
        image_data_uri_with_limit(&small, gif.len() as u64 - 1),
        None
    );
    let _ = std::fs::remove_dir_all(dir);
}

#[cfg(unix)]
#[test]
fn export_rejects_fifo_image_without_blocking() {
    use std::{process::Command, sync::mpsc, thread, time::Duration};

    let dir = std::env::temp_dir().join(format!("blink-export-fifo-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let fifo = dir.join("pipe.gif");
    let status = Command::new("mkfifo")
        .arg(&fifo)
        .status()
        .expect("run mkfifo");
    assert!(status.success(), "mkfifo failed");

    let fifo_for_thread = fifo.clone();
    let (tx, rx) = mpsc::channel();
    let handle = thread::spawn(move || {
        let _ = tx.send(image_data_uri(&fifo_for_thread));
    });

    if let Ok(result) = rx.recv_timeout(Duration::from_millis(500)) {
        let _ = handle.join();
        let _ = std::fs::remove_dir_all(&dir);
        assert_eq!(result, None, "FIFO must be rejected as non-regular file");
    } else {
        #[cfg(target_os = "linux")]
        {
            use std::os::unix::fs::OpenOptionsExt;
            let _ = std::fs::OpenOptions::new()
                .write(true)
                .custom_flags(0o4000)
                .open(&fifo);
        }
        let _ = handle.join();
        let _ = std::fs::remove_dir_all(&dir);
        panic!("image_data_uri blocked on FIFO");
    }
}

#[test]
fn export_rejects_control_char_smuggled_javascript_urls() {
    let html = render(
        "[tab](java&#x09;script:alert(1))\n\n[lead](&#x01;javascript:alert(1))\n\n[lf](java&#x0a;script:alert(1))\n",
    );
    assert!(
        !html.to_ascii_lowercase().contains("script:alert"),
        "exported HTML must never emit control-char smuggled javascript URLs: {html}"
    );
    assert!(html.contains("<a href=\"\">tab</a>"));
    assert!(html.contains("<a href=\"\">lead</a>"));
    assert!(html.contains("<a href=\"\">lf</a>"));
}
