//! Manual fiducial measurements on a prepared camera frame.
use std::{path::PathBuf, sync::Arc};

use anyhow::{Context, Result};
use eframe::egui;
use openpnp::{
    alignment::{Alignment, FiducialMeasurement},
    camera::{
        CameraFrame, fiducial_circle,
        fiducials::{export_csv, measure},
    },
    job::{FiducialTarget, JobPlan},
};

use super::{AMBER, MUTED, TEAL, frame::Snapshot};

/// Per-exposure values. Never carry the previous camera position onto a new frame.
#[derive(Default)]
pub(super) struct MarkInput {
    camera_xy: [String; 2],
    pub point: Option<[f64; 2]>,
}

impl MarkInput {
    fn camera_xy(&self) -> Result<[f64; 2]> {
        let [x, y] = self.camera_xy.each_ref().map(|value| {
            value
                .trim()
                .parse::<f64>()
                .context("Enter both camera coordinates in mm.")
        });
        Ok([x?, y?])
    }

    fn measurement(
        &self,
        mark: &FiducialTarget,
        frame: CameraFrame,
    ) -> Result<FiducialMeasurement> {
        let point = self
            .point
            .context("Click the center of the fiducial in the image.")?;
        measure(mark, frame, self.camera_xy()?, point)
    }

    fn controls(&mut self, ui: &mut egui::Ui, size: [u32; 2]) {
        ui.horizontal_wrapped(|ui| {
            ui.label("Image center at exposure (machine mm)");
            for (axis, text) in ["X", "Y"].into_iter().zip(&mut self.camera_xy) {
                ui.label(axis);
                ui.add(egui::TextEdit::singleline(text).desired_width(80.0));
            }
        });
        if let Some(point) = &mut self.point {
            ui.horizontal_wrapped(|ui| {
                ui.label("Fiducial center (px)");
                for ((axis, value), bound) in ["X ", "Y "].into_iter().zip(point).zip(size) {
                    ui.add(
                        egui::DragValue::new(value)
                            .speed(0.1)
                            .fixed_decimals(2)
                            .range(0.0..=(f64::from(bound) - 0.01))
                            .prefix(axis),
                    );
                }
            });
        }
    }
}

pub(super) struct Measurements {
    pub active: bool,
    selected: usize,
    rows: Vec<FiducialMeasurement>,
    fit: Option<Result<String>>,
    export: Option<Result<PathBuf>>,
    diameter_mm: f64,
    search_radius_mm: f64,
}

impl Default for Measurements {
    fn default() -> Self {
        Self {
            active: false,
            selected: 0,
            rows: Vec::new(),
            fit: None,
            export: None,
            diameter_mm: 1.0,
            search_radius_mm: 1.5,
        }
    }
}

pub(super) struct DetectionRequest {
    image: Arc<image::RgbImage>,
    frame: CameraFrame,
    expected: [f64; 2],
    diameter_mm: f64,
    search_radius_mm: f64,
}

impl DetectionRequest {
    pub(super) fn detect(self) -> Result<[f64; 2]> {
        fiducial_circle::detect(
            &self.image,
            self.frame,
            self.expected,
            self.diameter_mm,
            self.search_radius_mm,
        )
    }
}

impl Measurements {
    pub fn unexported(&self) -> bool {
        !self.rows.is_empty() && !self.export.as_ref().is_some_and(Result::is_ok)
    }

    fn find(&self, mark: &FiducialTarget) -> Option<usize> {
        self.rows
            .iter()
            .position(|row| row.holder_id == mark.holder_id && row.fiducial_id == mark.fiducial_id)
    }

    fn recompute(&mut self, job: &JobPlan) {
        self.export = None;
        self.fit = (!self.rows.is_empty()).then(|| {
            let alignment = Alignment::fit(job, &self.rows)?;
            let max_rms = alignment
                .residuals()
                .map(|(_, rms)| rms)
                .fold(0.0, f64::max);
            Ok(format!(
                "{} marked · max RMS {max_rms:.4} mm",
                self.rows.len()
            ))
        });
    }

