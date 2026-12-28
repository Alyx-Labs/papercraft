//! Platform-agnostic pressure, tilt, and rotation normalization with zero-pressure contingency.

/// Minimum positive contact pressure applied when a confirmed pressure-sensitive stylus
/// touches down with raw pressure `0.0` (preserving feather-light onset without zero-width gaps).
pub const MIN_NATIVE_CONTACT_PRESSURE: f32 = 0.02;

/// Predictable fallback pressure synthesized when a stylus lacks native pressure reporting
/// or its driver persistently outputs `0.0` during physical tip contact.
pub const FALLBACK_CONTINGENCY_PRESSURE: f32 = 1.0;

/// Consecutive zero-pressure contact frames required on a pressure-advertising device before
/// engaging contingency fallback (avoids triggering fallback on normal 1-2 frame light touches).
pub const ZERO_PRESSURE_CONTINGENCY_STREAK: u32 = 3;

/// Sanitizes a tilt angle in degrees into `[-90.0, 90.0]`, replacing non-finite inputs with `0.0`.
#[must_use]
pub fn sanitize_tilt_deg(deg: f32) -> f32 {
    if deg.is_finite() {
        deg.clamp(-90.0, 90.0)
    } else {
        0.0
    }
}

/// Sanitizes barrel rotation in degrees into `[0.0, 360.0)`, replacing non-finite inputs with `0.0`.
#[must_use]
pub fn sanitize_rotation_deg(deg: f32) -> f32 {
    if !deg.is_finite() {
        return 0.0;
    }
    let wrapped = deg.rem_euclid(360.0);
    if !wrapped.is_finite() || wrapped >= 360.0 {
        0.0
    } else {
        wrapped
    }
}

/// Converts spherical `(tilt_rad, orientation_rad)` (Android `MotionEvent` convention)
/// into W3C `(tilt_x, tilt_y)` degrees in `[-90.0, 90.0]`.
#[must_use]
pub fn spherical_tilt_to_xy_deg(tilt_rad: f32, orientation_rad: f32) -> (f32, f32) {
    if !tilt_rad.is_finite() || !orientation_rad.is_finite() {
        return (0.0, 0.0);
    }
    let clamped_tilt = tilt_rad.clamp(0.0, std::f32::consts::FRAC_PI_2);
    let sin_tilt = clamped_tilt.sin();
    let tilt_x = (sin_tilt * orientation_rad.sin())
        .clamp(-1.0, 1.0)
        .asin()
        .to_degrees();
    let tilt_y = (-sin_tilt * orientation_rad.cos())
        .clamp(-1.0, 1.0)
        .asin()
        .to_degrees();
    (sanitize_tilt_deg(tilt_x), sanitize_tilt_deg(tilt_y))
}

/// Converts UIKit `(altitude_rad, azimuth_rad)` into W3C `(tilt_x, tilt_y)` degrees.
///
/// `altitude_rad == PI/2` means perpendicular to the screen (0 deg tilt); `altitude_rad == 0`
/// means flat against the screen. `azimuth_rad == 0` points along `+X`, increasing clockwise.
#[must_use]
pub fn altitude_azimuth_to_xy_deg(altitude_rad: f32, azimuth_rad: f32) -> (f32, f32) {
    if !altitude_rad.is_finite() || !azimuth_rad.is_finite() {
        return (0.0, 0.0);
    }
    let alt = altitude_rad.clamp(0.0, std::f32::consts::FRAC_PI_2);
    let cos_alt = alt.cos();
    let tilt_x = (cos_alt * azimuth_rad.cos())
        .clamp(-1.0, 1.0)
        .asin()
        .to_degrees();
    let tilt_y = (cos_alt * azimuth_rad.sin())
        .clamp(-1.0, 1.0)
        .asin()
        .to_degrees();
    (sanitize_tilt_deg(tilt_x), sanitize_tilt_deg(tilt_y))
}

/// Per-tool pressure normalizer that preserves full native pressure while providing a stable
/// fallback for styluses or drivers that omit pressure or emit `0.0` during tip contact.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct PressureNormalizer {
    advertises_pressure: bool,
    observed_nonzero_pressure: bool,
    zero_contact_streak: u32,
    contingency_active: bool,
    last_contact_pressure: Option<f32>,
}

impl PressureNormalizer {
    #[must_use]
    pub const fn new(advertises_pressure: bool) -> Self {
        Self {
            advertises_pressure,
            observed_nonzero_pressure: false,
            zero_contact_streak: 0,
            contingency_active: false,
            last_contact_pressure: None,
        }
    }

    pub fn set_advertises_pressure(&mut self, advertises_pressure: bool) {
        self.advertises_pressure = advertises_pressure;
    }

    #[must_use]
    pub const fn advertises_pressure(&self) -> bool {
        self.advertises_pressure
    }

    #[must_use]
    pub const fn observed_native_pressure(&self) -> bool {
        self.observed_nonzero_pressure
    }

    #[must_use]
    pub const fn is_contingency_active(&self) -> bool {
        self.contingency_active
    }

