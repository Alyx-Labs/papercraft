//! Focused modal bodies for creating notebooks and editing notebook metadata.

use std::sync::Arc;

use egui::{Color32, CornerRadius, Margin, Rect, RichText, Sense, Stroke, StrokeKind, Vec2, pos2};
use papercraft_color::Color;
#[cfg(test)]
use papercraft_doc::UiTheme;
use papercraft_doc::{NotebookCover, PaperColor, PaperTemplate, ResolvedPaperColors};
use serde_json::json;

use crate::PaperCraftApp;
use crate::color_picker::{paint_hue_bar_picker, paint_sv_square_picker};
use crate::icons::{
    Icon, SwitchLayout, SwitchOption, chip_close_button, compact_icon_button, paint_icon,
    segmented_switch, toggle_switch_row,
};
use crate::library_folders::{
    FolderPickerDrafts, commit_pending_picker_folder, known_library_folders,
};
use crate::modal::{self, danger_action_button, primary_action_button, secondary_action_button};
use crate::page_format_picker::PageFormatDraft;
use crate::theme::{Tokens, to_color32};

pub(crate) const CUSTOM_COVER_QUICK_HEXES: &[(&str, &str)] = &[
    ("Cobalt Blue", "#1D4ED8"),
    ("Deep Teal", "#0F766E"),
    ("Forest Pine", "#15803D"),
    ("Warm Amber", "#B45309"),
    ("Crimson Berry", "#BE123C"),
    ("Royal Violet", "#7C3AED"),
    ("Dusty Rose", "#DB2777"),
    ("Midnight Ink", "#111827"),
];

/// Interactive draft state for choosing a custom RGB notebook cover color.
#[derive(Clone, Debug)]
pub struct CoverColorDraftState {
    pub open: bool,
    /// `[hue (0..=1), saturation (0..=1), value (0..=1)]`.
    pub hsv: [f32; 3],
    pub hex_draft: String,
}

impl Default for CoverColorDraftState {
    fn default() -> Self {
        Self::from_cover(NotebookCover::ClassicNavy)
    }
}

impl CoverColorDraftState {
    /// Initializes a draft from `cover`, opening the inline color studio for custom covers.
    pub fn from_cover(cover: NotebookCover) -> Self {
        let primary = cover.primary_color().with_alpha(1.0);
        Self {
            open: cover.is_custom(),
            hsv: primary.to_hsv(),
            hex_draft: primary.to_hex(),
        }
    }

    /// Synchronizes draft state from `cover`, expanding the studio only when `cover` is custom.
    pub fn sync_from_cover(&mut self, cover: NotebookCover) {
        self.set_color(cover.primary_color());
        self.open = cover.is_custom();
    }

    pub fn set_color(&mut self, color: Color) {
        let opaque = color.with_alpha(1.0);
        self.hsv = opaque.to_hsv();
        self.hex_draft = opaque.to_hex();
    }

    pub fn current_color(&self) -> Color {
        Color::from_hsv(self.hsv[0], self.hsv[1], self.hsv[2], 1.0)
    }

    pub fn current_cover(&self) -> NotebookCover {
        NotebookCover::from_color(self.current_color())
    }
}

fn color32_luma(c: Color32) -> f32 {
    0.299 * (f32::from(c.r()) / 255.0)
        + 0.587 * (f32::from(c.g()) / 255.0)
        + 0.114 * (f32::from(c.b()) / 255.0)
}

fn ensure_preview_line_contrast(bg: Color32, line: Color32) -> Color32 {
    let bg_luma = color32_luma(bg);
    let line_luma = color32_luma(line);
    if (bg_luma - line_luma).abs() >= 0.16 {
        return line;
    }
    if bg_luma < 0.45 {
        crate::motion::lerp_color(line, Color32::from_rgb(0xA6, 0xB2, 0xC6), 0.32)
    } else {
        crate::motion::lerp_color(line, Color32::from_rgb(0x74, 0x82, 0x98), 0.24)
    }
}

#[derive(Clone)]
struct PreviewPainter {
    p: egui::Painter,
    center: egui::Pos2,
    turns: i32,
}

impl PreviewPainter {
    fn new(p: &egui::Painter, center: egui::Pos2, turns: i32) -> Self {
        Self {
            p: p.clone(),
            center,
            turns: turns.rem_euclid(4),
        }
    }

    fn rot_pt(&self, pt: egui::Pos2) -> egui::Pos2 {
        let d = pt - self.center;
        let r = match self.turns {
            1 => Vec2::new(-d.y, d.x),
            2 => Vec2::new(-d.x, -d.y),
            3 => Vec2::new(d.y, -d.x),
            _ => d,
        };
        self.center + r
    }

    fn rot_rect(&self, rect: Rect) -> Rect {
        Rect::from_two_pos(self.rot_pt(rect.min), self.rot_pt(rect.max))
    }

    fn rect_stroke(
        &self,
        rect: Rect,
        corner_radius: impl Into<egui::CornerRadius>,
        stroke: Stroke,
        kind: StrokeKind,
    ) {
        self.p
            .rect_stroke(self.rot_rect(rect), corner_radius, stroke, kind);
    }

    fn line_segment(&self, points: [egui::Pos2; 2], stroke: Stroke) {
        self.p
            .line_segment([self.rot_pt(points[0]), self.rot_pt(points[1])], stroke);
    }

    fn circle_filled(&self, center: egui::Pos2, radius: f32, fill: Color32) {
        self.p.circle_filled(self.rot_pt(center), radius, fill);
    }

    fn with_clip_rect(&self, rect: Rect) -> Self {
        Self {
            p: self.p.with_clip_rect(self.rot_rect(rect)),
            center: self.center,
            turns: self.turns,
        }
    }
}

/// Paints a miniature paper sheet with background tint and scaled ruling lines.
pub(crate) fn paint_paper_preview_colors(
    p: &egui::Painter,
    rect: Rect,
    template: PaperTemplate,
    colors: ResolvedPaperColors,
    border: Color32,
) {
    paint_paper_preview_colors_rotated(p, rect, template, colors, border, 0);
}

/// Paints a miniature paper sheet rotated clockwise by `quarter_turns` 90° steps.
pub(crate) fn paint_paper_preview_colors_rotated(
    p: &egui::Painter,
    rect: Rect,
    template: PaperTemplate,
    colors: ResolvedPaperColors,
    border: Color32,
    quarter_turns: i32,
) {
    let turns = quarter_turns.rem_euclid(4);
    let unrot_size = if turns % 2 == 1 {
        Vec2::new(rect.height(), rect.width())
    } else {
        rect.size()
    };
    let unrot_rect = Rect::from_center_size(rect.center(), unrot_size);
    let rp = PreviewPainter::new(p, rect.center(), turns);

    let bg = to_color32(colors.background);
    let line = ensure_preview_line_contrast(bg, to_color32(colors.line));
    let margin = to_color32(colors.margin);

    let radius = crate::squircle::PAGE_PREVIEW_CORNER_RADIUS;
    let fill_rect = rect.shrink(0.5);
    if fill_rect.is_positive() {
        crate::squircle::paint_rounded_rect_filled(p, fill_rect, [(radius - 0.5).max(0.0); 4], bg);
    }

    let left = unrot_rect.left() + 4.0;
    let right = unrot_rect.right() - 4.0;
    let top = unrot_rect.top() + 5.0;
    let bottom = unrot_rect.bottom() - 5.0;

    match template {
        PaperTemplate::Blank => {
            let fold = (unrot_rect.width() * 0.17).clamp(5.0, 9.0);
            let corner = pos2(unrot_rect.right() - fold, unrot_rect.top() + fold);
            rp.line_segment(
                [
                    pos2(unrot_rect.right() - fold, unrot_rect.top() + 1.0),
                    corner,
                ],
                Stroke::new(0.85, line),
            );
            rp.line_segment(
                [
                    corner,
                    pos2(unrot_rect.right() - 1.0, unrot_rect.top() + fold),
                ],
                Stroke::new(0.85, line),
            );
        }
        PaperTemplate::RuledNarrow => {
            paint_horizontal_rules(&rp, left, right, top + 5.0, bottom, 4.8, line);
            let mx = unrot_rect.left() + unrot_rect.width() * 0.20;
            rp.line_segment(
                [
                    pos2(mx, unrot_rect.top() + 2.0),
                    pos2(mx, unrot_rect.bottom() - 2.0),
                ],
                Stroke::new(0.95, margin),
            );
        }
        PaperTemplate::RuledWide => {
            paint_horizontal_rules(&rp, left, right, top + 7.5, bottom, 8.2, line);
            let mx = unrot_rect.left() + unrot_rect.width() * 0.20;
            rp.line_segment(
                [
                    pos2(mx, unrot_rect.top() + 2.0),
                    pos2(mx, unrot_rect.bottom() - 2.0),
                ],
                Stroke::new(0.95, margin),
            );
        }
        PaperTemplate::Grid => {
            paint_horizontal_rules(&rp, left, right, top + 4.0, bottom, 6.4, line);
            let mut x = left + 4.0;
            while x < right - 1.0 {
                rp.line_segment([pos2(x, top), pos2(x, bottom)], Stroke::new(0.75, line));
                x += 6.4;
            }
        }
        PaperTemplate::Dotted => {
            let mut y = top + 4.0;
            while y < bottom - 1.0 {
                let mut x = left + 3.0;
                while x < right - 1.0 {
                    rp.circle_filled(pos2(x, y), 1.05, line);
                    x += 6.4;
                }
                y += 6.4;
            }
        }
        PaperTemplate::Cornell => {
            let header_y = unrot_rect.top() + unrot_rect.height() * 0.19;
            let footer_y = unrot_rect.bottom() - unrot_rect.height() * 0.21;
            let cue_x = unrot_rect.left() + unrot_rect.width() * 0.30;
            rp.line_segment(
                [pos2(left, header_y), pos2(right, header_y)],
                Stroke::new(0.95, margin),
            );
            rp.line_segment(
                [pos2(left, footer_y), pos2(right, footer_y)],
                Stroke::new(0.95, margin),
            );
            rp.line_segment(
                [pos2(cue_x, header_y), pos2(cue_x, footer_y)],
                Stroke::new(0.95, margin),
            );
            paint_horizontal_rules(
                &rp,
                cue_x + 3.0,
                right,
                header_y + 4.5,
                footer_y - 2.0,
                5.0,
                line,
            );
        }
        PaperTemplate::Isometric => {
            let p_clip = rp.with_clip_rect(unrot_rect.shrink(2.0));
            let step_x = 9.0_f32;
            let mut x = left + 4.0;
            while x < right - 1.0 {
                p_clip.line_segment([pos2(x, top), pos2(x, bottom)], Stroke::new(0.65, line));
                x += step_x;
            }
            let dy = (right - left) * 0.577;
            let mut y = top - dy;
            while y <= bottom + dy {
                p_clip.line_segment(
                    [pos2(left, y), pos2(right, y + dy)],
                    Stroke::new(0.65, line),
                );
                p_clip.line_segment(
                    [pos2(left, y), pos2(right, y - dy)],
                    Stroke::new(0.65, line),
                );
                y += 10.4;
            }
        }
        PaperTemplate::MusicStaff => {
            let mut staff_y = top + 3.0;
            while staff_y + 10.0 <= bottom {
                for l in 0..5 {
                    let ly = staff_y + l as f32 * 2.2;
                    rp.line_segment([pos2(left, ly), pos2(right, ly)], Stroke::new(0.65, line));
                }
                rp.line_segment(
                    [pos2(left, staff_y), pos2(left, staff_y + 8.8)],
                    Stroke::new(0.85, margin),
                );
                rp.line_segment(
                    [pos2(right, staff_y), pos2(right, staff_y + 8.8)],
                    Stroke::new(0.85, margin),
                );
                staff_y += 16.5;
            }
        }
        PaperTemplate::WeeklyPlanner => {
            let head_y = top + 5.0;
            rp.line_segment(
                [pos2(left, head_y), pos2(right, head_y)],
                Stroke::new(1.0, margin),
            );
            let box_rect = Rect::from_min_max(pos2(left, head_y + 3.0), pos2(right, bottom));
            rp.rect_stroke(box_rect, 1.0, Stroke::new(0.85, margin), StrokeKind::Inside);
            rp.line_segment(
                [
                    pos2(box_rect.center().x, box_rect.top()),
                    pos2(box_rect.center().x, box_rect.bottom()),
                ],
                Stroke::new(0.75, margin),
            );
            for r in 1..4 {
                let y = box_rect.top() + box_rect.height() * (r as f32 / 4.0);
                rp.line_segment([pos2(left, y), pos2(right, y)], Stroke::new(0.75, line));
            }
        }
        PaperTemplate::MonthlyPlanner => {
            let head_y = top + 5.0;
            rp.line_segment(
                [pos2(left, head_y), pos2(right, head_y)],
                Stroke::new(1.0, margin),
            );
            let grid_bottom = bottom - 9.0;
            let cw = (right - left) / 7.0;
            for c in 0..=7 {
                let x = left + c as f32 * cw;
                rp.line_segment(
                    [pos2(x, head_y + 3.0), pos2(x, grid_bottom)],
                    Stroke::new(0.65, line),
                );
            }
            let rh = (grid_bottom - (head_y + 3.0)) / 5.0;
            for r in 0..=5 {
                let y = head_y + 3.0 + r as f32 * rh;
                rp.line_segment([pos2(left, y), pos2(right, y)], Stroke::new(0.65, line));
            }
            rp.line_segment(
                [pos2(left, bottom - 3.0), pos2(right, bottom - 3.0)],
                Stroke::new(0.75, line),
            );
        }
        PaperTemplate::Checklist => {
            let head_y = top + 5.0;
            rp.line_segment(
                [pos2(left, head_y), pos2(right, head_y)],
                Stroke::new(1.0, margin),
            );
            let div_x = left + 8.0;
            rp.line_segment(
                [pos2(div_x, head_y), pos2(div_x, bottom)],
                Stroke::new(0.85, margin),
            );
            let mut y = head_y + 7.5;
            while y < bottom {
                rp.line_segment([pos2(left, y), pos2(right, y)], Stroke::new(0.7, line));
                let bx = Rect::from_min_size(pos2(left + 1.5, y - 5.5), Vec2::splat(4.0));
                rp.rect_stroke(bx, 0.5, Stroke::new(0.75, margin), StrokeKind::Inside);
                y += 7.5;
            }
        }
        PaperTemplate::RuledPlain => {
            paint_horizontal_rules(&rp, left, right, top + 5.0, bottom, 6.2, line);
        }
        PaperTemplate::EngineeringGrid => {
            paint_preview_engineering_grid(&rp, [left, top, right, bottom], line, margin);
        }
        PaperTemplate::CrossGrid => {
            paint_preview_cross_grid(&rp, [left, top, right, bottom], line);
        }
        PaperTemplate::MeetingNotes => {
            paint_preview_meeting_notes(&rp, [left, top, right, bottom], line, margin);
        }
        PaperTemplate::CornellGrid => {
            paint_preview_cornell_grid(&rp, unrot_rect, [left, right], line, margin);
        }
        PaperTemplate::TwoColumn => {
            paint_preview_two_column(&rp, [left, top, right, bottom], line, margin);
        }
        PaperTemplate::HandwritingGuide => {
            paint_preview_handwriting_guide(&rp, [left, top, right, bottom], line, margin);
        }
        PaperTemplate::CharacterGrid => {
            paint_preview_character_grid(&rp, [left, top, right, bottom], line, margin);
        }
        PaperTemplate::DailyPlanner => {
            paint_preview_daily_planner(&rp, [left, top, right, bottom], line, margin);
        }
        PaperTemplate::HabitTracker => {
            paint_preview_habit_tracker(&rp, [left, top, right, bottom], line, margin);
        }
        PaperTemplate::PriorityMatrix => {
            paint_preview_priority_matrix(&rp, [left, top, right, bottom], line, margin);
        }
        PaperTemplate::KanbanBoard => {
            paint_preview_kanban_board(&rp, [left, top, right, bottom], line, margin);
        }
        PaperTemplate::HexGrid => {
            paint_preview_hex_grid(&rp, unrot_rect, [left, top, right, bottom], line);
        }
        PaperTemplate::GuitarTab => {
            paint_preview_guitar_tab(&rp, [left, top, right, bottom], line, margin);
        }
        PaperTemplate::Storyboard => {
            paint_preview_storyboard(&rp, [left, top, right, bottom], line, margin);
        }
        PaperTemplate::CoordinateGrid => {
            paint_preview_coordinate_grid(&rp, [left, top, right, bottom], line, margin);
        }
    }

    if border.a() > 0 {
        crate::squircle::paint_rounded_rect_border(p, rect, [radius; 4], Stroke::new(1.0, border));
    }
}

fn paint_horizontal_rules(
    p: &PreviewPainter,
    left: f32,
    right: f32,
    start_y: f32,
    end_y: f32,
    step: f32,
    color: Color32,
) {
    let mut y = start_y;
    while y < end_y {
        p.line_segment([pos2(left, y), pos2(right, y)], Stroke::new(0.8, color));
        y += step;
    }
}

