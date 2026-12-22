use std::{path::Path, thread, time::Duration};

use anyhow::{Context, Result, bail, ensure};
use image::RgbImage;

use crate::{
    camera::{CameraCalibration, CameraFrame, length_mm},
    camera_image::CameraImageTransform,
    capture::capture_rgb,
    controller::{ConnectedController, ControllerQuery},
    feeder::{
        ADVANCED_LOOSE_PART_FEEDER, BLINDS_FEEDER, BlindsCoverActuation, BlindsFeeder,
        BlindsOcrAction, DRAG_FEEDER, Feeder, HEAP_FEEDER, LEVER_FEEDER, LOOSE_PART_FEEDER,
        PUSH_PULL_FEEDER, STRIP_FEEDER,
    },
    gcode::GcodeConfiguration,
    geometry::Pose,
    model::{
        AxisKind, CameraLooking, CameraSettleMethod, CvPipeline, ReferenceAxis, ReferenceCamera,
        ReferenceHead, ReferenceNozzle,
    },
    motion::Kinematics,
    vision::{
        pipeline_exec::{PipelineContext, execute_pipeline_with_context},
        template_stages::match_template_scores,
    },
    xml,
};

use super::{
    actuator::CameraLight,
    strip_vision::{StripObservation, StripVision},
};

/// Matcher used after capturing the downward-looking head camera.
enum PartMatcher {
    Pipeline(CvPipeline),
    Template { image: RgbImage, area: [u32; 4] },
}

/// Live camera-driven vision for loose-part, heap and drag/lever feeders.
pub(super) struct PartVision {
    pub feeder_id: String,
    location: Pose,
    matcher: PartMatcher,
    attempts: usize,
    negate_rotation: bool,
    check_initial_view: bool,
    use_pick_nominal: bool,
    part_id: Option<String>,
    configuration_directory: std::path::PathBuf,
}

/// Vision-driven fiducial/cover verification for a `BlindsFeeder`.
pub(super) struct BlindsVision {
    pub feeder_id: String,
    model: BlindsFeeder,
    pipeline: CvPipeline,
    calibrated: bool,
    cover_open: Option<bool>,
}

pub(super) enum LiveVision {
    Strip(StripVision),
    Part(PartVision),
    Blinds(BlindsVision),
}

impl LiveVision {
    pub(super) fn load(machine_xml: &Path, feeder_id: &str) -> Result<Self> {
        let class = xml::read(machine_xml, "openpnp-machine", |root| {
            let machine = xml::child(root, "machine").context("missing machine")?;
            let node = super::actuator::unique(machine, "feeders", "id", feeder_id)?;
            Ok(node.attribute("class").map(str::to_owned))
        })?;
        match class.as_deref() {
            Some(STRIP_FEEDER) => Ok(Self::Strip(StripVision::load(machine_xml, feeder_id)?)),
            Some(
                LOOSE_PART_FEEDER
                | ADVANCED_LOOSE_PART_FEEDER
                | HEAP_FEEDER
                | DRAG_FEEDER
                | LEVER_FEEDER
                | PUSH_PULL_FEEDER,
            ) => Ok(Self::Part(PartVision::load(machine_xml, feeder_id)?)),
            Some(BLINDS_FEEDER) => Ok(Self::Blinds(BlindsVision::load(machine_xml, feeder_id)?)),
            other => bail!("feeder {feeder_id} has unsupported live vision class {other:?}"),
        }
    }
}

