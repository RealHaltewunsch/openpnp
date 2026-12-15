//! Apply configured OpenPnP camera image transforms to a raw saved frame.

use std::{io::Write, path::Path};

use anyhow::{Context, Result, ensure};
use image::{ImageEncoder, Rgb, RgbImage, codecs::png::PngEncoder, imageops};

use crate::{
    camera::read_camera,
    image_tools::load_rgb,
    xml::{self, Element},
};

/// Read PNG or JPEG under the same dimension limits as captured frames.
/// Supply transforms only for a raw input, never for a prepared frame.
pub fn read_frame(
    path: impl AsRef<Path>,
    transform: Option<&CameraImageTransform>,
) -> Result<RgbImage> {
    let frame = load_rgb(path.as_ref())?;
    match transform {
        Some(transform) => transform.transform(frame),
        None => Ok(frame),
    }
}

pub(crate) fn write_png(frame: &RgbImage, writer: impl Write) -> Result<()> {
    PngEncoder::new(writer)
        .write_image(
            frame.as_raw(),
            frame.width(),
            frame.height(),
            image::ExtendedColorType::Rgb8,
        )
        .context("writing transformed camera PNG")
}

pub struct CameraImageTransform {
    deinterlace: bool,
    flip: [bool; 2],
    crop: [u32; 2],
    scale: [u32; 2],
    rotation_deg: f64,
    offset: [i64; 2],
    color_lut: Option<[[u8; 3]; 256]>,
    lens: Option<LensDistortion>,
}

struct LensDistortion {
    fx: f64,
    fy: f64,
    cx: f64,
    cy: f64,
    coefficients: [f64; 8],
}

impl CameraImageTransform {
    pub fn load(machine_xml: impl AsRef<Path>, camera_id: &str) -> Result<Self> {
        read_camera(machine_xml.as_ref(), camera_id, |_, camera| {
            Self::parse(camera)
        })
    }

    pub(crate) fn parse(camera: Element<'_, '_>) -> Result<Self> {
        if let Some(advanced) = xml::child(camera, "advanced-calibration") {
            let enabled = xml::bool_attr(advanced, "enabled", false)?;
            let overrides = xml::bool_attr(
                advanced,
                "overriding-old-transforms-and-distortion-correction-settings",
                false,
            )?;
            let valid = xml::bool_attr(advanced, "valid", false)?;
            ensure!(
                !(enabled && overrides && valid),
                "this camera uses an advanced lens calibration; use an already transformed frame"
            );
        }
        let gain = ["red-balance", "green-balance", "blue-balance"]
            .map(|name| xml::number_attr(camera, name, 1.0));
        let gamma = ["red-gamma", "green-gamma", "blue-gamma"]
            .map(|name| xml::number_attr(camera, name, 1.0));
        let [red_gain, green_gain, blue_gain] = gain;
        let [red_gamma, green_gamma, blue_gamma] = gamma;
        let gain = [red_gain?, green_gain?, blue_gain?];
        let gamma = [red_gamma?, green_gamma?, blue_gamma?];
        ensure!(
            gain.iter().all(|n| *n >= 0.0) && gamma.iter().all(|n| *n > 0.0),
            "invalid camera white balance"
        );
        let maps = ["red-color-map", "green-color-map", "blue-color-map"];
        let color_lut = if maps.iter().all(|name| xml::child(camera, name).is_some()) {
            let [red, green, blue] = maps.map(|name| numbers(camera, name));
            Some(color_map([red?, green?, blue?])?)
        } else {
            (gain != [1.0; 3] || gamma != [1.0; 3]).then(|| {
                std::array::from_fn(|value| {
                    std::array::from_fn(|channel| {
                        let scaled =
                            (value as f64 / 255.0 * gain[channel]).powf(1.0 / gamma[channel]);
                        (scaled * 255.0).clamp(0.0, 255.0) as u8
                    })
                })
            })
        };
        let crop = [
            unsigned_attr(camera, "crop-width")?,
            unsigned_attr(camera, "crop-height")?,
        ];
        let scale = [
            unsigned_attr(camera, "scale-width")?,
            unsigned_attr(camera, "scale-height")?,
        ];
        ensure!(
            (scale[0] == 0) == (scale[1] == 0),
            "camera resize needs both target dimensions"
        );
        ensure!(
            scale.iter().all(|n| *n <= 8192),
            "camera resize dimensions exceed 8192 pixels"
        );
        let lens = match xml::child(camera, "calibration") {
            Some(calibration) if xml::bool_attr(calibration, "enabled", false)? => {
                Some(LensDistortion::parse(calibration)?)
            }
            _ => None,
        };
        Ok(Self {
            deinterlace: xml::bool_attr(camera, "deinterlace", false)?,
            flip: [
                xml::bool_attr(camera, "flip-x", false)?,
                xml::bool_attr(camera, "flip-y", false)?,
            ],
            crop,
            scale,
            rotation_deg: xml::number_attr(camera, "rotation", 0.0)?,
            offset: [
                signed_attr(camera, "offset-x")?,
                signed_attr(camera, "offset-y")?,
            ],
            color_lut,
            lens,
        })
    }