fn paint_preview_engineering_grid(
    rp: &PreviewPainter,
    bounds: [f32; 4],
    line: Color32,
    margin: Color32,
) {
    let [left, top, right, bottom] = bounds;
    let step = 4.2_f32;
    let mut col = 1_u32;
    while left + col as f32 * step < right - 1.0 {
        let x = left + col as f32 * step;
        let major = col.is_multiple_of(4);
        let stroke = if major {
            Stroke::new(0.9, margin)
        } else {
            Stroke::new(0.55, line)
        };
        rp.line_segment([pos2(x, top), pos2(x, bottom)], stroke);
        col += 1;
    }
    let mut row = 1_u32;
    while top + row as f32 * step < bottom - 1.0 {
        let y = top + row as f32 * step;
        let major = row.is_multiple_of(4);
        let stroke = if major {
            Stroke::new(0.9, margin)
        } else {
            Stroke::new(0.55, line)
        };
        rp.line_segment([pos2(left, y), pos2(right, y)], stroke);
        row += 1;
    }
}

fn paint_preview_cross_grid(rp: &PreviewPainter, bounds: [f32; 4], line: Color32) {
    let [left, top, right, bottom] = bounds;
    let step = 8.0_f32;
    let arm = 1.6_f32;
    let mut y = top + 5.0;
    while y < bottom - 2.0 {
        let mut x = left + 4.0;
        while x < right - 2.0 {
            rp.line_segment(
                [pos2(x - arm, y), pos2(x + arm, y)],
                Stroke::new(0.75, line),
            );
            rp.line_segment(
                [pos2(x, y - arm), pos2(x, y + arm)],
                Stroke::new(0.75, line),
            );
            x += step;
        }
        y += step;
    }
}

fn paint_preview_meeting_notes(
    rp: &PreviewPainter,
    bounds: [f32; 4],
    line: Color32,
    margin: Color32,
) {
    let [left, top, right, bottom] = bounds;
    let h = (bottom - top).max(1.0);
    let head_y = top + h * 0.14;
    let meta_y = top + h * 0.28;
    let actions_y = top + h * 0.72;
    rp.line_segment(
        [pos2(left, head_y), pos2(right, head_y)],
        Stroke::new(1.0, margin),
    );
    rp.line_segment(
        [pos2(left, meta_y), pos2(right, meta_y)],
        Stroke::new(0.85, margin),
    );
    paint_horizontal_rules(rp, left, right, meta_y + 5.0, actions_y - 2.0, 5.2, line);
    rp.line_segment(
        [pos2(left, actions_y), pos2(right, actions_y)],
        Stroke::new(0.9, margin),
    );
    let mut y = actions_y + 6.5;
    while y < bottom {
        let bx = Rect::from_min_size(pos2(left + 0.5, y - 3.5), Vec2::splat(3.2));
        rp.rect_stroke(bx, 0.4, Stroke::new(0.7, margin), StrokeKind::Inside);
        rp.line_segment(
            [pos2(left + 5.5, y), pos2(right, y)],
            Stroke::new(0.7, line),
        );
        y += 6.5;
    }
}

fn paint_preview_cornell_grid(
    rp: &PreviewPainter,
    unrot_rect: Rect,
    lr: [f32; 2],
    line: Color32,
    margin: Color32,
) {
    let [left, right] = lr;
    let header_y = unrot_rect.top() + unrot_rect.height() * 0.19;
    let footer_y = unrot_rect.bottom() - unrot_rect.height() * 0.21;
    let cue_x = unrot_rect.left() + unrot_rect.width() * 0.30;
    rp.line_segment(
        [pos2(left, header_y), pos2(right, header_y)],
        Stroke::new(0.95, margin),
    );
    rp.line_segment(
        [pos2(left, footer_y), pos2(right, footer_y)],
        Stroke::new(0.95, margin),
    );
    rp.line_segment(
        [pos2(cue_x, header_y), pos2(cue_x, footer_y)],
        Stroke::new(0.95, margin),
    );
    let step = 5.4_f32;
    let mut gx = cue_x + step;
    while gx < right - 1.0 {
        rp.line_segment(
            [pos2(gx, header_y), pos2(gx, footer_y)],
            Stroke::new(0.6, line),
        );
        gx += step;
    }
    let mut gy = header_y + step;
    while gy < footer_y - 1.0 {
        rp.line_segment([pos2(cue_x, gy), pos2(right, gy)], Stroke::new(0.6, line));
        gy += step;
    }
    paint_horizontal_rules(
        rp,
        left,
        right,
        footer_y + 5.0,
        unrot_rect.bottom() - 4.0,
        5.2,
        line,
    );
}

fn paint_preview_two_column(rp: &PreviewPainter, bounds: [f32; 4], line: Color32, margin: Color32) {
    let [left, top, right, bottom] = bounds;
    let head_y = top + 6.0;
    let mid_x = (left + right) * 0.5;
    rp.line_segment(
        [pos2(left, head_y), pos2(right, head_y)],
        Stroke::new(0.95, margin),
    );
    rp.line_segment(
        [pos2(mid_x, head_y), pos2(mid_x, bottom)],
        Stroke::new(0.9, margin),
    );
    paint_horizontal_rules(rp, left, mid_x - 2.0, head_y + 5.5, bottom, 5.6, line);
    paint_horizontal_rules(rp, mid_x + 2.0, right, head_y + 5.5, bottom, 5.6, line);
}

fn paint_preview_handwriting_guide(
    rp: &PreviewPainter,
    bounds: [f32; 4],
    line: Color32,
    margin: Color32,
) {
    let [left, top, right, bottom] = bounds;
    let mut y = top + 3.0;
    while y + 10.5 <= bottom {
        rp.line_segment([pos2(left, y), pos2(right, y)], Stroke::new(0.6, line));
        let mid_y = y + 3.5;
        let mut dx = left;
        while dx < right - 1.5 {
            let x2 = (dx + 2.4).min(right);
            rp.line_segment([pos2(dx, mid_y), pos2(x2, mid_y)], Stroke::new(0.6, line));
            dx += 4.6;
        }
        rp.line_segment(
            [pos2(left, y + 7.5), pos2(right, y + 7.5)],
            Stroke::new(0.9, margin),
        );
        rp.line_segment(
            [pos2(left, y + 10.5), pos2(right, y + 10.5)],
            Stroke::new(0.6, line),
        );
        y += 15.0;
    }
}

fn paint_preview_character_grid(
    rp: &PreviewPainter,
    bounds: [f32; 4],
    line: Color32,
    margin: Color32,
) {
    let [left, top, right, bottom] = bounds;
    let cell = 10.5_f32;
    let pitch = 13.0_f32;
    let mut y = top + 2.0;
    while y + cell <= bottom {
        let mut x = left + 1.5;
        while x + cell <= right {
            let bx = Rect::from_min_size(pos2(x, y), Vec2::splat(cell));
            rp.rect_stroke(bx, 0.3, Stroke::new(0.8, margin), StrokeKind::Inside);
            rp.line_segment(
                [
                    pos2(x + 1.5, y + cell * 0.5),
                    pos2(x + cell - 1.5, y + cell * 0.5),
                ],
                Stroke::new(0.55, line),
            );
            rp.line_segment(
                [
                    pos2(x + cell * 0.5, y + 1.5),
                    pos2(x + cell * 0.5, y + cell - 1.5),
                ],
                Stroke::new(0.55, line),
            );
            x += pitch;
        }
        y += pitch;
    }
}

fn paint_preview_daily_planner(
    rp: &PreviewPainter,
    bounds: [f32; 4],
    line: Color32,
    margin: Color32,
) {
    let [left, top, right, bottom] = bounds;
    let head_y = top + 5.0;
    let split_x = left + (right - left) * 0.48;
    rp.line_segment(
        [pos2(left, head_y), pos2(right, head_y)],
        Stroke::new(1.0, margin),
    );
    rp.line_segment(
        [pos2(split_x, head_y + 2.0), pos2(split_x, bottom)],
        Stroke::new(0.85, margin),
    );
    paint_horizontal_rules(
        rp,
        left + 5.0,
        split_x - 2.0,
        head_y + 6.0,
        bottom,
        4.8,
        line,
    );
    let mid_y = head_y + (bottom - head_y) * 0.52;
    rp.line_segment(
        [pos2(split_x + 2.0, mid_y), pos2(right, mid_y)],
        Stroke::new(0.8, margin),
    );
    let mut ty = head_y + 7.5;
    while ty < mid_y - 2.0 {
        let bx = Rect::from_min_size(pos2(split_x + 2.5, ty - 3.0), Vec2::splat(3.0));
        rp.rect_stroke(bx, 0.3, Stroke::new(0.65, margin), StrokeKind::Inside);
        rp.line_segment(
            [pos2(split_x + 7.0, ty), pos2(right, ty)],
            Stroke::new(0.65, line),
        );
        ty += 6.2;
    }
    paint_horizontal_rules(rp, split_x + 2.5, right, mid_y + 5.0, bottom, 5.2, line);
}

fn paint_preview_habit_tracker(
    rp: &PreviewPainter,
    bounds: [f32; 4],
    line: Color32,
    margin: Color32,
) {
    let [left, top, right, bottom] = bounds;
    let head_y = top + 5.0;
    let grid_top = head_y + 3.0;
    let grid_bottom = bottom - 4.0;
    let split_x = left + (right - left) * 0.30;
    rp.line_segment(
        [pos2(left, head_y), pos2(right, head_y)],
        Stroke::new(1.0, margin),
    );
    let grid_rect = Rect::from_min_max(pos2(left, grid_top), pos2(right, grid_bottom));
    rp.rect_stroke(grid_rect, 0.6, Stroke::new(0.8, margin), StrokeKind::Inside);
    rp.line_segment(
        [pos2(split_x, grid_top), pos2(split_x, grid_bottom)],
        Stroke::new(0.8, margin),
    );
    let cols = 8;
    let cw = (right - split_x) / cols as f32;
    for c in 1..cols {
        let x = split_x + c as f32 * cw;
        rp.line_segment(
            [pos2(x, grid_top), pos2(x, grid_bottom)],
            Stroke::new(0.55, line),
        );
    }
    let rows = 6;
    let rh = (grid_bottom - grid_top) / rows as f32;
    for r in 1..rows {
        let y = grid_top + r as f32 * rh;
        rp.line_segment([pos2(left, y), pos2(right, y)], Stroke::new(0.6, line));
    }
}

fn paint_preview_priority_matrix(
    rp: &PreviewPainter,
    bounds: [f32; 4],
    line: Color32,
    margin: Color32,
) {
    let [left, top, right, bottom] = bounds;
    let head_y = top + 5.0;
    let grid_top = head_y + 3.0;
    let mid_x = (left + right) * 0.5;
    let mid_y = (grid_top + bottom) * 0.5;
    rp.line_segment(
        [pos2(left, head_y), pos2(right, head_y)],
        Stroke::new(1.0, margin),
    );
    let grid_rect = Rect::from_min_max(pos2(left, grid_top), pos2(right, bottom));
    rp.rect_stroke(
        grid_rect,
        0.6,
        Stroke::new(0.85, margin),
        StrokeKind::Inside,
    );
    rp.line_segment(
        [pos2(mid_x, grid_top), pos2(mid_x, bottom)],
        Stroke::new(0.85, margin),
    );
    rp.line_segment(
        [pos2(left, mid_y), pos2(right, mid_y)],
        Stroke::new(0.85, margin),
    );
    for (qx0, qx1) in [(left + 2.0, mid_x - 2.0), (mid_x + 2.0, right - 2.0)] {
        paint_horizontal_rules(rp, qx0, qx1, grid_top + 6.0, mid_y - 2.0, 5.2, line);
        paint_horizontal_rules(rp, qx0, qx1, mid_y + 6.0, bottom - 2.0, 5.2, line);
    }
}

fn paint_preview_kanban_board(
    rp: &PreviewPainter,
    bounds: [f32; 4],
    line: Color32,
    margin: Color32,
) {
    let [left, top, right, bottom] = bounds;
    let head_y = top + 5.0;
    let board_top = head_y + 3.0;
    rp.line_segment(
        [pos2(left, head_y), pos2(right, head_y)],
        Stroke::new(1.0, margin),
    );
    let gap = 2.5_f32;
    let col_w = ((right - left) - 2.0 * gap) / 3.0;
    for c in 0..3 {
        let x0 = left + c as f32 * (col_w + gap);
        let x1 = x0 + col_w;
        let col_rect = Rect::from_min_max(pos2(x0, board_top), pos2(x1, bottom));
        rp.rect_stroke(col_rect, 0.6, Stroke::new(0.8, margin), StrokeKind::Inside);
        rp.line_segment(
            [pos2(x0, board_top + 5.0), pos2(x1, board_top + 5.0)],
            Stroke::new(0.75, margin),
        );
        let mut cy = board_top + 14.0;
        while cy < bottom - 4.0 {
            rp.line_segment(
                [pos2(x0 + 1.5, cy), pos2(x1 - 1.5, cy)],
                Stroke::new(0.6, line),
            );
            cy += 11.0;
        }
    }
}

fn paint_preview_hex_grid(rp: &PreviewPainter, unrot_rect: Rect, bounds: [f32; 4], line: Color32) {
    let [left, top, right, bottom] = bounds;
    let p_clip = rp.with_clip_rect(unrot_rect.shrink(2.0));
    let r = 5.4_f32;
    let hex_w = 3.0_f32.sqrt() * r;
    let half_w = hex_w * 0.5;
    let row_step = 1.5 * r;
    let mut row = -1_i32;
    while (row as f32) * row_step <= (bottom - top) + row_step {
        let cy = top + row as f32 * row_step;
        let x_off = if row.rem_euclid(2) == 1 { half_w } else { 0.0 };
        let mut col = -1_i32;
        while (col as f32) * hex_w <= (right - left) + hex_w {
            let cx = left + col as f32 * hex_w + x_off;
            let v_bl = pos2(cx - half_w, cy + r * 0.5);
            let v_tl = pos2(cx - half_w, cy - r * 0.5);
            let v_top = pos2(cx, cy - r);
            let v_tr = pos2(cx + half_w, cy - r * 0.5);
            p_clip.line_segment([v_bl, v_tl], Stroke::new(0.65, line));
            p_clip.line_segment([v_tl, v_top], Stroke::new(0.65, line));
            p_clip.line_segment([v_top, v_tr], Stroke::new(0.65, line));
            col += 1;
        }
        row += 1;
    }
}

fn paint_preview_guitar_tab(rp: &PreviewPainter, bounds: [f32; 4], line: Color32, margin: Color32) {
    let [left, top, right, bottom] = bounds;
    let mid_x = (left + right) * 0.5;
    let mut staff_y = top + 3.0;
    while staff_y + 11.0 <= bottom {
        for s in 0..6 {
            let ly = staff_y + s as f32 * 2.1;
            rp.line_segment([pos2(left, ly), pos2(right, ly)], Stroke::new(0.6, line));
        }
        let end_y = staff_y + 10.5;
        rp.line_segment(
            [pos2(left, staff_y), pos2(left, end_y)],
            Stroke::new(0.85, margin),
        );
        rp.line_segment(
            [pos2(mid_x, staff_y), pos2(mid_x, end_y)],
            Stroke::new(0.7, margin),
        );
        rp.line_segment(
            [pos2(right, staff_y), pos2(right, end_y)],
            Stroke::new(0.85, margin),
        );
        staff_y += 18.0;
    }
}

fn paint_preview_storyboard(rp: &PreviewPainter, bounds: [f32; 4], line: Color32, margin: Color32) {
    let [left, top, right, bottom] = bounds;
    let head_y = top + 5.0;
    let body_top = head_y + 3.0;
    rp.line_segment(
        [pos2(left, head_y), pos2(right, head_y)],
        Stroke::new(1.0, margin),
    );
    let w = right - left;
    let h = bottom - body_top;
    let (cols, rows) = if w > h {
        (3_usize, 2_usize)
    } else {
        (2_usize, 3_usize)
    };
    let gap = 3.0_f32;
    let cw = (w - (cols - 1) as f32 * gap) / cols as f32;
    let rh = (h - (rows - 1) as f32 * gap) / rows as f32;
    for r in 0..rows {
        for c in 0..cols {
            let sx = left + c as f32 * (cw + gap);
            let sy = body_top + r as f32 * (rh + gap);
            let fh = (rh * 0.56).min(cw * (9.0 / 16.0)).max(3.0);
            let frame = Rect::from_min_size(pos2(sx, sy), Vec2::new(cw, fh));
            rp.rect_stroke(frame, 0.5, Stroke::new(0.8, margin), StrokeKind::Inside);
            rp.line_segment(
                [pos2(sx, sy + fh + 2.5), pos2(sx + cw, sy + fh + 2.5)],
                Stroke::new(0.6, line),
            );
            rp.line_segment(
                [pos2(sx, sy + fh + 5.2), pos2(sx + cw * 0.85, sy + fh + 5.2)],
                Stroke::new(0.6, line),
            );
        }
    }
}