impl PartVision {
    pub(super) fn load(machine_xml: &Path, feeder_id: &str) -> Result<Self> {
        xml::read(machine_xml, "openpnp-machine", |root| {
            let machine = xml::child(root, "machine").context("missing machine")?;
            let node = super::actuator::unique(machine, "feeders", "id", feeder_id)?;
            let part_id = node.attribute("part-id").map(str::to_owned);
            let configuration_directory = machine_xml
                .parent()
                .map(std::path::Path::to_path_buf)
                .unwrap_or_default();
            let feeder = Feeder::parse(node, feeder_id)?;
            if let Some(model) = feeder.loose_part() {
                return Ok(Self {
                    feeder_id: feeder_id.to_owned(),
                    location: model
                        .location
                        .context("ReferenceLoosePartFeeder requires location")?,
                    matcher: PartMatcher::Pipeline(model.pipeline.clone()),
                    attempts: 3,
                    negate_rotation: false,
                    check_initial_view: false,
                    use_pick_nominal: false,
                    part_id,
                    configuration_directory,
                });
            }
            if let Some(model) = feeder.advanced_loose_part() {
                return Ok(Self {
                    feeder_id: feeder_id.to_owned(),
                    location: model
                        .location
                        .context("AdvancedLoosePartFeeder requires location")?,
                    matcher: PartMatcher::Pipeline(model.pipeline.clone()),
                    attempts: 3,
                    negate_rotation: true,
                    check_initial_view: true,
                    use_pick_nominal: false,
                    part_id,
                    configuration_directory,
                });
            }
            if let Some(model) = feeder.heap() {
                return Ok(Self {
                    feeder_id: feeder_id.to_owned(),
                    location: model
                        .location
                        .context("ReferenceHeapFeeder requires location")?,
                    matcher: PartMatcher::Pipeline(model.feeder_pipeline.clone()),
                    attempts: 1,
                    negate_rotation: false,
                    check_initial_view: false,
                    use_pick_nominal: false,
                    part_id,
                    configuration_directory,
                });
            }
            if let Some(model) = feeder.push_pull() {
                ensure!(
                    model.is_vision_enabled(),
                    "push-pull feeder {feeder_id} vision is disabled"
                );
                let mut pipeline = model.pipeline.clone().unwrap_or_else(|| {
                    CvPipeline::from_xml_str(include_str!(
                        "../main/resources/org/openpnp/util/FeederVisionHelper-ColorKeyed-Pipeline.xml"
                    ))
                    .expect("valid embedded push-pull vision pipeline")
                });
                // OCR is not needed for geometry calibration; disable the
                // OCR stage so the pure-Rust stages can execute it.
                for stage in &mut pipeline.stages {
                    if stage.class_name.rsplit('.').next() == Some("SimpleOcr") {
                        stage.enabled = false;
                    }
                }
                return Ok(Self {
                    feeder_id: feeder_id.to_owned(),
                    location: model.location,
                    matcher: PartMatcher::Pipeline(pipeline),
                    attempts: 1,
                    negate_rotation: false,
                    check_initial_view: false,
                    use_pick_nominal: true,
                    part_id,
                    configuration_directory,
                });
            }
            let class = node.attribute("class").context("feeder requires class")?;
            let template_vision = if let Some(model) = feeder.drag() {
                (
                    model.location,
                    model.vision_template_image_name.clone(),
                    model.vision_area_of_interest,
                )
            } else if let Some(model) = feeder.lever() {
                (
                    model.location,
                    model.vision_template_image_name.clone(),
                    model.vision_area_of_interest,
                )
            } else {
                bail!("feeder {feeder_id} is not a camera-driven vision feeder");
            };
            let (location, template_name, area) = template_vision;
            let template_name = template_name
                .with_context(|| format!("feeder {feeder_id} requires a template-image-name"))?;
            let area = area.with_context(|| {
                format!("feeder {feeder_id} requires a non-empty area-of-interest")
            })?;
            let template_image =
                load_feeder_template(&configuration_directory, class, &template_name)
                    .with_context(|| {
                        format!("loading feeder {feeder_id} template {template_name:?}")
                    })?;
            Ok(Self {
                feeder_id: feeder_id.to_owned(),
                location,
                matcher: PartMatcher::Template {
                    image: template_image,
                    area,
                },
                attempts: 1,
                negate_rotation: false,
                check_initial_view: false,
                use_pick_nominal: false,
                part_id,
                configuration_directory,
            })
        })
    }

    pub(super) fn target_for_pick(&self, nominal: Option<Pose>) -> Pose {
        if self.use_pick_nominal {
            nominal.unwrap_or(self.location)
        } else {
            self.location
        }
    }

    fn locate_in_frame_public(
        &self,
        frame: &RgbImage,
        camera_pose: Pose,
        frame_geometry: &CameraFrame,
    ) -> Result<Option<Pose>> {
        self.locate_in_frame(frame, camera_pose, frame_geometry)
    }

    pub(super) fn attempts(&self) -> usize {
        self.attempts
    }