    pub fn transform_file(&self, image: impl AsRef<Path>, writer: impl Write) -> Result<()> {
        let frame = read_frame(image, Some(self))?;
        write_png(&frame, writer)
    }

    pub fn transform(&self, mut frame: RgbImage) -> Result<RgbImage> {
        ensure!(
            frame.width() > 0 && frame.height() > 0,
            "camera frame is empty"
        );
        if self.deinterlace {
            let half = frame.height() / 2;
            frame = RgbImage::from_fn(frame.width(), frame.height(), |x, y| {
                let source = if y >= half * 2 {
                    y
                } else {
                    y / 2 + half * (y % 2)
                };
                *frame.get_pixel(x, source)
            });
        }
        let [w, h] = self.crop;
        let w = if w == 0 {
            frame.width()
        } else {
            w.min(frame.width())
        };
        let h = if h == 0 {
            frame.height()
        } else {
            h.min(frame.height())
        };
        if (w, h) != frame.dimensions() {
            frame = imageops::crop_imm(
                &frame,
                frame.width() / 2 - w / 2,
                frame.height() / 2 - h / 2,
                w,
                h,
            )
            .to_image();
        }
        if let Some(lut) = &self.color_lut {
            for pixel in frame.pixels_mut() {
                let [r, g, b] = pixel.0.map(usize::from);
                *pixel = Rgb([lut[r][0], lut[g][1], lut[b][2]]);
            }
        }
        if let Some(lens) = &self.lens {
            frame = RgbImage::from_fn(frame.width(), frame.height(), |x, y| {
                let [x, y] = lens.source(f64::from(x), f64::from(y));
                bilinear(&frame, x, y)
            });
        }
        if self.scale != [0; 2] {
            let [w, h] = self.scale;
            frame = resize(&frame, w, h);
        }
        if self.rotation_deg != 0.0 {
            frame = rotate(&frame, self.rotation_deg)?;
        }
        if self.offset != [0; 2] {
            frame = RgbImage::from_fn(frame.width(), frame.height(), |x, y| {
                pixel(
                    &frame,
                    i64::from(x).saturating_sub(self.offset[0]),
                    i64::from(y).saturating_sub(self.offset[1]),
                )
            });
        }
        // OpenPnP flips about the named axis: X is vertical, Y is horizontal.
        if self.flip[0] {
            imageops::flip_vertical_in_place(&mut frame);
        }
        if self.flip[1] {
            imageops::flip_horizontal_in_place(&mut frame);
        }
        Ok(frame)
    }
}

impl LensDistortion {
    fn parse(calibration: Element<'_, '_>) -> Result<Self> {
        let matrix = numbers(calibration, "camera-matrix")?;
        ensure!(
            matrix.len() == 9 && matrix[0] > 0.0 && matrix[4] > 0.0,
            "invalid camera matrix"
        );
        let distortion = numbers(calibration, "distortion-coefficients")?;
        ensure!(
            matches!(distortion.len(), 4 | 5 | 8),
            "unsupported camera distortion model"
        );
        let mut coefficients = [0.0; 8];
        coefficients[..distortion.len()].copy_from_slice(&distortion);
        Ok(Self {
            fx: matrix[0],
            fy: matrix[4],
            cx: matrix[2],
            cy: matrix[5],
            coefficients,
        })
    }

    fn source(&self, image_x: f64, image_y: f64) -> [f64; 2] {
        let x = (image_x - self.cx) / self.fx;
        let y = (image_y - self.cy) / self.fy;
        let r2 = x * x + y * y;
        let [k1, k2, p1, p2, k3, k4, k5, k6] = self.coefficients;
        let radial =
            (1.0 + r2 * (k1 + r2 * (k2 + r2 * k3))) / (1.0 + r2 * (k4 + r2 * (k5 + r2 * k6)));
        let distorted_x = x * radial + 2.0 * p1 * x * y + p2 * (r2 + 2.0 * x * x);
        let distorted_y = y * radial + 2.0 * p2 * x * y + p1 * (r2 + 2.0 * y * y);
        [
            self.cx + self.fx * distorted_x,
            self.cy + self.fy * distorted_y,
        ]
    }
}

fn numbers(node: Element<'_, '_>, name: &str) -> Result<Vec<f64>> {
    let list = xml::child(node, name)
        .and_then(|node| node.text())
        .with_context(|| format!("missing {name}"))?;
    list.split(|c: char| c == ',' || c.is_whitespace())
        .filter(|value| !value.is_empty())
        .map(|value| {
            let value = value
                .parse::<f64>()
                .with_context(|| format!("invalid {name} value"))?;
            ensure!(value.is_finite(), "non-finite {name} value");
            Ok(value)
        })
        .collect()
}