fn paint_preview_coordinate_grid(
    rp: &PreviewPainter,
    bounds: [f32; 4],
    line: Color32,
    margin: Color32,
) {
    let [left, top, right, bottom] = bounds;
    let cx = (left + right) * 0.5;
    let cy = (top + bottom) * 0.5;
    let step = 6.2_f32;
    let mut d = step;
    while cx - d > left {
        rp.line_segment(
            [pos2(cx - d, top), pos2(cx - d, bottom)],
            Stroke::new(0.55, line),
        );
        rp.line_segment(
            [pos2(cx + d, top), pos2(cx + d, bottom)],
            Stroke::new(0.55, line),
        );
        d += step;
    }
    let mut d = step;
    while cy - d > top {
        rp.line_segment(
            [pos2(left, cy - d), pos2(right, cy - d)],
            Stroke::new(0.55, line),
        );
        rp.line_segment(
            [pos2(left, cy + d), pos2(right, cy + d)],
            Stroke::new(0.55, line),
        );
        d += step;
    }
    rp.line_segment([pos2(left, cy), pos2(right, cy)], Stroke::new(1.1, margin));
    rp.line_segment([pos2(cx, top), pos2(cx, bottom)], Stroke::new(1.1, margin));
}

/// Commits pending folder/tag drafts and creates a new notebook from `app.view.new_notebook_*`.
pub(crate) fn create_new_notebook_from_draft(app: &mut PaperCraftApp) -> Result<(), String> {
    let known_folders = known_library_folders(app);
    commit_pending_picker_folder(
        &known_folders,
        FolderPickerDrafts {
            folder: &mut app.view.new_notebook_folder,
            new_open: &mut app.view.folder_picker_new_open,
            new_name: &mut app.view.folder_picker_new_name,
        },
    );
    commit_active_tag_edit(
        &mut app.view.new_notebook_tags,
        &mut app.view.tag_edit_index,
        &mut app.view.tag_edit_draft,
        &mut app.view.tag_edit_focus_pending,
    );
    commit_tag_input_tokens(
        &app.view.new_notebook_tag_input,
        &mut app.view.new_notebook_tags,
    );
    app.view.new_notebook_tag_input.clear();

    let trimmed = app.view.new_notebook_title.trim();
    let (page_w, page_h) = app.view.new_notebook_format.effective_dimensions();
    let mut payload = json!({
        "preset": app.view.new_notebook_preset,
        "cover": app.view.new_notebook_cover,
        "template": app.view.new_notebook_template,
        "paper_color": app.view.new_notebook_color,
        "folder_path": app.view.new_notebook_folder,
        "favorite": app.view.new_notebook_favorite,
        "tags": app.view.new_notebook_tags,
        "resolution": app.view.new_notebook_format.preset,
        "orientation": app.view.new_notebook_format.orientation,
        "width": page_w,
        "height": page_h,
    });
    if !trimmed.is_empty() {
        payload["title"] = json!(trimmed);
    }
    if let Some(ref tpl_id) = app.view.new_notebook_custom_template_id {
        payload["custom_template_id"] = json!(tpl_id);
    }
    if let Some(ref cov_id) = app.view.new_notebook_custom_cover_id {
        payload["custom_cover_id"] = json!(cov_id);
    }
    if let Err(err) = app.session.execute("notebook.create", &payload) {
        let msg = err.to_string();
        app.view.template_import_error = Some(msg.clone());
        return Err(msg);
    }
    app.view.template_import_error = None;
    crate::sync_view_to_active_notebook(app);
    app.view.inspector_open = false;
    app.view.screen = crate::AppScreen::Editor;
    crate::tab_strip::sync_open_tabs(app);
    app.sync_local_logical_session_state(true);
    Ok(())
}

/// Inserts a new styled page into the active notebook using `app.view.page_setup_*` settings.
pub(crate) fn add_page_with_style_from_draft(app: &mut PaperCraftApp) -> bool {
    crate::canvas::commit_pending_text(app);
    let turns = app.view.page_setup_quarter_turns.rem_euclid(4);
    let (eff_w, eff_h) = page_setup_effective_dims(app);
    let (req_w, req_h) = if turns % 2 == 1 && app.view.page_setup_custom_template_id.is_some() {
        (eff_h, eff_w)
    } else {
        (eff_w, eff_h)
    };
    let mut payload = json!({
        "template": app.view.page_setup_template,
        "color": app.view.page_setup_color,
        "width": req_w,
        "height": req_h,
    });
    if turns == 0 || app.view.page_setup_custom_template_id.is_none() {
        payload["resolution"] = json!(app.view.page_setup_format.preset);
        payload["orientation"] = json!(app.view.page_setup_format.orientation);
    }
    if let Some(ref tpl_id) = app.view.page_setup_custom_template_id {
        payload["custom_template_id"] = json!(tpl_id);
    }
    if app.session.execute("page.add", &payload).is_ok() {
        if turns != 0 && app.view.page_setup_custom_template_id.is_some() {
            let _ = app
                .session
                .execute("page.rotate", &json!({ "quarter_turns": turns }));
        }
        app.mesh_cache.clear();
        return true;
    }
    false
}

/// Commits all pending edits from `NotebookSettings` drafts to the active notebook and pages.
pub(crate) fn save_notebook_settings_from_draft(app: &mut PaperCraftApp) {
    crate::canvas::commit_pending_text(app);
    let page_count = app.session.doc.page_count().max(1);
    let apply_all = app.view.page_setup_apply_all && page_count > 1;
    let turns = app.view.page_setup_quarter_turns.rem_euclid(4);
    let (eff_w, eff_h) = page_setup_effective_dims(app);

    // 1. Notebook identity & cover
    let trimmed_title = app.view.notebook_title_draft.trim().to_string();
    let title_changed = !trimmed_title.is_empty() && trimmed_title != app.session.doc.title;
    let current_custom_id = app
        .session
        .doc
        .custom_cover
        .as_ref()
        .map(|c| c.id.as_str())
        .filter(|id| !id.is_empty());
    let custom_cover_cleared =
        app.view.notebook_settings_clear_custom_cover && app.session.doc.custom_cover.is_some();
    let custom_cover_selected = app
        .view
        .notebook_settings_custom_cover_id
        .as_deref()
        .filter(|id| !id.is_empty() && app.session.prefs.custom_covers.iter().any(|c| c.id == *id));
    let custom_cover_changed = custom_cover_cleared
        || custom_cover_selected.is_some_and(|id| Some(id) != current_custom_id);
    let builtin_cover_changed =
        app.view.notebook_cover_draft != app.session.doc.cover && custom_cover_selected.is_none();
    let clearing_stray_cover_for_no_cover = app.view.notebook_cover_draft
        == papercraft_doc::NotebookCover::NoCover
        && custom_cover_selected.is_none()
        && app.session.doc.has_cover_page();
    let cover_changed =
        custom_cover_changed || builtin_cover_changed || clearing_stray_cover_for_no_cover;
    if title_changed || cover_changed {
        let mut rename_payload = json!({});
        if !trimmed_title.is_empty() {
            rename_payload["title"] = json!(trimmed_title);
        }
        if cover_changed {
            if let Some(cov_id) = custom_cover_selected {
                rename_payload["custom_cover_id"] = json!(cov_id);
            } else {
                rename_payload["cover"] = json!(app.view.notebook_cover_draft);
                if custom_cover_cleared {
                    rename_payload["clear_custom_cover"] = json!(true);
                }
            }
        }
        if app
            .session
            .execute("notebook.rename", &rename_payload)
            .is_ok()
            && cover_changed
        {
            app.view.clear_selection();
            app.mesh_cache.clear();
        }
    }

    // 2. Folder, favorite & inline tags (commit any pending input/edit first)
    commit_active_tag_edit(
        &mut app.view.notebook_tags_draft,
        &mut app.view.tag_edit_index,
        &mut app.view.tag_edit_draft,
        &mut app.view.tag_edit_focus_pending,
    );
    commit_tag_input_tokens(
        &app.view.notebook_tag_input_draft,
        &mut app.view.notebook_tags_draft,
    );
    app.view.notebook_tag_input_draft.clear();

    let known_folders = known_library_folders(app);
    commit_pending_picker_folder(
        &known_folders,
        FolderPickerDrafts {
            folder: &mut app.view.notebook_folder_draft,
            new_open: &mut app.view.folder_picker_new_open,
            new_name: &mut app.view.folder_picker_new_name,
        },
    );
    let next_tags = papercraft_doc::sanitize_notebook_tags(&app.view.notebook_tags_draft);
    app.view.notebook_tags_draft = next_tags.clone();
    let metadata_changed = app.view.notebook_folder_draft != app.session.doc.folder_path
        || app.view.notebook_favorite_draft != app.session.doc.favorite
        || next_tags != app.session.doc.tags;
    if metadata_changed {
        let _ = app.session.execute(
            "notebook.setMetadata",
            &json!({
                "folder_path": app.view.notebook_folder_draft,
                "favorite": app.view.notebook_favorite_draft,
                "tags": next_tags,
            }),
        );
    }

    // 3. Page template / tint / custom backdrop / rotation / dimensions
    let prev_dims = (app.session.doc.width, app.session.doc.height);
    let ref_idx = if app.session.doc.is_cover {
        app.session.doc.first_content_page_index()
    } else {
        app.session.doc.active_page_index()
    };
    let (ref_w, ref_h, ref_tpl, ref_col, ref_cust) = app
        .session
        .doc
        .with_resolved_page(ref_idx, |p| {
            (
                p.width,
                p.height,
                p.paper_template,
                p.paper_color,
                p.custom_template_id.clone(),
            )
        })
        .unwrap_or((
            app.session.doc.width,
            app.session.doc.height,
            app.session.doc.paper_template,
            app.session.doc.paper_color,
            app.session.doc.custom_template_id.clone(),
        ));
    let template_changed = apply_all
        || app.view.page_setup_template != ref_tpl
        || app.view.page_setup_color != ref_col
        || app.view.page_setup_custom_template_id != ref_cust
        || app.view.page_setup_clear_custom;
    if template_changed {
        let cmd = if apply_all || app.session.doc.is_cover {
            "page.applyTemplateAll"
        } else {
            "page.setTemplate"
        };
        let tpl_payload = if let Some(ref tpl_id) = app.view.page_setup_custom_template_id {
            json!({
                "custom_template_id": tpl_id,
                "color": app.view.page_setup_color,
            })
        } else {
            let mut p = json!({
                "template": app.view.page_setup_template,
                "color": app.view.page_setup_color,
            });
            if app.view.page_setup_clear_custom {
                p["clear_custom_template"] = json!(true);
            }
            p
        };
        let _ = app.session.execute(cmd, &tpl_payload);
        app.mesh_cache.clear();
    }

    if turns != 0 {
        let rot_payload = if apply_all {
            let all_pages: Vec<usize> = (0..page_count).collect();
            json!({ "pages": all_pages, "quarter_turns": turns })
        } else {
            json!({ "quarter_turns": turns })
        };
        let _ = app.session.execute("page.rotate", &rot_payload);
        app.mesh_cache.clear();
        app.view.fit_requested = true;
    }

    let size_apply_all = apply_all || app.session.doc.is_cover;
    let needs_size_update = (ref_w, ref_h) != (eff_w, eff_h)
        || (apply_all
            && app
                .session
                .doc
                .pages
                .iter()
                .any(|pg| (pg.width, pg.height) != (eff_w, eff_h)));
    if needs_size_update {
        let _ = app.session.execute(
            "page.setSize",
            &json!({
                "apply_all": size_apply_all,
                "resolution": app.view.page_setup_format.preset,
                "orientation": app.view.page_setup_format.orientation,
                "width": eff_w,
                "height": eff_h,
            }),
        );
        app.mesh_cache.clear();
    }
    if (app.session.doc.width, app.session.doc.height) != prev_dims {
        app.view.fit_requested = true;
    }
}

pub(crate) fn can_accept_tag_input(raw: &str, tags: &[String]) -> bool {
    let before = tags.to_vec();
    let mut candidate = tags.to_vec();
    let mut parsed_any = false;
    for part in raw.split([',', ';']) {
        if let Some(clean) = papercraft_doc::sanitize_notebook_tag(part) {
            parsed_any = true;
            candidate.push(clean);
        }
    }
    parsed_any && papercraft_doc::sanitize_notebook_tags(&candidate) != before
}

pub(crate) fn try_commit_tag_input_tokens(raw: &str, tags: &mut Vec<String>) -> bool {
    let before = tags.clone();
    let mut candidate = tags.clone();
    let mut parsed_any = false;
    for part in raw.split([',', ';']) {
        if let Some(clean) = papercraft_doc::sanitize_notebook_tag(part) {
            parsed_any = true;
            candidate.push(clean);
        }
    }
    if !parsed_any {
        return false;
    }
    let cleaned = papercraft_doc::sanitize_notebook_tags(&candidate);
    if cleaned == before {
        return false;
    }
    *tags = cleaned;
    true
}

pub(crate) fn can_commit_inline_tag_edit(tags: &[String], idx: usize, draft: &str) -> bool {
    if draft.trim().is_empty() {
        return true;
    }
    let Some(clean) = papercraft_doc::sanitize_notebook_tag(draft) else {
        return false;
    };
    !tags
        .iter()
        .enumerate()
        .any(|(i, existing)| i != idx && existing.eq_ignore_ascii_case(&clean))
}

pub(crate) fn try_commit_active_tag_edit(
    tags: &mut Vec<String>,
    edit_index: &mut Option<usize>,
    edit_draft: &mut String,
    focus_pending: &mut bool,
) -> bool {
    let Some(idx) = *edit_index else {
        return true;
    };
    if idx < tags.len() && !can_commit_inline_tag_edit(tags, idx, edit_draft) {
        *focus_pending = true;
        return false;
    }
    commit_active_tag_edit(tags, edit_index, edit_draft, focus_pending);
    true
}

fn commit_tag_input_tokens(raw: &str, tags: &mut Vec<String>) {
    for part in raw.split([',', ';']) {
        if let Some(clean) = papercraft_doc::sanitize_notebook_tag(part) {
            tags.push(clean);
        }
    }
    *tags = papercraft_doc::sanitize_notebook_tags(tags);
}

fn commit_active_tag_edit(
    tags: &mut Vec<String>,
    edit_index: &mut Option<usize>,
    edit_draft: &mut String,
    focus_pending: &mut bool,
) {
    let Some(idx) = edit_index.take() else {
        return;
    };
    *focus_pending = false;
    let draft = std::mem::take(edit_draft);
    if idx < tags.len() {
        if let Some(clean) = papercraft_doc::sanitize_notebook_tag(&draft) {
            tags[idx] = clean;
        } else {
            tags.remove(idx);
        }
        *tags = papercraft_doc::sanitize_notebook_tags(tags);
    }
}