    fn locate_in_frame(
        &self,
        frame: &RgbImage,
        camera_pose: Pose,
        frame_geometry: &CameraFrame,
    ) -> Result<Option<Pose>> {
        let ([dx, dy], rotation) = match &self.matcher {
            PartMatcher::Pipeline(pipeline) => {
                let context = PipelineContext {
                    units_per_pixel_mm: Some(frame_geometry.scale_mm_per_px),
                    configuration_directory: Some(self.configuration_directory.clone()),
                    part_id: self.part_id.clone(),
                    ..PipelineContext::default()
                };
                let output = execute_pipeline_with_context(pipeline, frame.clone(), &context)
                    .with_context(|| {
                        format!("running vision pipeline for feeder {}", self.feeder_id)
                    })?;
                let rects = output
                    .result("results")
                    .and_then(|result| result.rotated_rects())
                    .or_else(|| {
                        output
                            .results
                            .values()
                            .find_map(|result| result.rotated_rects())
                    });
                let Some(rects) = rects else {
                    return Ok(None);
                };
                let best = rects
                    .iter()
                    .map(|rect| {
                        let [dx, dy] = frame_geometry.pixel_offset_mm([rect.x, rect.y]);
                        (rect, dx.hypot(dy))
                    })
                    .min_by(|a, b| a.1.total_cmp(&b.1));
                let Some((rect, _)) = best else {
                    return Ok(None);
                };
                let rotation = if self.negate_rotation {
                    -(rect.angle + self.location.rotation_deg)
                } else {
                    rect.angle + self.location.rotation_deg
                };
                (frame_geometry.pixel_offset_mm([rect.x, rect.y]), rotation)
            }
            PartMatcher::Template { image, area } => {
                let [x, y, width, height] = *area;
                ensure!(
                    x < frame.width() && y < frame.height() && width > 0 && height > 0,
                    "feeder {} area-of-interest lies outside the camera frame",
                    self.feeder_id
                );
                let width = width.min(frame.width() - x);
                let height = height.min(frame.height() - y);
                let cropped =
                    RgbImage::from_fn(width, height, |px, py| *frame.get_pixel(x + px, y + py));
                let scores = match_template_scores(&cropped, image)
                    .with_context(|| format!("matching template for feeder {}", self.feeder_id))?;
                if scores.width == 0 || scores.height == 0 || !scores.max_val.is_finite() {
                    return Ok(None);
                }
                let mut best = None;
                for my in 0..scores.height {
                    for mx in 0..scores.width {
                        let score = scores.score(mx, my).unwrap_or(f64::NEG_INFINITY);
                        if best.is_none_or(|(_, _, best_score)| score > best_score) {
                            best = Some((mx, my, score));
                        }
                    }
                }
                let Some((mx, my, _)) = best else {
                    return Ok(None);
                };
                let center = [
                    f64::from(x + mx) + f64::from(image.width()) / 2.0,
                    f64::from(y + my) + f64::from(image.height()) / 2.0,
                ];
                (
                    frame_geometry.pixel_offset_mm(center),
                    self.location.rotation_deg,
                )
            }
        };
        let found = Pose {
            x_mm: camera_pose.x_mm + dx,
            y_mm: camera_pose.y_mm + dy,
            z_mm: self.location.z_mm,
            rotation_deg: rotation,
        };
        if self.check_initial_view {
            let half_w = frame_geometry.scale_mm_per_px[0] * frame.width() as f64 / 2.0;
            let half_h = frame_geometry.scale_mm_per_px[1] * frame.height() as f64 / 2.0;
            if (self.location.x_mm - found.x_mm).abs() > half_w
                || (self.location.y_mm - found.y_mm).abs() > half_h
            {
                return Ok(None);
            }
        }
        Ok(Some(found))
    }
}

impl BlindsVision {
    pub(super) fn load(machine_xml: &Path, feeder_id: &str) -> Result<Self> {
        xml::read(machine_xml, "openpnp-machine", |root| {
            let machine = xml::child(root, "machine").context("missing machine")?;
            let node = super::actuator::unique(machine, "feeders", "id", feeder_id)?;
            let feeder = Feeder::parse(node, feeder_id)?;
            let model = feeder
                .blinds()
                .cloned()
                .context("expected a BlindsFeeder")?;
            ensure!(
                model.vision_enabled,
                "Blinds feeder {feeder_id} vision is disabled"
            );
            ensure!(
                model.ocr_action == BlindsOcrAction::None,
                "Blinds feeder {feeder_id} OCR action is unsupported in live jobs; set ocr-action=None"
            );
            let mut pipeline = model
                .pipeline
                .clone()
                .context("Blinds feeder requires a vision pipeline")?;
            for stage in &mut pipeline.stages {
                if stage.class_name.rsplit('.').next() == Some("SimpleOcr") {
                    stage.enabled = false;
                }
            }
            Ok(Self {
                feeder_id: feeder_id.to_owned(),
                model,
                pipeline,
                calibrated: false,
                cover_open: None,
            })
        })
    }

    pub(super) fn fiducial_targets(&self) -> Vec<(usize, Pose)> {
        let mut targets = Vec::new();
        let initialized = |pose: Pose| {
            pose.x_mm != 0.0 || pose.y_mm != 0.0 || pose.z_mm != 0.0 || pose.rotation_deg != 0.0
        };
        for (index, pose) in [
            (1, self.model.fiducial1_location),
            (2, self.model.fiducial2_location),
            (3, self.model.fiducial3_location),
        ] {
            if initialized(pose) {
                targets.push((index, pose));
            }
        }
        targets
    }

    pub(super) fn record_fiducial(&mut self, index: usize, pose: Pose) -> Result<()> {
        match index {
            1 => self.model.fiducial1_location = pose,
            2 => self.model.fiducial2_location = pose,
            3 => self.model.fiducial3_location = pose,
            _ => bail!(
                "Blinds feeder {} has invalid fiducial index {index}",
                self.feeder_id
            ),
        }
        Ok(())
    }

