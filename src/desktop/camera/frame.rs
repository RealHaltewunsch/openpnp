use std::{
    path::{Path, PathBuf},
    sync::Arc,
};

use anyhow::{Context, Result, ensure};
use eframe::egui;
use image::{ImageFormat, RgbImage, imageops};
use openpnp::camera::CameraFrame;

use super::Update;
use crate::theme::{AMBER, BACKGROUND, MUTED};

// Keep full-resolution pixels for export even when the GPU texture must be smaller.
pub(super) struct Snapshot {
    pub frame: Arc<RgbImage>,
    pub texture: egui::TextureHandle,
    pub analysis: Option<super::inference::Analysis>,
    pub mark: super::fiducials::MarkInput,
    pub source: Option<String>,
}

pub(super) fn preview(frame: RgbImage, max_side: u32, source: Option<String>) -> Update {
    let (width, height) = frame.dimensions();
    let thumbnail;
    let rgb = if width.max(height) > max_side {
        let scale = f64::from(max_side) / f64::from(width.max(height));
        let scaled = |n: u32| ((f64::from(n) * scale).round() as u32).max(1);
        thumbnail = imageops::thumbnail(&frame, scaled(width), scaled(height));
        &thumbnail
    } else {
        &frame
    };
    let size = [rgb.width() as usize, rgb.height() as usize];
    let image = egui::ColorImage::from_rgb(size, rgb.as_raw());
    Update::Frame(frame, image, source)
}

pub(super) fn save_png(frame: &RgbImage, mut path: PathBuf) -> Result<PathBuf> {
    if path.extension().is_none() {
        path.set_extension("png");
    }
    ensure!(
        path.extension()
            .is_some_and(|ext| ext.eq_ignore_ascii_case("png")),
        "Choose a PNG filename"
    );
    let directory = path
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    let mut temp = tempfile::NamedTempFile::new_in(directory)?;
    frame
        .write_to(&mut temp, ImageFormat::Png)
        .context("encoding camera PNG")?;
    temp.as_file().sync_all()?;
    temp.persist_noclobber(&path)
        .with_context(|| format!("creating {}", path.display()))?;
    Ok(path)
}

pub(super) fn show(
    ui: &mut egui::Ui,
    snapshot: Option<&mut Snapshot>,
    marking: bool,
    scale: Option<[f64; 2]>,
    label: &str,
) {
    let sense = if marking {
        egui::Sense::click()
    } else {
        egui::Sense::hover()
    };
    let (rect, response) = ui.allocate_exact_size(ui.available_size(), sense);
    ui.painter().rect_filled(rect, 4.0, BACKGROUND);
    let Some(Snapshot {
        frame,
        texture,
        analysis,
        mark,
        ..
    }) = snapshot
    else {
        ui.painter().text(
            rect.center(),
            egui::Align2::CENTER_CENTER,
            label,
            egui::FontId::default(),
            MUTED,
        );
        return;
    };
    let (w, h) = frame.dimensions();
    let size = egui::vec2(w as f32, h as f32);
    let available = (rect.size() - egui::vec2(8.0, 30.0)).max(egui::Vec2::splat(1.0));
    let image = egui::Rect::from_center_size(
        rect.center() - egui::vec2(0.0, 11.0),
        size * (available / size).min_elem(),
    );
    egui::Image::new(&*texture).paint_at(ui, image);
    if marking {
        if response.clicked() {
            if let Some(point) = response
                .interact_pointer_pos()
                .and_then(|pos| image_point(image, size, pos))
            {
                mark.point = Some(point);
            }
        }
        if let Some([x, y]) = mark.point {
            let at = image.min + egui::vec2(x as f32, y as f32) / size * image.size();
            let stroke = egui::Stroke::new(1.5_f32, AMBER);
            let halo = egui::Stroke::new(4.0_f32, egui::Color32::from_white_alpha(220));
            let painter = ui.painter().with_clip_rect(image.intersect(ui.clip_rect()));
            painter.circle_stroke(at, 6.0, halo);
            for offset in [egui::vec2(11.0, 0.0), egui::vec2(0.0, 11.0)] {
                painter.line_segment([at - offset, at + offset], halo);
            }
            painter.circle_stroke(at, 6.0, stroke);
            for offset in [egui::vec2(11.0, 0.0), egui::vec2(0.0, 11.0)] {
                painter.line_segment([at - offset, at + offset], stroke);
            }
        }
    } else if let Some(result) = analysis {
        result.overlay(ui.painter(), image, size);
    }
    let mut text = format!("{w} × {h} px");
    if let Some(position) = response.hover_pos().filter(|p| image.contains(*p)) {
        let point = (position - image.min) / image.size() * size;
        text.push_str(&format!("    x {:.1}   y {:.1} px", point.x, point.y));
        if let Some(camera) = scale.and_then(|s| CameraFrame::new([w, h], s).ok()) {
            let [x, y] = camera.pixel_offset_mm([point.x.into(), point.y.into()]);
            text.push_str(&format!("    Δx {x:+.3}   Δy {y:+.3} mm"));
        }
    }
    ui.painter().text(
        rect.center_bottom() - egui::vec2(0.0, 4.0),
        egui::Align2::CENTER_BOTTOM,
        text,
        egui::FontId::default(),
        MUTED,
    );
}

fn image_point(image: egui::Rect, size: egui::Vec2, pos: egui::Pos2) -> Option<[f64; 2]> {
    let point = (pos - image.min) / image.size() * size;
    ((0.0..size.x).contains(&point.x) && (0.0..size.y).contains(&point.y))
        .then_some([f64::from(point.x), f64::from(point.y)])
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn map_click_to_original_image_excluding_letterbox_and_far_edge() {
        let rect = egui::Rect::from_min_size(egui::pos2(40.0, 80.0), egui::vec2(400.0, 300.0));
        let size = egui::vec2(3200.0, 2400.0);
        assert_eq!(
            image_point(rect, size, rect.center()),
            Some([1600.0, 1200.0])
        );
        assert_eq!(
            image_point(rect, size, egui::pos2(140.0, 305.0)),
            Some([800.0, 1800.0])
        );
        assert_eq!(image_point(rect, size, egui::pos2(140.0, 79.0)), None);
        assert_eq!(image_point(rect, size, rect.max), None);
    }

    #[test]
    fn png_export_preserves_original_resolution_and_never_replaces_files() {
        let frame = RgbImage::from_pixel(120, 80, image::Rgb([14, 53, 76]));
        let Update::Frame(full, image, _) = preview(frame, 60, None) else {
            unreachable!()
        };
        assert_eq!(image.size, [60, 40]);
        assert_eq!(image.pixels[0], egui::Color32::from_rgb(14, 53, 76));
        let dir = tempfile::tempdir().unwrap();
        let file = save_png(&full, dir.path().join("capture")).unwrap();
        assert_eq!(file, dir.path().join("capture.png"));
        assert!(save_png(&RgbImage::new(1, 1), file.clone()).is_err());
        assert_eq!(image::open(file).unwrap().to_rgb8(), full);
        assert!(save_png(&full, dir.path().join("capture.jpg")).is_err());
    }
}
