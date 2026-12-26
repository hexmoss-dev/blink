use super::{html::*, *};
use std::fs;

#[test]
fn list_marker_orders_and_alternates_bullets() {
    let mut ordered = vec![Some(1u64)];
    assert_eq!(list_marker(&mut ordered), "1. ");
    assert_eq!(list_marker(&mut ordered), "2. ");
    assert_eq!(ordered, vec![Some(3)]);

    assert_eq!(list_marker(&mut [None]), "• ");
    assert_eq!(list_marker(&mut [None, None]), "◦ ");
}

#[test]
fn resolves_relative_images_against_document_directory() {
    let root = std::env::temp_dir().join(format!("blink-markdown-test-{}", std::process::id()));
    let image_dir = root.join("images");
    let image = image_dir.join("photo.png");
    fs::create_dir_all(&image_dir).unwrap();
    fs::write(&image, b"").unwrap();

    assert_eq!(
        local_image_path("images/photo.png", Some(&root)),
        Some(image.canonicalize().unwrap())
    );

    let _ = fs::remove_file(image);
    let _ = fs::remove_dir_all(root);
}

#[test]
fn rejects_remote_images() {
    assert!(local_image_path("https://example.invalid/image.png", None).is_none());
    assert!(local_image_path("data:image/png;base64,AAAA", None).is_none());
}

#[test]
fn rejects_paths_outside_document_directory() {
    let root = std::env::temp_dir().join(format!("blink-md-escape-{}", std::process::id()));
    let base = root.join("doc");
    fs::create_dir_all(&base).unwrap();
    let secret = root.join("secret.png");
    fs::write(&secret, b"top secret").unwrap();

    assert!(local_image_path("../secret.png", Some(&base)).is_none());
    assert!(local_image_path("/etc/hostname", Some(&base)).is_none());
    let secret_uri = format!("file://{}", secret.display());
    assert!(local_image_path(&secret_uri, Some(&base)).is_none());
    assert!(local_image_path("photo.png", None).is_none());

    let _ = fs::remove_dir_all(root);
}

#[test]
fn strip_html_keeps_text_and_breaks() {
    assert_eq!(strip_html("<b>bold</b>"), "bold");
    assert_eq!(strip_html("a<br>b"), "a\nb");
    assert_eq!(strip_html("a<br />b"), "a\nb");
    assert_eq!(strip_html("<summary>Click</summary>"), "Click");
    assert_eq!(strip_html("plain"), "plain");
    assert_eq!(strip_html("a <b"), "a <b");
    assert_eq!(strip_html("a<!-- x > y -->b"), "ab");
    assert_eq!(strip_html("a<!-- unterminated"), "a");
    assert_eq!(
        strip_html("<div>\n  <b>Bold</b>,  <i>it</i><br>\n  next <!-- c --> word\n</div>\n"),
        "Bold, it\nnext word"
    );
    assert_eq!(strip_html("a<br><br>b<br>"), "a\n\nb\n");
    assert_eq!(strip_html("<script>alert(\"<b>\")</script>after"), "after");
    assert_eq!(strip_html("<STYLE type=x>p {}</style>"), "");
}

#[test]
fn only_web_and_mail_links_are_followed() {
    assert!(is_safe_link("https://example.invalid"));
    assert!(is_safe_link("mailto:someone@example.invalid"));
    assert!(!is_safe_link("file:///etc/passwd"));
    assert!(!is_safe_link("javascript:alert(1)"));
}

#[test]
fn bare_addresses_become_links_without_the_punctuation_after_them() {
    let links = |text| -> Vec<(String, String)> {
        bare_links(text)
            .into_iter()
            .map(|(range, url)| (text[range].to_owned(), url))
            .collect()
    };
    assert_eq!(
        links("See https://example.com/a_b. And www.example.com, too"),
        [
            (
                "https://example.com/a_b".into(),
                "https://example.com/a_b".into()
            ),
            ("www.example.com".into(), "http://www.example.com".into()),
        ]
    );
    assert_eq!(
        links("(https://en.wikipedia.org/wiki/Foo_(bar))"),
        [(
            "https://en.wikipedia.org/wiki/Foo_(bar)".into(),
            "https://en.wikipedia.org/wiki/Foo_(bar)".into()
        )]
    );
    assert_eq!(links("xhttps://example.com"), Vec::new());
    assert_eq!(links("https:// and www."), Vec::new());
}