    pub(super) fn finish_calibration(&mut self) -> Result<()> {
        let initialized = |pose: Pose| {
            pose.x_mm != 0.0 || pose.y_mm != 0.0 || pose.z_mm != 0.0 || pose.rotation_deg != 0.0
        };
        ensure!(
            initialized(self.model.fiducial1_location)
                && initialized(self.model.fiducial3_location),
            "Blinds feeder {} requires fiducial 1 and 3 locations for live calibration",
            self.feeder_id
        );
        if !initialized(self.model.fiducial2_location) {
            let f1 = self.model.fiducial1_location;
            let f3 = self.model.fiducial3_location;
            let dx = f3.x_mm - f1.x_mm;
            let dy = f3.y_mm - f1.y_mm;
            let distance = dx.hypot(dy);
            ensure!(
                distance.is_finite() && distance > 1e-6,
                "Blinds feeder {} fiducials 1 and 3 are coincident",
                self.feeder_id
            );
            let (ux, uy) = (dx / distance, dy / distance);
            let x_axis = (uy, -ux);
            let scale = self.model.tape_length_mm;
            self.model.fiducial2_location = Pose {
                x_mm: f1.x_mm + x_axis.0 * scale,
                y_mm: f1.y_mm + x_axis.1 * scale,
                ..f1
            };
        }
        self.calibrated = true;
        Ok(())
    }

    pub(super) fn is_calibrated(&self) -> bool {
        self.calibrated
    }

    pub(super) fn supports_cover_check(&self) -> bool {
        self.model.cover_type == crate::feeder::BlindsCoverType::BlindsCover
            && self.model.cover_actuation == BlindsCoverActuation::CheckOpen
    }

    pub(super) fn cover_check_target(&self) -> Result<Pose> {
        self.model.pick_location_for_pocket(2.0)
    }

    pub(super) fn pick_pose(&self, feed_count: u64) -> Result<Pose> {
        self.model.pick_location_for_feed_count(feed_count)
    }

    fn pipeline_rects(
        &self,
        camera: &LiveStripCamera,
        frame: &RgbImage,
        camera_pose: Pose,
    ) -> Result<Vec<Pose>> {
        let geometry = camera.frame_geometry(frame, self.model.location.z_mm)?;
        let context = PipelineContext {
            units_per_pixel_mm: Some(geometry.scale_mm_per_px),
            ..PipelineContext::default()
        };
        let output = execute_pipeline_with_context(&self.pipeline, frame.clone(), &context)
            .with_context(|| {
                format!(
                    "running vision pipeline for Blinds feeder {}",
                    self.feeder_id
                )
            })?;
        let rects = output
            .result("results")
            .and_then(|result| result.rotated_rects())
            .or_else(|| {
                output
                    .results
                    .values()
                    .find_map(|result| result.rotated_rects())
            });
        let Some(rects) = rects else {
            return Ok(Vec::new());
        };
        Ok(rects
            .iter()
            .map(|rect| {
                let [dx, dy] = geometry.pixel_offset_mm([rect.x, rect.y]);
                Pose {
                    x_mm: camera_pose.x_mm + dx,
                    y_mm: camera_pose.y_mm + dy,
                    z_mm: self.model.location.z_mm,
                    rotation_deg: self.model.location.rotation_deg,
                }
            })
            .collect())
    }

    pub(super) fn locate_fiducial(
        &self,
        camera: &LiveStripCamera,
        frame: &RgbImage,
        camera_pose: Pose,
        target: Pose,
    ) -> Result<Option<Pose>> {
        let rects = self.pipeline_rects(camera, frame, camera_pose)?;
        Ok(rects.into_iter().min_by(|a, b| {
            (a.x_mm - target.x_mm)
                .hypot(a.y_mm - target.y_mm)
                .total_cmp(&(b.x_mm - target.x_mm).hypot(b.y_mm - target.y_mm))
        }))
    }

    pub(super) fn cover_is_open(
        &mut self,
        camera: &LiveStripCamera,
        frame: &RgbImage,
        camera_pose: Pose,
    ) -> Result<bool> {
        if let Some(open) = self.cover_open.or_else(|| {
            (self.model.cover_actuation != BlindsCoverActuation::CheckOpen).then_some(true)
        }) {
            return Ok(open);
        }
        let rects = self.pipeline_rects(camera, frame, camera_pose)?;
        let target = self.cover_check_target()?;
        let nearest = rects.into_iter().min_by(|a, b| {
            (a.x_mm - target.x_mm)
                .hypot(a.y_mm - target.y_mm)
                .total_cmp(&(b.x_mm - target.x_mm).hypot(b.y_mm - target.y_mm))
        });
        let Some(center) = nearest else {
            return Ok(false);
        };
        let f1 = self.model.fiducial1_location;
        let f2 = self.model.fiducial2_location;
        let dx = f2.x_mm - f1.x_mm;
        let dy = f2.y_mm - f1.y_mm;
        let distance = dx.hypot(dy);
        ensure!(
            distance.is_finite() && distance > 1e-6,
            "Blinds feeder {} fiducials 1 and 2 are coincident",
            self.feeder_id
        );
        let local_x = ((center.x_mm - f1.x_mm) * dx + (center.y_mm - f1.y_mm) * dy) / distance;
        let pitch = self.model.pocket_pitch_mm;
        ensure!(
            pitch.is_finite() && pitch > 0.0,
            "Blinds feeder {} pocket pitch is invalid",
            self.feeder_id
        );
        let mut position = local_x % pitch;
        if position < 0.0 {
            position += pitch;
        }
        let open = self.model.is_cover_open_state(Some(position), true)?;
        if open {
            self.cover_open = Some(true);
        }
        Ok(open)
    }
}

