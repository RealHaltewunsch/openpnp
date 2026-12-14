use image::{Rgb, RgbImage};
use openpnp::tape_vision::{TapeSearch, detect_row};

fn tape(bright: bool, on_grid: bool) -> RgbImage {
    let mut holes: Vec<_> = (0..6)
        .filter(|index| *index != 2)
        .map(|index| {
            [
                180,
                if on_grid {
                    62 + index * 64
                } else {
                    53 + index * 51
                },
            ]
        })
        .collect();
    holes.extend([[202, 212], [411, 204]]);
    RgbImage::from_fn(600, 450, |x, y| {
        let hole = holes.iter().any(|point| {
            let dx = (f64::from(x) - f64::from(point[0])) / 15.0;
            let dy = (f64::from(y) - f64::from(point[1])) / 12.0;
            dx * dx + dy * dy < 1.0
        });
        let value = if hole {
            if bright { 176 } else { 57 }
        } else {
            88 + (x / 10) as u8
        };
        Rgb([value; 3])
    })
}

fn search() -> TapeSearch {
    TapeSearch {
        mm_per_pixel: [0.05, 0.0625],
        diameter_mm: 1.5,
        pitch_mm: 4.0,
        expected_px: Some([290.0, 223.0]),
        lateral_distance_mm: 5.5,
        lateral_tolerance_mm: 1.0,
        allow_center_on_row: false,
    }
}

#[test]
fn detects_both_contrast_polarities_with_a_missing_hole() {
    for bright in [false, true] {
        let row = detect_row(&tape(bright, true), search()).unwrap().unwrap();
        assert_eq!(row.holes_mm.len(), 5);
        assert_eq!(row.last_index, 5);
        assert!((row.pitch_mm() - 4.0).abs() < 0.06);
        assert!((row.first_mm[0] - 9.0).abs() < 0.1);
    }
}

#[test]
fn rejects_an_off_grid_row_and_supports_search_on_a_tape_start() {
    assert!(detect_row(&tape(false, false), search()).unwrap().is_none());

    let image = tape(false, true);
    let mut options = search();
    options.expected_px = Some([180.0, 62.0]);
    assert!(detect_row(&image, options).unwrap().is_none());
    options.allow_center_on_row = true;
    let row = detect_row(&image, options).unwrap().unwrap();
    assert_eq!(row.holes_mm.len(), 5);
}