/// Renders the Transfer Pages or Merge Notebooks modal body.
pub(crate) fn render_transfer_pages_body(
    app: &mut PaperCraftApp,
    ui: &mut egui::Ui,
    t: &Tokens,
) -> bool {
    ui.set_min_height(156.0);
    let notebook_count = app.session.notebooks.len();
    let active_nb = app.session.active_notebook;

    if let Some(source_idx) = app.view.transfer_merge_whole_notebook {
        let src_title = app
            .session
            .notebooks
            .get(source_idx)
            .map_or("Notebook", |d| d.title.as_str())
            .to_string();
        let src_pages = app
            .session
            .notebooks
            .get(source_idx)
            .map_or(0, |d| d.page_count());
        ui.label(
            RichText::new(format!(
                "Append all {src_pages} pages of \"{src_title}\" onto another notebook."
            ))
            .size(12.5)
            .color(t.text),
        );
        ui.add_space(10.0);
        if (app.view.transfer_target_notebook == source_idx
            || app
                .session
                .is_notebook_read_only(app.view.transfer_target_notebook))
            && notebook_count > 1
            && let Some(first_ok) = (0..notebook_count)
                .find(|&i| i != source_idx && !app.session.is_notebook_read_only(i))
        {
            app.view.transfer_target_notebook = first_ok;
        }
        draw_destination_notebook_picker(app, ui, Some(source_idx), t);
        ui.add_space(8.0);
        toggle_switch_row(
            ui,
            "transfer_merge_delete_source_switch",
            "Move merged source notebook to Trash after merging",
            "After appending all pages into the destination notebook, move the original source notebook to Trash.",
            &mut app.view.transfer_merge_delete_source,
            t,
        );
        return false;
    }

    let valid_count = app.view.transfer_pages_list.len();
    ui.label(
        RichText::new(format!(
            "Transferring {valid_count} {} from \"{}\".",
            if valid_count == 1 { "page" } else { "pages" },
            app.session.doc.title
        ))
        .size(12.5)
        .color(t.text),
    );
    ui.add_space(8.0);
    let source_read_only = app.session.is_read_only();
    let can_move =
        !source_read_only && valid_count > 0 && valid_count < app.session.doc.page_count();
    if !can_move {
        app.view.transfer_move_mode = false;
    }
    let transfer_mode_options = [
        SwitchOption::new(None, Some("Copy pages"), "Duplicate selected pages", true),
        SwitchOption::new(
            None,
            Some("Move pages"),
            "Move selected pages to the destination notebook",
            can_move,
        ),
    ];
    let (mode_clicked, _) = segmented_switch(
        ui,
        "transfer_pages_mode_switch",
        &transfer_mode_options,
        Some(usize::from(app.view.transfer_move_mode)),
        SwitchLayout::EqualWidth,
        t,
    );
    if let Some(idx) = mode_clicked {
        app.view.transfer_move_mode = idx == 1 && can_move;
    }
    if !can_move {
        let note = if source_read_only {
            "Source notebook is in Read-Only mode, so selected pages can only be copied."
        } else {
            "A notebook must keep at least one page, so moving all pages switches to Copy."
        };
        ui.label(RichText::new(note).size(11.0).color(t.text_muted));
    }

    ui.add_space(10.0);
    let has_other = notebook_count > 1;
    if !has_other {
        app.view.transfer_create_new_notebook = true;
    }
    let destination_options = [
        SwitchOption::new(
            None,
            Some("Existing notebook"),
            "Send selected pages into an existing notebook",
            has_other,
        ),
        SwitchOption::new(
            None,
            Some("Create new notebook"),
            "Create a new notebook for the selected pages",
            true,
        ),
    ];
    let (dest_clicked, _) = segmented_switch(
        ui,
        "transfer_pages_destination_switch",
        &destination_options,
        Some(usize::from(app.view.transfer_create_new_notebook)),
        SwitchLayout::EqualWidth,
        t,
    );
    if let Some(idx) = dest_clicked {
        app.view.transfer_create_new_notebook = idx == 1 || !has_other;
    }
    ui.add_space(8.0);
    let dest_subflow = u8::from(app.view.transfer_create_new_notebook);
    let dest_order = isize::from(app.view.transfer_create_new_notebook);
    modal::apply_subflow_motion(
        app,
        ui,
        modal::ActiveModal::TransferPages,
        dest_subflow,
        dest_order,
        |app, ui| {
            if app.view.transfer_create_new_notebook {
                let _ = crate::form_input::draw_text_input(
                    ui,
                    crate::form_input::FormInputSpec::standard(
                        egui::Id::unique("papercraft_transfer_new_title_input"),
                        ui.available_width(),
                        "Enter new notebook name...",
                    )
                    .leading_icon(Some(Icon::Notebook)),
                    &mut app.view.transfer_new_title,
                    t,
                );
            } else {
                let exclude = if app.view.transfer_move_mode {
                    Some(active_nb)
                } else {
                    None
                };
                draw_destination_notebook_picker(app, ui, exclude, t);
            }
        },
    );
    false
}

fn draw_destination_notebook_picker(
    app: &mut PaperCraftApp,
    ui: &mut egui::Ui,
    exclude_idx: Option<usize>,
    t: &Tokens,
) {
    if (Some(app.view.transfer_target_notebook) == exclude_idx
        || app
            .session
            .is_notebook_read_only(app.view.transfer_target_notebook))
        && let Some(first_ok) = (0..app.session.notebooks.len())
            .find(|&i| Some(i) != exclude_idx && !app.session.is_notebook_read_only(i))
    {
        app.view.transfer_target_notebook = first_ok;
    }
    let selected_ro = app
        .session
        .is_notebook_read_only(app.view.transfer_target_notebook);
    let selected_title = app
        .session
        .notebooks
        .get(app.view.transfer_target_notebook)
        .map_or_else(
            || "Select notebook".to_string(),
            |d| {
                if selected_ro {
                    format!("{} (Read-Only)", d.title)
                } else {
                    d.title.clone()
                }
            },
        );
    crate::theme::studio_combo_box(
        ui,
        "transfer_target_notebook_combo",
        RichText::new(selected_title).size(12.0).color(t.text),
        ui.available_width().min(360.0),
        |ui| {
            for (idx, nb) in app.session.notebooks.iter().enumerate() {
                if Some(idx) == exclude_idx {
                    continue;
                }
                let is_ro = app.session.is_notebook_read_only(idx);
                let label = if is_ro {
                    format!("{} ({} pages · Read-Only)", nb.title, nb.page_count())
                } else {
                    format!("{} ({} pages)", nb.title, nb.page_count())
                };
                ui.add_enabled_ui(!is_ro, |ui| {
                    ui.selectable_value(&mut app.view.transfer_target_notebook, idx, label);
                });
            }
        },
    );
    if selected_ro {
        ui.add_space(4.0);
        ui.label(
            RichText::new("Selected destination notebook is in Read-Only mode.")
                .size(11.0)
                .color(t.danger_fg),
        );
    }
}

/// Renders the Transfer Pages or Merge Notebooks modal footer.
pub(crate) fn render_transfer_pages_footer(
    app: &mut PaperCraftApp,
    ui: &mut egui::Ui,
    t: &Tokens,
) -> bool {
    let mut should_close = false;
    ui.horizontal(|ui| {
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            let is_merge = app.view.transfer_merge_whole_notebook.is_some();
            let needs_writable_target = is_merge || !app.view.transfer_create_new_notebook;
            let target_read_only = needs_writable_target
                && app
                    .session
                    .is_notebook_read_only(app.view.transfer_target_notebook);
            let cta = if is_merge {
                "Merge Notebooks"
            } else if app.view.transfer_move_mode {
                "Move Pages"
            } else {
                "Copy Pages"
            };
            let cta_resp = primary_action_button(ui, cta, !target_read_only, t);
            let cta_resp = if target_read_only {
                cta_resp.on_hover_text("Disabled: selected destination notebook is Read-Only")
            } else {
                cta_resp
            };
            if cta_resp.clicked() && !target_read_only {
                if let Some(source_idx) = app.view.transfer_merge_whole_notebook {
                    if app
                        .session
                        .execute(
                            "notebook.merge",
                            &json!({
                                "source_index": source_idx,
                                "target_index": app.view.transfer_target_notebook,
                                "delete_source": app.view.transfer_merge_delete_source,
                            }),
                        )
                        .is_ok()
                    {
                        app.view.transfer_merge_whole_notebook = None;
                        crate::sync_view_to_active_notebook(app);
                        should_close = true;
                    }
                } else {
                    let mut payload = json!({
                        "pages": app.view.transfer_pages_list,
                        "move_pages": app.view.transfer_move_mode,
                    });
                    if app.view.transfer_create_new_notebook {
                        payload["new_notebook_title"] = json!(app.view.transfer_new_title.trim());
                    } else {
                        payload["target_notebook"] = json!(app.view.transfer_target_notebook);
                    }
                    if app.session.execute("page.transfer", &payload).is_ok() {
                        app.view.selected_page_indices.clear();
                        app.mesh_cache.clear();
                        should_close = true;
                    }
                }
            }
            if secondary_action_button(ui, "Cancel", true, t).clicked() {
                app.view.transfer_merge_whole_notebook = None;
                should_close = true;
            }
        });
    });
    should_close
}

pub(crate) fn draw_inline_custom_cover_studio(
    ui: &mut egui::Ui,
    selected: &mut NotebookCover,
    draft: &mut CoverColorDraftState,
    t: &Tokens,
) -> bool {
    let avail_w = ui.available_width();
    egui::Frame::NONE
        .fill(t.panel_bg)
        .corner_radius(8.0)
        .inner_margin(Margin::same(10))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            if avail_w >= 470.0 {
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 10.0;
                    let mut changed =
                        paint_sv_square_picker(ui, Vec2::new(172.0, 76.0), &mut draft.hsv, t);
                    changed |=
                        paint_hue_bar_picker(ui, Vec2::new(16.0, 76.0), true, &mut draft.hsv[0], t);
                    if changed {
                        let c = draft.current_color();
                        draft.hex_draft = c.to_hex();
                        *selected = NotebookCover::from_color(c);
                    }
                    ui.vertical(|ui| {
                        ui.set_width(ui.available_width());
                        draw_custom_cover_hex_and_swatches(ui, selected, draft, t)
                    })
                    .inner
                })
                .inner
            } else {
                ui.vertical(|ui| {
                    ui.spacing_mut().item_spacing.y = 8.0;
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 8.0;
                        let sv_w = (ui.available_width() - 26.0).max(120.0);
                        let mut changed =
                            paint_sv_square_picker(ui, Vec2::new(sv_w, 72.0), &mut draft.hsv, t);
                        changed |= paint_hue_bar_picker(
                            ui,
                            Vec2::new(16.0, 72.0),
                            true,
                            &mut draft.hsv[0],
                            t,
                        );
                        if changed {
                            let c = draft.current_color();
                            draft.hex_draft = c.to_hex();
                            *selected = NotebookCover::from_color(c);
                        }
                    });
                    draw_custom_cover_hex_and_swatches(ui, selected, draft, t)
                })
                .inner
            }
        })
        .inner
}

fn draw_custom_cover_hex_and_swatches(
    ui: &mut egui::Ui,
    selected: &mut NotebookCover,
    draft: &mut CoverColorDraftState,
    t: &Tokens,
) -> bool {
    let current = draft.current_color();
    let [r, g, b, _] = current.to_rgba8();

    let draw_hex_field =
        |ui: &mut egui::Ui, draft: &mut CoverColorDraftState, selected: &mut NotebookCover| {
            let (swatch_rect, _) = ui.allocate_exact_size(Vec2::new(28.0, 28.0), Sense::hover());
            ui.painter()
                .rect_filled(swatch_rect, 6.0, to_color32(current));
            ui.painter().rect_stroke(
                swatch_rect,
                6.0,
                Stroke::new(1.0, t.border),
                StrokeKind::Inside,
            );

            crate::theme::studio_row_label(
                ui,
                RichText::new("Hex").size(12.0).color(t.text_muted),
                crate::form_input::HEX_INPUT_HEIGHT,
            );
            let hex_out = crate::form_input::draw_text_input(
                ui,
                crate::form_input::FormInputSpec::compact(
                    egui::Id::unique("papercraft_cover_hex_input"),
                    92.0,
                    "#000000",
                )
                .height(crate::form_input::HEX_INPUT_HEIGHT)
                .monospace(true)
                .font_size(crate::form_input::MONO_INPUT_FONT_SIZE)
                .char_limit(7),
                &mut draft.hex_draft,
                t,
            );
            if hex_out.changed
                && let Some(parsed) = Color::from_hex(draft.hex_draft.trim())
            {
                draft.hsv = parsed.with_alpha(1.0).to_hsv();
                *selected = NotebookCover::from_color(parsed);
            }
            if hex_out.lost_focus {
                draft.hex_draft = draft.current_color().to_hex();
            }
        };

    let draw_rgb_and_done = |ui: &mut egui::Ui, draft: &mut CoverColorDraftState| -> bool {
        let mut done_clicked = false;
        crate::theme::studio_row_label(
            ui,
            RichText::new(format!("{r}, {g}, {b}"))
                .size(10.5)
                .monospace()
                .color(t.text_muted),
            crate::form_input::HEX_INPUT_HEIGHT,
        );

        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            if compact_icon_button(ui, Icon::Check, Some("Done"), false, true, t)
                .on_hover_text("Collapse custom color controls while keeping this cover color")
                .clicked()
            {
                draft.open = false;
                done_clicked = true;
            }
        });
        done_clicked
    };

    let done_clicked = if ui.available_width() < 310.0 {
        ui.horizontal(|ui| {
            ui.set_height(crate::form_input::HEX_INPUT_HEIGHT);
            ui.spacing_mut().item_spacing.x = 8.0;
            draw_hex_field(ui, draft, selected);
        });
        ui.add_space(4.0);
        ui.horizontal(|ui| {
            ui.set_height(crate::form_input::HEX_INPUT_HEIGHT);
            ui.spacing_mut().item_spacing.x = 8.0;
            draw_rgb_and_done(ui, draft)
        })
        .inner
    } else {
        ui.horizontal(|ui| {
            ui.set_height(crate::form_input::HEX_INPUT_HEIGHT);
            ui.spacing_mut().item_spacing.x = 8.0;
            draw_hex_field(ui, draft, selected);
            draw_rgb_and_done(ui, draft)
        })
        .inner
    };

    ui.add_space(7.0);
    ui.label(
        RichText::new("Quick cover colors")
            .size(10.5)
            .color(t.text_muted),
    );
    ui.add_space(4.0);
    let swatch_target = if ui.available_width() < 420.0 {
        26.0
    } else {
        20.0
    };
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing = Vec2::new(7.0, 6.0);
        for &(name, hex) in CUSTOM_COVER_QUICK_HEXES {
            let Some(swatch_color) = Color::from_hex(hex) else {
                continue;
            };
            let target_cover = NotebookCover::from_color(swatch_color);
            let active = *selected == target_cover;
            let (dot_rect, dot_resp) =
                ui.allocate_exact_size(Vec2::splat(swatch_target), Sense::click());
            if ui.is_rect_visible(dot_rect) {
                let p = ui.painter();
                if active {
                    p.circle_stroke(dot_rect.center(), 9.2, Stroke::new(1.8, t.accent));
                }
                p.circle_filled(dot_rect.center(), 7.2, to_color32(swatch_color));
                let rim = if t.is_dark {
                    Color32::from_white_alpha(48)
                } else {
                    Color32::from_black_alpha(38)
                };
                p.circle_stroke(dot_rect.center(), 7.2, Stroke::new(0.9, rim));
            }
            if dot_resp
                .on_hover_cursor(egui::CursorIcon::PointingHand)
                .on_hover_text(format!("{name} ({hex})"))
                .clicked()
            {
                draft.set_color(swatch_color);
                *selected = target_cover;
            }
        }
    });
    done_clicked
}

pub(crate) fn draw_custom_template_chip(
    ui: &mut egui::Ui,
    name: &str,
    active: bool,
    t: &Tokens,
) -> (bool, bool) {
    let chip_id = ui.make_persistent_id(("custom_template_chip", name));
    let sel_t = crate::motion::hover_factor(ui.ctx(), chip_id.with("sel"), active);
    let pill_fill = crate::motion::lerp_color(t.panel_bg, t.accent_soft, sel_t);
    let pill_border = crate::motion::lerp_color(t.border, t.accent, sel_t);
    let mut select_clicked = false;
    let mut delete_clicked = false;
    egui::Frame::NONE
        .fill(pill_fill)
        .stroke(Stroke::new(1.0, pill_border))
        .corner_radius(7.0)
        .inner_margin(Margin::symmetric(8, 4))
        .show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 5.0;
                let name_color = crate::motion::lerp_color(t.text, t.accent, sel_t);
                let max_name_w = (ui.available_width() - 24.0).max(48.0);
                let label_clicked = ui
                    .scope(|ui| {
                        ui.set_max_width(max_name_w);
                        ui.add(
                            egui::Label::new(RichText::new(name).size(12.5).color(name_color))
                                .truncate()
                                .sense(Sense::click()),
                        )
                        .on_hover_cursor(egui::CursorIcon::PointingHand)
                        .clicked()
                    })
                    .inner;
                if label_clicked {
                    select_clicked = true;
                }
                if chip_close_button(ui, "Delete custom template", t.text_muted, t).clicked() {
                    delete_clicked = true;
                }
            });
        });
    (select_clicked, delete_clicked)
}

#[derive(Clone, Copy)]
pub(crate) enum TemplatePickerTarget {
    NewNotebook,
    NotebookSettings,
}

