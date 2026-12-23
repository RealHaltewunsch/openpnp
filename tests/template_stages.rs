use anyhow::Result;
use image::{Rgb, RgbImage};
use openpnp::vision::pipeline_exec::{DetectedCircle, DetectedRotatedRect};
use openpnp::vision::template_stages::{
    AffineTransform2D, TemplateScoreMap, affine_warp_image, create_model_template_image,
    match_part_template, match_parts_template, match_template_scores, unwarp_circle,
    unwarp_rotated_rect,
};

fn image(width: u32, height: u32, color: [u8; 3]) -> RgbImage {
    RgbImage::from_pixel(width, height, Rgb(color))
}

fn template_pattern() -> RgbImage {
    // A 12x12 pattern with a distinct orientation: bright top bar and red
    // lower-left block on a dark background.
    let mut template = image(12, 12, [5, 5, 5]);
    for y in 2..6 {
        for x in 2..10 {
            template.put_pixel(x, y, Rgb([240, 240, 240]));
        }
    }
    for y in 6..10 {
        for x in 2..6 {
            template.put_pixel(x, y, Rgb([220, 30, 30]));
        }
    }
    template
}

fn paste(image: &mut RgbImage, overlay: &RgbImage, left: i32, top: i32) {
    for y in 0..overlay.height() {
        for x in 0..overlay.width() {
            let px = left + x as i32;
            let py = top + y as i32;
            if px >= 0 && py >= 0 && (px as u32) < image.width() && (py as u32) < image.height() {
                let pixel = *overlay.get_pixel(x, y);
                image.put_pixel(px as u32, py as u32, pixel);
            }
        }
    }
}

fn rotate_90_clockwise(image: &RgbImage) -> RgbImage {
    let (width, height) = image.dimensions();
    let mut output = RgbImage::new(height, width);
    for y in 0..height {
        for x in 0..width {
            output.put_pixel(height - 1 - y, x, *image.get_pixel(x, y));
        }
    }
    output
}

fn rotate_180(image: &RgbImage) -> RgbImage {
    rotate_90_clockwise(&rotate_90_clockwise(image))
}

#[test]
fn template_score_map_finds_exact_pattern_and_row_maxima() {
    let mut source = image(48, 36, [10, 12, 14]);
    let mut pattern = image(8, 8, [0, 0, 0]);
    for y in 0..8 {
        for x in 0..8 {
            pattern.put_pixel(
                x,
                y,
                Rgb([
                    (40 + x * 17 + y * 5) as u8,
                    (20 + x * 3 + y * 23) as u8,
                    (70 + x * 13 + y * 7) as u8,
                ]),
            );
        }
    }
    paste(&mut source, &pattern, 17, 11);

    let scores = match_template_scores(&source, &pattern).unwrap();
    assert_eq!((scores.width, scores.height), (41, 29));
    assert!((scores.max_val - 1.0).abs() < 1e-6, "{}", scores.max_val);
    let exact = scores.score(17, 11).unwrap();
    assert!((exact - 1.0).abs() < 1e-6, "{exact}");
    let maxima = scores.local_maxima(0.95, scores.max_val);
    assert!(maxima.contains(&(17, 11)), "{maxima:?}");
    assert!(scores.score(41, 0).is_none());
    assert!(scores.score(0, 29).is_none());

    let too_large = image(4, 4, [0, 0, 0]);
    assert!(match_template_scores(&too_large, &pattern).is_err());

    let constant = image(8, 8, [120, 120, 120]);
    let flat = match_template_scores(&source, &constant).unwrap();
    assert!(flat.scores.iter().all(|score| *score == 0.0));
    assert_eq!(flat.max_val, 0.0);
}

#[test]
fn local_maxima_matches_java_mat_maxima_plateaus_and_filtering() {
    let map = TemplateScoreMap {
        width: 5,
        height: 5,
        max_val: 9.0,
        scores: vec![
            0.0, 0.0, 0.0, 0.0, 0.0, //
            0.0, 1.0, 2.0, 1.0, 0.0, //
            0.0, 2.0, 9.0, 2.0, 0.0, //
            0.0, 1.0, 2.0, 1.0, 0.0, //
            0.0, 0.0, 0.0, 0.0, 0.0,
        ],
    };
    assert_eq!(map.local_maxima(1.0, 9.0), vec![(2, 2)]);
    assert!(map.local_maxima(9.5, 10.0).is_empty());

    let plateau = TemplateScoreMap {
        width: 4,
        height: 1,
        max_val: 5.0,
        scores: vec![1.0, 5.0, 5.0, 1.0],
    };
    assert_eq!(plateau.local_maxima(5.0, 5.0), vec![(2, 0)]);

    let empty = TemplateScoreMap {
        width: 0,
        height: 0,
        max_val: 0.0,
        scores: vec![],
    };
    assert!(empty.local_maxima(0.0, 1.0).is_empty());
}

