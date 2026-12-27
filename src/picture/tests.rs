use super::*;

#[test]
fn svg_dimensions_handles_bom_doctype_comments_units_and_viewbox_fallbacks() {
    let bom_doctype = "\u{FEFF}<?xml version=\"1.0\"?>\
        <!-- comment -->\
        <!DOCTYPE svg PUBLIC \"-//W3C//DTD SVG 1.1//EN\" \"http://example.com\" [<!ENTITY x \"1\">]>\
        <svg width='100%' viewBox='0, 0, 320, 180'><rect/></svg>";
    assert_eq!(svg_dimensions(bom_doctype.as_bytes()), Some((320, 180)));

    let width_only_with_vb = b"<svg width=\"160\" viewBox=\"0 0 80 40\"/>";
    assert_eq!(svg_dimensions(width_only_with_vb), Some((160, 80)));

    let height_only_with_vb = b"<svg height=\"2in\" viewBox=\"0 0 100 50\"/>";
    assert_eq!(svg_dimensions(height_only_with_vb), Some((384, 192)));

    let bare_svg = b"<svg xmlns=\"http://www.w3.org/2000/svg\"/>";
    assert_eq!(svg_dimensions(bare_svg), Some((300, 150)));

    assert_eq!(svg_dimensions(b"<html><body><svg/></body></html>"), None);
    assert_eq!(svg_dimensions(b"<svgx width=\"10\" height=\"10\"/>"), None);
    assert_eq!(svg_dimensions(b"plain text"), None);
}

#[test]
fn jxl_and_heif_parsers_reject_corrupt_or_truncated_headers() {
    assert_eq!(parse_jxl_size_header(&[0; 16], 16), None);
    assert_eq!(
        parse_jxl_size_header(&[0xFF, 0x0A, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0], 2),
        None
    );
    assert_eq!(heif_mime(b"not a box"), None);
    assert_eq!(heif_mime(b"\0\0\0\x10ftypmp42heic"), None);
    assert_eq!(parse_heif_meta(b""), None);
    assert_eq!(parse_heif_meta(&[0, 0, 0, 0]), None);
}

#[test]
fn loader_output_parser_rejects_short_zero_and_overflowing_frames() {
    assert!(parse_loader_output(vec![0; 8], 1000).is_none());
    let zero_w: Vec<u8> = [0_u32, 4, 1].iter().flat_map(|v| v.to_le_bytes()).collect();
    assert!(parse_loader_output(zero_w, 1000).is_none());
    let overflow: Vec<u8> = [0x8000_0000_u32, 0x8000_0000, 0]
        .iter()
        .flat_map(|v| v.to_le_bytes())
        .collect();
    assert!(parse_loader_output(overflow, 1000).is_none());
    let short_pixels: Vec<u8> = [2_u32, 2, 0]
        .iter()
        .flat_map(|v| v.to_le_bytes())
        .chain([1, 2, 3, 4])
        .collect();
    assert!(parse_loader_output(short_pixels, 1000).is_none());

    let valid: Vec<u8> = [1_u32, 2, 1]
        .iter()
        .flat_map(|v| v.to_le_bytes())
        .chain([10, 20, 30, 255, 40, 50, 60, 255])
        .collect();
    let decoded = parse_loader_output(valid, 1000).expect("valid loader frame");
    assert_eq!((decoded.width, decoded.height), (1, 2));
    assert_eq!(decoded.pixels.len(), 8);
}