fn load_feeder_template(config_dir: &Path, class: &str, name: &str) -> Result<RgbImage> {
    let named = Path::new(name);
    let candidates = if named.is_absolute() {
        vec![named.to_path_buf()]
    } else {
        vec![config_dir.join(class).join(named), config_dir.join(named)]
    };
    let path = candidates
        .iter()
        .find(|path| path.is_file())
        .with_context(|| {
            format!(
                "template image {name:?} not found (looked in {})",
                candidates
                    .iter()
                    .map(|path| path.display().to_string())
                    .collect::<Vec<_>>()
                    .join(", ")
            )
        })?;
    Ok(image::open(path)
        .with_context(|| format!("reading template image {}", path.display()))?
        .to_rgb8())
}

impl LiveStripCamera {
    pub(super) fn target_raw_xy_for_location(&self, location: Pose) -> [f64; 2] {
        [
            location.x_mm - self.offsets.x_mm,
            location.y_mm - self.offsets.y_mm,
        ]
    }
}

pub(super) struct LiveStripCamera {
    device: String,
    driver_id: String,
    offsets: Pose,
    settle: Duration,
    light: CameraLight,
    calibration: CameraCalibration,
    transform: CameraImageTransform,
    kinematics: Kinematics,
}

impl LiveStripCamera {
    pub(super) fn load(machine_xml: &Path, driver_id: &str, device: &str) -> Result<Self> {
        ensure!(
            !device.trim().is_empty(),
            "strip vision needs a camera device"
        );
        ControllerQuery::load(machine_xml, driver_id)?.validate_live_start()?;
        let gcode = GcodeConfiguration::load(machine_xml)?;
        let (offsets, settle, light, calibration, transform) = xml::read(
            machine_xml,
            "openpnp-machine",
            |root| {
                let machine = xml::child(root, "machine").context("missing machine")?;
                let head = xml::elements(machine, "heads")
                    .next()
                    .context("missing default head")?;
                let head_model = ReferenceHead::parse_with_fallback_id(head, Some("head-0"))?;
                let camera_node = xml::elements(head, "cameras")
                    .next()
                    .context("missing default head camera")?;
                let model = ReferenceCamera::parse(camera_node, Some(head_model.id.clone()))?;
                ensure!(
                    model.looking == CameraLooking::Down,
                    "strip vision requires a downward-looking head camera"
                );
                for (key, letter, axis_id) in [
                    ("axis-X-id", "X", model.axis_x_id.as_deref()),
                    ("axis-Y-id", "Y", model.axis_y_id.as_deref()),
                ] {
                    let id = axis_id.with_context(|| format!("<camera> requires {key}"))?;
                    let controller_axis = super::actuator::unique(machine, "axes", "id", id)?;
                    let axis = ReferenceAxis::parse(controller_axis)?;
                    ensure!(
                        axis.kind == AxisKind::Controller
                            && axis.driver_id.as_deref() == Some(driver_id)
                            && axis.letter.as_deref() == Some(letter)
                            && axis.soft_limit_low_enabled
                            && axis.soft_limit_high_enabled,
                        "strip camera requires direct {letter} with controller soft limits on {driver_id}"
                    );
                    for nozzle in xml::elements(head, "nozzles") {
                        let nozzle =
                            ReferenceNozzle::parse_for_head(nozzle, Some(head_model.id.clone()))?;
                        let shared = if letter == "X" {
                            nozzle.axis_x_id.as_deref()
                        } else {
                            nozzle.axis_y_id.as_deref()
                        };
                        ensure!(
                            shared == Some(id),
                            "strip camera and nozzles must share {letter}"
                        );
                    }
                }
                let mut offsets = crate::camera::saved_camera_offsets_from_model(&model)?;
                if let Some(id) = model.axis_z_id.as_deref() {
                    let axis_node = super::actuator::unique(machine, "axes", "id", id)?;
                    let axis = ReferenceAxis::parse(axis_node)?;
                    ensure!(
                        axis.kind == AxisKind::Virtual,
                        "strip camera requires fixed physical Z"
                    );
                    offsets.z_mm += length_mm(axis.home_coordinate)?;
                    ensure!(offsets.z_mm.is_finite(), "invalid fixed strip camera Z");
                }
                let fixed = u64::try_from(model.settle_time_ms)
                    .context("invalid strip camera settle time")?;
                let timeout = u64::try_from(model.settle_timeout_ms)
                    .context("invalid strip camera settle timeout")?;
                // Capture one fresh frame after the entire configured adaptive-settle window.
                let settle_ms = match model.settle_method {
                    None | Some(CameraSettleMethod::FixedTime) => fixed,
                    Some(_) => fixed.max(timeout),
                };
                let calibration = CameraCalibration::from_model(machine, &model)?;
                calibration.scale_mm_per_px(None, Some(offsets.z_mm))?;
                let transform = CameraImageTransform::from_model(&model)?;
                Ok((
                    offsets,
                    Duration::from_millis(settle_ms),
                    CameraLight::from_model(machine, &model, driver_id, &gcode)?,
                    calibration,
                    transform,
                ))
            },
        )?;
        Ok(Self {
            device: device.to_owned(),
            driver_id: driver_id.to_owned(),
            offsets,
            settle,
            light,
            calibration,
            transform,
            kinematics: Kinematics::load(machine_xml)?,
        })
    }