#[test]
fn match_part_template_matches_upright_and_rotated_instances() -> Result<()> {
    let template = template_pattern();
    // Template image pixels 0..11 have center (5.5, 5.5); use an image region
    // whose center is also (31.5, 31.5) for exact sub-pixel alignment.
    let mut source = image(64, 64, [0, 0, 0]);
    paste(&mut source, &template, 26, 26);
    let model = DetectedRotatedRect {
        x: 31.5,
        y: 31.5,
        width: 12.0,
        height: 12.0,
        angle: 0.0,
    };
    let matches = match_part_template(&source, &template, None, &[model], 0.7)?;
    assert_eq!(matches.len(), 1);
    assert_eq!(matches[0].x, 31.5);
    assert_eq!(matches[0].y, 31.5);
    assert!((matches[0].angle - 0.0).abs() < 1e-6);

    let rotated = rotate_90_clockwise(&template);
    let mut rotated_source = image(64, 64, [0, 0, 0]);
    paste(&mut rotated_source, &rotated, 26, 26);
    let matches = match_part_template(&rotated_source, &template, None, &[model], 0.7)?;
    assert_eq!(matches.len(), 1);
    assert!(
        (matches[0].angle - 90.0).abs() < 1e-6,
        "unexpected angle {}",
        matches[0].angle
    );

    let no_model = match_part_template(&source, &template, None, &[], 0.7)?;
    assert!(no_model.is_empty());

    // A blank image region cannot match the structured template.
    let blank = image(64, 64, [0, 0, 0]);
    let no_match = match_part_template(&blank, &template, None, &[model], 0.7)?;
    assert!(no_match.is_empty());
    Ok(())
}

#[test]
fn match_parts_template_handles_multiple_candidates_and_skips_misses() -> Result<()> {
    let template = template_pattern();
    let mut source = image(96, 64, [0, 0, 0]);
    paste(&mut source, &template, 15, 26);
    paste(&mut source, &rotate_180(&template), 65, 26);
    let models = [
        DetectedRotatedRect {
            x: 20.5,
            y: 31.5,
            width: 12.0,
            height: 12.0,
            angle: 0.0,
        },
        DetectedRotatedRect {
            x: 70.5,
            y: 31.5,
            width: 12.0,
            height: 12.0,
            angle: 0.0,
        },
        DetectedRotatedRect {
            x: 45.5,
            y: 31.5,
            width: 12.0,
            height: 12.0,
            angle: 0.0,
        },
    ];
    let matches = match_parts_template(&source, &template, None, &models, 0.7)?;
    assert_eq!(matches.len(), 2);
    assert!((matches[0].x - 20.5).abs() < 1e-6);
    assert!((matches[0].angle - 0.0).abs() < 1e-6);
    assert!((matches[1].x - 70.5).abs() < 1e-6);
    let second = matches[1].angle.rem_euclid(360.0);
    assert!((second - 180.0).abs() < 1e-6, "angle {second}");
    Ok(())
}

#[test]
fn create_model_template_image_rotates_landscape_rect_to_portrait() -> Result<()> {
    // 20x10 landscape rectangle: left half red, right half blue.
    let mut source = image(80, 60, [0, 0, 0]);
    for y in 25..35 {
        for x in 30..40 {
            source.put_pixel(x, y, Rgb([220, 20, 20]));
        }
        for x in 40..50 {
            source.put_pixel(x, y, Rgb([20, 20, 220]));
        }
    }
    let rect = DetectedRotatedRect {
        x: 40.0,
        y: 30.0,
        width: 20.0,
        height: 10.0,
        angle: 0.0,
    };
    let (cropped, model) = create_model_template_image(&source, rect, 0.0)?;
    assert_eq!(cropped.dimensions(), (11, 21));
    assert_eq!(model.width, 10.0);
    assert_eq!(model.height, 20.0);
    assert_eq!(model.x, 5.5);
    assert_eq!(model.y, 10.5);
    assert!((model.angle - 0.0).abs() < 1e-6);
    // After the 90-degree counter-clockwise rotation the original right
    // (blue) half is at the top of the portrait crop.
    let top = *cropped.get_pixel(5, 2);
    let bottom = *cropped.get_pixel(5, 17);
    assert!(top.0[2] > 180 && top.0[0] < 60, "top {top:?}");
    assert!(bottom.0[0] > 180 && bottom.0[2] < 60, "bottom {bottom:?}");

    // Requesting degrees=90 keeps the landscape orientation in the output.
    let (landscape, model) = create_model_template_image(&source, rect, 90.0)?;
    assert_eq!(landscape.dimensions(), (21, 11));
    assert!((model.angle - 90.0).abs() < 1e-6);
    assert_eq!(model.width, 10.0);
    assert_eq!(model.height, 20.0);
    assert_eq!(model.x, 10.5);
    assert_eq!(model.y, 5.5);
    let left = *landscape.get_pixel(3, 5);
    let right = *landscape.get_pixel(16, 5);
    assert!(left.0[0] > 180, "left {left:?}");
    assert!(right.0[2] > 180, "right {right:?}");
    Ok(())
}

