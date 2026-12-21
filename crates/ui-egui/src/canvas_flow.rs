//! Pure layout, hit-testing, camera clamping, and boundary clipping helpers for
//! Infinite Flow continuous-scroll mode.

use std::ops::Range;

use egui::{Pos2, Rect, pos2};
use papercraft_doc::{Document, GeometricShape, StrokeSample};
use papercraft_geom::{Affine2, Point};

/// Vertical spacing in page points between stacked pages in Infinite Flow mode.
pub(crate) const PAGE_STACK_GAP_PT: f64 = 36.0;

/// Single page positioned along the shared vertical center spine of a notebook stack.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct StackedPageSlot {
    pub(crate) index: usize,
    pub(crate) width: f64,
    pub(crate) height: f64,
    pub(crate) stack_x: f64,
    pub(crate) stack_y: f64,
}

impl StackedPageSlot {
    #[inline]
    pub(crate) fn stack_bottom(&self) -> f64 {
        self.stack_y + self.height
    }

    #[inline]
    pub(crate) fn center_y(&self) -> f64 {
        self.stack_y + self.height * 0.5
    }
}

/// Precomputed vertical stack geometry for all pages in a document.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct StackedPageLayout {
    pub(crate) active_index: usize,
    pub(crate) total_height: f64,
    pub(crate) max_width: f64,
    pub(crate) slots: Vec<StackedPageSlot>,
}

impl StackedPageLayout {
    #[must_use]
    pub(crate) fn from_doc(doc: &Document) -> Self {
        let count = doc.page_count().max(1);
        let active_index = doc.active_page_index().min(count - 1);
        let mut slots = Vec::with_capacity(count);
        let mut y = 0.0_f64;
        let mut max_width = 64.0_f64;

        for idx in 0..count {
            let (raw_w, raw_h) = doc.page_dimensions(idx).unwrap_or((doc.width, doc.height));
            let width = f64::from(raw_w.clamp(64, 8192));
            let height = f64::from(raw_h.clamp(64, 8192));
            let stack_x = -0.5 * width;
            slots.push(StackedPageSlot {
                index: idx,
                width,
                height,
                stack_x,
                stack_y: y,
            });
            max_width = max_width.max(width);
            y += height;
            if idx + 1 < count {
                y += PAGE_STACK_GAP_PT;
            }
        }

        Self {
            active_index,
            total_height: y.max(64.0),
            max_width,
            slots,
        }
    }

    #[inline]
    fn active_slot(&self) -> StackedPageSlot {
        self.slots
            .get(self.active_index)
            .copied()
            .unwrap_or(StackedPageSlot {
                index: 0,
                width: 1200.0,
                height: 1600.0,
                stack_x: -600.0,
                stack_y: 0.0,
            })
    }

    #[must_use]
    pub(crate) fn page_affine(
        &self,
        page_idx: usize,
        active_zoom: f32,
        active_pan: [f64; 2],
    ) -> Affine2 {
        let scale = f64::from(sanitize_zoom(active_zoom));
        let active = self.active_slot();
        let Some(slot) = self.slots.get(page_idx).copied() else {
            return Affine2::new(scale, active_pan[0], active_pan[1]);
        };
        let dx = slot.stack_x - active.stack_x;
        let dy = slot.stack_y - active.stack_y;
        Affine2::new(
            scale,
            active_pan[0] + dx * scale,
            active_pan[1] + dy * scale,
        )
    }

    #[must_use]
    pub(crate) fn page_screen_rect(
        &self,
        page_idx: usize,
        active_zoom: f32,
        active_pan: [f64; 2],
    ) -> Rect {
        let Some(slot) = self.slots.get(page_idx).copied() else {
            return Rect::NOTHING;
        };
        let xf = self.page_affine(page_idx, active_zoom, active_pan);
        let tl = xf.to_screen(Point::ZERO);
        let br = xf.to_screen(Point::new(slot.width, slot.height));
        Rect::from_min_max(
            pos2(tl.x as f32, tl.y as f32),
            pos2(br.x as f32, br.y as f32),
        )
    }