fn unsigned_attr(node: Element<'_, '_>, name: &str) -> Result<u32> {
    node.attribute(name)
        .unwrap_or("0")
        .parse()
        .with_context(|| format!("invalid {name}"))
}

fn signed_attr(node: Element<'_, '_>, name: &str) -> Result<i64> {
    node.attribute(name)
        .unwrap_or("0")
        .parse()
        .with_context(|| format!("invalid {name}"))
}

fn color_map(colors: [Vec<f64>; 3]) -> Result<[[u8; 3]; 256]> {
    let levels = colors[0].len();
    ensure!(
        (2..=128).contains(&levels)
            && 256 % levels == 0
            && colors.iter().all(|values| values.len() == levels),
        "invalid camera color maps"
    );
    let range = 256 / levels;
    let half = range / 2;
    Ok(std::array::from_fn(|value| {
        let shifted = value + half;
        let mut upper = shifted / range;
        let lower = upper.saturating_sub(1);
        let mut upper_weight = (shifted % range) as f64 / range as f64;
        let mut lower_weight = 1.0 - upper_weight;
        if upper == 0 {
            lower_weight = -lower_weight;
        } else if upper >= levels {
            upper = levels - 2;
            lower_weight += 2.0 * upper_weight;
            upper_weight = -upper_weight;
        }
        std::array::from_fn(|channel| {
            let result =
                colors[channel][lower] * lower_weight + colors[channel][upper] * upper_weight;
            (result * 255.0).clamp(0.0, 255.0) as u8
        })
    }))
}

fn resize(frame: &RgbImage, width: u32, height: u32) -> RgbImage {
    let [x_scale, y_scale] = [
        f64::from(frame.width()) / f64::from(width),
        f64::from(frame.height()) / f64::from(height),
    ];
    RgbImage::from_fn(width, height, |x, y| {
        let x = ((f64::from(x) + 0.5) * x_scale - 0.5).clamp(0.0, f64::from(frame.width() - 1));
        let y = ((f64::from(y) + 0.5) * y_scale - 0.5).clamp(0.0, f64::from(frame.height() - 1));
        bilinear(frame, x, y)
    })
}

fn rotate(frame: &RgbImage, degrees: f64) -> Result<RgbImage> {
    let (sin, cos) = degrees.rem_euclid(360.0).to_radians().sin_cos();
    let [cx, cy] = [
        f64::from(frame.width()) / 2.0,
        f64::from(frame.height()) / 2.0,
    ];
    let [rx, ry] = [
        cx * cos.abs() + cy * sin.abs(),
        cx * sin.abs() + cy * cos.abs(),
    ];
    // OpenCV's RotatedRect bounding rectangle includes both integer endpoints.
    let width = ((cx + rx).ceil() - (cx - rx).floor()) as u32 + 1;
    let height = ((cy + ry).ceil() - (cy - ry).floor()) as u32 + 1;
    ensure!(
        width <= 8192 && height <= 8192,
        "rotated frame exceeds 8192 pixels"
    );
    Ok(RgbImage::from_fn(width, height, |x, y| {
        let x = f64::from(x) - f64::from(width) / 2.0;
        let y = f64::from(y) - f64::from(height) / 2.0;
        bilinear(frame, cx + cos * x - sin * y, cy + sin * x + cos * y)
    }))
}

fn pixel(frame: &RgbImage, x: i64, y: i64) -> Rgb<u8> {
    if x < 0 || y < 0 || x >= i64::from(frame.width()) || y >= i64::from(frame.height()) {
        Rgb([0; 3])
    } else {
        *frame.get_pixel(x as u32, y as u32)
    }
}

fn bilinear(frame: &RgbImage, x: f64, y: f64) -> Rgb<u8> {
    if !(-1.0..f64::from(frame.width())).contains(&x)
        || !(-1.0..f64::from(frame.height())).contains(&y)
    {
        return Rgb([0; 3]);
    }
    let (ix, iy) = (x.floor() as i64, y.floor() as i64);
    let borders = [
        pixel(frame, ix, iy),
        pixel(frame, ix + 1, iy),
        pixel(frame, ix, iy + 1),
        pixel(frame, ix + 1, iy + 1),
    ];
    let (fx, fy) = (x - ix as f64, y - iy as f64);
    Rgb(std::array::from_fn(|channel| {
        let [a, b, c, d] = borders.map(|value| f64::from(value[channel]));
        ((1.0 - fy) * ((1.0 - fx) * a + fx * b) + fy * ((1.0 - fx) * c + fx * d)).round() as u8
    }))
}
