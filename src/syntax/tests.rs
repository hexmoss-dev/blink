use super::*;

#[test]
fn lang_candidates_maps_aliases() {
    assert_eq!(lang_candidates("rust"), vec!["rust"]);
    assert_eq!(lang_candidates("rs"), vec!["rs", "rust"]);
    assert_eq!(lang_candidates("JavaScript"), vec!["javascript", "js"]);
    assert_eq!(lang_candidates("python extra-flag"), vec!["python", "py"]);
    assert_eq!(lang_candidates("bash"), vec!["bash", "sh"]);
    assert_eq!(lang_candidates("c++"), vec!["c++", "cpp"]);
    assert_eq!(lang_candidates(""), Vec::<String>::new());
    assert_eq!(lang_candidates("   "), Vec::<String>::new());
}

#[test]
fn markdown_highlighter_produces_spans_for_headings_and_code() {
    let hl = MarkdownHighlighter::new();
    let buffer = CodeBuffer::from_str("# Heading\n\n**bold** and `code`\n");
    hl.prepare(&buffer, 0..3, false);
    let heading = hl.highlight_line(0, "# Heading", false);
    assert_ne!(heading, Vec::new());
    let body = hl.highlight_line(2, "**bold** and `code`", false);
    assert_ne!(body, Vec::new());
    assert!(
        body.iter()
            .all(|span| span.range.end <= "**bold** and `code`".len())
    );
}

#[test]
fn fenced_code_highlighting_covers_rust_in_light_and_dark() {
    let code = "fn main() {\n    let x = 42;\n}";
    let light = highlight_code_runs(code, "rust", false);
    let dark = highlight_code_runs(code, "rust", true);
    assert_ne!(light, Vec::new());
    assert_ne!(dark, Vec::new());
    assert_ne!(light[0].style.color, dark[0].style.color);
}

#[test]
fn document_code_highlights_match_fenced_blocks_in_order() {
    let doc = "Intro\n\n```rust\nfn a() {}\n```\n\n```json\n{\"k\": 1}\n```\n";
    let runs = code_highlights_for_document(doc, false);
    assert_eq!(runs.len(), 2);
    assert_ne!(runs[0], Vec::new());
    assert_ne!(runs[1], Vec::new());
}

#[test]
fn fenced_code_edit_updates_downstream_lines_and_scroll_preserves_checkpoints() {
    use std::fmt::Write;
    let mut src = String::from("Intro line\n# Heading\n**bold text**\n");
    for idx in 0..140 {
        let _ = writeln!(src, "Paragraph line {idx} with **bold**.");
    }
    let mut buffer = CodeBuffer::from_str(&src);
    let hl = MarkdownHighlighter::new();

    hl.prepare(&buffer, 96..130, false);
    let checkpoints_deep = hl.cache.borrow().checkpoints.len();
    let gen_before = hl.generation();
    assert!(checkpoints_deep >= 4);

    hl.prepare(&buffer, 0..10, false);
    assert_eq!(hl.generation(), gen_before);
    assert_eq!(hl.cache.borrow().checkpoints.len(), checkpoints_deep);

    let heading_before = hl.highlight_line(1, buffer.line(1).unwrap(), false);
    buffer.set_cursor(0, 0);
    buffer.insert("```\n");
    hl.prepare(&buffer, 0..10, false);
    assert!(hl.generation() > gen_before);
    let heading_in_fence = hl.highlight_line(2, buffer.line(2).unwrap(), false);
    assert_ne!(heading_before, heading_in_fence);
}

#[test]
fn cached_code_runs_return_shared_rc_for_identical_blocks() {
    let code = "pub fn cached() -> usize { 42 }";
    let first = highlight_code_runs_cached(code, "rust", false);
    let second = highlight_code_runs_cached(code, "rust", false);
    assert!(Rc::ptr_eq(&first, &second));
}

fn assert_window_matches_cold(
    hl: &MarkdownHighlighter,
    buffer: &CodeBuffer,
    window: Range<usize>,
    dark: bool,
) {
    let cold = MarkdownHighlighter::new();
    cold.prepare(buffer, window.clone(), dark);
    for line_idx in window {
        let text = buffer.line(line_idx).unwrap();
        assert_eq!(
            hl.highlight_line(line_idx, text, dark),
            cold.highlight_line(line_idx, text, dark),
            "span mismatch on line {line_idx}"
        );
    }
}