pub(crate) fn draw_custom_templates_section(
    app: &mut PaperCraftApp,
    ui: &mut egui::Ui,
    target: TemplatePickerTarget,
    t: &Tokens,
) {
    let apply_to_new_notebook = matches!(target, TemplatePickerTarget::NewNotebook);
    crate::theme::studio_wrapped_row(
        ui,
        Vec2::new(6.0, 6.0),
        crate::modal::ACTION_BUTTON_HEIGHT,
        |ui| {
            crate::theme::studio_row_label(
                ui,
                RichText::new("Custom Paper Templates:")
                    .size(12.5)
                    .color(t.text),
                crate::modal::ACTION_BUTTON_HEIGHT,
            );
            if secondary_action_button(ui, "Save Image as Template", true, t)
                .on_hover_text(
                    "Upload an image (PNG, JPG, WebP) to save and use as a reusable page background",
                )
                .clicked()
            {
                app.trigger_import_custom_template(crate::PendingTemplateImport::Image {
                    apply_to_page: false,
                    apply_to_new_notebook,
                });
            }
            if secondary_action_button(ui, "Save PDF as Template", true, t)
                .on_hover_text("Save page 1 of a PDF document as a reusable custom paper template")
                .clicked()
            {
                app.trigger_import_custom_template(crate::PendingTemplateImport::Pdf {
                    apply_to_page: false,
                    apply_to_new_notebook,
                });
            }
        },
    );
    if let Some(ref err) = app.view.template_import_error {
        ui.label(RichText::new(err).size(11.0).color(t.danger_fg));
    }
    let custom_templates = app.session.prefs.custom_templates.clone();
    if custom_templates.is_empty() {
        return;
    }

    ui.add_space(6.0);
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing = Vec2::new(6.0, 6.0);
        let mut delete_id = None;
        for tpl in &custom_templates {
            let selected_id = match target {
                TemplatePickerTarget::NewNotebook => {
                    app.view.new_notebook_custom_template_id.as_deref()
                }
                TemplatePickerTarget::NotebookSettings => {
                    app.view.page_setup_custom_template_id.as_deref()
                }
            };
            let active = selected_id == Some(tpl.id.as_str());
            let (selected_clicked, del_clicked) =
                draw_custom_template_chip(ui, &tpl.name, active, t);
            if selected_clicked {
                match target {
                    TemplatePickerTarget::NewNotebook => {
                        app.view.new_notebook_custom_template_id = Some(tpl.id.clone());
                        app.view.new_notebook_format =
                            PageFormatDraft::from_dimensions(tpl.width, tpl.height);
                    }
                    TemplatePickerTarget::NotebookSettings => {
                        app.view.page_setup_custom_template_id = Some(tpl.id.clone());
                        app.view.page_setup_clear_custom = false;
                        app.view.page_setup_format =
                            PageFormatDraft::from_dimensions(tpl.width, tpl.height);
                        app.view.page_setup_quarter_turns = 0;
                    }
                }
            }
            if del_clicked {
                delete_id = Some(tpl.id.clone());
            }
        }
        if let Some(id) = delete_id {
            if app.view.new_notebook_custom_template_id.as_deref() == Some(id.as_str()) {
                app.view.new_notebook_custom_template_id = None;
            }
            if app.view.page_setup_custom_template_id.as_deref() == Some(id.as_str()) {
                app.view.page_setup_custom_template_id = None;
                app.view.page_setup_clear_custom =
                    app.session.doc.custom_template_id.as_deref() == Some(id.as_str());
            }
            let _ = app.session.execute("template.delete", &json!({ "id": id }));
        }
    });
}

pub(crate) fn page_setup_effective_dims(app: &PaperCraftApp) -> (u32, u32) {
    app.view.page_setup_format.effective_dimensions()
}

pub(crate) fn page_setup_style_label(app: &PaperCraftApp) -> String {
    if let Some(ref tpl_id) = app.view.page_setup_custom_template_id
        && let Some(tpl) = app
            .session
            .prefs
            .custom_templates
            .iter()
            .find(|item| &item.id == tpl_id)
    {
        return tpl.name.clone();
    }
    app.view.page_setup_template.label().to_string()
}

pub(crate) fn paint_tint_chip_swatch(
    p: &egui::Painter,
    rect: Rect,
    color: PaperColor,
    border: Color32,
) {
    let bg = to_color32(color.background_color());
    let line = ensure_preview_line_contrast(bg, to_color32(color.line_color()));
    let fill_rect = rect.shrink(0.5);
    if fill_rect.is_positive() {
        crate::squircle::paint_rounded_rect_filled(p, fill_rect, [2.5; 4], bg);
    }
    let y1 = rect.top() + rect.height() * 0.38;
    let y2 = rect.top() + rect.height() * 0.68;
    p.line_segment(
        [pos2(rect.left() + 3.0, y1), pos2(rect.right() - 3.0, y1)],
        Stroke::new(0.9, line),
    );
    p.line_segment(
        [pos2(rect.left() + 3.0, y2), pos2(rect.right() - 3.0, y2)],
        Stroke::new(0.9, line),
    );
    crate::squircle::paint_rounded_rect_border(p, rect, [3.0; 4], Stroke::new(1.0, border));
}

#[cfg(test)]
pub(crate) const PREVIEW_GRID_THUMB_SIZE: Vec2 = Vec2::new(52.0, 68.0);

#[cfg(test)]
pub(crate) const fn preview_grid_columns(avail_w: f32) -> usize {
    if avail_w >= 540.0 { 6 } else { 3 }
}

#[cfg(test)]
pub(crate) struct PreviewGridTileSpec<'a> {
    pub(crate) id: egui::Id,
    pub(crate) label: &'a str,
    pub(crate) tooltip: &'a str,
    pub(crate) selected: bool,
}

/// Renders `items` inside the standardized responsive preview grid (6 columns on desktop,
/// 3 columns on compact viewports) shared by Cover, Size, and Paper steps.
#[cfg(test)]
pub(crate) fn draw_preview_grid<T>(
    ui: &mut egui::Ui,
    items: &[T],
    mut draw_tile: impl FnMut(&mut egui::Ui, &T),
) {
    let cols = preview_grid_columns(ui.available_width());
    let rows: Vec<&[T]> = items.chunks(cols).collect();
    let total_rows = rows.len();
    for (row_idx, row) in rows.into_iter().enumerate() {
        ui.columns(cols, |col_uis| {
            for (col_idx, item) in row.iter().enumerate() {
                draw_tile(&mut col_uis[col_idx], item);
            }
        });
        if row_idx + 1 < total_rows {
            ui.add_space(6.0);
        }
    }
}

/// Renders one standardized `52 × 68` preview tile with animated selection/hover state.
#[cfg(test)]
pub(crate) fn draw_preview_grid_tile(
    ui: &mut egui::Ui,
    spec: PreviewGridTileSpec<'_>,
    t: &Tokens,
    paint_preview: impl FnOnce(&mut egui::Ui, Rect, &TileMotionColors),
) -> egui::Response {
    let style = tile_motion_colors(ui, spec.id, spec.selected, t);
    let resp = egui::Frame::NONE
        .fill(style.fill)
        .stroke(style.stroke)
        .corner_radius(8.0)
        .inner_margin(Margin::symmetric(5, 8))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.vertical_centered(|ui| {
                let (thumb_rect, _) =
                    ui.allocate_exact_size(PREVIEW_GRID_THUMB_SIZE, Sense::hover());
                paint_preview(ui, thumb_rect, &style);
                ui.add_space(6.0);
                ui.add(
                    egui::Label::new(RichText::new(spec.label).size(11.5).color(style.fg_color))
                        .wrap(),
                );
            });
        })
        .response;
    let click_resp = ui
        .interact(resp.rect, spec.id, Sense::click())
        .on_hover_cursor(egui::CursorIcon::PointingHand)
        .on_hover_text(spec.tooltip);
    ui.ctx()
        .data_mut(|d| d.insert_temp(spec.id.with("hov_mem"), click_resp.hovered()));
    click_resp
}

/// Names the notebook and explains its 30-day recovery period before it is confirmed.
pub(crate) fn render_delete_notebook_confirmation_body(
    app: &mut PaperCraftApp,
    ui: &mut egui::Ui,
    t: &Tokens,
) -> bool {
    let target = app.view.pending_delete_notebook.as_ref();
    let target_exists = target.is_some_and(|target| {
        app.session
            .notebooks
            .iter()
            .any(|notebook| Arc::ptr_eq(notebook, target))
    });

    ui.vertical(|ui| {
        let heading = if target_exists {
            target.map_or_else(
                || "Move this notebook to Trash?".to_string(),
                |notebook| format!("Move \"{}\" to Trash?", notebook.title),
            )
        } else {
            "This notebook is no longer available".to_string()
        };
        ui.label(RichText::new(heading).size(15.0).strong().color(t.text));
        ui.add_space(8.0);
        let description = if target_exists {
            "Its pages and drawings will move to Trash for 30 days. Open Trash from the library to restore it before it expires."
        } else {
            "Close this dialog and choose an available notebook to move to Trash."
        };
        ui.label(RichText::new(description).size(12.0).color(t.text_muted));
    });
    false
}

/// Runs the engine Trash command only after the user confirms it.
pub(crate) fn render_delete_notebook_confirmation_footer(
    app: &mut PaperCraftApp,
    ui: &mut egui::Ui,
    t: &Tokens,
) -> bool {
    let pending_target = app.view.pending_delete_notebook.as_ref();
    let target_index = pending_target.and_then(|target| {
        app.session
            .notebooks
            .iter()
            .position(|notebook| Arc::ptr_eq(notebook, target))
    });
    let target_exists = target_index.is_some();
    let mut should_close = false;
    ui.horizontal(|ui| {
        if danger_action_button(ui, "Move to Trash", target_exists, t).clicked()
            && let Some(index) = target_index
        {
            let deleted_id = app
                .session
                .notebooks
                .get(index)
                .map(|notebook| notebook.id.clone());
            app.flush_pending_autosaves();
            if app
                .session
                .execute("notebook.delete", &json!({ "index": index }))
                .is_ok()
            {
                if let Some(deleted_id) = deleted_id {
                    app.view.notebook_cameras.remove(&deleted_id);
                    if app.view.active_camera_notebook_id.as_deref() == Some(deleted_id.as_str()) {
                        app.view.active_camera_notebook_id = None;
                    }
                }
                crate::sync_view_to_active_notebook(app);
                if app.session.notebooks.is_empty() {
                    app.view.screen = crate::AppScreen::Home;
                }
                should_close = true;
            }
        }

        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            if secondary_action_button(ui, "Cancel", true, t).clicked() {
                should_close = true;
            }
        });
    });
    should_close
}

fn valid_pending_page_reorder(app: &PaperCraftApp) -> Option<crate::PendingPageReorder> {
    let pending = app.view.pending_page_reorder?;
    let page_count = app.session.doc.page_count();
    if pending.notebook_index == app.session.active_notebook
        && pending.from < page_count
        && pending.to < page_count
        && pending.from != pending.to
    {
        Some(pending)
    } else {
        None
    }
}

/// Shows the source and target page positions before reordering via drag-and-drop.
pub(crate) fn render_reorder_page_confirmation_body(
    app: &mut PaperCraftApp,
    ui: &mut egui::Ui,
    t: &Tokens,
) -> bool {
    let pending = valid_pending_page_reorder(app);
    ui.vertical(|ui| {
        if let Some(req) = pending {
            let from_num = req.from + 1;
            let to_num = req.to + 1;
            let delta = req.from.abs_diff(req.to);
            let step_noun = if delta == 1 { "position" } else { "positions" };
            let direction = if req.to < req.from {
                format!("{delta} {step_noun} earlier")
            } else {
                format!("{delta} {step_noun} later")
            };

            egui::Frame::NONE
                .fill(t.panel_bg)
                .corner_radius(CornerRadius::same(10))
                .inner_margin(Margin::same(12))
                .show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    ui.horizontal(|ui| {
                        let (badge, _) = ui.allocate_exact_size(Vec2::splat(36.0), Sense::hover());
                        ui.painter()
                            .rect_filled(badge, CornerRadius::same(9), t.accent_soft);
                        paint_icon(ui.painter(), badge.shrink(9.0), Icon::Paper, t.accent);
                        ui.vertical(|ui| {
                            ui.set_width(ui.available_width());
                            ui.add(
                                egui::Label::new(
                                    RichText::new(format!(
                                        "Move Page {from_num} to position {to_num}?"
                                    ))
                                    .size(14.5)
                                    .strong()
                                    .color(t.text),
                                )
                                .wrap(),
                            );
                            ui.add(
                                egui::Label::new(
                                    RichText::new(format!(
                                        "Page {from_num} -> Position {to_num}  •  {direction}"
                                    ))
                                    .size(11.5)
                                    .color(t.text_muted),
                                )
                                .wrap(),
                            );
                        });
                    });
                });
            ui.add_space(10.0);
            ui.add(
                egui::Label::new(
                    RichText::new(
                        "Pages in between will shift to keep your notebook in sequence. You can undo this reorder anytime.",
                    )
                    .size(12.0)
                    .color(t.text_muted),
                )
                .wrap(),
            );
        } else {
            ui.label(
                RichText::new("This page reorder is no longer available")
                    .size(15.0)
                    .strong()
                    .color(t.text),
            );
            ui.add_space(8.0);
            ui.add(
                egui::Label::new(
                    RichText::new("Close this dialog and try reordering the page again.")
                        .size(12.0)
                        .color(t.text_muted),
                )
                .wrap(),
            );
        }
    });
    false
}

fn remap_selected_pages_after_move(selected: &mut [usize], from: usize, to: usize) {
    for idx in selected.iter_mut() {
        *idx = if *idx == from {
            to
        } else if from < *idx && *idx <= to {
            idx.saturating_sub(1)
        } else if to <= *idx && *idx < from {
            idx.saturating_add(1)
        } else {
            *idx
        };
    }
}

/// Executes `page.move` only after the user confirms the dragged position change.
pub(crate) fn render_reorder_page_confirmation_footer(
    app: &mut PaperCraftApp,
    ui: &mut egui::Ui,
    t: &Tokens,
) -> bool {
    let valid_reorder = valid_pending_page_reorder(app);
    let target_valid = valid_reorder.is_some();
    let mut should_close = false;
    ui.horizontal(|ui| {
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            if primary_action_button(ui, "Move Page", target_valid, t).clicked()
                && let Some(req) = valid_reorder
            {
                crate::canvas::commit_pending_text(app);
                if app
                    .session
                    .execute("page.move", &json!({ "from": req.from, "to": req.to }))
                    .is_ok()
                {
                    remap_selected_pages_after_move(
                        &mut app.view.selected_page_indices,
                        req.from,
                        req.to,
                    );
                    app.mesh_cache.clear();
                    should_close = true;
                }
            }
            if secondary_action_button(ui, "Cancel", true, t).clicked() {
                should_close = true;
            }
        });
    });
    should_close
}

fn draw_pdf_insert_option_card(
    ui: &mut egui::Ui,
    id_salt: &str,
    icon: Icon,
    title: &str,
    subtitle: &str,
    selected: bool,
    t: &Tokens,
) -> egui::Response {
    let width = ui.available_width().max(120.0);
    let inner_pad = 11.0_f32;
    let badge_sz = 32.0_f32;
    let radio_sz = 16.0_f32;
    let gap = 10.0_f32;
    let text_w = (width - inner_pad * 2.0 - badge_sz - radio_sz - gap * 2.0).max(80.0);

    let title_galley =
        ui.painter()
            .layout_no_wrap(title.to_string(), egui::FontId::proportional(13.0), t.text);
    let sub_galley = ui.painter().layout(
        subtitle.to_string(),
        egui::FontId::proportional(11.5),
        t.text_muted,
        text_w,
    );
    let content_h = (title_galley.size().y + 2.0 + sub_galley.size().y).max(badge_sz);
    let height = content_h + inner_pad * 2.0;

    let id = ui.make_persistent_id(("papercraft_pdf_insert_option", id_salt));
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(width, height), Sense::click());
    let hover_t = crate::motion::hover_factor(ui.ctx(), id.with("hov"), resp.hovered());
    let sel_t = crate::motion::hover_factor(ui.ctx(), id.with("sel"), selected);

    let rest_fill = crate::motion::lerp_color(t.field_bg, t.border.gamma_multiply(0.28), hover_t);
    let fill = crate::motion::lerp_color(rest_fill, t.accent_soft, sel_t);
    let rest_border =
        crate::motion::lerp_color(t.border, t.text_muted.gamma_multiply(0.65), hover_t);
    let border = crate::motion::lerp_color(rest_border, t.accent, sel_t);
    let stroke_w = crate::motion::lerp_f32(1.0, 1.5, sel_t);
    ui.painter().rect(
        rect,
        CornerRadius::same(10),
        fill,
        Stroke::new(stroke_w, border),
        StrokeKind::Inside,
    );

    let badge_rect = Rect::from_min_size(
        pos2(rect.left() + inner_pad, rect.center().y - badge_sz * 0.5),
        Vec2::splat(badge_sz),
    );
    let badge_fill = crate::motion::lerp_color(
        t.panel_bg,
        t.accent.gamma_multiply(if t.is_dark { 0.24 } else { 0.14 }),
        sel_t,
    );
    ui.painter()
        .rect_filled(badge_rect, CornerRadius::same(8), badge_fill);
    let icon_color = crate::motion::lerp_color(t.icon_fg_muted, t.accent_icon_fg(), sel_t);
    paint_icon(ui.painter(), badge_rect.shrink(7.0), icon, icon_color);

    let text_x = badge_rect.right() + gap;
    let text_top = rect.center().y - (title_galley.size().y + 2.0 + sub_galley.size().y) * 0.5;
    let title_color = crate::motion::lerp_color(t.text, t.accent, sel_t * 0.35);
    ui.painter().galley_with_override_text_color(
        pos2(text_x, text_top),
        title_galley.clone(),
        title_color,
    );
    ui.painter().galley_with_override_text_color(
        pos2(text_x, text_top + title_galley.size().y + 2.0),
        sub_galley,
        t.text_muted,
    );

    let radio_center = pos2(rect.right() - inner_pad - radio_sz * 0.5, rect.center().y);
    let radio_border = crate::motion::lerp_color(t.border, t.accent, sel_t);
    ui.painter().circle_stroke(
        radio_center,
        radio_sz * 0.5 - 1.0,
        Stroke::new(crate::motion::lerp_f32(1.25, 1.75, sel_t), radio_border),
    );
    if sel_t > 0.01 {
        ui.painter()
            .circle_filled(radio_center, 4.0 * sel_t, t.accent);
    }

    resp.on_hover_cursor(egui::CursorIcon::PointingHand)
}

