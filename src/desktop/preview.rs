use eframe::egui::{self, Color32, Pos2, Rect, Stroke, Vec2, pos2, vec2};
use openpnp::{geometry::Side, job::JobPlan};

use crate::placement_color;
use crate::theme::{AMBER, BACKGROUND, MUTED, TEAL};

pub struct Preview {
    zoom: f32,
    pan: Vec2,
}

impl Default for Preview {
    fn default() -> Self {
        Self {
            zoom: 1.0,
            pan: Vec2::ZERO,
        }
    }
}

impl Preview {
    pub fn fit(&mut self) {
        *self = Self::default();
    }

    pub fn show(
        &mut self,
        ui: &mut egui::Ui,
        job: &JobPlan,
        visible: &[usize],
        side: Option<Side>,
        selection: &mut Option<usize>,
    ) {
        let (response, painter) =
            ui.allocate_painter(ui.available_size(), egui::Sense::click_and_drag());
        let rect = response.rect;
        painter.rect_filled(rect, 5.0, BACKGROUND);
        let Some(bounds) = Bounds::for_job(job) else {
            painter.text(
                rect.center(),
                egui::Align2::CENTER_CENTER,
                "This job has no boards",
                egui::FontId::proportional(16.0),
                MUTED,
            );
            return;
        };

        self.pan += response.drag_delta();
        if let Some(pointer) = response.hover_pos() {
            let scroll = ui.input(|input| input.smooth_scroll_delta.y);
            let previous = self.zoom;
            self.zoom = (previous * (scroll * 0.007).exp()).clamp(0.35, 18.0);
            let ratio = self.zoom / previous;
            let anchor = pointer - rect.center();
            self.pan = anchor + (self.pan - anchor) * ratio;
        }

        let scale = bounds.fit_scale(rect) * f64::from(self.zoom);
        let center = rect.center() + self.pan;
        let screen = |point: [f64; 2]| {
            pos2(
                center.x + ((point[0] - bounds.center[0]) * scale) as f32,
                center.y - ((point[1] - bounds.center[1]) * scale) as f32,
            )
        };

        // Choose a grid spacing in millimeters that stays legible at the current zoom.
        let spacing = 10.0_f64.powf((25.0 / scale).log10().ceil());
        let origin = screen([0.0, 0.0]);
        let step = (spacing * scale) as f32;
        grid(&painter, rect, origin, step);
        if step.is_finite() {
            painter.text(
                rect.left_bottom() + vec2(12.0, -10.0),
                egui::Align2::LEFT_BOTTOM,
                format!("Grid {spacing} mm"),
                egui::FontId::proportional(13.0),
                MUTED,
            );
        }

        for board in &job.boards {
            if side.is_some_and(|side| side != board.side) {
                continue;
            }
            let tint = match board.side {
                Side::Top => TEAL,
                Side::Bottom => AMBER,
            };
            let mut corners = board.corners_mm.map(screen).to_vec();
            if corners.iter().any(|point| !point.is_finite()) {
                continue;
            }
            corners.push(corners[0]);
            let strength = if board.enabled { 0.5 } else { 0.25 };
            painter.add(egui::Shape::line(
                corners,
                Stroke::new(1.0_f32, tint.gamma_multiply(strength)),
            ));
            if rect.contains(screen(board.corners_mm[0])) {
                painter.text(
                    screen(board.corners_mm[0]) + vec2(4.0, -4.0),
                    egui::Align2::LEFT_BOTTOM,
                    &board.id,
                    egui::FontId::proportional(12.0),
                    tint.gamma_multiply(0.7),
                );
            }
        }

        let mut nearest = None;
        let mut nearest_distance = 10.0_f32;
        let cursor = response.hover_pos();
        for index in visible {
            let row = &job.placements[*index];
            let point = screen([row.pose.x_mm, row.pose.y_mm]);
            if !rect.contains(point) {
                continue;
            }
            let selected = *selection == Some(*index);
            let color = placement_color(row);
            painter.circle_filled(point, if selected { 5.0 } else { 2.8 }, color);
            if selected {
                painter.circle_stroke(point, 8.0, Stroke::new(1.2_f32, Color32::WHITE));
            }
            if let Some(cursor) = cursor {
                let distance = point.distance(cursor);
                if distance < nearest_distance {
                    nearest = Some(*index);
                    nearest_distance = distance;
                }
            }
        }
        for mark in &job.fiducials {
            if side.is_some_and(|side| side != mark.side) {
                continue;
            }
            let point = screen([mark.pose.x_mm, mark.pose.y_mm]);
            if rect.contains(point) {
                painter.circle_stroke(point, 4.5, Stroke::new(1.0_f32, Color32::WHITE));
            }
        }
        if response.clicked() {
            *selection = nearest;
        }
        if let Some(index) = nearest {
            let row = &job.placements[index];
            response.on_hover_text(format!("{} · {}", row.board_id, row.placement_id));
        }
    }
}

fn grid(painter: &egui::Painter, rect: Rect, origin: Pos2, step: f32) {
    if !origin.is_finite() || !(10.0..=500.0).contains(&step) {
        return;
    }
    let stroke = Stroke::new(1.0_f32, Color32::from_rgb(28, 40, 50));
    let mut x = rect.left() + (origin.x - rect.left()).rem_euclid(step);
    while x < rect.right() {
        painter.vline(x, rect.y_range(), stroke);
        x += step;
    }
    let mut y = rect.top() + (origin.y - rect.top()).rem_euclid(step);
    while y < rect.bottom() {
        painter.hline(rect.x_range(), y, stroke);
        y += step;
    }
}

struct Bounds {
    center: [f64; 2],
    size: [f64; 2],
}

impl Bounds {
    fn for_job(job: &JobPlan) -> Option<Self> {
        let mut points = job
            .boards
            .iter()
            .flat_map(|board| board.corners_mm)
            .chain(
                job.placements
                    .iter()
                    .map(|row| [row.pose.x_mm, row.pose.y_mm]),
            )
            .chain(
                job.fiducials
                    .iter()
                    .map(|row| [row.pose.x_mm, row.pose.y_mm]),
            )
            .filter(|[x, y]| x.is_finite() && y.is_finite());
        let mut min = points.next()?;
        let mut max = min;
        for point in points {
            for axis in 0..2 {
                min[axis] = min[axis].min(point[axis]);
                max[axis] = max[axis].max(point[axis]);
            }
        }
        Some(Self {
            center: [min[0].midpoint(max[0]), min[1].midpoint(max[1])],
            size: [(max[0] - min[0]).max(1.0), (max[1] - min[1]).max(1.0)],
        })
    }

    fn fit_scale(&self, rect: Rect) -> f64 {
        let drawable = rect.shrink(32.0);
        let x = f64::from(drawable.width().max(1.0)) / self.size[0];
        let y = f64::from(drawable.height().max(1.0)) / self.size[1];
        x.min(y).max(f64::MIN_POSITIVE)
    }
}