#[test]
fn img_tags_give_their_source_and_description() {
    let chunk = r#"<p align="center"><img width=200 src="logo.png" alt='A &amp; B'/></p>"#;
    let images = html_images(chunk);
    assert_eq!(images.len(), 1);
    let (range, source, alt, width) = &images[0];
    assert!(chunk[range.clone()].starts_with("<img") && chunk[range.clone()].ends_with("/>"));
    assert_eq!((source.as_str(), alt.as_str()), ("logo.png", "A & B"));
    assert_eq!(*width, Some(200));
    assert_eq!(html_images("<img src=a width='50%'>")[0].3, None);
    assert_eq!(html_images("<imgx src=a>"), Vec::new());
    assert_eq!(html_images("<img src=a"), Vec::new());
}

#[test]
fn headings_get_standard_identifiers() {
    assert_eq!(heading_slug("Hello, World! 2"), "hello-world-2");
    assert_eq!(heading_slug("snake_case and-dash"), "snake_case-and-dash");
    assert_eq!(heading_slug("Привіт світ"), "привіт-світ");
    let ids: Vec<String> = events("# A\n\n## A\n\n### `b` c\n")
        .into_iter()
        .filter_map(|(event, _)| match event {
            Event::Start(Tag::Heading { id, .. }) => id.map(|id| id.to_string()),
            _ => None,
        })
        .collect();
    assert_eq!(ids, ["a", "a-1", "b-c"]);
}

#[test]
fn wiki_links_point_at_markdown_files() {
    assert_eq!(wiki_destination("Other page"), "Other page.md");
    assert_eq!(wiki_destination("notes.txt"), "notes.txt");
    assert_eq!(
        wiki_destination("Page#Some Section"),
        "Page.md#some-section"
    );
    assert_eq!(wiki_destination("#Here"), "#here");
}

#[test]
fn front_matter_and_math_that_does_not_typeset_read_as_code() {
    let evs =
        events("---\ntitle: x\n---\n\n$$\na^2\n$$\n\n$$\n\\nope\n$$\n\nInline $b$ and $\\nope$.\n");
    let code_blocks: Vec<String> = evs
        .iter()
        .filter_map(|(event, _)| match event {
            Event::Start(Tag::CodeBlock(CodeBlockKind::Fenced(info))) => Some(info.to_string()),
            _ => None,
        })
        .collect();
    assert_eq!(code_blocks, ["yaml", "latex"]);
    let has = |wanted: Event| evs.iter().any(|(event, _)| *event == wanted);
    assert!(has(Event::DisplayMath("\na^2\n".into())));
    assert!(has(Event::InlineMath("b".into())));
    assert!(has(Event::Text("\\nope\n".into())));
    assert!(has(Event::Code("\\nope".into())));
}

#[test]
fn links_are_followed_to_the_web_headings_and_markdown_files() {
    let base = Path::new("/docs");
    assert_eq!(
        link_target("https://example.com", Some(base)),
        Some(LinkTarget::Web("https://example.com".into()))
    );
    assert_eq!(
        link_target("#caf%C3%A9", Some(base)),
        Some(LinkTarget::Heading("café".into()))
    );
    assert_eq!(
        link_target("guide/My%20Notes.md#intro", Some(base)),
        Some(LinkTarget::Document(PathBuf::from(
            "/docs/guide/My Notes.md"
        )))
    );
    assert_eq!(
        link_target("../README.MARKDOWN", Some(base)),
        Some(LinkTarget::Document(PathBuf::from(
            "/docs/../README.MARKDOWN"
        )))
    );
    assert_eq!(link_target("script.sh", Some(base)), None);
    assert_eq!(link_target("/etc/notes.md", Some(base)), None);
    assert_eq!(link_target("file:///docs/a.md", Some(base)), None);
    assert_eq!(link_target("a.md", None), None);
}

