use std::{
    path::{Path, PathBuf},
    sync::Arc,
};

use anyhow::{Context, Result, ensure};
use eframe::egui;
use image::{ImageFormat, RgbImage, imageops};
use openpnp::camera::CameraFrame;

use super::super::{BACKGROUND, MUTED};
use super::Update;

// Keep full-resolution pixels for export even when the GPU texture must be smaller.
pub(super) struct Snapshot {
    pub frame: Arc<RgbImage>,
    pub texture: egui::TextureHandle,
    pub analysis: Option<super::inference::Analysis>,
}

pub(super) fn preview(frame: RgbImage, max_side: u32) -> Update {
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
    Update::Frame(frame, image)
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
    snapshot: Option<&Snapshot>,
    scale: Option<[f64; 2]>,
    label: &str,
) {
    let (rect, response) = ui.allocate_exact_size(ui.available_size(), egui::Sense::hover());
    ui.painter().rect_filled(rect, 4.0, BACKGROUND);
    let Some(Snapshot {
        frame,
        texture,
        analysis,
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
    egui::Image::new(texture).paint_at(ui, image);
    if let Some(result) = analysis {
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

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn png_export_preserves_original_resolution_and_never_replaces_files() {
        let frame = RgbImage::from_pixel(120, 80, image::Rgb([14, 53, 76]));
        let Update::Frame(full, image) = preview(frame, 60) else {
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
