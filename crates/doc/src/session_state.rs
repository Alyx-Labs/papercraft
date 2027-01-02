//! Pure, platform-agnostic logical session state models.
//!
//! Logical session state captures which notebook was last opened and the active
//! view/position within that notebook. It is intentionally separated from:
//! - Desktop window metadata (window bounds, monitor placement, maximized/fullscreen state),
//!   so a future optional sync toggle can read and write only these logical fields.
//! - Shared workspace studio preferences (`studio_prefs.json`) and synced folder manifests
//!   (`sync_manifest.json`), so manual or automated folder sync never overwrites startup state
//!   across devices.

use serde::{Deserialize, Serialize};

use crate::sanitize_notebook_id;

/// Minimum sanitized canvas zoom level accepted in persisted logical view state.
pub const MIN_SESSION_CAMERA_ZOOM: f32 = 0.15;
/// Maximum sanitized canvas zoom level accepted in persisted logical view state.
pub const MAX_SESSION_CAMERA_ZOOM: f32 = 6.0;
/// Maximum absolute logical pan coordinate accepted in persisted logical view state.
pub const MAX_SESSION_CAMERA_PAN_ABS: f64 = 1_000_000.0;

/// Active logical view and position within an opened notebook.
///
/// Strictly contains notebook-level reading/editing position (active page and optional
/// canvas camera transform), with zero desktop window or monitor metadata.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct NotebookViewPosition {
    /// Zero-based active page index within the notebook.
    pub page_index: usize,
    /// Last canvas zoom level, or `None` to fit the active page into the viewport.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub zoom: Option<f32>,
    /// Last canvas pan offset `[x, y]` in logical points relative to the active page origin,
    /// or `None` to fit the active page into the viewport.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pan: Option<[f64; 2]>,
}

impl NotebookViewPosition {
    /// Constructs a sanitized [`NotebookViewPosition`].
    #[must_use]
    pub fn new(page_index: usize, zoom: Option<f32>, pan: Option<[f64; 2]>) -> Self {
        Self {
            page_index,
            zoom,
            pan,
        }
        .sanitized()
    }

    /// Returns a validated copy with hostile floating-point values (`NaN`, `Infinity`, or
    /// non-positive zoom) stripped cleanly so restoration falls back to fit-to-viewport.
    #[must_use]
    pub fn sanitized(&self) -> Self {
        let valid_zoom = self
            .zoom
            .filter(|z| z.is_finite() && *z > 0.01)
            .map(|z| z.clamp(MIN_SESSION_CAMERA_ZOOM, MAX_SESSION_CAMERA_ZOOM));
        let valid_pan = self
            .pan
            .filter(|p| p[0].is_finite() && p[1].is_finite())
            .map(|p| {
                [
                    p[0].clamp(-MAX_SESSION_CAMERA_PAN_ABS, MAX_SESSION_CAMERA_PAN_ABS),
                    p[1].clamp(-MAX_SESSION_CAMERA_PAN_ABS, MAX_SESSION_CAMERA_PAN_ABS),
                ]
            });
        let (zoom, pan) = match (valid_zoom, valid_pan) {
            (Some(z), Some(p)) => (Some(z), Some(p)),
            _ => (None, None),
        };
        Self {
            page_index: self.page_index,
            zoom,
            pan,
        }
    }

    /// Returns `true` when both zoom and pan carry sanitized finite camera values.
    #[must_use]
    pub fn has_camera(&self) -> bool {
        self.zoom.is_some() && self.pan.is_some()
    }

    /// Compares two view positions with small floating-point tolerances for debounced persistence.
    #[must_use]
    pub fn approximately_eq(&self, other: &Self) -> bool {
        if self.page_index != other.page_index {
            return false;
        }
        match ((self.zoom, self.pan), (other.zoom, other.pan)) {
            ((None, None), (None, None)) => true,
            ((Some(za), Some(pa)), (Some(zb), Some(pb))) => {
                (za - zb).abs() <= 1e-4
                    && (pa[0] - pb[0]).abs() <= 0.5
                    && (pa[1] - pb[1]).abs() <= 0.5
            }
            _ => false,
        }
    }
}

/// Device-independent logical session state for a single PaperCraft workspace.
///
/// Contains exclusively logical startup/restoration fields (last opened notebook ID and last
/// active view/position within that notebook), cleanly separated from desktop window metadata
/// and shared synced workspace preferences.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct LogicalSessionState {
    /// Stable UUID of the last opened notebook to automatically reopen on launch.
    /// `None` indicates the default Home / Library view.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_notebook_id: Option<String>,
    /// Last active view/position within [`Self::last_notebook_id`].
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_view: Option<NotebookViewPosition>,
    /// Non-negative UTC timestamp in milliseconds of the last logical session update.
    #[serde(default)]
    pub updated_at_ms: i64,
}