#[test]
fn incremental_forward_scroll_matches_cold_and_skips_overlapping_lines() {
    use std::fmt::Write;
    let mut src = String::new();
    for idx in 0..180 {
        if idx % 24 == 4 {
            src.push_str("```rust\n");
        } else if idx % 24 == 9 {
            src.push_str("```\n");
        } else if (5..9).contains(&(idx % 24)) {
            let _ = writeln!(src, "pub fn line_{idx}() -> usize {{ {idx} }}");
        } else {
            let _ = writeln!(src, "Paragraph {idx} with **bold** and `code`.");
        }
    }
    let buffer = CodeBuffer::from_str(&src);
    let hl = MarkdownHighlighter::new();

    hl.prepare(&buffer, 10..50, true);
    assert_window_matches_cold(&hl, &buffer, 10..50, true);

    let before = hl.cache.borrow().parsed_lines;
    hl.prepare(&buffer, 15..55, true);
    assert_eq!(hl.cache.borrow().parsed_lines - before, 5);
    assert_window_matches_cold(&hl, &buffer, 15..55, true);

    let before = hl.cache.borrow().parsed_lines;
    hl.prepare(&buffer, 20..60, true);
    assert_eq!(hl.cache.borrow().parsed_lines - before, 5);
    assert_window_matches_cold(&hl, &buffer, 20..60, true);

    let before = hl.cache.borrow().parsed_lines;
    hl.prepare(&buffer, 25..50, true);
    assert_eq!(hl.cache.borrow().parsed_lines - before, 0);
    assert_window_matches_cold(&hl, &buffer, 25..50, true);

    let before = hl.cache.borrow().parsed_lines;
    hl.prepare(&buffer, 60..100, true);
    assert_eq!(hl.cache.borrow().parsed_lines - before, 40);
    assert_window_matches_cold(&hl, &buffer, 60..100, true);

    let before = hl.cache.borrow().parsed_lines;
    hl.prepare(&buffer, 56..96, true);
    assert!(hl.cache.borrow().parsed_lines - before < 32);
    assert_window_matches_cold(&hl, &buffer, 56..96, true);
}

#[test]
fn inline_scanner_bounds_overlong_lines_and_handles_unclosed_delimiters() {
    let hl = MarkdownHighlighter::new();
    let overlong = format!("**{}**", "a".repeat(20_000));
    let buffer = CodeBuffer::from_str(&overlong);
    hl.prepare(&buffer, 0..1, false);
    assert_eq!(hl.highlight_line(0, &overlong, false), Vec::new());

    let unclosed = format!(
        "{} {} {} {} {}",
        "$a ".repeat(400),
        "_b ".repeat(400),
        "*c ".repeat(400),
        "[d ".repeat(400),
        "`e ".repeat(400)
    );
    let buf_unclosed = CodeBuffer::from_str(&unclosed);
    hl.prepare(&buf_unclosed, 0..1, false);
    assert!(hl.highlight_line(0, &unclosed, false).len() <= 2000);
}

#[test]
fn single_line_prose_edit_converges_after_one_line_and_scroll_overscan_hits() {
    use std::fmt::Write;
    let mut src = String::new();
    for idx in 0..100 {
        let _ = writeln!(src, "Paragraph line {idx} with **bold**.");
    }
    let mut buffer = CodeBuffer::from_str(&src);
    let hl = MarkdownHighlighter::new();

    hl.prepare(&buffer, 0..60, false);
    let before = hl.cache.borrow().parsed_lines;
    let gen_before = hl.generation();

    buffer.set_cursor(25, 0);
    buffer.insert("edit ");
    hl.prepare(&buffer, 0..60, false);
    assert_eq!(
        hl.cache.borrow().parsed_lines - before,
        1,
        "same-line-count prose edit must converge after parsing 1 line"
    );
    assert_eq!(hl.generation(), gen_before);
    assert_window_matches_cold(&hl, &buffer, 0..60, false);

    // Scroll down 1 line then back up 1 line: overscan keeps the return free.
    hl.prepare(&buffer, 1..61, false);
    let before_up = hl.cache.borrow().parsed_lines;
    hl.prepare(&buffer, 0..60, false);
    assert_eq!(hl.cache.borrow().parsed_lines - before_up, 0);
}
