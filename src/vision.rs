//! Client for OpenPnP's local versioned vision service.

pub mod circular_symmetry;
pub mod image_filters;
pub mod ocr;
pub mod pipeline;
pub mod pipeline_exec;
pub mod template_stages;

use std::{io::Read, time::Duration};

use anyhow::{Context, Result, bail, ensure};
use base64::{Engine as _, engine::general_purpose::STANDARD};
use serde::{Deserialize, Serialize};
use ureq::{Agent, Body, http::Response};

pub const DEFAULT_PORT: u16 = 8010;
/// Leaves room for Base64 expansion and JSON within the service's 32 MiB limit.
pub const MAX_PNG_BYTES: u64 = 23 * 1024 * 1024;
const MAX_RESPONSE_BYTES: u64 = 128 * 1024;

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum VisionTask {
    BottomVision,
    Homing,
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum DetectionStatus {
    Detected,
    Uncertain,
    NoDetection,
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum Ambiguity {
    None,
    Mirror,
    #[serde(rename = "180")]
    HalfTurn,
    Symmetric,
}

#[derive(Debug, Deserialize, Serialize)]
pub struct Detection {
    #[serde(skip)]
    image_size_px: [u32; 2],
    pub task: VisionTask,
    pub status: DetectionStatus,
    pub confidence: f64,
    pub model_version: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub center_px: Option<[f64; 2]>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub size_px: Option<[f64; 2]>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub angle_deg: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub ambiguity: Option<Ambiguity>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub visibility: Option<f64>,
}

impl Detection {
    pub fn image_size_px(&self) -> [u32; 2] {
        self.image_size_px
    }
}

#[derive(Default, Debug)]
pub struct VisionHints {
    pub housing_px: Option<[f64; 2]>,
    pub search_area_px: Option<[u32; 4]>,
}

pub struct VisionClient {
    agent: Agent,
    endpoint: String,
}

impl VisionClient {
    pub fn new(port: u16, timeout: Duration) -> Result<Self> {
        ensure!(
            port != 0 && !timeout.is_zero(),
            "vision client requires a valid port and a positive timeout"
        );
        let config = Agent::config_builder()
            .proxy(None)
            .max_redirects(0)
            .timeout_global(Some(timeout))
            .http_status_as_error(false)
            .build();
        Ok(Self {
            agent: config.into(),
            endpoint: format!("http://127.0.0.1:{port}"),
        })
    }

    pub fn health(&self) -> Result<serde_json::Value> {
        let response = self
            .agent
            .get(format!("{}/v1/health", self.endpoint))
            .header("Accept", "application/json")
            .call()
            .context("requesting vision service health")?;
        let body = response_json(response)?;
        ensure!(
            body["service"] == "openpnp-vision",
            "unexpected service identity"
        );
        ensure!(
            body["contract_version"] == 1,
            "unsupported vision service contract {}",
            body["contract_version"]
        );
        Ok(body)
    }

    pub fn infer(
        &self,
        task: VisionTask,
        image: impl Read,
        hints: &VisionHints,
    ) -> Result<Detection> {
        let mut png = Vec::new();
        image
            .take(MAX_PNG_BYTES + 1)
            .read_to_end(&mut png)
            .context("reading vision PNG")?;
        self.infer_png(task, &png, hints)
    }

    /// Encode the original RGB pixels once, independently of any preview texture.
    pub fn infer_rgb(
        &self,
        task: VisionTask,
        frame: &image::RgbImage,
        hints: &VisionHints,
    ) -> Result<Detection> {
        let mut png = LimitedPng::default();
        crate::camera_image::write_png(frame, &mut png)?;
        self.infer_png(task, &png.0, hints)
    }

    fn infer_png(&self, task: VisionTask, png: &[u8], hints: &VisionHints) -> Result<Detection> {
        ensure!(
            png.len() as u64 <= MAX_PNG_BYTES,
            "vision PNG is larger than {MAX_PNG_BYTES} bytes"
        );
        let [width, height] = png_dimensions(png)?;

        let mut request = serde_json::json!({
            "task": task,
            "image_png_base64": STANDARD.encode(png),
        });
        if let Some([width_px, height_px]) = hints.housing_px {
            ensure!(
                [width_px, height_px]
                    .iter()
                    .all(|side| side.is_finite() && *side > 0.0),
                "expected housing dimensions must be finite and positive"
            );
            request["expected_housing"] =
                serde_json::json!({ "width_px": width_px, "height_px": height_px });
        }
        if let Some([x, y, w, h]) = hints.search_area_px {
            ensure!(
                w > 0 && h > 0 && x.saturating_add(w) <= width && y.saturating_add(h) <= height,
                "search area is outside the supplied image"
            );
            request["search_area"] = serde_json::json!([x, y, w, h]);
        }

        let response = self
            .agent
            .post(format!("{}/v1/infer", self.endpoint))
            .header("Accept", "application/json")
            .send_json(request)
            .context("requesting vision inference")?;
        let body = response_json(response)?;
        let mut detection: Detection =
            serde_json::from_value(body).context("invalid vision result")?;
        detection.image_size_px = [width, height];
        ensure!(
            detection.task == task,
            "vision response is for a different task"
        );
        ensure!(
            unit_interval(detection.confidence),
            "invalid vision confidence"
        );
        ensure!(
            !detection.model_version.trim().is_empty(),
            "missing vision model version"
        );

        if task == VisionTask::Homing {
            // A homing result has no component housing. Never draw fields
            // that were not validated for this task.
            detection.size_px = None;
            detection.angle_deg = None;
            detection.ambiguity = None;
            ensure!(
                detection.visibility.is_some_and(unit_interval),
                "invalid homing visibility"
            );
        }
        if detection.status == DetectionStatus::Detected {
            let [x, y] = detection
                .center_px
                .context("detected result is missing center_px")?;
            ensure!(
                (0.0..f64::from(width)).contains(&x) && (0.0..f64::from(height)).contains(&y),
                "detected center is outside the supplied image"
            );
            if task == VisionTask::BottomVision {
                let [w, h] = detection
                    .size_px
                    .context("detected result is missing size_px")?;
                ensure!(
                    w > 0.0 && h > 0.0 && w <= f64::from(width) && h <= f64::from(height),
                    "invalid bottom vision size"
                );
                ensure!(
                    detection
                        .angle_deg
                        .is_some_and(|angle| (-180.0..=180.0).contains(&angle)),
                    "invalid bottom vision angle"
                );
            }
        } else {
            detection.center_px = None;
            detection.size_px = None;
            detection.angle_deg = None;
            detection.ambiguity = None;
        }
        Ok(detection)
    }
}

// Stop the encoder as soon as the service limit is reached instead of
// buffering an entire oversized camera frame before rejecting it.
#[derive(Default)]
struct LimitedPng(Vec<u8>);

impl std::io::Write for LimitedPng {
    fn write(&mut self, data: &[u8]) -> std::io::Result<usize> {
        if data.len() > MAX_PNG_BYTES as usize - self.0.len() {
            return Err(std::io::Error::other(format!(
                "vision PNG is larger than {MAX_PNG_BYTES} bytes"
            )));
        }
        self.0.extend_from_slice(data);
        Ok(data.len())
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

fn unit_interval(value: f64) -> bool {
    (0.0..=1.0).contains(&value)
}

fn response_json(mut response: Response<Body>) -> Result<serde_json::Value> {
    let status = response.status();
    let body = response
        .body_mut()
        .with_config()
        .limit(MAX_RESPONSE_BYTES)
        .read_json::<serde_json::Value>();
    if !status.is_success() {
        let detail = body
            .as_ref()
            .ok()
            .and_then(service_error)
            .unwrap_or_default();
        bail!("vision service returned HTTP {status}{detail}");
    }
    let body = body.context("parsing vision service response")?;
    if body["status"] == "ERROR" {
        bail!(
            "vision service reported an error{}",
            service_error(&body).unwrap_or_default()
        );
    }
    Ok(body)
}

fn service_error(body: &serde_json::Value) -> Option<String> {
    let code = body["error"]["code"].as_str()?;
    let detail = body["error"]["detail"].as_str().unwrap_or_default();
    Some(format!(" ({code}) {detail}"))
}

fn png_dimensions(png: &[u8]) -> Result<[u32; 2]> {
    let header = png.get(..24).context("vision input is not a PNG image")?;
    ensure!(
        &header[..16] == b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR",
        "vision input is not a PNG image"
    );
    let width = u32::from_be_bytes(header[16..20].try_into()?);
    let height = u32::from_be_bytes(header[20..24].try_into()?);
    ensure!(width > 0 && height > 0, "PNG dimensions must be positive");
    Ok([width, height])
}