#[test]
fn affine_warp_and_unwarp_round_trip_rectangles_and_circles() -> Result<()> {
    let mut source = image(80, 60, [0, 0, 0]);
    for y in 20..40 {
        for x in 10..50 {
            source.put_pixel(x, y, Rgb([(x * 5) as u8, (y * 6) as u8, 100]));
        }
    }
    let (cropped, transform) = affine_warp_image(
        &source,
        (10.0, 20.0),
        (50.0, 20.0),
        (10.0, 40.0),
        40.0,
        20.0,
    )?;
    assert_eq!(cropped.dimensions(), (40, 20));
    assert_eq!(transform.apply(10.0, 20.0), (0.0, 0.0));
    assert_eq!(transform.apply(50.0, 20.0), (40.0, 0.0));
    assert_eq!(transform.apply(10.0, 40.0), (0.0, 20.0));
    for y in 0..20 {
        for x in 0..40 {
            assert_eq!(cropped.get_pixel(x, y), source.get_pixel(x + 10, y + 20));
        }
    }
    let inverse = transform.inverse()?;
    let (x, y) = inverse.apply(20.0, 10.0);
    assert!((x - 30.0).abs() < 1e-9);
    assert!((y - 30.0).abs() < 1e-9);

    // Non-uniform scaling: x' = 2*(x-10), y' = 3*(y-10).
    let (warped, scaling) = affine_warp_image(
        &source,
        (10.0, 10.0),
        (50.0, 10.0),
        (10.0, 30.0),
        80.0,
        60.0,
    )?;
    assert_eq!(warped.dimensions(), (80, 60));
    let (px, py) = scaling.apply(50.0, 30.0);
    assert!((px - 80.0).abs() < 1e-9);
    assert!((py - 60.0).abs() < 1e-9);

    let warped_circle = DetectedCircle {
        x: 30.0,
        y: 15.0,
        diameter: 12.0,
    };
    let circle = unwarp_circle(&scaling, warped_circle)?;
    assert!((circle.x - 25.0).abs() < 1e-9);
    assert!((circle.y - 15.0).abs() < 1e-9);
    // Horizontal radius 12 maps to 6, vertical radius 12 maps to 4: mean 5.
    assert!((circle.diameter - 5.0).abs() < 1e-9);

    let warped_rect = DetectedRotatedRect {
        x: 30.0,
        y: 15.0,
        width: 20.0,
        height: 12.0,
        angle: 0.0,
    };
    let rect = unwarp_rotated_rect(&scaling, warped_rect)?;
    assert!((rect.x - 25.0).abs() < 1e-9);
    assert!((rect.y - 15.0).abs() < 1e-9);
    assert!((rect.width - 10.0).abs() < 1e-9, "{}", rect.width);
    assert!((rect.height - 4.0).abs() < 1e-9, "{}", rect.height);
    assert!((rect.angle - 0.0).abs() < 1e-9, "{}", rect.angle);
    Ok(())
}

#[test]
fn affine_warp_and_inverse_reject_degenerate_inputs() {
    let source = image(20, 20, [0, 0, 0]);
    assert!(affine_warp_image(&source, (1.0, 1.0), (2.0, 2.0), (3.0, 3.0), 10.0, 10.0).is_err());
    assert!(affine_warp_image(&source, (0.0, 0.0), (10.0, 0.0), (0.0, 10.0), 0.0, 10.0).is_err());
    let singular = AffineTransform2D {
        a: 1.0,
        b: 2.0,
        c: 2.0,
        d: 4.0,
        e: 0.0,
        f: 0.0,
    };
    assert!(singular.inverse().is_err());
}