    pub(super) fn target_raw_xy(&self, observation: StripObservation) -> [f64; 2] {
        let target = observation.viewpoint();
        [
            target.x_mm - self.offsets.x_mm,
            target.y_mm - self.offsets.y_mm,
        ]
    }

    pub(super) fn verify_clearance(
        &self,
        controller: &mut ConnectedController,
        target: [f64; 2],
    ) -> Result<()> {
        let report = controller.read_position()?;
        self.kinematics
            .checked_xy_at_safe_z(&self.driver_id, &report, target[0], target[1])?;
        Ok(())
    }

    pub(super) fn capture_at(
        &self,
        controller: &mut ConnectedController,
        vision: &StripVision,
        observation: StripObservation,
        expected_raw_xy: [f64; 2],
        cancelled: &impl Fn() -> bool,
    ) -> Result<Pose> {
        let (frame, pose) = self.capture_frame_at(
            controller,
            observation.viewpoint(),
            expected_raw_xy,
            cancelled,
        )?;
        vision.measure_hole(observation, &frame, &self.calibration, pose)
    }

    pub(super) fn frame_geometry(&self, frame: &RgbImage, target_z_mm: f64) -> Result<CameraFrame> {
        self.calibration.frame(
            [frame.width(), frame.height()],
            Some(target_z_mm),
            Some(self.offsets.z_mm),
        )
    }

    pub(super) fn capture_frame(
        &self,
        controller: &mut ConnectedController,
        expected_pose: Pose,
        expected_raw_xy: [f64; 2],
        cancelled: &impl Fn() -> bool,
    ) -> Result<(RgbImage, Pose)> {
        self.capture_frame_at(controller, expected_pose, expected_raw_xy, cancelled)
    }

    pub(super) fn locate_part_frame(
        &self,
        vision: &PartVision,
        frame: &RgbImage,
        camera_pose: Pose,
    ) -> Result<Option<Pose>> {
        let frame_geometry = self.frame_geometry(frame, vision.location.z_mm)?;
        vision.locate_in_frame_public(frame, camera_pose, &frame_geometry)
    }

    fn capture_frame_at(
        &self,
        controller: &mut ConnectedController,
        expected_pose: Pose,
        expected_raw_xy: [f64; 2],
        cancelled: &impl Fn() -> bool,
    ) -> Result<(RgbImage, Pose)> {
        ensure!(
            !cancelled(),
            "cancelled before confirming strip camera pose"
        );
        let report = controller.read_position()?;
        let (_, target) = self.kinematics.checked_xy_at_safe_z(
            &self.driver_id,
            &report,
            expected_raw_xy[0],
            expected_raw_xy[1],
        )?;
        let mut pose = expected_pose;
        pose.z_mm = self.offsets.z_mm;
        for axis in target {
            let actual = report
                .axes
                .iter()
                .find(|value| value.axis_id == axis.id)
                .context("controller omitted a strip camera axis")?
                .coordinate;
            let residual = actual - axis.coordinate;
            ensure!(
                residual.abs() <= 0.02,
                "axis {} reported {}, expected {} at strip camera capture",
                axis.id,
                actual,
                axis.coordinate
            );
            match axis.letter.as_deref() {
                Some("X") => pose.x_mm += residual,
                Some("Y") => pose.y_mm += residual,
                _ => anyhow::bail!("unexpected strip camera axis"),
            }
        }
        ensure!(!cancelled(), "cancelled before strip camera illumination");
        let frame = self.light.capture(controller, || {
            let start = std::time::Instant::now();
            while let Some(remaining) = self.settle.checked_sub(start.elapsed()) {
                ensure!(!cancelled(), "cancelled while settling strip camera");
                thread::sleep(remaining.min(Duration::from_millis(25)));
            }
            ensure!(!cancelled(), "cancelled before strip image capture");
            capture_rgb(&self.device, &self.transform)
        })?;
        ensure!(!cancelled(), "cancelled during strip image capture");
        Ok((frame, pose))
    }
}

#[cfg(test)]
mod tests {
    use image::{Rgb, RgbImage};

    use super::*;