    /// Computes the camera `pan` for `to_idx` that preserves every visible page at the
    /// exact same screen coordinates it had while `from_idx` was active.
    #[must_use]
    pub(crate) fn pan_for_page_switch(
        &self,
        from_idx: usize,
        to_idx: usize,
        zoom: f32,
        pan: [f64; 2],
    ) -> [f64; 2] {
        let (Some(from), Some(to)) = (self.slots.get(from_idx), self.slots.get(to_idx)) else {
            return pan;
        };
        let scale = f64::from(sanitize_zoom(zoom));
        [
            pan[0] + (to.stack_x - from.stack_x) * scale,
            pan[1] + (to.stack_y - from.stack_y) * scale,
        ]
    }

    #[inline]
    fn screen_y_to_stack_y(&self, screen_y: f64, zoom: f32, pan: [f64; 2]) -> f64 {
        let scale = f64::from(sanitize_zoom(zoom));
        self.active_slot().stack_y + (screen_y - pan[1]) / scale
    }

    /// Returns the half-open page index range intersecting `avail` expanded vertically by `margin_px`.
    #[must_use]
    pub(crate) fn visible_page_range(
        &self,
        avail: Rect,
        zoom: f32,
        pan: [f64; 2],
        margin_px: f32,
    ) -> Range<usize> {
        if self.slots.is_empty() || !avail.is_positive() {
            return 0..0;
        }
        let m = if margin_px.is_finite() {
            f64::from(margin_px.max(0.0))
        } else {
            0.0
        };
        let stack_top = self.screen_y_to_stack_y(f64::from(avail.top()) - m, zoom, pan);
        let stack_bot = self.screen_y_to_stack_y(f64::from(avail.bottom()) + m, zoom, pan);
        if !stack_top.is_finite() || !stack_bot.is_finite() {
            return 0..0;
        }

        let start = self
            .slots
            .partition_point(|slot| slot.stack_bottom() < stack_top);
        let end = self.slots.partition_point(|slot| slot.stack_y <= stack_bot);
        start..end.max(start)
    }

    /// Returns the page index whose rectangle contains `screen_pos`, if any.
    #[must_use]
    pub(crate) fn hit_page_at_screen_pos(
        &self,
        screen_pos: Pos2,
        zoom: f32,
        pan: [f64; 2],
    ) -> Option<usize> {
        if !screen_pos.x.is_finite() || !screen_pos.y.is_finite() || self.slots.is_empty() {
            return None;
        }
        let stack_y = self.screen_y_to_stack_y(f64::from(screen_pos.y), zoom, pan);
        if !stack_y.is_finite() {
            return None;
        }
        let idx = self
            .slots
            .partition_point(|slot| slot.stack_bottom() < stack_y);
        let slot = self.slots.get(idx)?;
        if stack_y < slot.stack_y || stack_y > slot.stack_bottom() {
            return None;
        }
        let rect = self.page_screen_rect(idx, zoom, pan);
        rect.contains(screen_pos).then_some(idx)
    }

    /// Returns the page covering the viewport's vertical center, or the nearest page across a gap.
    #[must_use]
    pub(crate) fn dominant_page_for_viewport(
        &self,
        avail: Rect,
        zoom: f32,
        pan: [f64; 2],
    ) -> usize {
        if self.slots.is_empty() {
            return 0;
        }
        if !avail.is_positive() {
            return self.active_index.min(self.slots.len() - 1);
        }
        let mid_y = self.screen_y_to_stack_y(f64::from(avail.center().y), zoom, pan);
        if !mid_y.is_finite() {
            return self.active_index.min(self.slots.len() - 1);
        }
        let idx = self
            .slots
            .partition_point(|slot| slot.stack_bottom() < mid_y);
        if idx >= self.slots.len() {
            return self.slots.len() - 1;
        }
        let curr = self.slots[idx];
        if mid_y >= curr.stack_y || idx == 0 {
            return curr.index;
        }
        let prev = self.slots[idx - 1];
        if (mid_y - prev.center_y()).abs() <= (curr.center_y() - mid_y).abs() {
            prev.index
        } else {
            curr.index
        }
    }