#[test]
fn jxl_ratio_width_multiplies_before_dividing_for_small_and_non_divisible_heights() {
    // small=1, height=(0+1)*8=8, ratio=2 (12:10 => 8*12/10 = 9), all_default=1.
    let bits_12_10: u16 = 1 | (2 << 6) | (1 << 9);
    let [lo, hi] = bits_12_10.to_le_bytes();
    let mut h_12_10 = [0_u8; 16];
    h_12_10[..4].copy_from_slice(&[0xFF, 0x0A, lo, hi]);
    assert_eq!(parse_jxl_size_header(&h_12_10, 4), Some((9, 8)));

    // small=1, height=(0+1)*8=8, ratio=5 (16:9 => 8*16/9 = 14), all_default=1.
    let bits_16_9: u16 = 1 | (5 << 6) | (1 << 9);
    let [lo, hi] = bits_16_9.to_le_bytes();
    let mut h_16_9 = [0_u8; 16];
    h_16_9[..4].copy_from_slice(&[0xFF, 0x0A, lo, hi]);
    assert_eq!(parse_jxl_size_header(&h_16_9, 4), Some((14, 8)));

    assert_eq!(jxl_ratio_width(100, 5), Some(177));
}

#[test]
fn svgz_gzip_bytes_do_not_produce_broken_svg_mime_type() {
    assert_eq!(mime_type(&[0x1F, 0x8B, 0x08, 0x00, 0x00]), None);
}

#[test]
fn truncated_heif_with_huge_meta_box_returns_none_without_panicking() {
    use std::time::{SystemTime, UNIX_EPOCH};

    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .expect("time")
        .as_nanos();
    let path = std::env::temp_dir().join(format!(
        "blink-bad-heif-{}-{nanos}.avif",
        std::process::id()
    ));
    let mut bytes = Vec::new();
    bytes.extend_from_slice(&20u32.to_be_bytes());
    bytes.extend_from_slice(b"ftypavif\0\0\0\0mif1");
    bytes.extend_from_slice(&(4_u32 * 1024 * 1024).to_be_bytes());
    bytes.extend_from_slice(b"meta");
    fs::write(&path, &bytes).expect("write crafted avif");
    assert_eq!(dimensions(&path), None);
    let _ = fs::remove_file(&path);
}

#[test]
fn find_picture_loader_probes_fallback_libexec_dirs_and_exe_sibling() {
    use std::os::unix::fs::PermissionsExt;
    use std::time::{SystemTime, UNIX_EPOCH};

    struct TempDir(PathBuf);
    impl Drop for TempDir {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    assert!(FALLBACK_LIBEXECDIRS.contains(&"/usr/libexec"));
    assert!(FALLBACK_LIBEXECDIRS.contains(&"/usr/lib"));
    assert!(FALLBACK_LIBEXECDIRS.contains(&"/usr/lib/meridian"));

    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .expect("time")
        .as_nanos();
    let dir = TempDir(
        std::env::temp_dir().join(format!("blink-loader-probe-{}-{nanos}", std::process::id())),
    );
    let libexec = dir.0.join("libexec");
    let usr_lib = dir.0.join("usr-lib");
    let exe_dir = dir.0.join("bin");
    fs::create_dir_all(&libexec).expect("libexec");
    fs::create_dir_all(&usr_lib).expect("usr-lib");
    fs::create_dir_all(&exe_dir).expect("bin");

    // Non-executable file in first dir is skipped in favor of executable in fallback dir.
    let non_exec = libexec.join(LOADER_NAME);
    fs::write(&non_exec, b"#!/bin/sh\n").expect("write non-exec");
    fs::set_permissions(&non_exec, fs::Permissions::from_mode(0o644)).expect("chmod 644");

    let fallback_bin = usr_lib.join(LOADER_NAME);
    fs::write(&fallback_bin, b"#!/bin/sh\n").expect("write fallback");
    fs::set_permissions(&fallback_bin, fs::Permissions::from_mode(0o755)).expect("chmod 755");

    let found = find_picture_loader_in(&[&libexec, &usr_lib], Some(&exe_dir), None, None);
    assert_eq!(found, Some(fallback_bin));

    // Falls back to sibling next to executable when libexec dirs are empty.
    let sibling = exe_dir.join(LOADER_NAME);
    fs::write(&sibling, b"#!/bin/sh\n").expect("write sibling");
    fs::set_permissions(&sibling, fs::Permissions::from_mode(0o755)).expect("chmod 755");
    let found_sibling = find_picture_loader_in(&[&libexec], Some(&exe_dir), None, None);
    assert_eq!(found_sibling, Some(sibling));
}