fn pdf_insert_summary_labels(items: &[crate::QueuedPdfImportItem]) -> (String, Option<String>) {
    if items.len() == 1 {
        return (items[0].display_name.clone(), None);
    }
    let heading = format!("{} PDF files selected", items.len());
    const MAX_PREVIEW: usize = 2;
    let preview = items
        .iter()
        .take(MAX_PREVIEW)
        .map(|it| it.display_name.as_str())
        .collect::<Vec<_>>()
        .join(", ");
    let extra = items.len().saturating_sub(MAX_PREVIEW);
    let detail = if extra > 0 {
        format!("{preview} (+{extra} more)")
    } else {
        preview
    };
    (heading, Some(detail))
}

/// Renders the placement question modal shown after selecting PDF(s) to insert into a notebook.
pub(crate) fn render_insert_pdf_position_body(
    app: &mut PaperCraftApp,
    ui: &mut egui::Ui,
    t: &Tokens,
) -> bool {
    let valid_state = app.view.pending_pdf_insert.as_ref().is_some_and(|pending| {
        pending.target_notebook_id == app.session.doc.id && !app.session.is_read_only()
    });
    if !valid_state {
        ui.vertical(|ui| {
            let message = if app.session.is_read_only() {
                "Read-Only mode is active — unlock this notebook to insert PDF pages."
            } else {
                "The selected PDF files are no longer pending for this notebook."
            };
            ui.label(
                RichText::new("Cannot insert PDF pages right now")
                    .size(14.5)
                    .strong()
                    .color(t.text),
            );
            ui.add_space(6.0);
            ui.add(egui::Label::new(RichText::new(message).size(12.0).color(t.text_muted)).wrap());
        });
        return false;
    }

    let (summary_heading, summary_detail, mut choice) = match app.view.pending_pdf_insert.as_ref() {
        Some(pending) => {
            let (h, d) = pdf_insert_summary_labels(&pending.items);
            (h, d, pending.placement)
        }
        None => return false,
    };
    let page_count = app.session.doc.page_count().max(1);
    let active_idx = app
        .session
        .doc
        .active_page_index()
        .min(page_count.saturating_sub(1));
    let has_cover = app.session.doc.has_cover_page();
    let active_is_cover = has_cover && active_idx == 0;
    let active_label = if active_is_cover {
        "Cover".to_string()
    } else {
        format!("Page {}", active_idx + 1)
    };
    let page_noun = if page_count == 1 { "page" } else { "pages" };

    ui.vertical(|ui| {
        ui.set_width(ui.available_width());
        egui::Frame::NONE
            .fill(t.panel_bg)
            .corner_radius(CornerRadius::same(10))
            .inner_margin(Margin::same(12))
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.horizontal(|ui| {
                    let (badge, _) = ui.allocate_exact_size(Vec2::splat(36.0), Sense::hover());
                    ui.painter()
                        .rect_filled(badge, CornerRadius::same(9), t.accent_soft);
                    paint_icon(ui.painter(), badge.shrink(9.0), Icon::PdfFile, t.accent);
                    ui.vertical(|ui| {
                        ui.set_width(ui.available_width());
                        ui.add(
                            egui::Label::new(
                                RichText::new(summary_heading)
                                    .size(14.0)
                                    .strong()
                                    .color(t.text),
                            )
                            .truncate(),
                        );
                        if let Some(detail) = summary_detail {
                            ui.add(
                                egui::Label::new(
                                    RichText::new(detail).size(11.5).color(t.text_muted),
                                )
                                .truncate(),
                            );
                        }
                        ui.add(
                            egui::Label::new(
                                RichText::new(format!(
                                    "Active: {active_label}  •  {page_count} {page_noun} in notebook"
                                ))
                                .size(11.5)
                                .color(t.text_muted),
                            )
                            .wrap(),
                        );
                    });
                });
            });

        ui.add_space(10.0);
        ui.label(
            RichText::new("Where should the new pages be inserted?")
                .size(12.5)
                .strong()
                .color(t.text),
        );
        ui.add_space(6.0);

        let after_sub = if active_is_cover {
            "Insert immediately after the Cover page (position 2).".to_string()
        } else {
            format!(
                "Insert immediately after Page {} (position {}).",
                active_idx + 1,
                active_idx + 2
            )
        };
        let end_sub = if has_cover && page_count == 1 {
            "Append after the Cover page at the end of this notebook.".to_string()
        } else {
            format!("Append after Page {page_count} at the end of this notebook.")
        };
        let start_sub = if has_cover {
            "Insert right after the Cover page (position 2).".to_string()
        } else {
            "Insert before Page 1 at the beginning of this notebook.".to_string()
        };

        let options = [
            (
                crate::PdfInsertPosition::AfterCurrent,
                "after_current",
                Icon::AddPage,
                "After current page",
                after_sub,
            ),
            (
                crate::PdfInsertPosition::End,
                "end",
                Icon::MoveDown,
                "At the end",
                end_sub,
            ),
            (
                crate::PdfInsertPosition::Start,
                "start",
                Icon::MoveUp,
                "At the start",
                start_sub,
            ),
        ];

        for (idx, (pos, salt, icon, title, sub)) in options.into_iter().enumerate() {
            if idx > 0 {
                ui.add_space(6.0);
            }
            if draw_pdf_insert_option_card(ui, salt, icon, title, &sub, choice == pos, t).clicked()
            {
                choice = pos;
            }
        }
    });

    if let Some(pending) = app.view.pending_pdf_insert.as_mut() {
        pending.placement = choice;
    }
    false
}

/// Footer bar for [`modal::ActiveModal::InsertPdfPosition`] (`Cancel` + `Insert Pages`).
pub(crate) fn render_insert_pdf_position_footer(
    app: &mut PaperCraftApp,
    ui: &mut egui::Ui,
    t: &Tokens,
) -> bool {
    let can_confirm = app.view.pending_pdf_insert.as_ref().is_some_and(|pending| {
        !pending.items.is_empty()
            && pending.target_notebook_id == app.session.doc.id
            && !app.session.is_read_only()
    });
    let mut should_close = false;
    ui.horizontal(|ui| {
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            if primary_action_button(ui, "Insert Pages", can_confirm, t).clicked()
                && let Some(pending) = app.view.pending_pdf_insert.take()
            {
                let position = pending.placement;
                let _ = app.confirm_pending_pdf_insert(pending, position);
                should_close = true;
            }
            if secondary_action_button(ui, "Cancel", true, t).clicked() {
                should_close = true;
            }
        });
    });
    should_close
}

pub(crate) struct TileMotionColors {
    pub(crate) fill: Color32,
    pub(crate) border_color: Color32,
    pub(crate) stroke: Stroke,
    pub(crate) fg_color: Color32,
}