    /// Normalizes a raw contact reading (`0.0..=1.0`, or `None` when omitted by the driver).
    ///
    /// Guarantees a strictly positive pressure during physical contact so strokes never collapse
    /// to zero width and clicks are never blocked, while preserving genuine native pressure ramps.
    pub fn normalize_contact(&mut self, raw_pressure: Option<f32>, is_initial_down: bool) -> f32 {
        let finite_raw = raw_pressure
            .filter(|p| p.is_finite())
            .map(|p| p.clamp(0.0, 1.0));

        if let Some(p) = finite_raw
            && p > 0.0
        {
            self.observed_nonzero_pressure = true;
            self.zero_contact_streak = 0;
            self.contingency_active = false;
            let effective = p.max(MIN_NATIVE_CONTACT_PRESSURE);
            self.last_contact_pressure = Some(effective);
            return effective;
        }

        // Tip is physically in contact, yet raw pressure is missing or 0.0.
        if !self.advertises_pressure && !self.observed_nonzero_pressure {
            self.contingency_active = true;
            self.last_contact_pressure = Some(FALLBACK_CONTINGENCY_PRESSURE);
            return FALLBACK_CONTINGENCY_PRESSURE;
        }

        if !self.observed_nonzero_pressure {
            self.zero_contact_streak = self.zero_contact_streak.saturating_add(1);
            if self.contingency_active
                || self.zero_contact_streak >= ZERO_PRESSURE_CONTINGENCY_STREAK
            {
                self.contingency_active = true;
                self.last_contact_pressure = Some(FALLBACK_CONTINGENCY_PRESSURE);
                return FALLBACK_CONTINGENCY_PRESSURE;
            }
            self.last_contact_pressure = Some(MIN_NATIVE_CONTACT_PRESSURE);
            return MIN_NATIVE_CONTACT_PRESSURE;
        }

        // Confirmed pressure-capable stylus reporting a transient 0.0 contact sample.
        let effective = if is_initial_down {
            MIN_NATIVE_CONTACT_PRESSURE
        } else {
            self.last_contact_pressure
                .unwrap_or(MIN_NATIVE_CONTACT_PRESSURE)
                .max(MIN_NATIVE_CONTACT_PRESSURE)
        };
        self.last_contact_pressure = Some(effective);
        effective
    }

    /// Clears per-stroke state on tip lift so high ending pressure never leaks into the next stroke.
    pub fn on_contact_end(&mut self) {
        self.last_contact_pressure = None;
        self.zero_contact_streak = 0;
    }

    /// Clears per-proximity transient state while remembering verified hardware capability.
    pub fn on_proximity_exit(&mut self) {
        self.last_contact_pressure = None;
        self.zero_contact_streak = 0;
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use super::*;
    use std::f32::consts::{FRAC_PI_2, FRAC_PI_3, FRAC_PI_6, PI};

    #[test]
    fn native_pressure_stylus_preserves_readings_and_initial_light_onset() {
        let mut norm = PressureNormalizer::new(true);
        assert_eq!(
            norm.normalize_contact(Some(0.0), true),
            MIN_NATIVE_CONTACT_PRESSURE
        );
        assert!(!norm.is_contingency_active());

        let mid = norm.normalize_contact(Some(0.45), false);
        assert!((mid - 0.45).abs() < 1e-6);
        assert!(norm.observed_native_pressure());

        // Transient 0.0 mid-stroke carries forward previous contact pressure cleanly.
        let carried = norm.normalize_contact(Some(0.0), false);
        assert!((carried - 0.45).abs() < 1e-6);

        // Lifting resets last contact pressure so the next stroke starts fresh.
        norm.on_contact_end();
        assert_eq!(
            norm.normalize_contact(Some(0.0), true),
            MIN_NATIVE_CONTACT_PRESSURE
        );
    }

    #[test]
    fn non_pressure_and_persistent_zero_pressure_pens_engage_contingency_and_recover() {
        // Stylus without pressure capability immediately synthesizes stable fallback pressure.
        let mut passive = PressureNormalizer::new(false);
        assert_eq!(
            passive.normalize_contact(None, true),
            FALLBACK_CONTINGENCY_PRESSURE
        );
        assert!(passive.is_contingency_active());

        // Digitizer that advertises pressure in descriptor yet reports 0.0 persistently
        // activates contingency after ZERO_PRESSURE_CONTINGENCY_STREAK frames, then switches
        // back to native pressure the moment a genuine reading arrives.
        let mut buggy = PressureNormalizer::new(true);
        assert_eq!(
            buggy.normalize_contact(Some(0.0), true),
            MIN_NATIVE_CONTACT_PRESSURE
        );
        assert_eq!(
            buggy.normalize_contact(Some(0.0), false),
            MIN_NATIVE_CONTACT_PRESSURE
        );
        assert_eq!(
            buggy.normalize_contact(Some(0.0), false),
            FALLBACK_CONTINGENCY_PRESSURE
        );
        assert!(buggy.is_contingency_active());

        let real = buggy.normalize_contact(Some(0.62), false);
        assert!((real - 0.62).abs() < 1e-6);
        assert!(!buggy.is_contingency_active());
        assert!(buggy.observed_native_pressure());
    }

    #[test]
    fn tilt_and_rotation_helpers_handle_valid_and_hostile_values() {
        let (tx, ty) = spherical_tilt_to_xy_deg(FRAC_PI_6, FRAC_PI_2);
        assert!((tx - 30.0).abs() < 0.05);
        assert!(ty.abs() < 0.05);

        let (ix, iy) = altitude_azimuth_to_xy_deg(FRAC_PI_2, 0.0);
        assert!(ix.abs() < 1e-4 && iy.abs() < 1e-4);

        let (ix2, iy2) = altitude_azimuth_to_xy_deg(FRAC_PI_3, PI / 2.0);
        assert!(ix2.abs() < 0.05);
        assert!((iy2 - 30.0).abs() < 0.05);

        assert_eq!(sanitize_tilt_deg(f32::NAN), 0.0);
        assert_eq!(sanitize_tilt_deg(-150.0), -90.0);
        assert_eq!(sanitize_rotation_deg(-90.0), 270.0);
        assert_eq!(sanitize_rotation_deg(f32::INFINITY), 0.0);
    }
}