    /// Clamps `pan` so the page stack stays reachable inside `avail` during interactive scrolling.
    #[must_use]
    pub(crate) fn clamp_pan_to_stack(&self, avail: Rect, zoom: f32, pan: [f64; 2]) -> [f64; 2] {
        if self.slots.is_empty() || !avail.is_positive() {
            return pan;
        }
        let scale = f64::from(sanitize_zoom(zoom));
        let active = self.active_slot();

        let stack_h_px = self.total_height * scale;
        let overscroll_y = f64::from((avail.height() * 0.5).max(64.0));
        let max_origin_y = f64::from(avail.top()) + overscroll_y;
        let min_origin_y = f64::from(avail.bottom()) - overscroll_y - stack_h_px;
        let (y_lo, y_hi) = if min_origin_y <= max_origin_y {
            (min_origin_y, max_origin_y)
        } else {
            let center_y = f64::from(avail.center().y) - stack_h_px * 0.5;
            (center_y, center_y)
        };
        let stack_origin_y = pan[1] - active.stack_y * scale;
        let clamped_origin_y = if stack_origin_y.is_finite() {
            stack_origin_y.clamp(y_lo, y_hi)
        } else {
            f64::from(avail.top())
        };
        let next_pan_y = clamped_origin_y + active.stack_y * scale;

        let half_max_w_px = self.max_width * 0.5 * scale;
        let overscroll_x = f64::from((avail.width() * 0.5).max(64.0));
        let spine_x = pan[0] - active.stack_x * scale;
        let min_spine_x = f64::from(avail.left()) + overscroll_x - half_max_w_px;
        let max_spine_x = f64::from(avail.right()) - overscroll_x + half_max_w_px;
        let (x_lo, x_hi) = if min_spine_x <= max_spine_x {
            (min_spine_x, max_spine_x)
        } else {
            let center_x = f64::from(avail.center().x);
            (center_x, center_x)
        };
        let clamped_spine_x = if spine_x.is_finite() {
            spine_x.clamp(x_lo, x_hi)
        } else {
            f64::from(avail.center().x)
        };
        let next_pan_x = clamped_spine_x + active.stack_x * scale;

        [next_pan_x, next_pan_y]
    }
}

#[inline]
fn sanitize_zoom(zoom: f32) -> f32 {
    if zoom.is_finite() && zoom > 0.01 {
        zoom
    } else {
        1.0
    }
}

#[inline]
fn page_dims_f64(width: u32, height: u32) -> (f64, f64) {
    (f64::from(width.max(1)), f64::from(height.max(1)))
}

#[inline]
pub(crate) fn point_inside_page(pt: Point, width: u32, height: u32) -> bool {
    let (w, h) = page_dims_f64(width, height);
    pt.is_finite() && pt.x >= 0.0 && pt.y >= 0.0 && pt.x <= w && pt.y <= h
}

#[inline]
pub(crate) fn clamp_point_to_page(pt: Point, width: u32, height: u32) -> Point {
    let (w, h) = page_dims_f64(width, height);
    let x = if pt.x.is_finite() {
        pt.x.clamp(0.0, w)
    } else {
        0.0
    };
    let y = if pt.y.is_finite() {
        pt.y.clamp(0.0, h)
    } else {
        0.0
    };
    Point::new(x, y)
}

/// Computes where the directed segment `inside -> outside` exits `[0..width, 0..height]`.
#[must_use]
pub(crate) fn clip_segment_exit_to_page(
    inside: Point,
    outside: Point,
    width: u32,
    height: u32,
) -> Point {
    let (w, h) = page_dims_f64(width, height);
    let a = clamp_point_to_page(inside, width, height);
    if !outside.is_finite() {
        return a;
    }
    let dx = outside.x - a.x;
    let dy = outside.y - a.y;
    let mut t_exit = 1.0_f64;

    if dx > 1e-12 {
        t_exit = t_exit.min((w - a.x) / dx);
    } else if dx < -1e-12 {
        t_exit = t_exit.min((0.0 - a.x) / dx);
    }
    if dy > 1e-12 {
        t_exit = t_exit.min((h - a.y) / dy);
    } else if dy < -1e-12 {
        t_exit = t_exit.min((0.0 - a.y) / dy);
    }

    let t = if t_exit.is_finite() {
        t_exit.clamp(0.0, 1.0)
    } else {
        0.0
    };
    clamp_point_to_page(Point::new(a.x + dx * t, a.y + dy * t), width, height)
}

