use std::time::Duration;

use anyhow::Result;
use eframe::egui;
use image::RgbImage;
use openpnp::{
    camera::{CameraFrame, MeasuredFeature},
    vision::{DEFAULT_PORT, Detection, DetectionStatus, VisionClient, VisionHints, VisionTask},
};

use super::super::{AMBER, MUTED, TEAL};

#[derive(Clone, Copy)]
pub(super) struct Settings {
    task: VisionTask,
    port: u16,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            task: VisionTask::BottomVision,
            port: DEFAULT_PORT,
        }
    }
}

pub(super) struct Analysis {
    detection: Detection,
    measurement: Option<MeasuredFeature>,
}

impl Settings {
    pub fn controls(&mut self, ui: &mut egui::Ui, result: &mut Option<Analysis>) -> bool {
        let before = (self.task, self.port);
        let analyze = ui
            .horizontal(|ui| {
                ui.label("Vision");
                ui.selectable_value(&mut self.task, VisionTask::BottomVision, "Bottom vision");
                ui.selectable_value(&mut self.task, VisionTask::Homing, "Homing");
                ui.add(
                    egui::DragValue::new(&mut self.port)
                        .prefix("Port ")
                        .range(1..=65535),
                )
                .on_hover_text("Local service at 127.0.0.1");
                ui.button("Analyze")
                    .on_hover_text("Send the full frame to the local vision service")
                    .clicked()
            })
            .inner;
        if analyze || before != (self.task, self.port) {
            *result = None;
        }
        if let Some(result) = result {
            result.describe(ui);
        }
        analyze
    }

    pub fn analyze(self, frame: &RgbImage, scale: Option<[f64; 2]>) -> Result<Analysis> {
        let client = VisionClient::new(self.port, Duration::from_secs(10))?;
        let detection = client.infer_rgb(self.task, frame, &VisionHints::default())?;
        let measurement = if let Some(scale) = scale {
            CameraFrame::new(detection.image_size_px(), scale)?.project_detection(&detection)?
        } else {
            None
        };
        Ok(Analysis {
            detection,
            measurement,
        })
    }
}

impl Analysis {
    fn describe(&self, ui: &mut egui::Ui) {
        let d = &self.detection;
        let (status, color) = match d.status {
            DetectionStatus::Detected => ("Detected", TEAL),
            DetectionStatus::NoDetection => ("No detection", MUTED),
            DetectionStatus::Uncertain => ("Uncertain", AMBER),
        };
        ui.horizontal_wrapped(|ui| {
            ui.colored_label(
                color,
                format!("{status} · {:.1}% confidence", 100.0 * d.confidence),
            )
            .on_hover_text(format!("Model {}", d.model_version));
            if let Some(v) = d.visibility {
                ui.label(format!("{:.1}% visible", 100.0 * v));
            }
            if let Some([x, y]) = d.center_px {
                ui.label(format!("Center {x:.1}, {y:.1} px"));
            }
            if let Some(([w, h], angle)) = d.size_px.zip(d.angle_deg) {
                ui.label(format!("{w:.1} × {h:.1} px  ·  {angle:.1}°"));
            }
            if let Some(m) = &self.measurement {
                let [x, y] = m.center_offset_mm;
                ui.label(format!("Δx {x:+.3}   Δy {y:+.3} mm"));
                if let Some(([w, h], angle)) = m.housing_size_mm.zip(m.rotation_deg) {
                    ui.label(format!("{w:.3} × {h:.3} mm  ·  {angle:.1}°"));
                }
            }
        });
    }

    /// Draw on the displayed frame only. Saving the frame keeps the input pixels intact.
    pub fn overlay(&self, painter: &egui::Painter, rect: egui::Rect, size: egui::Vec2) {
        let Some([x, y]) = self.detection.center_px else {
            return;
        };
        let painter = painter.with_clip_rect(rect.intersect(painter.clip_rect()));
        let scale = rect.size() / size;
        let center = rect.min + egui::vec2(x as f32, y as f32) * scale;
        let stroke = egui::Stroke::new(1.75_f32, TEAL);
        painter.circle_stroke(center, 6.0, stroke);
        for offset in [egui::vec2(10.0, 0.0), egui::vec2(0.0, 10.0)] {
            painter.line_segment([center - offset, center + offset], stroke);
        }
        if let Some(([width, height], angle)) = self.detection.size_px.zip(self.detection.angle_deg)
        {
            let (sin, cos) = (angle as f32).to_radians().sin_cos();
            let a = 0.5 * width as f32 * egui::vec2(cos, sin) * scale;
            let b = 0.5 * height as f32 * egui::vec2(-sin, cos) * scale;
            painter.add(egui::Shape::closed_line(
                vec![
                    center - a - b,
                    center + a - b,
                    center + a + b,
                    center - a + b,
                ],
                stroke,
            ));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn overlay_projects_the_rotated_housing_in_preview_coordinates() {
        let analysis = Analysis {
            detection: serde_json::from_str(
                r#"{"task":"bottom-vision","status":"DETECTED",
                "confidence":0.95,"model_version":"mock","center_px":[100,50],
                "size_px":[20,10],"angle_deg":90}"#,
            )
            .unwrap(),
            measurement: None,
        };
        let ctx = egui::Context::default();
        let rect = egui::Rect::from_min_size(egui::pos2(5.0, 10.0), egui::vec2(100.0, 50.0));
        let out = ctx.run(Default::default(), |ctx| {
            let painter = ctx.layer_painter(egui::LayerId::background());
            analysis.overlay(&painter, rect, egui::vec2(200.0, 100.0));
        });
        let path = out
            .shapes
            .iter()
            .find_map(|shape| match &shape.shape {
                egui::Shape::Path(path) => Some(path),
                _ => None,
            })
            .unwrap();
        assert!(path.closed);
        assert_eq!(path.points.len(), 4);
        assert_eq!(path.points[0], egui::pos2(57.5, 30.0));
        assert_eq!(path.points[2], egui::pos2(52.5, 40.0));
    }
}
