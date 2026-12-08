//! Pure, unit-tested Win32 GDI print layout, pixel conversion, and `DEVMODEW` helpers.

pub const MAX_PRINT_RENDER_DIM: u32 = 3600;

const DEVMODEW_MIN_LEN: usize = 220;
const DEVMODE_DM_SIZE_OFFSET: usize = 68;
const DEVMODE_MIN_DM_SIZE: u16 = 92;
const DEVMODE_DM_FIELDS_OFFSET: usize = 72;
const DEVMODE_DM_ORIENTATION_OFFSET: usize = 76;
const DM_ORIENTATION: u32 = 0x0000_0001;
const DMORIENT_PORTRAIT: i16 = 1;
const DMORIENT_LANDSCAPE: i16 = 2;

/// Sanitizes a notebook/document title for OS spooler job names.
#[must_use]
pub fn sanitize_print_job_name(raw: &str) -> String {
    let mut out = String::new();
    let mut last_was_space = false;
    for ch in raw.chars() {
        if out.chars().count() >= 128 {
            break;
        }
        if ch.is_control() || ch.is_whitespace() {
            if !out.is_empty() && !last_was_space {
                out.push(' ');
                last_was_space = true;
            }
        } else {
            out.push(ch);
            last_was_space = false;
        }
    }
    let trimmed = out.trim();
    if trimmed.is_empty() {
        "PaperCraft Notebook".to_string()
    } else {
        trimmed.to_string()
    }
}

/// Computes an aspect-preserving destination rectangle `(x, y, w, h)` centered inside `page_w x page_h`.
#[must_use]
pub fn compute_print_dest_rect(
    src_w: u32,
    src_h: u32,
    page_w: i32,
    page_h: i32,
) -> Option<(i32, i32, i32, i32)> {
    if src_w == 0 || src_h == 0 || page_w <= 0 || page_h <= 0 {
        return None;
    }
    let sw = f64::from(src_w);
    let sh = f64::from(src_h);
    let pw = f64::from(page_w);
    let ph = f64::from(page_h);
    let scale = (pw / sw).min(ph / sh);
    if !scale.is_finite() || scale <= 0.0 {
        return None;
    }
    let dest_w = (sw * scale).round().clamp(1.0, pw) as i32;
    let dest_h = (sh * scale).round().clamp(1.0, ph) as i32;
    let dest_x = ((page_w - dest_w) / 2).max(0);
    let dest_y = ((page_h - dest_h) / 2).max(0);
    Some((dest_x, dest_y, dest_w, dest_h))
}

/// Returns `true` when rotating the rendered page 90 degrees aligns its orientation with the sheet.
#[must_use]
pub fn should_auto_rotate_for_sheet(page_w: f32, page_h: f32, sheet_w: u32, sheet_h: u32) -> bool {
    if !page_w.is_finite()
        || !page_h.is_finite()
        || page_w <= 0.0
        || page_h <= 0.0
        || sheet_w == 0
        || sheet_h == 0
    {
        return false;
    }
    if (page_w - page_h).abs() <= 1.0 || sheet_w == sheet_h {
        return false;
    }
    let page_landscape = page_w > page_h;
    let sheet_landscape = sheet_w > sheet_h;
    page_landscape != sheet_landscape
}

/// Computes bounded `(max_w, max_h)` raster dimensions for a target printable sheet.
#[must_use]
pub fn compute_render_target_bounds(
    printable_w: u32,
    printable_h: u32,
    auto_rotate: bool,
    max_dim: u32,
) -> (u32, u32) {
    let cap = max_dim.clamp(64, 4096);
    let safe_w = printable_w.clamp(64, cap);
    let safe_h = printable_h.clamp(64, cap);
    if auto_rotate {
        (safe_h, safe_w)
    } else {
        (safe_w, safe_h)
    }
}

/// Converts straight RGBA8 pixels into opaque BGRA8 pixels in place for Win32 `BI_RGB` DIBs.
pub fn rgba_to_bgra_in_place(rgba: &mut [u8]) {
    for px in rgba.as_chunks_mut::<4>().0 {
        px.swap(0, 2);
        px[3] = 255;
    }
}