pub(crate) fn tile_motion_colors(
    ui: &egui::Ui,
    id: egui::Id,
    selected: bool,
    t: &Tokens,
) -> TileMotionColors {
    let prev_hovered = ui
        .ctx()
        .data(|d| d.get_temp::<bool>(id.with("hov_mem")))
        .unwrap_or(false);
    let select_t = crate::motion::hover_factor(ui.ctx(), id.with("sel"), selected);
    let hover_t = crate::motion::hover_factor(ui.ctx(), id.with("hov"), prev_hovered && !selected);
    let rest_fill = crate::motion::lerp_color(t.panel_bg, t.border.gamma_multiply(0.3), hover_t);
    let fill = crate::motion::lerp_color(rest_fill, t.accent_soft, select_t);
    let rest_border =
        crate::motion::lerp_color(t.border, t.text_muted.gamma_multiply(0.55), hover_t);
    let border_color = crate::motion::lerp_color(rest_border, t.accent, select_t);
    let stroke = Stroke::new(crate::motion::lerp_f32(1.0, 1.5, select_t), border_color);
    let fg_color = crate::motion::lerp_color(t.text, t.accent, select_t);
    TileMotionColors {
        fill,
        border_color,
        stroke,
        fg_color,
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    use super::*;

    fn collect_shape_texts(shapes: &[egui::epaint::ClippedShape], out: &mut Vec<String>) {
        fn visit(shape: &egui::Shape, out: &mut Vec<String>) {
            match shape {
                egui::Shape::Text(text) => out.push(text.galley.text().to_string()),
                egui::Shape::Vec(items) => {
                    for s in items {
                        visit(s, out);
                    }
                }
                _ => {}
            }
        }
        for clipped in shapes {
            visit(&clipped.shape, out);
        }
    }

    #[test]
    fn new_notebook_and_settings_render_without_redundancy_and_support_custom_cover_color() {
        let ctx = egui::Context::default();
        let mut app = PaperCraftApp::default();
        let mut time_s = 0.0_f64;

        let run_step_texts = |ctx: &egui::Context,
                              app: &mut PaperCraftApp,
                              time_s: &mut f64,
                              dark: bool,
                              settings: bool,
                              events: Vec<egui::Event>| {
            *time_s += 0.04;
            let raw = egui::RawInput {
                screen_rect: Some(Rect::from_min_size(
                    egui::Pos2::ZERO,
                    Vec2::new(1280.0, 800.0),
                )),
                time: Some(*time_s),
                events,
                ..Default::default()
            };
            let out = ctx.run_ui(raw, |ui| {
                crate::theme::apply_visuals(
                    ui.ctx(),
                    if dark { UiTheme::Dark } else { UiTheme::Light },
                );
                if settings {
                    let _ = crate::new_notebook_modal::show_settings_with_flow(
                        app, ui, 1.0, 1.0, true, 1.0, 0.0,
                    );
                } else {
                    let _ = crate::new_notebook_modal::show(app, ui, 1.0, 1.0, true);
                }
            });
            let mut texts = Vec::new();
            collect_shape_texts(&out.shapes, &mut texts);
            out.drop_without_applying_deltas();
            texts.join(" | ")
        };

        let scroll_gallery_texts = |ctx: &egui::Context,
                                    app: &mut PaperCraftApp,
                                    time_s: &mut f64,
                                    dark: bool,
                                    settings: bool| {
            let mut seen = String::new();
            for delta_y in [-450.0_f32, -450.0, -450.0, -450.0, -450.0, 0.0] {
                let mut events = vec![egui::Event::PointerMoved(egui::pos2(800.0, 420.0))];
                if delta_y.abs() > 0.1 {
                    events.push(egui::Event::MouseWheel {
                        unit: egui::MouseWheelUnit::Point,
                        delta: Vec2::new(0.0, delta_y),
                        phase: egui::TouchPhase::Move,
                        source: egui::MouseWheelSource::Wheel,
                        modifiers: egui::Modifiers::NONE,
                    });
                }
                let frame_txt = run_step_texts(ctx, app, time_s, dark, settings, events);
                seen.push(' ');
                seen.push_str(&frame_txt);
            }
            *time_s += 0.5;
            let _ = run_step_texts(
                ctx,
                app,
                time_s,
                dark,
                settings,
                vec![egui::Event::PointerGone],
            );
            seen
        };

        modal::open(&mut app, modal::ActiveModal::NewNotebook);
        app.view.new_notebook_title = "Architecture Studio".to_string();
        app.view.new_notebook_cover = NotebookCover::custom_rgb(0x2B, 0x7A, 0x78);
        app.view
            .cover_color_draft
            .sync_from_cover(app.view.new_notebook_cover);
        assert!(app.view.cover_color_draft.open);
        assert_eq!(app.view.cover_color_draft.hex_draft, "#2B7A78");

        let assert_contains_all = |haystack: &str, expected: &[&str]| {
            for item in expected {
                assert!(haystack.contains(item), "missing {item:?}");
            }
        };
        let assert_omits_all = |haystack: &str, absent: &[&str]| {
            for item in absent {
                assert!(!haystack.contains(item), "unexpected {item:?}");
            }
        };

        // Cover gallery renders No Cover first, then Custom Covers & Classic Hardcovers (including Custom Color)
        // with the inline color studio open, and omits the removed Studio Palette group.
        let mut joined = String::new();
        for _ in 0..3 {
            joined = run_step_texts(&ctx, &mut app, &mut time_s, true, false, Vec::new());
        }
        assert_contains_all(
            &joined,
            &[
                "New Notebook",
                "No Cover",
                "Custom Covers",
                "Classic Hardcovers",
                "Custom Color",
            ],
        );
        assert_omits_all(&joined, &["Studio Palette", "Essentials"]);

        let scrolled_joined = scroll_gallery_texts(&ctx, &mut app, &mut time_s, true, false);
        assert_contains_all(
            &scrolled_joined,
            &[
                "Quick cover colors",
                "Artistic & Editorial",
                "Technical & Precision",
                "Textured & Pattern",
            ],
        );
        assert_omits_all(&scrolled_joined, &["Studio Palette"]);

        // Switching to Paper mode renders categorized paper templates cleanly.
        app.view.new_notebook_step = 1;
        let mut paper_joined = run_step_texts(&ctx, &mut app, &mut time_s, true, false, Vec::new());
        paper_joined.push(' ');
        paper_joined.push_str(&scroll_gallery_texts(
            &ctx,
            &mut app,
            &mut time_s,
            true,
            false,
        ));
        assert_contains_all(
            &paper_joined,
            &["Essentials", "Writing & Study", "Planners", "Specialty"],
        );

        // Switching back to a preset collapses the inline custom studio cleanly.
        let mut preset_draft = CoverColorDraftState::default();
        preset_draft.sync_from_cover(NotebookCover::SageGreen);
        assert!(!preset_draft.open);

        // Notebook settings also renders the split-pane Cover & Paper sections cleanly with custom cover open.
        app.session
            .execute(
                "notebook.create",
                &json!({
                    "title": "Field Sketchbook",
                    "cover": NotebookCover::custom_rgb(0xBE, 0x12, 0x3C),
                    "template": PaperTemplate::Dotted,
                    "paper_color": PaperColor::WarmCream,
                }),
            )
            .unwrap();
        modal::open(&mut app, modal::ActiveModal::NotebookSettings);
        assert!(app.view.cover_color_draft.open);
        assert_eq!(app.view.cover_color_draft.hex_draft, "#BE123C");

        for step in [0usize, 1usize] {
            app.view.notebook_settings_step = step;
            let mut joined_settings = String::new();
            for _ in 0..3 {
                joined_settings =
                    run_step_texts(&ctx, &mut app, &mut time_s, false, true, Vec::new());
            }
            assert!(joined_settings.contains("Notebook Settings"));
            if step == 0 {
                assert_contains_all(
                    &joined_settings,
                    &["No Cover", "Custom Covers", "Classic Hardcovers"],
                );
                let scrolled_settings =
                    scroll_gallery_texts(&ctx, &mut app, &mut time_s, false, true);
                assert_contains_all(&scrolled_settings, &["Custom Color", "Quick cover colors"]);
                assert_omits_all(&scrolled_settings, &["Studio Palette"]);
            } else {
                let mut paper_settings = joined_settings.clone();
                paper_settings.push(' ');
                paper_settings.push_str(&scroll_gallery_texts(
                    &ctx,
                    &mut app,
                    &mut time_s,
                    false,
                    true,
                ));
                assert_contains_all(
                    &paper_settings,
                    &["Essentials", "Writing & Study", "Planners", "Specialty"],
                );
            }
        }
    }

    fn find_modal_label_center(
        shapes: &[egui::epaint::ClippedShape],
        needle: &str,
    ) -> Option<egui::Pos2> {
        fn visit(shape: &egui::Shape, needle: &str) -> Option<egui::Pos2> {
            match shape {
                egui::Shape::Text(t) if t.galley.text() == needle => {
                    Some(t.pos + t.galley.rect.center().to_vec2())
                }
                egui::Shape::Vec(items) => items.iter().find_map(|s| visit(s, needle)),
                _ => None,
            }
        }
        shapes.iter().find_map(|c| visit(&c.shape, needle))
    }

    fn run_page_setup_modal_frame(
        ctx: &egui::Context,
        app: &mut PaperCraftApp,
        events: Vec<egui::Event>,
        time: f64,
    ) -> Vec<egui::epaint::ClippedShape> {
        let raw = egui::RawInput {
            screen_rect: Some(Rect::from_min_size(
                egui::Pos2::ZERO,
                Vec2::new(1280.0, 800.0),
            )),
            time: Some(time),
            events,
            ..Default::default()
        };
        let mut shapes = Vec::new();
        let out = ctx.run_ui(raw, |ui| {
            crate::theme::apply_light_visuals(ui.ctx());
            modal::show(app, ui);
        });
        shapes.extend(out.shapes.clone());
        out.drop_without_applying_deltas();
        shapes
    }

    fn click_page_setup_label(ctx: &egui::Context, app: &mut PaperCraftApp, label: &str, t0: f64) {
        let shapes = run_page_setup_modal_frame(ctx, app, Vec::new(), t0);
        let pos = find_modal_label_center(&shapes, label)
            .unwrap_or_else(|| panic!("expected modal label {label:?}"));
        for (pressed, dt) in [(true, 0.02), (false, 0.04)] {
            let _ = run_page_setup_modal_frame(
                ctx,
                app,
                vec![
                    egui::Event::PointerMoved(pos),
                    egui::Event::PointerButton {
                        pos,
                        button: egui::PointerButton::Primary,
                        pressed,
                        modifiers: egui::Modifiers::NONE,
                    },
                ],
                t0 + dt,
            );
        }
        let _ = run_page_setup_modal_frame(ctx, app, Vec::new(), t0 + 0.08);
    }

    fn settle_modal_frames(ctx: &egui::Context, app: &mut PaperCraftApp, mut t: f64) {
        for _ in 0..8 {
            let _ = run_page_setup_modal_frame(ctx, app, Vec::new(), t);
            t += 0.05;
        }
    }

    #[test]
    fn page_setup_modal_supports_live_preview_cancel_apply_all_and_add_page() {
        let ctx = egui::Context::default();
        let mut app = PaperCraftApp::default();
        let _ = app.session.execute("page.add", &json!({}));
        let _ = app.session.execute("page.select", &json!({ "index": 0 }));
        let orig_tpl = app.session.doc.paper_template;
        let orig_color = app.session.doc.paper_color;
        let (orig_w, orig_h) = app.session.doc.page_dimensions(0).unwrap();

        // Opening NotebookSettings starts on Cover (step 0); configure format/paper drafts, Cancel leaves document unchanged.
        modal::open(&mut app, modal::ActiveModal::NotebookSettings);
        assert_eq!(app.view.notebook_settings_step, 0);
        let _ = run_page_setup_modal_frame(&ctx, &mut app, Vec::new(), 0.05);
        app.view
            .page_setup_format
            .select_preset(papercraft_doc::PageResolutionPreset::A4);
        app.view
            .page_setup_format
            .set_orientation(papercraft_doc::PageOrientation::Landscape);
        assert_eq!(
            app.view.page_setup_format.preset,
            papercraft_doc::PageResolutionPreset::A4
        );
        assert_eq!(
            app.view.page_setup_format.orientation,
            papercraft_doc::PageOrientation::Landscape
        );

        // Click Paper card caption ("Ruled (Narrow)") in left sidebar to open Paper gallery.
        click_page_setup_label(&ctx, &mut app, orig_tpl.label(), 0.24);
        assert_eq!(app.view.notebook_settings_step, 1);

        click_page_setup_label(&ctx, &mut app, PaperTemplate::Grid.label(), 0.42);
        app.view.page_setup_color = PaperColor::DarkSlate;
        assert_eq!(app.view.page_setup_template, PaperTemplate::Grid);
        assert_eq!(app.view.page_setup_color, PaperColor::DarkSlate);
        assert_eq!(app.session.doc.paper_template, orig_tpl);

        click_page_setup_label(&ctx, &mut app, "Cancel", 0.60);
        assert_eq!(app.view.active_modal, None);
        assert_eq!(app.session.doc.paper_template, orig_tpl);
        assert_eq!(app.session.doc.paper_color, orig_color);
        assert_eq!(
            app.session.doc.page_dimensions(0).unwrap(),
            (orig_w, orig_h)
        );

        // Re-open, select A5 Landscape + All 2 Pages, switch to Paper -> Dotted + WarmCream -> Apply.
        settle_modal_frames(&ctx, &mut app, 0.85);
        modal::open(&mut app, modal::ActiveModal::NotebookSettings);
        let _ = run_page_setup_modal_frame(&ctx, &mut app, Vec::new(), 1.35);
        app.view
            .page_setup_format
            .select_preset(papercraft_doc::PageResolutionPreset::A5Compact);
        app.view
            .page_setup_format
            .set_orientation(papercraft_doc::PageOrientation::Landscape);
        click_page_setup_label(&ctx, &mut app, "All 2 Pages", 1.50);
        click_page_setup_label(&ctx, &mut app, orig_tpl.label(), 1.65);
        click_page_setup_label(&ctx, &mut app, PaperTemplate::Dotted.label(), 1.80);
        app.view.page_setup_color = PaperColor::WarmCream;
        click_page_setup_label(&ctx, &mut app, "Apply to All Pages", 1.95);

        assert_eq!(app.view.active_modal, None);
        assert_eq!(app.session.doc.paper_template, PaperTemplate::Dotted);
        assert_eq!(app.session.doc.paper_color, PaperColor::WarmCream);
        assert_eq!(app.session.doc.page_dimensions(0).unwrap(), (1190, 840));
        assert_eq!(app.session.doc.page_dimensions(1).unwrap(), (1190, 840));

        // Re-open, switch active page to US Letter Portrait + Checklist -> + Add Page with Style.
        settle_modal_frames(&ctx, &mut app, 2.2);
        modal::open(&mut app, modal::ActiveModal::NotebookSettings);
        let _ = run_page_setup_modal_frame(&ctx, &mut app, Vec::new(), 2.7);
        app.view
            .page_setup_format
            .select_preset(papercraft_doc::PageResolutionPreset::UsLetter);
        app.view
            .page_setup_format
            .set_orientation(papercraft_doc::PageOrientation::Portrait);
        app.view.notebook_settings_step = 1;
        click_page_setup_label(&ctx, &mut app, PaperTemplate::Checklist.label(), 2.95);
        click_page_setup_label(&ctx, &mut app, "+ Add Page with Style", 3.15);
        assert_eq!(app.view.active_modal, None);
        assert_eq!(app.session.doc.page_count(), 3);
        assert_eq!(app.session.doc.paper_template, PaperTemplate::Checklist);
        assert_eq!(app.session.doc.width, 1224);
        assert_eq!(app.session.doc.height, 1584);
        // Existing pages stayed at A5 Landscape independently of the newly inserted page.
        assert_eq!(app.session.doc.page_dimensions(0).unwrap(), (1190, 840));
    }

    fn find_modal_text_center_y(
        shapes: &[egui::epaint::ClippedShape],
        needle: &str,
    ) -> Option<f32> {
        fn visit(shape: &egui::epaint::Shape, needle: &str) -> Option<f32> {
            match shape {
                egui::epaint::Shape::Text(text) if text.galley.text() == needle => {
                    Some(text.pos.y + text.galley.size().y * 0.5)
                }
                egui::epaint::Shape::Vec(children) => {
                    children.iter().find_map(|child| visit(child, needle))
                }
                _ => None,
            }
        }
        shapes.iter().find_map(|c| visit(&c.shape, needle))
    }

    #[test]
    fn page_setup_modal_wraps_and_aligns_inline_row_labels() {
        let ctx = egui::Context::default();
        let mut app = PaperCraftApp::default();
        let _ = app.session.execute("page.add", &json!({}));
        let _ = app.session.execute("page.select", &json!({ "index": 0 }));
        modal::open(&mut app, modal::ActiveModal::NotebookSettings);
        app.view.notebook_settings_step = 1;

        let mut shapes_step1 = Vec::new();
        for frame in 0..8 {
            shapes_step1 =
                run_page_setup_modal_frame(&ctx, &mut app, Vec::new(), f64::from(frame) * 0.05);
        }

        let ly_apply = find_modal_text_center_y(&shapes_step1, "Apply to:")
            .unwrap_or_else(|| panic!("expected label \"Apply to:\""));
        let cy_apply = find_modal_text_center_y(&shapes_step1, "This Page Only")
            .unwrap_or_else(|| panic!("expected control \"This Page Only\""));
        assert!(
            (ly_apply - cy_apply).abs() <= 1.5,
            "\"Apply to:\" ({ly_apply:.2}) and \"This Page Only\" ({cy_apply:.2}) should align vertically"
        );

        let mut shapes_scrolled = Vec::new();
        for (i, delta_y) in [-600.0_f32, -600.0, -600.0, 0.0].into_iter().enumerate() {
            let mut events = vec![egui::Event::PointerMoved(egui::pos2(800.0, 420.0))];
            if delta_y.abs() > 0.1 {
                events.push(egui::Event::MouseWheel {
                    unit: egui::MouseWheelUnit::Point,
                    delta: Vec2::new(0.0, delta_y),
                    phase: egui::TouchPhase::Move,
                    source: egui::MouseWheelSource::Wheel,
                    modifiers: egui::Modifiers::NONE,
                });
            }
            shapes_scrolled = run_page_setup_modal_frame(
                &ctx,
                &mut app,
                events,
                0.45 + f64::from(i as u32) * 0.04,
            );
        }
        let ly_custom = find_modal_text_center_y(&shapes_scrolled, "Custom Paper Templates:")
            .unwrap_or_else(|| panic!("expected label \"Custom Paper Templates:\""));
        let cy_custom = find_modal_text_center_y(&shapes_scrolled, "Save Image as Template")
            .unwrap_or_else(|| panic!("expected control \"Save Image as Template\""));
        assert!(
            (ly_custom - cy_custom).abs() <= 1.5,
            "\"Custom Paper Templates:\" ({ly_custom:.2}) and \"Save Image as Template\" ({cy_custom:.2}) should align vertically"
        );

        // Verify custom cover Hex + input + RGB + Done row shares one horizontal centerline.
        let t = crate::theme::Tokens::light();
        let mut selected = NotebookCover::default();
        let mut draft = CoverColorDraftState {
            open: true,
            hsv: Color::from_hex("#2563EB")
                .unwrap_or(Color::BLACK)
                .with_alpha(1.0)
                .to_hsv(),
            hex_draft: "#2563EB".to_string(),
        };
        let raw = egui::RawInput {
            screen_rect: Some(Rect::from_min_size(
                egui::Pos2::ZERO,
                Vec2::new(600.0, 400.0),
            )),
            ..Default::default()
        };
        let out = ctx.run_ui(raw, |ui| {
            crate::theme::apply_light_visuals(ui.ctx());
            draw_custom_cover_hex_and_swatches(ui, &mut selected, &mut draft, &t);
        });
        let row_shapes = out.shapes.clone();
        out.drop_without_applying_deltas();

        let ys: Vec<f32> = ["Hex", "#2563EB", "37, 99, 235", "Done"]
            .iter()
            .map(|needle| {
                find_modal_text_center_y(&row_shapes, needle)
                    .unwrap_or_else(|| panic!("expected custom cover row text {needle:?}"))
            })
            .collect();
        let min_y = ys.iter().copied().fold(f32::INFINITY, f32::min);
        let max_y = ys.iter().copied().fold(f32::NEG_INFINITY, f32::max);
        assert!(
            max_y - min_y <= 1.5,
            "custom cover Hex/RGB/Done row should share vertical center: {ys:?}"
        );
    }

    fn collect_line_segments(shapes: &[egui::epaint::ClippedShape]) -> Vec<[egui::Pos2; 2]> {
        let mut out = Vec::new();
        fn visit(shape: &egui::epaint::Shape, out: &mut Vec<[egui::Pos2; 2]>) {
            match shape {
                egui::epaint::Shape::LineSegment { points, .. } => out.push(*points),
                egui::epaint::Shape::Vec(children) => {
                    for child in children {
                        visit(child, out);
                    }
                }
                _ => {}
            }
        }
        for clipped in shapes {
            visit(&clipped.shape, &mut out);
        }
        out
    }

    #[test]
    fn page_setup_footer_places_scope_switch_beside_save_without_overlap() {
        fn text_rect(shapes: &[egui::epaint::ClippedShape], needle: &str) -> Option<Rect> {
            fn visit(shape: &egui::epaint::Shape, needle: &str) -> Option<Rect> {
                match shape {
                    egui::epaint::Shape::Text(text) if text.galley.text() == needle => {
                        Some(Rect::from_min_size(text.pos, text.galley.size()))
                    }
                    egui::epaint::Shape::Vec(children) => {
                        children.iter().find_map(|child| visit(child, needle))
                    }
                    _ => None,
                }
            }
            shapes.iter().find_map(|c| visit(&c.shape, needle))
        }

        let ctx = egui::Context::default();
        let mut app = PaperCraftApp::default();
        for _ in 0..11 {
            let _ = app.session.execute("page.add", &json!({}));
        }
        modal::open(&mut app, modal::ActiveModal::NotebookSettings);

        for step in [0usize, 1] {
            app.view.notebook_settings_step = step;
            app.view.page_setup_apply_all = true;
            let mut shapes = Vec::new();
            for frame in 0..8 {
                shapes = run_page_setup_modal_frame(
                    &ctx,
                    &mut app,
                    Vec::new(),
                    step as f64 + f64::from(frame) * 0.05,
                );
            }
            assert!(
                text_rect(&shapes, "Rotate 90°").is_none(),
                "NotebookSettings top bar must match NewNotebook without Rotate 90°"
            );
            let top_std = text_rect(&shapes, "Standard").unwrap_or(Rect::NOTHING);
            let add = text_rect(&shapes, "+ Add Page with Style").unwrap_or(Rect::NOTHING);
            let label = text_rect(&shapes, "Apply to:").unwrap_or(Rect::NOTHING);
            let single = text_rect(&shapes, "This Page Only").unwrap_or(Rect::NOTHING);
            let all = text_rect(&shapes, "All 12 Pages").unwrap_or(Rect::NOTHING);
            let cancel = text_rect(&shapes, "Cancel").unwrap_or(Rect::NOTHING);
            let save = text_rect(&shapes, "Apply to All Pages").unwrap_or(Rect::NOTHING);
            for r in [top_std, add, label, single, all, cancel, save] {
                assert!(r.is_positive(), "missing control text on step {step}");
            }
            assert!((label.center().y - single.center().y).abs() <= 1.5);
            assert!(label.right() < single.left());
            assert!(single.right() < all.left());
            assert!((add.center().y - save.center().y).abs() <= 1.5);
            assert!(add.right() < cancel.left(), "{add:?} overlaps {cancel:?}");
            assert!(cancel.right() < save.left());
            assert!(top_std.bottom() < label.top());
            assert!(all.bottom() < save.top());
        }
    }

    #[test]
    fn paper_preview_insets_fill_inside_rounded_border_and_skips_transparent_border() {
        let ctx = egui::Context::default();
        let rect = Rect::from_min_size(pos2(10.0, 20.0), Vec2::new(72.0, 96.0));
        let colors = PaperColor::PureWhite.resolved_colors(UiTheme::Light, false);

        let out = ctx.run_ui(
            egui::RawInput {
                screen_rect: Some(Rect::from_min_size(
                    egui::Pos2::ZERO,
                    Vec2::new(200.0, 200.0),
                )),
                ..Default::default()
            },
            |ui| {
                paint_paper_preview_colors_rotated(
                    ui.painter(),
                    rect,
                    PaperTemplate::RuledNarrow,
                    colors,
                    Color32::from_rgb(0x3E, 0x45, 0x52),
                    0,
                );
            },
        );
        let paths: Vec<egui::epaint::PathShape> = out
            .shapes
            .iter()
            .filter_map(|c| match &c.shape {
                egui::Shape::Path(p) => Some(p.clone()),
                _ => None,
            })
            .collect();
        out.drop_without_applying_deltas();
        assert_eq!(paths.len(), 2, "expected inset rounded fill and border");
        let fill_bounds = paths[0].visual_bounding_rect();
        assert!(
            fill_bounds.left() >= rect.left() + 0.4 && fill_bounds.right() <= rect.right() - 0.4,
            "paper fill must stay inset inside border centerline: {fill_bounds:?} vs {rect:?}"
        );
        assert!((paths[1].stroke.width - 1.0).abs() < 1e-4);

        let out_borderless = ctx.run_ui(
            egui::RawInput {
                screen_rect: Some(Rect::from_min_size(
                    egui::Pos2::ZERO,
                    Vec2::new(200.0, 200.0),
                )),
                ..Default::default()
            },
            |ui| {
                paint_paper_preview_colors_rotated(
                    ui.painter(),
                    rect,
                    PaperTemplate::RuledNarrow,
                    colors,
                    Color32::TRANSPARENT,
                    0,
                );
            },
        );
        let borderless_paths = out_borderless
            .shapes
            .iter()
            .filter(|c| matches!(&c.shape, egui::Shape::Path(_)))
            .count();
        out_borderless.drop_without_applying_deltas();
        assert_eq!(
            borderless_paths, 1,
            "transparent border should emit only the inset fill path"
        );
    }

    #[test]
    fn page_setup_rotate_90_rotates_preview_across_all_four_angles() {
        let ctx = egui::Context::default();
        let mut app = PaperCraftApp::default();
        modal::open(&mut app, modal::ActiveModal::NotebookSettings);
        app.view.notebook_settings_step = 1;
        let shapes = run_page_setup_modal_frame(&ctx, &mut app, Vec::new(), 0.05);
        assert!(
            find_modal_label_center(&shapes, "Rotate 90°").is_none(),
            "NotebookSettings keeps the same top bar structure as NewNotebook without Rotate 90°"
        );

        // Verify RuledNarrow red margin line rotates left -> top -> right -> bottom across 0..4 turns.
        let colors = PaperColor::WarmCream.resolved_colors(UiTheme::Light, false);
        let mut margin_positions = Vec::new();
        for turns in 0..4 {
            let rect = if turns % 2 == 1 {
                Rect::from_center_size(pos2(100.0, 100.0), Vec2::new(76.0, 57.0))
            } else {
                Rect::from_center_size(pos2(100.0, 100.0), Vec2::new(57.0, 76.0))
            };
            let raw = egui::RawInput {
                screen_rect: Some(Rect::from_min_size(
                    egui::Pos2::ZERO,
                    Vec2::new(200.0, 200.0),
                )),
                ..Default::default()
            };
            let out = ctx.run_ui(raw, |ui| {
                paint_paper_preview_colors_rotated(
                    ui.painter(),
                    rect,
                    PaperTemplate::RuledNarrow,
                    colors,
                    Color32::GRAY,
                    turns,
                );
            });
            let segs = collect_line_segments(&out.shapes);
            out.drop_without_applying_deltas();
            // Last segment emitted by RuledNarrow is the margin line.
            margin_positions.push(*segs.last().expect("margin segment"));
        }
        // 0 deg: vertical on left half (< 100).
        assert!((margin_positions[0][0].x - margin_positions[0][1].x).abs() < 0.1);
        assert!(margin_positions[0][0].x < 100.0);
        // 90 deg: horizontal on top half (< 100).
        assert!((margin_positions[1][0].y - margin_positions[1][1].y).abs() < 0.1);
        assert!(margin_positions[1][0].y < 100.0);
        // 180 deg: vertical on right half (> 100).
        assert!((margin_positions[2][0].x - margin_positions[2][1].x).abs() < 0.1);
        assert!(margin_positions[2][0].x > 100.0);
        // 270 deg: horizontal on bottom half (> 100).
        assert!((margin_positions[3][0].y - margin_positions[3][1].y).abs() < 0.1);
        assert!(margin_positions[3][0].y > 100.0);
    }

    #[test]
    fn new_notebook_modal_supports_resolution_presets_and_custom_dimensions() {
        let ctx = egui::Context::default();
        let mut app = PaperCraftApp::default();

        modal::open(&mut app, modal::ActiveModal::NewNotebook);
        assert_eq!(app.view.new_notebook_step, 0);
        assert_eq!(
            app.view.new_notebook_format.preset,
            papercraft_doc::PageResolutionPreset::Standard
        );

        let mut texts = Vec::new();
        for frame in 0..5 {
            let shapes = run_page_setup_modal_frame(
                &ctx,
                &mut app,
                Vec::new(),
                0.02 + f64::from(frame) * 0.05,
            );
            texts.clear();
            collect_shape_texts(&shapes, &mut texts);
        }
        let joined = texts.join(" | ");
        assert!(joined.contains("Standard"), "got: {joined}");
        assert!(joined.contains("1200 × 1600 pt"), "got: {joined}");

        // Configure A4 + Landscape and create notebook directly without stepped Next clicks.
        app.view
            .new_notebook_format
            .select_preset(papercraft_doc::PageResolutionPreset::A4);
        app.view
            .new_notebook_format
            .set_orientation(papercraft_doc::PageOrientation::Landscape);
        app.view.new_notebook_title = "Deck A4".to_string();
        click_page_setup_label(&ctx, &mut app, "Create Notebook", 0.50);
        assert_eq!(app.view.active_modal, None);
        assert_eq!(app.session.doc.title, "Deck A4");
        assert_eq!(app.session.doc.page_dimensions(0), Some((1684, 1190)));

        // Re-open, configure Custom dimensions, verify inline Width/Height controls, and create.
        let mut settle_t = 0.75;
        for _ in 0..8 {
            let _ = run_page_setup_modal_frame(&ctx, &mut app, Vec::new(), settle_t);
            settle_t += 0.05;
        }
        modal::open(&mut app, modal::ActiveModal::NewNotebook);
        app.view.new_notebook_title = "UltraWide".to_string();
        app.view
            .new_notebook_format
            .set_custom_dimensions(2560, 1440);
        let mut custom_shapes = Vec::new();
        for frame in 0..6 {
            custom_shapes = run_page_setup_modal_frame(
                &ctx,
                &mut app,
                Vec::new(),
                1.30 + f64::from(frame) * 0.05,
            );
        }
        let mut custom_texts = Vec::new();
        collect_shape_texts(&custom_shapes, &mut custom_texts);
        let custom_joined = custom_texts.join(" | ");
        assert!(custom_joined.contains("Width"), "got: {custom_joined}");
        assert!(custom_joined.contains("Height"), "got: {custom_joined}");
        assert!(
            custom_joined.contains("2560 × 1440 pt"),
            "got: {custom_joined}"
        );

        click_page_setup_label(&ctx, &mut app, "Create Notebook", 1.75);
        assert_eq!(app.view.active_modal, None);
        assert_eq!(app.session.doc.title, "UltraWide");
        assert_eq!(app.session.doc.page_dimensions(0), Some((2560, 1440)));
    }

    #[test]
    fn new_notebook_creates_notebook_with_favorite_and_tags() {
        let ctx = egui::Context::default();
        let mut app = PaperCraftApp::default();
        app.session
            .execute(
                "notebook.setMetadata",
                &json!({ "index": 0, "tags": ["exam"] }),
            )
            .unwrap();

        modal::open(&mut app, modal::ActiveModal::NewNotebook);
        app.view.new_notebook_title = "Organic Chemistry".to_string();
        app.view.new_notebook_folder = "College/Spring".to_string();
        app.view.new_notebook_favorite = true;
        app.view.new_notebook_tag_input = "lab, lecture".to_string();
        let _ = run_page_setup_modal_frame(&ctx, &mut app, Vec::new(), 0.05);

        // Click the 1-click suggestion chip "+#exam" in the left sidebar and create directly.
        click_page_setup_label(&ctx, &mut app, "+#exam", 0.20);
        assert_eq!(app.view.new_notebook_tags, vec!["exam".to_string()]);

        click_page_setup_label(&ctx, &mut app, "Create Notebook", 0.45);

        assert_eq!(app.view.active_modal, None);
        assert_eq!(app.session.doc.title, "Organic Chemistry");
        assert_eq!(app.session.doc.folder_path, "College/Spring");
        assert!(app.session.doc.favorite);
        assert_eq!(app.session.doc.tags, vec!["exam", "lab", "lecture"]);
    }

    #[test]
    fn notebook_settings_edits_inline_tags_favorite_cover_and_page_style_end_to_end() {
        let ctx = egui::Context::default();
        let mut app = PaperCraftApp::default();
        app.session
            .execute(
                "notebook.setMetadata",
                &json!({
                    "index": 0,
                    "folder_path": "School/Term1",
                    "favorite": false,
                    "tags": ["draft", "physics"],
                }),
            )
            .unwrap();

        modal::open(&mut app, modal::ActiveModal::NotebookSettings);
        for frame in 0..4 {
            let _ = run_page_setup_modal_frame(
                &ctx,
                &mut app,
                Vec::new(),
                0.02 + f64::from(frame) * 0.03,
            );
        }

        // Click #draft chip text -> enters inline tag edit mode -> rename -> Save Changes commits it.
        click_page_setup_label(&ctx, &mut app, "#draft", 0.15);
        assert_eq!(app.view.tag_edit_index, Some(0));
        assert_eq!(app.view.tag_edit_draft, "draft");
        app.view.tag_edit_draft = "final".to_string();
        app.view.notebook_title_draft = "Physics Honors".to_string();
        app.view.notebook_tag_input_draft = "2026".to_string();
        let shapes = run_page_setup_modal_frame(&ctx, &mut app, Vec::new(), 0.24);

        // Click the Star Favorite icon_button directly below the "Favorite" header label.
        let fav_label_pos =
            find_modal_label_center(&shapes, "Favorite").expect("Favorite label should render");
        let star_pos = pos2(fav_label_pos.x, fav_label_pos.y + 22.0);
        for (pressed, dt) in [(true, 0.25), (false, 0.27)] {
            let _ = run_page_setup_modal_frame(
                &ctx,
                &mut app,
                vec![
                    egui::Event::PointerMoved(star_pos),
                    egui::Event::PointerButton {
                        pos: star_pos,
                        button: egui::PointerButton::Primary,
                        pressed,
                        modifiers: egui::Modifiers::NONE,
                    },
                ],
                dt,
            );
        }
        click_page_setup_label(&ctx, &mut app, "Sage Green", 0.35);
        click_page_setup_label(&ctx, &mut app, PaperTemplate::RuledNarrow.label(), 0.45);
        click_page_setup_label(&ctx, &mut app, PaperTemplate::Grid.label(), 0.55);
        click_page_setup_label(&ctx, &mut app, "Save Changes", 0.65);

        assert_eq!(app.view.active_modal, None);
        assert_eq!(app.session.doc.title, "Physics Honors");
        assert_eq!(app.session.doc.cover, NotebookCover::SageGreen);
        assert!(app.session.doc.favorite);
        assert_eq!(app.session.doc.tags, vec!["final", "physics", "2026"]);
        assert_eq!(app.session.doc.paper_template, PaperTemplate::Grid);
    }

    #[test]
    fn notebook_cover_and_paper_galleries_share_consistent_card_dimensions() {
        fn collect_card_rects_containing_label(
            shapes: &[egui::epaint::ClippedShape],
            label: &str,
        ) -> Vec<Rect> {
            fn collect_rects_and_centers(
                shape: &egui::epaint::Shape,
                label: &str,
                rects: &mut Vec<Rect>,
                centers: &mut Vec<egui::Pos2>,
            ) {
                match shape {
                    egui::epaint::Shape::Rect(r) => rects.push(r.rect),
                    egui::epaint::Shape::Text(t) if t.galley.text().contains(label) => {
                        centers.push(t.galley.rect.translate(t.pos.to_vec2()).center());
                    }
                    egui::epaint::Shape::Vec(children) => {
                        for child in children {
                            collect_rects_and_centers(child, label, rects, centers);
                        }
                    }
                    _ => {}
                }
            }
            let mut rects = Vec::new();
            let mut centers = Vec::new();
            for clipped in shapes {
                collect_rects_and_centers(&clipped.shape, label, &mut rects, &mut centers);
            }
            assert!(!centers.is_empty(), "expected tile label {label:?}");
            rects
                .into_iter()
                .filter(|r| {
                    centers.iter().any(|c| r.contains(*c))
                        && (90.0..=140.0).contains(&r.width())
                        && (100.0..=150.0).contains(&r.height())
                })
                .collect()
        }

        let ctx = egui::Context::default();
        let mut app = PaperCraftApp::default();
        modal::open(&mut app, modal::ActiveModal::NotebookSettings);

        let samples = [
            (0usize, "Classic Navy", "Plum Studio"),
            (1usize, "Dotted", "Grid"),
        ];
        let mut measured_sizes = Vec::new();
        for (step, first_label, second_label) in samples {
            app.view.notebook_settings_step = step;
            let mut shapes = Vec::new();
            for frame in 0..4 {
                shapes = run_page_setup_modal_frame(
                    &ctx,
                    &mut app,
                    Vec::new(),
                    f64::from(step as u32) + f64::from(frame) * 0.05,
                );
            }
            let r1 = collect_card_rects_containing_label(&shapes, first_label);
            let r2 = collect_card_rects_containing_label(&shapes, second_label);
            assert!(!r1.is_empty(), "missing card rect for {first_label:?}");
            assert!(!r2.is_empty(), "missing card rect for {second_label:?}");
            let card1 = r1[0];
            let card2 = r2[0];
            assert!(
                (card1.width() - card2.width()).abs() <= 1.0
                    && (card1.height() - card2.height()).abs() <= 1.0,
                "step {step} cards {card1:?} and {card2:?} differed in size"
            );
            measured_sizes.push((card1.width(), card1.height()));
        }

        assert!(
            (measured_sizes[0].0 - measured_sizes[1].0).abs() <= 1.0
                && (measured_sizes[0].1 - measured_sizes[1].1).abs() <= 1.0,
            "Cover ({:.1}×{:.1}) and Paper ({:.1}×{:.1}) gallery cards should match",
            measured_sizes[0].0,
            measured_sizes[0].1,
            measured_sizes[1].0,
            measured_sizes[1].1
        );
    }

    #[test]
    fn merge_notebooks_modal_delete_source_switch_toggles_flag() {
        let ctx = egui::Context::default();
        let mut app = PaperCraftApp::default();
        app.session
            .execute("notebook.create", &json!({ "title": "Target Book" }))
            .unwrap();
        app.view.transfer_merge_whole_notebook = Some(0);
        app.view.transfer_merge_delete_source = false;
        modal::open(&mut app, modal::ActiveModal::TransferPages);

        let mut shapes = Vec::new();
        for frame in 0..4 {
            shapes =
                run_page_setup_modal_frame(&ctx, &mut app, Vec::new(), f64::from(frame) * 0.05);
        }
        let label_pos = find_modal_label_center(
            &shapes,
            "Move merged source notebook to Trash after merging",
        )
        .expect("merge delete-source switch label should render");

        let _ = run_page_setup_modal_frame(
            &ctx,
            &mut app,
            vec![
                egui::Event::PointerMoved(label_pos),
                egui::Event::PointerButton {
                    pos: label_pos,
                    button: egui::PointerButton::Primary,
                    pressed: true,
                    modifiers: egui::Modifiers::NONE,
                },
            ],
            0.25,
        );
        let _ = run_page_setup_modal_frame(
            &ctx,
            &mut app,
            vec![egui::Event::PointerButton {
                pos: label_pos,
                button: egui::PointerButton::Primary,
                pressed: false,
                modifiers: egui::Modifiers::NONE,
            }],
            0.29,
        );
        assert!(app.view.transfer_merge_delete_source);
    }

    #[test]
    fn remap_selected_pages_after_move_tracks_moved_and_shifted_indices() {
        let mut forward = vec![0, 1, 3];
        remap_selected_pages_after_move(&mut forward, 0, 2);
        assert_eq!(forward, vec![2, 0, 3]);

        let mut backward = vec![0, 2, 3];
        remap_selected_pages_after_move(&mut backward, 2, 0);
        assert_eq!(backward, vec![1, 0, 3]);
    }

    #[test]
    fn tag_input_and_inline_rename_reject_duplicates_and_shake_action_buttons() {
        let mut tags = vec!["draft".to_string(), "notes".to_string()];
        assert!(!try_commit_tag_input_tokens("DRAFT", &mut tags));
        assert_eq!(tags, vec!["draft", "notes"]);
        assert!(!try_commit_tag_input_tokens("  , ;  ", &mut tags));
        assert!(try_commit_tag_input_tokens("final", &mut tags));
        assert_eq!(tags, vec!["draft", "notes", "final"]);

        let mut edit_idx = Some(0);
        let mut edit_draft = "FINAL".to_string();
        let mut focus_pending = false;
        assert!(!try_commit_active_tag_edit(
            &mut tags,
            &mut edit_idx,
            &mut edit_draft,
            &mut focus_pending,
        ));
        assert_eq!(edit_idx, Some(0));
        assert!(focus_pending);

        let ctx = egui::Context::default();
        let mut app = PaperCraftApp::default();
        modal::open(&mut app, modal::ActiveModal::NotebookSettings);
        app.view.notebook_settings_step = 0;
        app.view.notebook_tags_draft = vec!["draft".to_string()];
        app.view.notebook_tag_input_draft = "DRAFT".to_string();

        let mut shapes = Vec::new();
        for frame in 0..4 {
            shapes =
                run_page_setup_modal_frame(&ctx, &mut app, Vec::new(), f64::from(frame) * 0.05);
        }
        let add_pos =
            find_modal_label_center(&shapes, "Add").expect("Add tag button should render");
        let _ = run_page_setup_modal_frame(
            &ctx,
            &mut app,
            vec![
                egui::Event::PointerMoved(add_pos),
                egui::Event::PointerButton {
                    pos: add_pos,
                    button: egui::PointerButton::Primary,
                    pressed: true,
                    modifiers: egui::Modifiers::NONE,
                },
            ],
            0.25,
        );
        let _ = run_page_setup_modal_frame(
            &ctx,
            &mut app,
            vec![egui::Event::PointerButton {
                pos: add_pos,
                button: egui::PointerButton::Primary,
                pressed: false,
                modifiers: egui::Modifiers::NONE,
            }],
            0.29,
        );

        assert_eq!(app.view.notebook_tags_draft, vec!["draft"]);
        assert_eq!(app.view.notebook_tag_input_draft, "DRAFT");
        let shake_shapes = run_page_setup_modal_frame(&ctx, &mut app, Vec::new(), 0.32);
        let add_pos_shaking =
            find_modal_label_center(&shake_shapes, "Add").expect("shaking Add tag button");
        assert!(
            (add_pos_shaking.x - add_pos.x).abs() > 0.25,
            "expected Add tag button to shake horizontally: before={} after={}",
            add_pos.x,
            add_pos_shaking.x
        );
    }
}