    fn make_vision(negate: bool, check_initial: bool, location: Pose) -> PartVision {
        let pipeline = CvPipeline::from_xml_str(
            r#"<cv-pipeline><stages>
              <cv-stage class="org.openpnp.vision.pipeline.stages.Threshold" name="binary" enabled="true" threshold="200" auto="false" invert="false"/>
              <cv-stage class="org.openpnp.vision.pipeline.stages.FindContours" name="contours" enabled="true" retrieval-mode="External" approximation-method="Simple"/>
              <cv-stage class="org.openpnp.vision.pipeline.stages.MinAreaRectContours" name="results" enabled="true" contours-stage-name="contours"/>
            </stages></cv-pipeline>"#,
        )
        .unwrap();
        PartVision {
            feeder_id: "F".to_owned(),
            location,
            matcher: PartMatcher::Pipeline(pipeline),
            attempts: 3,
            negate_rotation: negate,
            check_initial_view: check_initial,
            use_pick_nominal: false,
            part_id: None,
            configuration_directory: std::path::PathBuf::new(),
        }
    }

    fn frame() -> RgbImage {
        let mut image = RgbImage::from_pixel(100, 100, Rgb([0, 0, 0]));
        for y in 35..45 {
            for x in 50..70 {
                image.put_pixel(x, y, Rgb([255, 255, 255]));
            }
        }
        image
    }

    #[test]
    fn part_vision_projects_nearest_rect_center_and_rotation() {
        let vision = make_vision(
            false,
            false,
            Pose {
                x_mm: 10.0,
                y_mm: 20.0,
                z_mm: -5.0,
                rotation_deg: 15.0,
            },
        );
        let geometry = CameraFrame::new([100, 100], [0.1, 0.1]).unwrap();
        let found = vision
            .locate_in_frame(
                &frame(),
                Pose {
                    x_mm: 10.0,
                    y_mm: 20.0,
                    z_mm: 0.0,
                    rotation_deg: 0.0,
                },
                &geometry,
            )
            .unwrap()
            .unwrap();
        assert!((found.x_mm - 11.0).abs() < 0.1, "{found:?}");
        assert!((found.y_mm - 21.0).abs() < 0.1, "{found:?}");
        assert_eq!(found.z_mm, -5.0);
        let mirrored = make_vision(
            true,
            false,
            Pose {
                x_mm: 10.0,
                y_mm: 20.0,
                z_mm: -5.0,
                rotation_deg: 15.0,
            },
        );
        let found_mirrored = mirrored
            .locate_in_frame(
                &frame(),
                Pose {
                    x_mm: 10.0,
                    y_mm: 20.0,
                    z_mm: 0.0,
                    rotation_deg: 0.0,
                },
                &geometry,
            )
            .unwrap()
            .unwrap();
        assert!((found.rotation_deg + found_mirrored.rotation_deg).abs() < 0.01);
    }

    #[test]
    fn template_vision_projects_centered_match_from_area_of_interest() {
        let mut image = RgbImage::from_pixel(100, 100, Rgb([0, 0, 0]));
        let template = RgbImage::from_fn(10, 10, |x, y| {
            if (2..8).contains(&x) && (2..8).contains(&y) {
                Rgb([255, 255, 255])
            } else {
                Rgb([20, 20, 20])
            }
        });
        for y in 0..10 {
            for x in 0..10 {
                image.put_pixel(60 + x, 30 + y, *template.get_pixel(x, y));
            }
        }
        let vision = PartVision {
            feeder_id: "F".to_owned(),
            location: Pose {
                x_mm: 10.0,
                y_mm: 20.0,
                z_mm: -5.0,
                rotation_deg: 7.0,
            },
            matcher: PartMatcher::Template {
                image: template,
                area: [50, 20, 30, 30],
            },
            attempts: 1,
            negate_rotation: false,
            check_initial_view: false,
            use_pick_nominal: false,
            part_id: None,
            configuration_directory: std::path::PathBuf::new(),
        };
        let geometry = CameraFrame::new([100, 100], [0.1, 0.1]).unwrap();
        let found = vision
            .locate_in_frame(
                &image,
                Pose {
                    x_mm: 10.0,
                    y_mm: 20.0,
                    z_mm: 0.0,
                    rotation_deg: 0.0,
                },
                &geometry,
            )
            .unwrap()
            .unwrap();
        assert!((found.x_mm - 11.45).abs() < 0.15, "{found:?}");
        assert!((found.y_mm - 21.55).abs() < 0.15, "{found:?}");
        assert_eq!(found.rotation_deg, 7.0);
    }