/// Rotates an RGBA8 pixel buffer 90 degrees clockwise, returning `(rotated, new_w, new_h)`.
#[must_use]
pub fn rotate_rgba_90_cw(rgba: &[u8], width: u32, height: u32) -> Option<(Vec<u8>, u32, u32)> {
    if width == 0 || height == 0 {
        return None;
    }
    let w_usize = usize::try_from(width).ok()?;
    let h_usize = usize::try_from(height).ok()?;
    let expected_len = w_usize.checked_mul(h_usize)?.checked_mul(4)?;
    if rgba.len() != expected_len {
        return None;
    }

    let new_w = height;
    let new_h = width;
    let new_w_usize = h_usize;
    let mut out = vec![0u8; expected_len];
    for y in 0..h_usize {
        for x in 0..w_usize {
            let nx = h_usize - 1 - y;
            let ny = x;
            let src = (y * w_usize + x) * 4;
            let dst = (ny * new_w_usize + nx) * 4;
            if let (Some(sp), Some(dp)) = (rgba.get(src..src + 4), out.get_mut(dst..dst + 4)) {
                dp.copy_from_slice(sp);
            }
        }
    }
    Some((out, new_w, new_h))
}

/// Updates `dmFields` (`DM_ORIENTATION`) and `dmOrientation` in a raw `DEVMODEW` byte buffer.
pub fn update_devmode_orientation(devmode_bytes: &mut [u8], landscape: bool) -> bool {
    if devmode_bytes.len() < DEVMODEW_MIN_LEN {
        return false;
    }
    let dm_size = u16::from_le_bytes([
        devmode_bytes[DEVMODE_DM_SIZE_OFFSET],
        devmode_bytes[DEVMODE_DM_SIZE_OFFSET + 1],
    ]);
    if dm_size < DEVMODE_MIN_DM_SIZE {
        return false;
    }
    let dm_fields = u32::from_le_bytes([
        devmode_bytes[DEVMODE_DM_FIELDS_OFFSET],
        devmode_bytes[DEVMODE_DM_FIELDS_OFFSET + 1],
        devmode_bytes[DEVMODE_DM_FIELDS_OFFSET + 2],
        devmode_bytes[DEVMODE_DM_FIELDS_OFFSET + 3],
    ]) | DM_ORIENTATION;
    devmode_bytes[DEVMODE_DM_FIELDS_OFFSET..DEVMODE_DM_FIELDS_OFFSET + 4]
        .copy_from_slice(&dm_fields.to_le_bytes());
    let orient = if landscape {
        DMORIENT_LANDSCAPE
    } else {
        DMORIENT_PORTRAIT
    };
    devmode_bytes[DEVMODE_DM_ORIENTATION_OFFSET..DEVMODE_DM_ORIENTATION_OFFSET + 2]
        .copy_from_slice(&orient.to_le_bytes());
    true
}

/// Converts 1-based inclusive Win32 `PRINTPAGERANGE` tuples into deduplicated 0-based page indices.
#[must_use]
pub fn expand_win32_page_ranges(ranges: &[(u32, u32)], max_page: usize) -> Vec<usize> {
    if max_page == 0 {
        return Vec::new();
    }
    let max_one_based = u32::try_from(max_page).unwrap_or(u32::MAX);
    let mut out = Vec::new();
    for &(from_page, to_page) in ranges {
        if from_page == 0 || to_page == 0 || from_page > to_page || from_page > max_one_based {
            continue;
        }
        let clamped_to = to_page.min(max_one_based);
        for one_based in from_page..=clamped_to {
            let idx = (one_based - 1) as usize;
            if idx < max_page && !out.contains(&idx) {
                out.push(idx);
                if out.len() >= max_page {
                    return out;
                }
            }
        }
    }
    out
}

/// Extracts the NUL-terminated UTF-16 printer device name from a raw Win32 `DEVNAMES` byte buffer.
#[must_use]
pub fn extract_devnames_device_name(raw_bytes: &[u8]) -> Option<String> {
    if raw_bytes.len() < 10 {
        return None;
    }
    let device_offset_units = u16::from_le_bytes([raw_bytes[2], raw_bytes[3]]) as usize;
    let start_byte = device_offset_units.checked_mul(2)?;
    if start_byte < 8 || start_byte + 2 > raw_bytes.len() {
        return None;
    }
    let mut units = Vec::new();
    for pair in raw_bytes[start_byte..].as_chunks::<2>().0 {
        let code = u16::from_le_bytes(*pair);
        if code == 0 {
            break;
        }
        units.push(code);
        if units.len() >= 4096 {
            break;
        }
    }
    if units.is_empty() {
        return None;
    }
    let name = String::from_utf16_lossy(&units).trim().to_string();
    (!name.is_empty()).then_some(name)
}

