use image::{Rgb, RgbImage};
use openpnp::nozzle::{BoreSearch, inspect_bore};

#[test]
fn locates_the_requested_bore_in_original_pixels() {
    let image = RgbImage::from_fn(480, 320, |x, y| {
        let inside = [(240.0, 160.0), (33.0, 34.0)]
            .iter()
            .any(|(cx, cy)| (f64::from(x) - cx).hypot(f64::from(y) - cy) < 10.0);
        Rgb([if inside { 0 } else { 255 }; 3])
    });

    let center = inspect_bore(&image, "N045 links", BoreSearch::default())
        .measurement
        .unwrap();
    assert!((center.x_px - 240.0).abs() < 1.0);
    assert!((center.y_px - 160.0).abs() < 1.0);

    let mut search = BoreSearch {
        center_px: Some([22.0, 38.0]),
        radius_px: 22.0,
        expected_diameter_px: Some(center.diameter_px),
    };
    let edge = inspect_bore(&image, "N045 links", search)
        .measurement
        .unwrap();
    assert!((edge.x_px - 33.0).abs() < 1.0);
    assert!((edge.y_px - 34.0).abs() < 1.0);
    assert!((center.diameter_px - edge.diameter_px).abs() < 0.1);
    search.center_px = Some([85.0, 34.0]);
    assert!(
        inspect_bore(&image, "N045 links", search)
            .measurement
            .is_none()
    );
}

#[test]
fn sharper_edges_have_a_higher_normalized_focus_score() {
    let marked = |blur: f64| {
        RgbImage::from_fn(160, 160, |x, y| {
            let r = (f64::from(x) - 80.0).hypot(f64::from(y) - 80.0);
            let value = (35.0 + ((r - 12.0) / blur + 0.5).clamp(0.0, 1.0) * 190.0) as u8;
            Rgb([value; 3])
        })
    };
    let sharp = inspect_bore(&marked(1.0), "N045", BoreSearch::default())
        .measurement
        .unwrap();
    let soft = inspect_bore(&marked(6.0), "N045", BoreSearch::default())
        .measurement
        .unwrap();
    assert!(sharp.sharpness > soft.sharpness + 0.2, "{sharp:?} {soft:?}");
}