    #[test]
    fn push_pull_default_pipeline_executes_without_ocr() {
        let mut pipeline = CvPipeline::from_xml_str(include_str!(
            "../main/resources/org/openpnp/util/FeederVisionHelper-ColorKeyed-Pipeline.xml"
        ))
        .unwrap();
        for stage in &mut pipeline.stages {
            if stage.class_name.rsplit('.').next() == Some("SimpleOcr") {
                stage.enabled = false;
            }
        }
        let image = RgbImage::from_pixel(80, 80, Rgb([20, 20, 20]));
        let context = PipelineContext {
            units_per_pixel_mm: Some([0.1, 0.1]),
            ..PipelineContext::default()
        };
        execute_pipeline_with_context(&pipeline, image, &context)
            .expect("push-pull default pipeline should execute without OCR");
    }

    #[test]
    fn blinds_and_push_pull_vision_load_from_saved_machine_xml() {
        let directory = tempfile::tempdir().unwrap();
        let machine = directory.path().join("machine.xml");
        std::fs::write(
            &machine,
            r#"<openpnp-machine><machine>
                <feeders>
                  <feeder class="org.openpnp.machine.reference.feeder.BlindsFeeder" id="B" vision-enabled="true" cover-type="BlindsCover" cover-actuation="CheckOpen" first-pocket="1" last-pocket="2">
                    <location units="Millimeters" x="0" y="0" z="-3" rotation="0"/>
                    <fiducial-1-location units="Millimeters" x="1" y="2" z="0"/>
                    <fiducial-2-location units="Millimeters" x="11" y="2" z="0"/>
                    <fiducial-3-location units="Millimeters" x="1" y="12" z="0"/>
                    <tape-length value="10" units="Millimeters"/>
                    <pocket-pitch value="4" units="Millimeters"/>
                  </feeder>
                  <feeder class="org.openpnp.machine.reference.feeder.ReferencePushPullFeeder" id="P">
                    <location units="Millimeters" x="30" y="35" z="-3"/>
                    <hole-1-location units="Millimeters" x="0" y="0" z="0"/>
                    <hole-2-location units="Millimeters" x="0" y="4" z="0"/>
                    <feed-start-location units="Millimeters" x="10" y="20" z="-3"/>
                    <feed-end-location units="Millimeters" x="14" y="20" z="-3"/>
                  </feeder>
                </feeders>
            </machine></openpnp-machine>"#,
        )
        .unwrap();
        let LiveVision::Blinds(blinds) = LiveVision::load(&machine, "B").unwrap() else {
            panic!("expected Blinds vision");
        };
        assert!(blinds.supports_cover_check());
        assert_eq!(blinds.fiducial_targets().len(), 3);
        let LiveVision::Part(push_pull) = LiveVision::load(&machine, "P").unwrap() else {
            panic!("expected PushPull part vision");
        };
        assert!(push_pull.use_pick_nominal);
        assert_eq!(push_pull.attempts(), 1);
        let mut blinds = blinds;
        blinds.finish_calibration().unwrap();
        assert!(blinds.is_calibrated());
    }

    #[test]
    fn blinds_calibration_reconstructs_missing_fiducial_two() {
        let directory = tempfile::tempdir().unwrap();
        let machine = directory.path().join("machine.xml");
        std::fs::write(
            &machine,
            r#"<openpnp-machine><machine>
                <feeders>
                  <feeder class="org.openpnp.machine.reference.feeder.BlindsFeeder" id="B" vision-enabled="true" cover-type="BlindsCover" cover-actuation="CheckOpen" first-pocket="1" last-pocket="2">
                    <location units="Millimeters" x="0" y="0" z="-3" rotation="0"/>
                    <fiducial-1-location units="Millimeters" x="1" y="2" z="0"/>
                    <fiducial-3-location units="Millimeters" x="1" y="12" z="0"/>
                    <tape-length value="10" units="Millimeters"/>
                    <pocket-pitch value="4" units="Millimeters"/>
                  </feeder>
                </feeders>
            </machine></openpnp-machine>"#,
        )
        .unwrap();
        let LiveVision::Blinds(mut blinds) = LiveVision::load(&machine, "B").unwrap() else {
            panic!("expected Blinds vision");
        };
        assert_eq!(blinds.fiducial_targets().len(), 2);
        blinds.finish_calibration().unwrap();
        assert_eq!(blinds.model.fiducial2_location.x_mm, 11.0);
        assert_eq!(blinds.model.fiducial2_location.y_mm, 2.0);
    }

    #[test]
    fn part_vision_returns_none_without_results_or_outside_initial_view() {
        let geometry = CameraFrame::new([100, 100], [0.1, 0.1]).unwrap();
        let blank = RgbImage::from_pixel(100, 100, Rgb([0, 0, 0]));
        let vision = make_vision(false, false, Pose::default());
        assert!(
            vision
                .locate_in_frame(&blank, Pose::default(), &geometry)
                .unwrap()
                .is_none()
        );
        let guarded = make_vision(false, true, Pose::default());
        assert!(
            guarded
                .locate_in_frame(
                    &frame(),
                    Pose {
                        x_mm: 100.0,
                        y_mm: 0.0,
                        ..Pose::default()
                    },
                    &geometry,
                )
                .unwrap()
                .is_none()
        );
    }
}
