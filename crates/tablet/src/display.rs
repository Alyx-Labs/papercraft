//! Pure cross-platform display geometry types and coordinate conversion helpers.
//!
//! Platform backends in [`crate::windows`] and [`crate::macos`] populate these structs using
//! native display APIs without leaking OS handles upward.

/// Rectangular display bounds in platform screen coordinates.
///
/// - On Windows: virtual-screen physical pixels (top-left origin on the primary display).
/// - On macOS: desktop logical points with top-left origin on the main display (matching `winit`).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct DisplayRect {
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
}

impl DisplayRect {
    #[must_use]
    pub const fn new(x: f64, y: f64, width: f64, height: f64) -> Self {
        Self {
            x,
            y,
            width,
            height,
        }
    }

    #[must_use]
    pub fn is_valid(&self) -> bool {
        self.x.is_finite()
            && self.y.is_finite()
            && self.width.is_finite()
            && self.height.is_finite()
            && self.width > 0.0
            && self.height > 0.0
    }
}

/// Snapshot of one connected OS display monitor.
#[derive(Clone, Debug, PartialEq)]
pub struct DisplayMonitorInfo {
    /// Stable OS monitor identifier (Windows PnP device interface ID or adapter ID; macOS display UUID).
    pub id: String,
    /// Human-readable display or OS adapter name.
    pub name: String,
    /// Full monitor rectangle in platform screen coordinates.
    pub bounds: DisplayRect,
    /// Usable work area excluding OS taskbar / menu bar / dock, in the same coordinate space.
    pub work_area: DisplayRect,
    /// Native DPI scale factor (`>= 0.5`).
    pub scale_factor: f64,
    /// `true` if the OS designates this monitor as the primary display.
    pub is_primary: bool,
}

/// Converts a macOS Cocoa bottom-left screen rectangle (`NSScreen.frame` / `visibleFrame`)
/// into top-left screen coordinates relative to the main display (`CGMainDisplayID` height),
/// matching `CGDisplayBounds` and `winit::dpi::LogicalPosition`.
#[must_use]
pub fn flip_macos_rect_to_top_left(
    cocoa_x: f64,
    cocoa_y: f64,
    width: f64,
    height: f64,
    main_display_height: f64,
) -> DisplayRect {
    let top_y = main_display_height - height - cocoa_y;
    DisplayRect::new(cocoa_x, top_y, width, height)
}

/// Formats 16 raw CoreFoundation UUID bytes into a canonical lowercase display identifier.
#[must_use]
pub fn format_macos_display_uuid(bytes: [u8; 16]) -> String {
    format!(
        "cg-uuid:{:02x}{:02x}{:02x}{:02x}-{:02x}{:02x}-{:02x}{:02x}-{:02x}{:02x}-{:02x}{:02x}{:02x}{:02x}{:02x}{:02x}",
        bytes[0],
        bytes[1],
        bytes[2],
        bytes[3],
        bytes[4],
        bytes[5],
        bytes[6],
        bytes[7],
        bytes[8],
        bytes[9],
        bytes[10],
        bytes[11],
        bytes[12],
        bytes[13],
        bytes[14],
        bytes[15],
    )
}

/// Sanitizes a monitor DPI scale factor reported by the OS into a finite safe range.
#[must_use]
pub fn sanitize_monitor_scale_factor(raw: f64) -> f64 {
    if raw.is_finite() && (0.5..=16.0).contains(&raw) {
        raw
    } else {
        1.0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn flip_macos_rect_matches_primary_and_secondary_screens() {
        // Primary 1920x1080 display with 25pt menu bar at top and 70pt dock at bottom:
        // Cocoa visibleFrame has origin.y = 70, height = 985.
        let primary_visible = flip_macos_rect_to_top_left(0.0, 70.0, 1920.0, 985.0, 1080.0);
        assert_eq!(primary_visible, DisplayRect::new(0.0, 25.0, 1920.0, 985.0));

        // Secondary 2560x1440 monitor to the right, top-aligned with primary (cocoa y = -360):
        let secondary_bounds = flip_macos_rect_to_top_left(1920.0, -360.0, 2560.0, 1440.0, 1080.0);
        assert_eq!(
            secondary_bounds,
            DisplayRect::new(1920.0, 0.0, 2560.0, 1440.0)
        );
        // Secondary with 25pt menu bar (cocoa y = -360, height = 1415):
        let secondary_visible = flip_macos_rect_to_top_left(1920.0, -360.0, 2560.0, 1415.0, 1080.0);
        assert_eq!(
            secondary_visible,
            DisplayRect::new(1920.0, 25.0, 2560.0, 1415.0)
        );
    }

    #[test]
    fn format_macos_display_uuid_produces_canonical_lowercase_id() {
        let id = format_macos_display_uuid([
            0x37, 0xd8, 0x83, 0x2a, 0x2d, 0x66, 0x02, 0xca, 0xb9, 0xf7, 0x8f, 0x30, 0x53, 0x01,
            0xb2, 0x34,
        ]);
        assert_eq!(id, "cg-uuid:37d8832a-2d66-02ca-b9f7-8f305301b234");
    }

    #[test]
    fn sanitize_monitor_scale_factor_rejects_hostile_values() {
        assert_eq!(sanitize_monitor_scale_factor(2.0), 2.0);
        assert_eq!(sanitize_monitor_scale_factor(1.25), 1.25);
        assert_eq!(sanitize_monitor_scale_factor(0.0), 1.0);
        assert_eq!(sanitize_monitor_scale_factor(-1.5), 1.0);
        assert_eq!(sanitize_monitor_scale_factor(f64::NAN), 1.0);
        assert_eq!(sanitize_monitor_scale_factor(f64::INFINITY), 1.0);
        assert_eq!(sanitize_monitor_scale_factor(99.0), 1.0);
    }

    #[cfg(target_os = "windows")]
    #[test]
    fn windows_connected_display_monitors_returns_valid_non_panicking_metadata() {
        let monitors = crate::windows::connected_display_monitors();
        for mon in &monitors {
            assert!(!mon.id.is_empty(), "monitor id must be non-empty");
            assert!(
                mon.bounds.is_valid(),
                "monitor bounds must be finite and positive"
            );
            assert!(
                mon.work_area.is_valid(),
                "monitor work area must be finite and positive"
            );
            assert!(
                (0.5..=16.0).contains(&mon.scale_factor),
                "scale factor out of bounds: {}",
                mon.scale_factor
            );
        }
        assert!(crate::windows::display_monitor_info_for_hmonitor(0).is_none());
        assert!(crate::windows::display_monitor_info_for_hwnd(0).is_none());
    }
}