/// Clamps a drag translation so `start_bounds` stays inside `[0..width, 0..height]` when it fits,
/// or cannot be dragged further outside any side it already overhangs.
#[must_use]
pub(crate) fn clamp_translation_to_page(
    start_bounds: [f64; 4],
    raw_delta: [f64; 2],
    width: u32,
    height: u32,
) -> [f64; 2] {
    let (w, h) = page_dims_f64(width, height);
    let [bx, by, bw, bh] = start_bounds;
    if !(bx.is_finite() && by.is_finite() && bw.is_finite() && bh.is_finite()) {
        return [0.0, 0.0];
    }
    let raw_dx = if raw_delta[0].is_finite() {
        raw_delta[0]
    } else {
        0.0
    };
    let raw_dy = if raw_delta[1].is_finite() {
        raw_delta[1]
    } else {
        0.0
    };
    let dx = clamp_axis_translation(bx, bw.max(0.0), raw_dx, w);
    let dy = clamp_axis_translation(by, bh.max(0.0), raw_dy, h);
    [dx, dy]
}

fn clamp_axis_translation(start: f64, extent: f64, delta: f64, limit: f64) -> f64 {
    if extent <= limit {
        let min_d = -start;
        let max_d = limit - (start + extent);
        delta.clamp(min_d, max_d)
    } else {
        let start_over_lo = (-start).max(0.0);
        let start_over_hi = ((start + extent) - limit).max(0.0);
        let min_d = if start_over_lo > 0.0 {
            -start_over_hi
        } else {
            limit - (start + extent)
        };
        let max_d = if start_over_hi > 0.0 {
            start_over_lo
        } else {
            -start
        };
        if min_d <= max_d {
            delta.clamp(min_d, max_d)
        } else {
            delta.clamp(max_d, min_d)
        }
    }
}

/// Clamps shape endpoints and polygon vertices into `[0..width, 0..height]`.
#[allow(dead_code)]
pub(crate) fn clamp_shape_to_page(shape: &mut GeometricShape, width: u32, height: u32) {
    let p1 = clamp_point_to_page(Point::new(shape.x1, shape.y1), width, height);
    let p2 = clamp_point_to_page(Point::new(shape.x2, shape.y2), width, height);
    shape.x1 = p1.x;
    shape.y1 = p1.y;
    shape.x2 = p2.x;
    shape.y2 = p2.y;
    for pt in &mut shape.points {
        *pt = clamp_point_to_page(*pt, width, height);
    }
}