#[test]
fn ticking_a_box_leaves_the_word_count() {
    assert_eq!(word_count("- [ ] buy milk\n- [x] done"), 7);
    assert_eq!(word_count("- [x] buy milk\n- [x] done"), 7);
    assert_eq!(word_count("a [ b ]"), 4);
}

#[test]
fn shortcodes_become_emoji() {
    assert_eq!(
        replace_shortcodes("Done :tada: :+1:", |_| true),
        "Done 🎉 👍"
    );
    assert_eq!(
        replace_shortcodes("at 10:30:45 :nope: a:b", |_| true),
        "at 10:30:45 :nope: a:b"
    );
    assert_eq!(replace_shortcodes("::smile::", |_| true), ":😄:");
    assert_eq!(
        replace_shortcodes(":tada: :+1:", |emoji| emoji == "👍"),
        ":tada: 👍"
    );
    assert_eq!(
        replace_shortcodes("🎉 👍 👨‍👩‍👧 🇺🇦 → 日本", |emoji| emoji
            == "👍"),
        ":tada: 👍 :family_man_woman_girl: :ukraine: → 日本"
    );
}

#[test]
fn toggle_task_range_flips_checkbox_in_source() {
    let src = "- [ ] first\n- [x] second\n";
    assert_eq!(toggle_task_range(src, 2), Some((2..5, "[x]")));
    assert_eq!(toggle_task_range(src, 14), Some((14..17, "[ ]")));
    assert_eq!(toggle_task_range(src, 0), None);
}

#[test]
fn open_html_ends_elements_in_their_container() {
    let mut open = OpenHtml::default();
    open.open('a');
    assert_eq!(open.follow(&Event::Start(Tag::Item)), Vec::<char>::new());
    open.open('b');
    open.open('c');
    assert_eq!(
        open.close(true, |element| *element == 'a'),
        Vec::<char>::new()
    );
    assert_eq!(open.close(false, |element| *element != 'a'), ['c', 'b']);
    open.open('d');
    assert_eq!(open.follow(&Event::End(TagEnd::Item)), ['d']);
    assert_eq!(open.close_all(), ['a']);
}

#[test]
fn details_and_summaries_are_found_in_html() {
    assert_eq!(
        html_parts("<DETAILS open>\n<summary class=x>Title <em>here</em></summary>\n"),
        [
            HtmlPart::DetailsStart { open: true },
            HtmlPart::SummaryStart,
            HtmlPart::Text("Title ".into()),
            HtmlPart::StyleStart(HtmlStyle::Italic),
            HtmlPart::Text("here".into()),
            HtmlPart::StyleEnd(HtmlStyle::Italic),
            HtmlPart::SummaryEnd,
        ]
    );
    assert_eq!(html_parts("</details >"), [HtmlPart::DetailsEnd]);
    assert!(
        html_parts("<detailsx>")
            .iter()
            .all(|part| matches!(part, HtmlPart::Text(_)))
    );
}

#[test]
fn link_target_rejects_control_chars_and_nul_percent_encoding() {
    let base = Path::new("/docs");
    assert_eq!(link_target("java\tscript:alert(1)", Some(base)), None);
    assert_eq!(link_target("\x01javascript:alert(1)", Some(base)), None);
    assert_eq!(link_target("java\nscript:alert(1)", Some(base)), None);
    assert_eq!(link_target("notes%00evil.md", Some(base)), None);
    assert_eq!(link_target("notes\0evil.md", Some(base)), None);
    assert_eq!(
        link_target("../README.MARKDOWN", Some(base)),
        Some(LinkTarget::Document(PathBuf::from(
            "/docs/../README.MARKDOWN"
        )))
    );
}