    fn record(&mut self, job: &JobPlan, row: FiducialMeasurement) {
        if let Some(index) = self.find(&job.fiducials[self.selected]) {
            self.rows[index] = row;
        } else {
            self.rows.push(row);
        }
        self.recompute(job);
    }

    fn export(&mut self, job: &JobPlan) {
        let Some(mut path) = rfd::FileDialog::new()
            .set_title("Export fiducial measurements to a new CSV")
            .add_filter("Fiducial measurements", &["csv"])
            .set_file_name("measurements.csv")
            .save_file()
        else {
            return;
        };
        if path.extension().is_none() {
            path.set_extension("csv");
        }
        self.export = Some(export_csv(job, &self.rows, &path).map(|_| path));
    }

    pub fn controls(
        &mut self,
        ui: &mut egui::Ui,
        job: &JobPlan,
        mut snapshot: Option<&mut Snapshot>,
        scale: Option<[f64; 2]>,
        down: bool,
    ) -> Option<DetectionRequest> {
        let marks = &job.fiducials;
        if marks.is_empty() {
            ui.colored_label(MUTED, "This job has no active fiducials.");
            return None;
        }
        let mut detection = None;
        let previous = self.selected;
        let label = |mark: &FiducialTarget| {
            let holder = if mark.holder_id.is_empty() {
                "Root"
            } else {
                &mark.holder_id
            };
            format!("{holder} · {}", mark.fiducial_id)
        };
        ui.horizontal_wrapped(|ui| {
            egui::ComboBox::from_id_salt("fiducial-target")
                .selected_text(label(&marks[self.selected]))
                .width(210.0)
                .truncate()
                .show_ui(ui, |ui| {
                    for (i, mark) in marks.iter().enumerate() {
                        let mut text = label(mark);
                        if let Some(index) = self.find(mark) {
                            let row = &self.rows[index];
                            text.push_str(&format!("  ({:.3}, {:.3} mm)", row.x_mm, row.y_mm));
                        }
                        ui.selectable_value(&mut self.selected, i, text);
                    }
                });
            let mark = &marks[self.selected];
            ui.colored_label(
                MUTED,
                format!("Nominal {:.3}, {:.3} mm", mark.pose.x_mm, mark.pose.y_mm),
            );
            if let Some(i) = self.find(mark) {
                let row = &self.rows[i];
                ui.label(format!("Measured {:.3}, {:.3} mm", row.x_mm, row.y_mm));
                if ui.button("Remove").clicked() {
                    self.rows.remove(i);
                    self.recompute(job);
                }
            }
        });
        if self.selected != previous {
            if let Some(s) = &mut snapshot {
                s.mark.point = None;
            }
        }
        match (snapshot, scale, down) {
            (_, _, false) | (_, None, _) => {
                ui.colored_label(
                    MUTED,
                    "Select a calibrated downward-looking camera profile.",
                );
            }
            (None, _, _) => {
                ui.colored_label(MUTED, "Open an image or capture a frame.");
            }
            (Some(snapshot), Some(scale), true) => {
                let size = [snapshot.frame.width(), snapshot.frame.height()];
                let mark = &marks[self.selected];
                snapshot.mark.controls(ui, size);
                let calibration = CameraFrame::new(size, scale);
                ui.horizontal_wrapped(|ui| {
                    ui.label("Pad diameter (mm)");
                    ui.add(
                        egui::DragValue::new(&mut self.diameter_mm)
                            .speed(0.01)
                            .range(0.01..=100.0),
                    );
                    ui.label("Search radius (mm)");
                    ui.add(
                        egui::DragValue::new(&mut self.search_radius_mm)
                            .speed(0.01)
                            .range(0.01..=100.0),
                    );
                    if let (Ok(frame), Ok([x, y])) = (&calibration, snapshot.mark.camera_xy()) {
                        if ui.button("Find circular fiducial").clicked() {
                            detection = Some(DetectionRequest {
                                image: snapshot.frame.clone(),
                                frame: *frame,
                                expected: frame
                                    .pixel_at_offset([mark.pose.x_mm - x, mark.pose.y_mm - y]),
                                diameter_mm: self.diameter_mm,
                                search_radius_mm: self.search_radius_mm,
                            });
                        }
                    }
                });
                let measured = calibration.and_then(|frame| snapshot.mark.measurement(mark, frame));
                match measured {
                    Ok(row) => {
                        ui.horizontal_wrapped(|ui| {
                            ui.label(format!("Machine X {:.4}  Y {:.4} mm", row.x_mm, row.y_mm));
                            let label = if self.find(mark).is_some() {
                                "Replace measurement"
                            } else {
                                "Record measurement"
                            };
                            if ui.button(label).clicked() {
                                self.record(job, row);
                                snapshot.mark.point = None;
                            }
                        });
                    }
                    Err(e) => {
                        ui.colored_label(MUTED, e.to_string());
                    }
                }
            }
        }
        ui.horizontal_wrapped(|ui| {
            if ui
                .add_enabled(
                    self.fit.as_ref().is_some_and(Result::is_ok),
                    egui::Button::new("Export CSV…"),
                )
                .clicked()
            {
                self.export(job);
            }
            match &self.fit {
                None => {
                    ui.colored_label(MUTED, "Measure at least two marks on each chosen holder.")
                }
                Some(Ok(summary)) => ui.colored_label(TEAL, summary),
                Some(Err(e)) => {
                    ui.colored_label(AMBER, format!("{} marked · {e:#}", self.rows.len()))
                }
            };
        });
        match &self.export {
            Some(Ok(path)) => {
                ui.add(egui::Label::new(format!("Saved {}", path.display())).truncate());
            }
            Some(Err(error)) => {
                ui.colored_label(AMBER, format!("{error:#}"));
            }
            None if !self.rows.is_empty() => {
                ui.colored_label(AMBER, "Export before changing jobs or closing OpenPnP.");
            }
            None => {}
        }
        detection
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use openpnp::job::load_job;

    #[test]
    fn unsaved_measurements_guard_job_switch_and_survive_camera_close() {
        let mut desktop = crate::Desktop::default();
        let path = PathBuf::from("samples/EAT001/EAT001.job.xml");
        desktop.open(path.clone());
        let job = desktop.job.as_ref().unwrap().1.clone();
        let frame = CameraFrame::new([400, 300], [0.02, 0.01]).unwrap();
        let row = measure(&job.fiducials[0], frame, [5.0, 6.0], [200.0, 150.0]).unwrap();
        desktop.camera.measurements.record(&job, row);
        desktop.camera.close_preview();
        desktop.request_open(path);
        assert!(desktop.ui.pending_navigation.is_some());
        assert!(desktop.camera.unexported());
        desktop.camera.review_measurements();
        assert!(desktop.camera.visible);
        assert!(desktop.camera.measurements.active);
        desktop.camera.reset_job();
        assert!(!desktop.camera.unexported());
    }

    #[test]
    fn requires_explicit_pose_and_point_then_replaces_one_measurement() {
        let job = load_job("samples/EAT001/EAT001.job.xml").unwrap();
        let frame = CameraFrame::new([400, 300], [0.02, 0.01]).unwrap();
        let mut input = MarkInput::default();
        let mark = &job.fiducials[0];
        assert!(input.measurement(mark, frame).is_err());
        input.point = Some([215.0, 170.0]);
        assert!(input.measurement(mark, frame).is_err());
        input.camera_xy = ["22.5".into(), "-1.75".into()];
        let mut panel = Measurements::default();
        panel.record(&job, input.measurement(mark, frame).unwrap());
        assert!(panel.fit.as_ref().unwrap().is_err());
        input.point = Some([210.0, 150.0]);
        panel.record(&job, input.measurement(mark, frame).unwrap());
        assert_eq!(panel.rows.len(), 1);
        assert_eq!(panel.rows[0].x_mm, 22.7);
        assert_eq!(panel.rows[0].y_mm, -1.75);
        panel.selected = 1;
        input.camera_xy = ["42.5".into(), "9.5".into()];
        panel.record(&job, input.measurement(&job.fiducials[1], frame).unwrap());
        assert!(panel.fit.as_ref().unwrap().is_ok());
    }
}