/// Clamps stroke samples into `[0..width, 0..height]`.
#[allow(dead_code)]
pub(crate) fn clamp_stroke_samples_to_page(samples: &mut [StrokeSample], width: u32, height: u32) {
    for sample in samples {
        let clamped = clamp_point_to_page(sample.point(), width, height);
        sample.x = clamped.x;
        sample.y = clamped.y;
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use super::*;

    #[test]
    fn mixed_size_stack_centers_pages_and_switches_active_page_without_jump() {
        let mut doc = Document::new(800, 1000);
        doc.add_page(None, None).expect("add page 2");
        doc.add_page(None, None).expect("add page 3");
        assert!(doc.select_page(0));
        doc.pages[1].width = 1200;
        doc.pages[1].height = 600;
        doc.pages[2].width = 600;
        doc.pages[2].height = 900;

        let layout = StackedPageLayout::from_doc(&doc);
        assert_eq!(layout.slots.len(), 3);
        assert_eq!(layout.max_width, 1200.0);
        assert_eq!(layout.slots[0].stack_x, -400.0);
        assert_eq!(layout.slots[1].stack_x, -600.0);
        assert_eq!(layout.slots[2].stack_x, -300.0);
        assert_eq!(layout.slots[0].stack_y, 0.0);
        assert_eq!(layout.slots[1].stack_y, 1000.0 + PAGE_STACK_GAP_PT);
        assert_eq!(
            layout.slots[2].stack_y,
            1000.0 + PAGE_STACK_GAP_PT + 600.0 + PAGE_STACK_GAP_PT
        );

        let zoom = 0.5_f32;
        let pan0 = [300.0, 120.0];
        let rects_before: Vec<Rect> = (0..3)
            .map(|i| layout.page_screen_rect(i, zoom, pan0))
            .collect();

        let pan1 = layout.pan_for_page_switch(0, 1, zoom, pan0);
        let mut layout1 = layout.clone();
        layout1.active_index = 1;
        for (i, before) in rects_before.iter().enumerate() {
            let after = layout1.page_screen_rect(i, zoom, pan1);
            assert!((before.left() - after.left()).abs() < 1e-4);
            assert!((before.top() - after.top()).abs() < 1e-4);
            assert!((before.width() - after.width()).abs() < 1e-4);
            assert!((before.height() - after.height()).abs() < 1e-4);
        }
    }

    #[test]
    fn visible_range_hit_test_and_dominant_page_use_exact_stack_bounds() {
        let mut doc = Document::new(800, 1000);
        for _ in 0..49 {
            doc.add_page(None, None).expect("add page");
        }
        assert!(doc.select_page(0));
        let layout = StackedPageLayout::from_doc(&doc);
        let avail = Rect::from_min_size(pos2(0.0, 0.0), egui::vec2(1000.0, 800.0));
        let zoom = 1.0_f32;
        let pan = [100.0, 20.0];

        let vis = layout.visible_page_range(avail, zoom, pan, 0.0);
        assert_eq!(vis, 0..1);
        assert_eq!(
            layout.hit_page_at_screen_pos(pos2(500.0, 100.0), zoom, pan),
            Some(0)
        );
        assert_eq!(
            layout.hit_page_at_screen_pos(pos2(50.0, 100.0), zoom, pan),
            None
        );
        assert_eq!(
            layout.hit_page_at_screen_pos(pos2(500.0, 1030.0), zoom, pan),
            None
        );
        assert_eq!(
            layout.hit_page_at_screen_pos(pos2(500.0, 1060.0), zoom, pan),
            Some(1)
        );

        let pan_page5 = [100.0, -(5.0 * (1000.0 + PAGE_STACK_GAP_PT)) + 20.0];
        let vis5 = layout.visible_page_range(avail, zoom, pan_page5, 0.0);
        assert_eq!(vis5, 5..6);
        assert_eq!(layout.dominant_page_for_viewport(avail, zoom, pan_page5), 5);
    }

    #[test]
    fn pan_clamp_keeps_stack_reachable_without_drifting_away() {
        let mut doc = Document::new(800, 1000);
        doc.add_page(None, None).expect("add page");
        assert!(doc.select_page(0));
        let layout = StackedPageLayout::from_doc(&doc);
        let avail = Rect::from_min_size(pos2(0.0, 0.0), egui::vec2(1000.0, 800.0));
        let far_up = layout.clamp_pan_to_stack(avail, 1.0, [100.0, -50_000.0]);
        assert!(far_up[1] > -5000.0);
        let far_down = layout.clamp_pan_to_stack(avail, 1.0, [100.0, 50_000.0]);
        assert!(far_down[1] <= 401.0);
    }

    #[test]
    fn clip_segment_exit_hits_exact_page_border() {
        let right =
            clip_segment_exit_to_page(Point::new(700.0, 100.0), Point::new(900.0, 200.0), 800, 600);
        assert!((right.x - 800.0).abs() < 1e-6);
        assert!((right.y - 150.0).abs() < 1e-6);

        let top =
            clip_segment_exit_to_page(Point::new(100.0, 50.0), Point::new(200.0, -50.0), 800, 600);
        assert!((top.x - 150.0).abs() < 1e-6);
        assert!((top.y - 0.0).abs() < 1e-6);

        let nan_safe = clip_segment_exit_to_page(
            Point::new(100.0, 50.0),
            Point::new(f64::NAN, f64::INFINITY),
            800,
            600,
        );
        assert_eq!(nan_safe, Point::new(100.0, 50.0));
    }

    #[test]
    fn clamp_translation_keeps_fitting_selection_inside_page() {
        let clamped =
            clamp_translation_to_page([100.0, 100.0, 200.0, 150.0], [900.0, -300.0], 800, 600);
        assert!((clamped[0] - 500.0).abs() < 1e-6);
        assert!((clamped[1] - (-100.0)).abs() < 1e-6);
    }
}