impl LogicalSessionState {
    /// Constructs a sanitized [`LogicalSessionState`] targeting `notebook_id` at `view`.
    #[must_use]
    pub fn with_notebook(
        notebook_id: String,
        view: NotebookViewPosition,
        updated_at_ms: i64,
    ) -> Self {
        Self {
            last_notebook_id: Some(notebook_id),
            last_view: Some(view),
            updated_at_ms,
        }
        .sanitized()
    }

    /// Returns a sanitized copy with valid notebook ID characters, finite view bounds, and
    /// consistent `last_view` clearing when no notebook ID is set.
    #[must_use]
    pub fn sanitized(&self) -> Self {
        let clean_id = self
            .last_notebook_id
            .as_deref()
            .map(sanitize_notebook_id)
            .filter(|id| !id.is_empty());
        let clean_view = if clean_id.is_some() {
            Some(self.last_view.clone().unwrap_or_default().sanitized())
        } else {
            None
        };
        Self {
            last_notebook_id: clean_id,
            last_view: clean_view,
            updated_at_ms: self.updated_at_ms.max(0),
        }
    }

    /// Returns `true` when no last opened notebook is recorded.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.last_notebook_id.is_none()
    }

    /// Compares notebook target and view position while ignoring `updated_at_ms`.
    #[must_use]
    pub fn same_position(&self, other: &Self) -> bool {
        if self.last_notebook_id != other.last_notebook_id {
            return false;
        }
        match (&self.last_view, &other.last_view) {
            (None, None) => true,
            (Some(a), Some(b)) => a.approximately_eq(b),
            _ => false,
        }
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    use super::*;

    #[test]
    fn notebook_view_position_sanitizes_hostile_floats_and_partial_camera() {
        let nan_zoom = NotebookViewPosition::new(4, Some(f32::NAN), Some([10.0, 20.0]));
        assert_eq!(nan_zoom.page_index, 4);
        assert_eq!(nan_zoom.zoom, None);
        assert_eq!(nan_zoom.pan, None);
        assert!(!nan_zoom.has_camera());

        let inf_pan = NotebookViewPosition::new(2, Some(1.5), Some([f64::INFINITY, -5.0]));
        assert_eq!(inf_pan.page_index, 2);
        assert_eq!(inf_pan.zoom, None);
        assert_eq!(inf_pan.pan, None);

        let partial = NotebookViewPosition::new(1, Some(1.5), None);
        assert_eq!(partial.zoom, None);
        assert_eq!(partial.pan, None);

        let clamped = NotebookViewPosition::new(3, Some(99.0), Some([9e9, -9e9]));
        assert_eq!(clamped.zoom, Some(MAX_SESSION_CAMERA_ZOOM));
        assert_eq!(
            clamped.pan,
            Some([MAX_SESSION_CAMERA_PAN_ABS, -MAX_SESSION_CAMERA_PAN_ABS])
        );
        assert!(clamped.has_camera());
    }

    #[test]
    fn logical_session_state_sanitizes_and_roundtrips_json() {
        let raw = LogicalSessionState {
            last_notebook_id: Some("  nb-123_abc/..\\  ".to_string()),
            last_view: Some(NotebookViewPosition {
                page_index: 5,
                zoom: Some(1.75),
                pan: Some([120.5, -340.25]),
            }),
            updated_at_ms: -42,
        };
        let clean = raw.sanitized();
        assert_eq!(clean.last_notebook_id.as_deref(), Some("nb-123_abc"));
        assert_eq!(clean.updated_at_ms, 0);
        let view = clean.last_view.as_ref().expect("view preserved");
        assert_eq!(view.page_index, 5);
        assert_eq!(view.zoom, Some(1.75));
        assert_eq!(view.pan, Some([120.5, -340.25]));

        let json = serde_json::to_string(&clean).unwrap();
        // Verify pure logical payload contains zero desktop window metadata fields.
        assert!(!json.contains("window"));
        assert!(!json.contains("monitor"));
        assert!(!json.contains("maximized"));
        let decoded: LogicalSessionState = serde_json::from_str(&json).unwrap();
        assert_eq!(decoded, clean);

        // Unknown future fields deserialize cleanly without errors.
        let with_unknown =
            r#"{"last_notebook_id":"nb-1","last_view":{"page_index":2},"future_field":true}"#;
        let parsed: LogicalSessionState = serde_json::from_str(with_unknown).unwrap();
        assert_eq!(parsed.last_notebook_id.as_deref(), Some("nb-1"));
        assert_eq!(parsed.last_view.as_ref().unwrap().page_index, 2);
    }

    #[test]
    fn logical_session_state_clears_view_when_notebook_id_is_empty() {
        let empty = LogicalSessionState::with_notebook(
            "   ///   ".to_string(),
            NotebookViewPosition::new(3, Some(1.2), Some([10.0, 20.0])),
            1_000,
        );
        assert!(empty.is_empty());
        assert_eq!(empty.last_notebook_id, None);
        assert_eq!(empty.last_view, None);
    }
}