/// Expands `0..page_count` across `copies` respecting `collate` ordering.
#[must_use]
pub fn build_copy_print_plan(page_count: usize, copies: u32, collate: bool) -> Vec<usize> {
    if page_count == 0 {
        return Vec::new();
    }
    let count = usize::try_from(copies.clamp(1, 999)).unwrap_or(1);
    let total = page_count.saturating_mul(count).min(100_000);
    let mut plan = Vec::with_capacity(total);
    if collate {
        'outer: for _ in 0..count {
            for page in 0..page_count {
                if plan.len() >= total {
                    break 'outer;
                }
                plan.push(page);
            }
        }
    } else {
        'outer_uncollated: for page in 0..page_count {
            for _ in 0..count {
                if plan.len() >= total {
                    break 'outer_uncollated;
                }
                plan.push(page);
            }
        }
    }
    plan
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    use super::*;

    #[test]
    fn sanitize_print_job_name_strips_controls_and_caps_length() {
        assert_eq!(
            sanitize_print_job_name("   \n\t\x07 "),
            "PaperCraft Notebook"
        );
        assert_eq!(
            sanitize_print_job_name("  Bio\nNotes:\tLecture 1  "),
            "Bio Notes: Lecture 1"
        );
        let long = "a".repeat(200);
        assert_eq!(sanitize_print_job_name(&long).chars().count(), 128);
    }

    #[test]
    fn compute_print_dest_rect_fits_and_centers_preserving_aspect() {
        assert_eq!(compute_print_dest_rect(0, 100, 1000, 1000), None);
        assert_eq!(compute_print_dest_rect(100, 100, 0, 1000), None);
        assert_eq!(compute_print_dest_rect(100, 100, -5, 1000), None);

        // Portrait page (1:2) centered in square sheet (1000x1000) -> 500x1000 at x=250.
        assert_eq!(
            compute_print_dest_rect(500, 1000, 1000, 1000),
            Some((250, 0, 500, 1000))
        );
        // Landscape page (2:1) centered in portrait sheet (1000x2000) -> 1000x500 at y=750.
        assert_eq!(
            compute_print_dest_rect(1200, 600, 1000, 2000),
            Some((0, 750, 1000, 500))
        );
    }

    #[test]
    fn auto_rotation_and_render_bounds_handle_matching_and_mismatched_sheets() {
        assert!(!should_auto_rotate_for_sheet(600.0, 800.0, 2400, 3200));
        assert!(!should_auto_rotate_for_sheet(800.0, 600.0, 3200, 2400));
        assert!(should_auto_rotate_for_sheet(800.0, 600.0, 2400, 3200));
        assert!(should_auto_rotate_for_sheet(600.0, 800.0, 3200, 2400));
        assert!(!should_auto_rotate_for_sheet(500.0, 500.0, 2400, 3200));
        assert!(!should_auto_rotate_for_sheet(f32::NAN, 800.0, 2400, 3200));

        assert_eq!(
            compute_render_target_bounds(2400, 3200, false, MAX_PRINT_RENDER_DIM),
            (2400, 3200)
        );
        assert_eq!(
            compute_render_target_bounds(2400, 3200, true, MAX_PRINT_RENDER_DIM),
            (3200, 2400)
        );
        assert_eq!(
            compute_render_target_bounds(9600, 12800, true, MAX_PRINT_RENDER_DIM),
            (3600, 3600)
        );
        assert_eq!(
            compute_render_target_bounds(10, 20, false, MAX_PRINT_RENDER_DIM),
            (64, 64)
        );
    }

    #[test]
    fn rgba_to_bgra_and_rotate_90_cw_preserve_pixels() {
        let mut px = vec![10, 20, 30, 128, 40, 50, 60, 0];
        rgba_to_bgra_in_place(&mut px);
        assert_eq!(px, vec![30, 20, 10, 255, 60, 50, 40, 255]);

        // 2x3 image:
        // [P0, P1]
        // [P2, P3]
        // [P4, P5]
        // 90 deg CW -> 3x2:
        // [P4, P2, P0]
        // [P5, P3, P1]
        let src = vec![
            1, 0, 0, 255, 2, 0, 0, 255, // row 0
            3, 0, 0, 255, 4, 0, 0, 255, // row 1
            5, 0, 0, 255, 6, 0, 0, 255, // row 2
        ];
        let (rot, rw, rh) = rotate_rgba_90_cw(&src, 2, 3).unwrap();
        assert_eq!((rw, rh), (3, 2));
        let reds: Vec<u8> = rot.as_chunks::<4>().0.iter().map(|c| c[0]).collect();
        assert_eq!(reds, vec![5, 3, 1, 6, 4, 2]);
        assert_eq!(rotate_rgba_90_cw(&src, 0, 3), None);
        assert_eq!(rotate_rgba_90_cw(&src[..4], 2, 3), None);
    }

    #[test]
    fn update_devmode_orientation_validates_and_sets_offsets() {
        let mut too_small = vec![0u8; 100];
        assert!(!update_devmode_orientation(&mut too_small, true));

        let mut bad_size = vec![0u8; DEVMODEW_MIN_LEN];
        bad_size[68..70].copy_from_slice(&40u16.to_le_bytes());
        assert!(!update_devmode_orientation(&mut bad_size, true));

        let mut valid = vec![0u8; DEVMODEW_MIN_LEN];
        valid[68..70].copy_from_slice(&220u16.to_le_bytes());
        valid[72..76].copy_from_slice(&0x0000_0800u32.to_le_bytes());
        assert!(update_devmode_orientation(&mut valid, true));
        assert_eq!(
            u32::from_le_bytes(valid[72..76].try_into().unwrap()),
            0x0000_0801
        );
        assert_eq!(i16::from_le_bytes(valid[76..78].try_into().unwrap()), 2);

        assert!(update_devmode_orientation(&mut valid, false));
        assert_eq!(i16::from_le_bytes(valid[76..78].try_into().unwrap()), 1);
    }

    #[test]
    fn expand_win32_page_ranges_validates_clamps_and_deduplicates() {
        assert!(expand_win32_page_ranges(&[(1, 3)], 0).is_empty());
        assert!(expand_win32_page_ranges(&[(0, 2), (4, 2), (6, 8)], 5).is_empty());
        assert_eq!(
            expand_win32_page_ranges(&[(2, 4), (3, 9), (1, 1)], 5),
            vec![1, 2, 3, 4, 0]
        );
    }

    #[test]
    fn extract_devnames_device_name_handles_valid_and_hostile_buffers() {
        assert_eq!(extract_devnames_device_name(&[0u8; 6]), None);

        let mut buf = vec![0u8; 8];
        // Offset 4 code units == 8 bytes right after DEVNAMES header.
        buf[2..4].copy_from_slice(&4u16.to_le_bytes());
        for ch in "HP Color LaserJet\0".encode_utf16() {
            buf.extend_from_slice(&ch.to_le_bytes());
        }
        assert_eq!(
            extract_devnames_device_name(&buf).as_deref(),
            Some("HP Color LaserJet")
        );

        // Out-of-bounds offset and offset inside header must return None.
        buf[2..4].copy_from_slice(&999u16.to_le_bytes());
        assert_eq!(extract_devnames_device_name(&buf), None);
        buf[2..4].copy_from_slice(&2u16.to_le_bytes());
        assert_eq!(extract_devnames_device_name(&buf), None);
    }

    #[test]
    fn build_copy_print_plan_supports_collated_and_uncollated_copies() {
        assert!(build_copy_print_plan(0, 3, true).is_empty());
        assert_eq!(build_copy_print_plan(3, 0, true), vec![0, 1, 2]);
        assert_eq!(build_copy_print_plan(3, 2, true), vec![0, 1, 2, 0, 1, 2]);
        assert_eq!(build_copy_print_plan(3, 2, false), vec![0, 0, 1, 1, 2, 2]);
    }
}
