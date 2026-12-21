use std::io::{self, BufReader};
use std::path::{Path, PathBuf};
use std::time::Duration;
use std::{collections::HashMap, fs::File};

use anyhow::{Context, Result, ensure};
use clap::{Args, Parser, Subcommand, ValueEnum};
use openpnp::alignment::{Alignment, read_measurements};
use openpnp::camera::CameraCalibration;
use openpnp::camera_image::CameraImageTransform;
use openpnp::configuration::Configuration;
use openpnp::gcode::GcodeConfiguration;
use openpnp::geometry::{Pose, Side};
use openpnp::import::{self, BottomX, PartIds};
use openpnp::job::{
    JobMount, JobPlan, MountKind, PlacementStateChange, create_job, load_job, write_edited_job,
};
use openpnp::machine::{default_config_directory, initialize_config_directory};
use openpnp::motion::Kinematics;
use openpnp::nozzle::{BoreSearch, inspect_bore, inspect_file};
use openpnp::routes::preview_routes_with_start;
use openpnp::runtime::{JobRun, PreviewEvent, PreviewOptions};
use openpnp::simulation::{OwnedOperation, simulate};
use openpnp::tape_vision::{TapeSearch, detect_file, detect_row};
use openpnp::vision::{DEFAULT_PORT, VisionClient, VisionHints, VisionTask};

#[derive(Parser)]
#[command(version, about)]
struct Cli {
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    /// Summarize an existing OpenPnP job.
    Inspect { job: PathBuf },
    /// Measure a circular board fiducial in an already transformed downward camera frame.
    MeasureFiducial {
        job: PathBuf,
        image: PathBuf,
        #[arg(long)]
        machine: PathBuf,
        #[arg(long)]
        camera: String,
        #[arg(long)]
        holder: String,
        #[arg(long)]
        fiducial: String,
        #[arg(long)]
        diameter_mm: f64,
        #[arg(long)]
        search_radius_mm: f64,
        #[arg(long, allow_negative_numbers = true)]
        camera_x_mm: f64,
        #[arg(long, allow_negative_numbers = true)]
        camera_y_mm: f64,
        #[arg(long, allow_negative_numbers = true)]
        camera_z_mm: Option<f64>,
    },
    /// Create an offline starter machine, parts and packages in a new directory.
    InitConfig {
        /// Defaults to OPENPNP_CONFIG_DIR or ~/.openpnp2.
        #[arg(long)]
        config: Option<PathBuf>,
    },
    /// Load and validate the machine, parts and packages used for job planning.
    CheckConfig {
        /// Defaults to OPENPNP_CONFIG_DIR or ~/.openpnp2.
        #[arg(long)]
        config: Option<PathBuf>,
    },
    /// Print ordered offline steps and driver commands as JSON without connecting.
    Preview {
        job: PathBuf,
        /// Configuration folder. Defaults to OPENPNP_CONFIG_DIR or ~/.openpnp2.
        #[arg(long)]
        config: Option<PathBuf>,
        /// Requested feed rate for G-code template expansion in mm/min.
        #[arg(long)]
        gcode_feed_mm_per_min: f64,
        /// Require mock Boolean vacuum commands for each pick and place.
        #[arg(long)]
        vacuum: bool,
        /// Require mock Boolean commands for selected ReferenceAutoFeeders.
        #[arg(long)]
        auto_feed: bool,
        /// Include saved passive nozzle-tip rack waypoints for planned changes.
        #[arg(long)]
        tip_change_paths: bool,
        /// Align placement coordinates to measured fiducials in this CSV.
        #[arg(long)]
        measurements: Option<PathBuf>,
    },
    /// Execute a job on a homed and prepared machine using its configured controller.
    #[cfg(feature = "controller")]
    Run {
        job: PathBuf,
        #[arg(long)]
        config: Option<PathBuf>,
        #[arg(long)]
        driver: String,
        #[arg(long)]
        serial_port: Option<String>,
        #[arg(long)]
        gcode_feed_mm_per_min: f64,
        #[arg(long)]
        measurements: Option<PathBuf>,
        /// Measure selected board or panel fiducials before placement.
        #[arg(long, conflicts_with = "measurements", requires_all = ["fiducial_camera", "fiducial_holder", "fiducial_diameter_mm", "fiducial_search_radius_mm"])]
        fiducial_camera_device: Option<String>,
        #[arg(long, requires = "fiducial_camera_device")]
        fiducial_camera: Option<String>,
        #[arg(long, requires = "fiducial_camera_device")]
        fiducial_holder: Vec<String>,
        #[arg(long, requires = "fiducial_camera_device")]
        fiducial_diameter_mm: Option<f64>,
        #[arg(long, requires = "fiducial_camera_device")]
        fiducial_search_radius_mm: Option<f64>,
        /// Video device for the configured down-looking strip feeder camera.
        #[arg(long)]
        strip_camera_device: Option<String>,
        /// Video device for the configured upward-looking bottom camera.
        #[arg(long)]
        bottom_camera_device: Option<String>,
        #[arg(long, default_value_t = DEFAULT_PORT)]
        vision_port: u16,
        /// New job file beside the source for confirmed placement state.
        #[arg(long, required_unless_present = "preflight_only")]
        output: Option<PathBuf>,
        /// Check live inputs and dependencies without opening the controller or saving files.
        #[arg(long, conflicts_with = "confirm_prepared")]
        preflight_only: bool,
        /// Confirm homing, board registration, a clear work area and a prepared feeder.
        #[arg(long)]
        confirm_prepared: bool,
    },
    /// Save a job copy using only operations confirmed in a live run journal.
    #[cfg(feature = "controller")]
    RecoverRun {
        journal: PathBuf,
        #[arg(long)]
        output: PathBuf,
    },
    /// Simulate feeder and nozzle selection with an existing machine configuration.
    Simulate {
        job: PathBuf,
        /// Configuration folder. Defaults to OPENPNP_CONFIG_DIR or ~/.openpnp2.
        #[arg(long)]
        config: Option<PathBuf>,
        /// Include checked controller coordinates for the pick and place waypoints.
        #[arg(long)]
        motion: bool,
        /// Expand configured G-code moves at this feed rate in mm/min.
        #[arg(long, requires = "motion")]
        gcode_feed_mm_per_min: Option<f64>,
        /// Known raw axis coordinate at the start of the first route, as AXIS=COORD.
        #[arg(
            long = "previous-axis",
            value_name = "AXIS=COORD",
            requires = "gcode_feed_mm_per_min"
        )]
        previous_axis: Vec<String>,
        /// Align placement coordinates to measured fiducials in this CSV.
        #[arg(long)]
        measurements: Option<PathBuf>,
    },
    /// Import CAD placements and write an OpenPnP board XML file to stdout.
    Import {
        input: PathBuf,
        #[arg(long, value_enum)]
        format: ImportFormat,
        #[arg(long)]
        name: String,
        #[arg(long, default_value_t = 0.0)]
        width_mm: f64,
        #[arg(long, default_value_t = 0.0)]
        height_mm: f64,
        /// KiCad CSV coordinates are expressed in inches.
        #[arg(long)]
        inches: bool,
        /// Preserve KiCad bottom X coordinates from an unmirrored export.
        #[arg(long)]
        unmirrored_bottom_x: bool,
        /// Proteus PKP files include a stock-code column before Layer.
        #[arg(long)]
        stock_codes: bool,
        /// Eagle package IDs include the library name.
        #[arg(long)]
        library_prefix: bool,
        /// Import only top-side Eagle elements.
        #[arg(long, conflicts_with = "bottom_only")]
        top_only: bool,
        /// Import only bottom-side Eagle elements.
        #[arg(long, conflicts_with = "top_only")]
        bottom_only: bool,
        /// Bottom-side .mnb or .GBP file for Eagle mountsmd ULP or Gerber solder paste imports.
        #[arg(long)]
        bottom_input: Option<PathBuf>,
        /// Use the component value as the part ID.
        #[arg(long)]
        value_only: bool,
    },
    /// Import a footprint and write an OpenPnP footprint XML fragment to stdout.
    ImportFootprint {
        input: PathBuf,
        #[arg(long, value_enum, default_value_t = FootprintFormat::KicadMod)]
        format: FootprintFormat,
    },
    /// Inspect or run a task on the local OpenPnP vision service.
    Vision {
        #[arg(long, default_value_t = DEFAULT_PORT)]
        port: u16,
        #[arg(long, default_value_t = 10)]
        timeout_seconds: u64,
        #[command(subcommand)]
        command: VisionCommand,
    },
    /// Calculate a nozzle target in configured controller coordinates.
    Axes {
        machine: PathBuf,
        #[arg(long)]
        nozzle: String,
        #[arg(long, allow_negative_numbers = true)]
        x_mm: f64,
        #[arg(long, allow_negative_numbers = true)]
        y_mm: f64,
        #[arg(long, allow_negative_numbers = true)]
        z_mm: f64,
        #[arg(long, default_value_t = 0.0, allow_negative_numbers = true)]
        rotation_deg: f64,
        /// Preview the saved G-code move template at this feed rate in mm/min.
        #[arg(long)]
        gcode_feed_mm_per_min: Option<f64>,
        /// Known raw axis coordinate before the move, as AXIS=COORD.
        #[arg(
            long = "previous-axis",
            value_name = "AXIS=COORD",
            requires = "gcode_feed_mm_per_min"
        )]
        previous_axis: Vec<String>,
    },
    /// Preview a saved nozzle-tip change at the configured Safe Z.
    TipChangePreview {
        machine: PathBuf,
        #[arg(long)]
        nozzle: String,
        #[arg(long)]
        tip: String,
        #[arg(long)]
        unload: bool,
        #[arg(long)]
        gcode_feed_mm_per_min: f64,
        /// Apply the saved XY slot vision offset without capturing a new image.
        #[arg(long)]
        use_saved_vision_offset: bool,
        /// Known raw axis coordinate before the first approach, as AXIS=COORD.
        #[arg(long = "previous-axis", value_name = "AXIS=COORD")]
        previous_axis: Vec<String>,
    },
    /// Execute a passive tip change and record the confirmed motion.
    #[cfg(feature = "controller")]
    ControllerTipChange {
        machine: PathBuf,
        #[arg(long)]
        driver: String,
        #[arg(long)]
        serial_port: Option<String>,
        #[arg(long)]
        nozzle: String,
        #[arg(long)]
        tip: String,
        #[arg(long)]
        unload: bool,
        #[arg(long)]
        gcode_feed_mm_per_min: f64,
        #[arg(long)]
        receipt: PathBuf,
        /// Confirm a clear rack path, a homed machine at Safe Z and the expected physical tip state.
        #[arg(long)]
        confirm_prepared: bool,
    },
    /// Save the verified physical tip state after a completed passive change.
    #[cfg(feature = "controller")]
    FinalizeTipChange {
        machine: PathBuf,
        #[arg(long)]
        receipt: PathBuf,
        /// Confirm the physical nozzle and rack match the completed change.
        #[arg(long)]
        confirm_tip_state: bool,
    },
    /// Measure suction bore focus in saved frames or one camera capture.
    NozzleFocus {
        #[arg(required_unless_present = "device")]
        images: Vec<PathBuf>,
        #[arg(long, conflicts_with = "images", requires_all = ["machine", "camera"])]
        device: Option<String>,
        #[arg(long, requires = "device")]
        machine: Option<PathBuf>,
        #[arg(long, requires = "device")]
        camera: Option<String>,
        #[arg(long)]
        tip: String,
        #[arg(long, requires = "center_y")]
        center_x: Option<f64>,
        #[arg(long, requires = "center_x")]
        center_y: Option<f64>,
        #[arg(long, default_value_t = 60.0)]
        radius_px: f64,
        #[arg(long)]
        expected_diameter_px: Option<f64>,
    },
    /// List video inputs and their --device values for the current platform.
    CameraDevices {
        /// On Windows, match the saved OpenPnP camera profiles in this machine file.
        #[arg(long)]
        machine: Option<PathBuf>,
    },
    /// Capture one frame with FFmpeg and write the transformed PNG to stdout.
    CameraCapture {
        #[arg(long)]
        device: String,
        #[arg(long)]
        machine: PathBuf,
        #[arg(long)]
        camera: String,
    },
    /// Apply a saved camera configuration to a raw frame and write PNG to stdout.
    CameraFrame {
        image: PathBuf,
        #[arg(long)]
        machine: PathBuf,
        #[arg(long)]
        camera: String,
    },
    /// Detect a row of tape sprocket holes in a saved or live camera frame.
    TapeVision {
        #[command(flatten)]
        input: CameraInput,
        #[arg(long, required_unless_present = "machine", conflicts_with = "machine")]
        mm_per_pixel_x: Option<f64>,
        #[arg(long, required_unless_present = "machine", conflicts_with = "machine")]
        mm_per_pixel_y: Option<f64>,
        #[arg(long, default_value_t = 1.5)]
        diameter_mm: f64,
        #[arg(long, default_value_t = 4.0)]
        pitch_mm: f64,
        #[arg(long, requires = "center_y")]
        center_x: Option<f64>,
        #[arg(long, requires = "center_x")]
        center_y: Option<f64>,
        #[arg(long, default_value_t = 3.5)]
        lateral_distance_mm: f64,
        #[arg(long, default_value_t = 1.75)]
        lateral_tolerance_mm: f64,
        /// Allow the expected center to be on the row, requiring adjacent observed holes.
        #[arg(long)]
        tape_start: bool,
    },
    /// Query the position reported by a saved G-code controller connection.
    #[cfg(feature = "controller")]
    ControllerPosition {
        machine: PathBuf,
        #[arg(long)]
        driver: String,
        #[arg(long)]
        serial_port: Option<String>,
        /// Wait for the configured motion-completion response before reading position.
        #[arg(long)]
        wait_for_idle: bool,
        /// Calculate this nozzle's pose from the checked controller axes.
        #[arg(long)]
        nozzle: Option<String>,
    },
    /// Read a configured actuator, such as a nozzle vacuum sensor.
    #[cfg(feature = "controller")]
    ControllerActuator {
        machine: PathBuf,
        #[arg(long)]
        actuator: String,
        #[arg(long)]
        serial_port: Option<String>,
    },
    /// Jog controller X/Y while leaving every nozzle in its configured Safe Z zone.
    #[cfg(feature = "controller")]
    ControllerJogXy {
        machine: PathBuf,
        #[arg(long)]
        driver: String,
        #[arg(long)]
        serial_port: Option<String>,
        #[arg(long, allow_negative_numbers = true)]
        x_mm: f64,
        #[arg(long, allow_negative_numbers = true)]
        y_mm: f64,
        #[arg(long)]
        gcode_feed_mm_per_min: f64,
        /// Home the configured raw controller axes first.
        #[arg(long)]
        home: bool,
        /// Confirm a clear work area and unloaded nozzles, and a homed controller if --home is omitted.
        #[arg(long)]
        confirm_prepared: bool,
    },
    /// Normalize reported rotary coordinates by full turns while at Safe Z.
    #[cfg(feature = "controller")]
    ControllerRebaseRotation {
        machine: PathBuf,
        #[arg(long)]
        driver: String,
        #[arg(long)]
        serial_port: Option<String>,
        /// Confirm a homed and unloaded machine at rest.
        #[arg(long)]
        confirm_prepared: bool,
    },
    /// Approach a board fiducial at Safe Z and measure from the captured image.
    #[cfg(feature = "controller")]
    ControllerMeasureFiducial {
        job: PathBuf,
        #[arg(long)]
        machine: PathBuf,
        #[arg(long)]
        driver: String,
        #[arg(long)]
        serial_port: Option<String>,
        #[arg(long)]
        camera: String,
        #[arg(long)]
        device: String,
        /// Measure this board or panel. Repeat to measure several.
        #[arg(long, required = true)]
        holder: Vec<String>,
        /// Measure only this mark on a single holder. Omit for a validated holder-wide measurement.
        #[arg(long)]
        fiducial: Option<String>,
        #[arg(long)]
        diameter_mm: f64,
        #[arg(long)]
        search_radius_mm: f64,
        #[arg(long)]
        feed_mm_per_min: f64,
        /// Confirm a homed, unloaded machine and a clear work area.
        #[arg(long)]
        confirm_prepared: bool,
    },
    /// Apply visual homing using the head camera at Safe Z.
    #[cfg(feature = "controller")]
    ControllerVisualHome {
        machine: PathBuf,
        #[arg(long)]
        driver: String,
        #[arg(long)]
        serial_port: Option<String>,
        #[arg(long)]
        device: String,
        #[arg(long, default_value_t = DEFAULT_PORT)]
        vision_port: u16,
        #[arg(long, default_value_t = 15)]
        vision_timeout_seconds: u64,
        /// Maximum XY discrepancy and correction in millimeters.
        #[arg(long)]
        max_correction_mm: f64,
        /// Move the head camera above the fiducial at this feed rate. Otherwise observe from the current position.
        #[arg(long)]
        approach_feed_mm_per_min: Option<f64>,
        /// Run the configured raw homing sequence before approaching the fiducial.
        #[arg(long, requires = "approach_feed_mm_per_min")]
        home: bool,
        /// Confirm an unloaded machine with a clear work area, already homed unless --home is supplied.
        #[arg(long)]
        confirm_prepared: bool,
    },
    /// Save a machine.xml copy with an updated controller connection.
    #[cfg(feature = "controller")]
    ConfigureController {
        machine: PathBuf,
        #[arg(long)]
        driver: String,
        #[arg(long)]
        output: PathBuf,
        #[command(subcommand)]
        connection: ControllerConnection,
    },
    /// Export nominal fiducial coordinates as a measurement CSV template.
    Fiducials { job: PathBuf },
    /// Create an OpenPnP job from a board or panel file.
    CreateJob {
        source: PathBuf,
        #[arg(long)]
        output: PathBuf,
        #[arg(long)]
        panel: bool,
        #[arg(long)]
        bottom: bool,
        #[arg(long, default_value_t = 0.0, allow_negative_numbers = true)]
        x_mm: f64,
        #[arg(long, default_value_t = 0.0, allow_negative_numbers = true)]
        y_mm: f64,
        #[arg(long, default_value_t = 0.0, allow_negative_numbers = true)]
        z_mm: f64,
        #[arg(long, default_value_t = 0.0, allow_negative_numbers = true)]
        rotation_deg: f64,
        #[arg(long)]
        check_fiducials: bool,
    },
    /// Save a job copy with an updated placement state.
    SetPlacement {
        job: PathBuf,
        #[arg(long)]
        output: PathBuf,
        #[arg(long)]
        board: String,
        #[arg(long)]
        placement: String,
        #[arg(long, action = clap::ArgAction::Set)]
        enabled: Option<bool>,
        #[arg(long, action = clap::ArgAction::Set)]
        placed: Option<bool>,
    },
    /// Export placement coordinates for an existing OpenPnP job.
    Plan {
        job: PathBuf,
        #[arg(long, value_enum, default_value_t = Format::Csv)]
        format: Format,
        /// Include disabled and already placed components on the active side.
        #[arg(long)]
        all: bool,
        /// Align the exported coordinates to measured fiducials in this CSV.
        #[arg(long)]
        measurements: Option<PathBuf>,
    },
}

#[cfg(feature = "controller")]
#[derive(Subcommand)]
enum ControllerConnection {
    Serial {
        #[arg(long)]
        port: String,
        #[arg(long)]
        baud: u32,
    },
    Tcp {
        #[arg(long)]
        host: String,
        #[arg(long)]
        port: u16,
    },
}

#[derive(Clone, Copy, ValueEnum)]
enum Format {
    Csv,
    Json,
}

fn config_directory(path: Option<PathBuf>) -> Result<PathBuf> {
    path.or_else(default_config_directory)
        .context("no configuration directory; supply --config or set OPENPNP_CONFIG_DIR")
}

fn parse_previous_axes(machine: &Path, inputs: &[String]) -> Result<Option<HashMap<String, f64>>> {
    if inputs.is_empty() {
        return Ok(None);
    }
    let source = std::fs::read_to_string(machine)
        .with_context(|| format!("reading {}", machine.display()))?;
    let document = roxmltree::Document::parse(&source)
        .with_context(|| format!("parsing {}", machine.display()))?;
    let machine_node = document
        .descendants()
        .find(|node| node.has_tag_name("machine"))
        .context("missing <machine> element")?;
    let axes = machine_node
        .children()
        .filter(|node| node.has_tag_name("axes"))
        .flat_map(|group| group.children())
        .filter(|node| node.has_tag_name("axis"))
        .filter_map(|axis| {
            Some((
                axis.attribute("id")?.to_owned(),
                axis.attribute("letter")
                    .filter(|letter| !letter.is_empty())
                    .map(str::to_owned),
            ))
        })
        .collect::<Vec<_>>();
    let mut previous = HashMap::new();
    for item in inputs {
        let (key, value) = item
            .split_once('=')
            .with_context(|| format!("invalid --previous-axis {item:?}; expected AXIS=COORD"))?;
        let key = key.trim();
        let value = value
            .trim()
            .parse::<f64>()
            .with_context(|| format!("invalid --previous-axis coordinate for {key:?}"))?;
        ensure!(
            !key.is_empty() && value.is_finite(),
            "invalid --previous-axis {item:?}"
        );
        let id = if let Some((id, _)) = axes.iter().find(|(id, _)| id == key) {
            id.clone()
        } else {
            let mut matches = axes.iter().filter(|(_, letter)| {
                letter
                    .as_deref()
                    .is_some_and(|letter| letter.eq_ignore_ascii_case(key))
            });
            let (id, _) = matches
                .next()
                .with_context(|| format!("unknown axis {key:?} in --previous-axis"))?;
            ensure!(
                matches.next().is_none(),
                "ambiguous axis {key:?} in --previous-axis"
            );
            id.clone()
        };
        ensure!(
            previous.insert(id.clone(), value).is_none(),
            "duplicate --previous-axis for axis {id}"
        );
    }
    Ok(Some(previous))
}

#[derive(Clone, Copy, PartialEq, ValueEnum)]
enum ImportFormat {
    KicadPos,
    KicadCsv,
    AltiumCsv,
    DipTraceCsv,
    ProteusPkp,
    ReferenceCsv,
    EagleBoard,
    EagleMountsmdUlp,
    GerberSolderPaste,
}

#[derive(Clone, Copy, ValueEnum)]
enum FootprintFormat {
    KicadMod,
}

#[derive(Args)]
struct CameraInput {
    /// Already transformed image. Omit when using --device.
    #[arg(required_unless_present = "device")]
    image: Option<PathBuf>,
    /// Capture one raw frame via FFmpeg and apply the camera transforms.
    #[arg(long, conflicts_with = "image", requires_all = ["machine", "camera"])]
    device: Option<String>,
    /// Read camera calibration from this machine.xml.
    #[arg(long, requires = "camera")]
    machine: Option<PathBuf>,
    #[arg(long, requires = "machine")]
    camera: Option<String>,
    #[arg(long, requires = "camera", allow_negative_numbers = true)]
    object_z_mm: Option<f64>,
    #[arg(long, requires = "camera", allow_negative_numbers = true)]
    camera_z_mm: Option<f64>,
}

impl CameraInput {
    fn calibration(&self) -> Result<Option<CameraCalibration>> {
        self.machine
            .as_ref()
            .zip(self.camera.as_deref())
            .map(|(path, id)| CameraCalibration::load(path, id))
            .transpose()
    }

    fn live_transform(&self) -> Result<(&str, CameraImageTransform)> {
        let device = self.device.as_deref().context("missing camera device")?;
        let path = self.machine.as_ref().context("missing machine.xml")?;
        let id = self.camera.as_deref().context("missing camera ID")?;
        Ok((device, CameraImageTransform::load(path, id)?))
    }
}

#[derive(Subcommand)]
enum VisionCommand {
    /// Read service and model status.
    Health,
    /// Send a saved PNG or a newly captured camera frame to a task head.
    Infer {
        #[command(flatten)]
        input: CameraInput,
        #[arg(long, value_enum)]
        task: InferenceTask,
    },
    /// Measure the configured machine homing fiducial without moving the controller.
    HomingMeasurement {
        /// Already transformed PNG. Omit when using --device.
        #[arg(required_unless_present = "device")]
        image: Option<PathBuf>,
        #[arg(long, conflicts_with = "image")]
        device: Option<String>,
        #[arg(long)]
        machine: PathBuf,
        /// Actual camera X coordinate at exposure, in millimeters.
        #[arg(long, allow_negative_numbers = true)]
        camera_x_mm: f64,
        /// Actual camera Y coordinate at exposure, in millimeters.
        #[arg(long, allow_negative_numbers = true)]
        camera_y_mm: f64,
        #[arg(long, allow_negative_numbers = true)]
        camera_z_mm: Option<f64>,
    },
}

#[derive(Clone, Copy, ValueEnum)]
enum InferenceTask {
    BottomVision,
    Homing,
}

#[derive(serde::Serialize)]
struct PreviewReport<'a> {
    offline: bool,
    source_simulated: bool,
    requested_feed_mm_per_min: f64,
    mock_outputs: PreviewOptions,
    placements: usize,
    tip_changes: usize,
    steps: Vec<ReportStep<'a>>,
}

#[derive(serde::Serialize)]
struct ReportStep<'a> {
    operation_index: usize,
    #[serde(flatten)]
    operation: &'a OwnedOperation,
    events: Vec<PreviewEvent<'a>>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    tip_change_path: Vec<openpnp::runtime::TipChangePoint>,
}

fn load_job_with_measurements(job: PathBuf, measurements: Option<PathBuf>) -> Result<JobPlan> {
    let plan = load_job(job)?;
    let Some(path) = measurements else {
        return Ok(plan);
    };
    let reader = File::open(&path).with_context(|| format!("opening {}", path.display()))?;
    let alignment = Alignment::fit(&plan, &read_measurements(reader)?)
        .with_context(|| format!("fitting fiducials from {}", path.display()))?;
    let plan = alignment.apply(plan)?;
    for (id, rms) in alignment.residuals() {
        eprintln!("{id}: fiducial fit RMS {rms:.4} mm");
    }
    Ok(plan)
}

fn write_fiducial_rows(
    measurements: impl IntoIterator<Item = openpnp::alignment::FiducialMeasurement>,
) -> Result<()> {
    let mut writer = csv::Writer::from_writer(io::stdout().lock());
    writer.write_record(["holder_id", "fiducial_id", "x_mm", "y_mm"])?;
    for measurement in measurements {
        writer.write_record([
            measurement.holder_id,
            measurement.fiducial_id,
            measurement.x_mm.to_string(),
            measurement.y_mm.to_string(),
        ])?;
    }
    writer.flush()?;
    Ok(())
}

fn main() -> Result<()> {
    match Cli::parse().command {
        Command::Inspect { job } => {
            let plan = load_job(job)?;
            if plan.simulated {
                println!("Offline simulation. Placed entries include simulated placements.");
            }
            println!("Boards: {}", plan.board_count);
            println!("Panels: {}", plan.panel_count);
            println!("Pending placements: {}", plan.pending().count());
            println!("Active fiducials: {}", plan.fiducials.len());
        }
        Command::InitConfig { config } => {
            let directory = config_directory(config)?;
            initialize_config_directory(&directory)?;
            println!("{}", directory.display());
        }
        Command::CheckConfig { config } => {
            let directory = config_directory(config)?;
            Configuration::load(&directory)?;
            println!("{}", directory.display());
        }
        Command::Preview {
            job,
            config,
            gcode_feed_mm_per_min,
            vacuum,
            auto_feed,
            tip_change_paths,
            measurements,
        } => {
            let job = load_job_with_measurements(job, measurements)?;
            let mock_outputs = PreviewOptions { vacuum, auto_feed };
            let configuration = config_directory(config)?;
            Configuration::load(&configuration)?;
            let machine = configuration.join("machine.xml");
            let run = JobRun::preview(&job, configuration, gcode_feed_mm_per_min, mock_outputs)?;
            let mut steps = Vec::with_capacity(run.total_operations());
            for operation_index in 0..run.total_operations() {
                let step = run
                    .step_preview(operation_index)
                    .context("missing preview step")?;
                let tip_change_path = match step.operation {
                    OwnedOperation::LoadTip { nozzle_id, tip_id }
                    | OwnedOperation::UnloadTip { nozzle_id, tip_id }
                        if tip_change_paths =>
                    {
                        let unload = matches!(step.operation, OwnedOperation::UnloadTip { .. });
                        openpnp::runtime::preview_tip_change(
                            &machine,
                            nozzle_id,
                            tip_id,
                            unload,
                            gcode_feed_mm_per_min,
                        )
                        .with_context(|| {
                            format!(
                                "previewing tip {tip_id} on nozzle {nozzle_id} at operation {}",
                                operation_index + 1
                            )
                        })?
                    }
                    _ => Vec::new(),
                };
                steps.push(ReportStep {
                    operation_index,
                    operation: step.operation,
                    events: step.events().collect(),
                    tip_change_path,
                });
            }
            let report = PreviewReport {
                offline: true,
                source_simulated: job.simulated,
                requested_feed_mm_per_min: gcode_feed_mm_per_min,
                mock_outputs,
                placements: run.total_placements(),
                tip_changes: run.tip_changes(),
                steps,
            };
            serde_json::to_writer_pretty(io::stdout().lock(), &report)?;
            println!();
        }
        #[cfg(feature = "controller")]
        Command::Run {
            job,
            config,
            driver,
            serial_port,
            gcode_feed_mm_per_min,
            measurements,
            fiducial_camera_device,
            fiducial_camera,
            fiducial_holder,
            fiducial_diameter_mm,
            fiducial_search_radius_mm,
            strip_camera_device,
            bottom_camera_device,
            vision_port,
            output,
            confirm_prepared,
            preflight_only,
        } => {
            use openpnp::runtime::{
                LiveJobOptions, LiveRegistrationOptions, execute_live_job_with_progress,
                preflight_live_job,
            };
            use std::sync::{
                Arc,
                atomic::{AtomicBool, Ordering},
            };

            ensure!(
                confirm_prepared || preflight_only,
                "live execution requires --confirm-prepared; home the machine and verify registration, tool and feeder first"
            );
            let plan = load_job_with_measurements(job.clone(), measurements)?;
            let cancelled = Arc::new(AtomicBool::new(false));
            let signal = Arc::clone(&cancelled);
            ctrlc::try_set_handler(move || signal.store(true, Ordering::Relaxed))
                .context("installing live-run interrupt handler")?;
            let config_directory = config_directory(config)?;
            Configuration::load(&config_directory)?;
            let options = LiveJobOptions {
                source: &job,
                configuration: &config_directory,
                output: output.as_deref().unwrap_or(&job),
                driver_id: &driver,
                serial_port: serial_port.as_deref(),
                strip_camera_device: strip_camera_device.as_deref(),
                bottom_camera_device: bottom_camera_device.as_deref(),
                vision_port,
                feed_mm_per_min: gcode_feed_mm_per_min,
            };
            let stop_requested = || cancelled.load(Ordering::Relaxed);
            let registration = if let Some(device) = fiducial_camera_device.as_deref() {
                Some(LiveRegistrationOptions {
                    camera_id: fiducial_camera
                        .as_deref()
                        .context("missing fiducial camera ID")?,
                    device,
                    holders: &fiducial_holder,
                    diameter_mm: fiducial_diameter_mm.context("missing fiducial diameter")?,
                    search_radius_mm: fiducial_search_radius_mm
                        .context("missing fiducial search radius")?,
                })
            } else {
                None
            };
            if preflight_only {
                let count = preflight_live_job(&plan, options, registration, stop_requested)?;
                println!(
                    "Live preflight passed for {count} pending placements. Controller was not opened."
                );
            } else {
                let count = execute_live_job_with_progress(
                    &plan,
                    options,
                    registration,
                    stop_requested,
                    |_| {},
                )?;
                println!("Confirmed placements: {count}");
            }
        }
        #[cfg(feature = "controller")]
        Command::RecoverRun { journal, output } => {
            let count = openpnp::runtime::recover_confirmed_job(&journal, &output)?;
            println!("Recovered confirmed placements: {count}");
        }
        Command::Simulate {
            job,
            config,
            motion,
            gcode_feed_mm_per_min,
            previous_axis,
            measurements,
        } => {
            let job = load_job_with_measurements(job, measurements)?;
            let config = config_directory(config)?;
            let configuration = Configuration::load(&config)?;
            let machine = configuration.machine_configuration();
            let result = simulate(&job, machine)?;
            let stdout = io::stdout().lock();
            if motion {
                let path = config.join("machine.xml");
                let kinematics = Kinematics::load(&path)?;
                let gcode = gcode_feed_mm_per_min
                    .map(|rate| Ok::<_, anyhow::Error>((GcodeConfiguration::load(&path)?, rate)))
                    .transpose()?;
                let start = parse_previous_axes(&path, &previous_axis)?;
                let routes = preview_routes_with_start(
                    &result,
                    machine,
                    &kinematics,
                    gcode.as_ref().map(|(config, rate)| (config, *rate)),
                    start.as_ref(),
                )?;
                serde_json::to_writer_pretty(
                    stdout,
                    &serde_json::json!({ "simulation": result, "routes": routes }),
                )?;
            } else {
                serde_json::to_writer_pretty(stdout, &result)?;
            }
            println!();
        }
        Command::Import {
            input,
            format,
            name,
            width_mm,
            height_mm,
            inches,
            unmirrored_bottom_x,
            stock_codes,
            library_prefix,
            top_only,
            bottom_only,
            bottom_input,
            value_only,
        } => {
            ensure!(
                !inches || format == ImportFormat::KicadCsv,
                "--inches applies to KiCad CSV"
            );
            ensure!(
                !unmirrored_bottom_x
                    || matches!(format, ImportFormat::KicadPos | ImportFormat::KicadCsv),
                "--unmirrored-bottom-x applies to KiCad imports"
            );
            ensure!(
                !stock_codes || format == ImportFormat::ProteusPkp,
                "--stock-codes applies to Proteus PKP"
            );
            ensure!(
                !library_prefix || format == ImportFormat::EagleBoard,
                "--library-prefix applies to Eagle board imports"
            );
            ensure!(
                !(top_only || bottom_only) || format == ImportFormat::EagleBoard,
                "--top-only and --bottom-only apply to Eagle board imports"
            );
            ensure!(
                bottom_input.is_none()
                    || matches!(
                        format,
                        ImportFormat::EagleMountsmdUlp | ImportFormat::GerberSolderPaste
                    ),
                "--bottom-input applies to Eagle mountsmd ULP and Gerber solder paste imports"
            );
            let input_side = if format == ImportFormat::EagleMountsmdUlp
                && input
                    .extension()
                    .and_then(|extension| extension.to_str())
                    .is_some_and(|extension| extension.eq_ignore_ascii_case("mnb"))
                || format == ImportFormat::GerberSolderPaste
                    && input
                        .extension()
                        .and_then(|extension| extension.to_str())
                        .is_some_and(|extension| extension.eq_ignore_ascii_case("gbp"))
            {
                Side::Bottom
            } else {
                Side::Top
            };
            ensure!(
                bottom_input.is_none() || input_side == Side::Top,
                "--bottom-input needs a top-side input file"
            );
            if format == ImportFormat::GerberSolderPaste {
                let reader = BufReader::new(
                    File::open(&input).with_context(|| format!("opening {}", input.display()))?,
                );
                let mut pads = openpnp::gerber::gerber_solder_paste(reader, input_side)
                    .with_context(|| format!("importing {}", input.display()))?;
                if let Some(bottom) = &bottom_input {
                    let reader = BufReader::new(
                        File::open(bottom)
                            .with_context(|| format!("opening {}", bottom.display()))?,
                    );
                    pads.extend(
                        openpnp::gerber::gerber_solder_paste(reader, Side::Bottom)
                            .with_context(|| format!("importing {}", bottom.display()))?,
                    );
                }
                openpnp::gerber::write_solder_paste_board(io::stdout().lock(), &name, &pads)?;
                return Ok(());
            }
            let reader = BufReader::new(
                File::open(&input).with_context(|| format!("opening {}", input.display()))?,
            );
            let bottom_x = if unmirrored_bottom_x {
                BottomX::Unmirrored
            } else {
                BottomX::Mirrored
            };
            let placements = match format {
                ImportFormat::KicadPos => import::kicad_pos(reader, bottom_x),
                ImportFormat::KicadCsv => import::kicad_csv(reader, inches, bottom_x),
                ImportFormat::AltiumCsv => import::altium_csv(reader),
                ImportFormat::DipTraceCsv => import::diptrace_csv(reader),
                ImportFormat::ProteusPkp => import::proteus_pkp(reader, stock_codes),
                ImportFormat::ReferenceCsv => import::reference_csv(reader),
                ImportFormat::EagleBoard => {
                    let side = if top_only {
                        Some(Side::Top)
                    } else if bottom_only {
                        Some(Side::Bottom)
                    } else {
                        None
                    };
                    import::eagle_board(reader, library_prefix, side)
                }
                ImportFormat::EagleMountsmdUlp => {
                    let mut placements = import::eagle_mountsmd_ulp(reader, input_side)?;
                    if let Some(bottom) = &bottom_input {
                        let reader = BufReader::new(
                            File::open(bottom)
                                .with_context(|| format!("opening {}", bottom.display()))?,
                        );
                        placements.extend(
                            import::eagle_mountsmd_ulp(reader, Side::Bottom)
                                .with_context(|| format!("importing {}", bottom.display()))?,
                        );
                    }
                    Ok(placements)
                }
                ImportFormat::GerberSolderPaste => unreachable!("handled above"),
            }
            .with_context(|| format!("importing {}", input.display()))?;
            let part_ids = if value_only {
                PartIds::ValueOnly
            } else {
                PartIds::FootprintAndValue
            };
            import::write_board(
                io::stdout().lock(),
                &name,
                [width_mm, height_mm],
                &placements,
                part_ids,
            )?;
        }
        Command::ImportFootprint { input, format } => {
            let reader = BufReader::new(
                File::open(&input).with_context(|| format!("opening {}", input.display()))?,
            );
            match format {
                FootprintFormat::KicadMod => {
                    let footprint = openpnp::kicad_mod::kicad_mod_footprint(reader)
                        .with_context(|| format!("importing {}", input.display()))?;
                    openpnp::kicad_mod::write_footprint(io::stdout().lock(), &footprint)?;
                }
            }
        }
        Command::MeasureFiducial {
            job,
            image,
            machine,
            camera,
            holder,
            fiducial,
            diameter_mm,
            search_radius_mm,
            camera_x_mm,
            camera_y_mm,
            camera_z_mm,
        } => {
            use openpnp::camera::{camera_profiles, fiducial_circle, fiducials};
            let job = load_job(job)?;
            let mark = job
                .fiducials
                .iter()
                .find(|mark| mark.holder_id == holder && mark.fiducial_id == fiducial)
                .context("unknown or inactive job fiducial")?;
            let profile = camera_profiles(machine)?
                .into_iter()
                .find(|profile| profile.id == camera)
                .context("unknown camera ID")?;
            ensure!(profile.looking_down, "select a downward-looking camera");
            let image = image::open(&image)
                .with_context(|| format!("opening {}", image.display()))?
                .into_rgb8();
            let frame = profile.calibration?.frame(
                [image.width(), image.height()],
                Some(mark.pose.z_mm),
                camera_z_mm,
            )?;
            let expected =
                frame.pixel_at_offset([mark.pose.x_mm - camera_x_mm, mark.pose.y_mm - camera_y_mm]);
            let center =
                fiducial_circle::detect(&image, frame, expected, diameter_mm, search_radius_mm)?;
            let measurement = fiducials::measure(mark, frame, [camera_x_mm, camera_y_mm], center)?;
            write_fiducial_rows([measurement])?;
        }
        Command::Vision {
            port,
            timeout_seconds,
            command,
        } => {
            let client = VisionClient::new(port, Duration::from_secs(timeout_seconds))?;
            let stdout = io::stdout().lock();
            match command {
                VisionCommand::Health => serde_json::to_writer_pretty(stdout, &client.health()?)?,
                VisionCommand::HomingMeasurement {
                    image,
                    device,
                    machine,
                    camera_x_mm,
                    camera_y_mm,
                    camera_z_mm,
                } => {
                    let home = openpnp::camera::homing::VisualHome::load(&machine)?;
                    let hints = VisionHints::default();
                    let result = if let Some(path) = image {
                        let stream = File::open(&path)
                            .with_context(|| format!("opening {}", path.display()))?;
                        client.infer(VisionTask::Homing, stream, &hints)?
                    } else {
                        let transform = CameraImageTransform::load(&machine, home.camera_id())?;
                        let device = device.as_deref().context("missing camera device")?;
                        let frame = openpnp::capture::capture_rgb(device, &transform)?;
                        client.infer_rgb(VisionTask::Homing, &frame, &hints)?
                    };
                    let report = home.measure(&result, [camera_x_mm, camera_y_mm], camera_z_mm)?;
                    serde_json::to_writer_pretty(stdout, &report)?;
                }
                VisionCommand::Infer { input, task } => {
                    let task = match task {
                        InferenceTask::BottomVision => VisionTask::BottomVision,
                        InferenceTask::Homing => VisionTask::Homing,
                    };
                    let calibration = input.calibration()?;
                    let hints = VisionHints::default();
                    let result = if let Some(path) = &input.image {
                        let stream = File::open(path)
                            .with_context(|| format!("opening {}", path.display()))?;
                        client.infer(task, stream, &hints)?
                    } else {
                        let (device, transform) = input.live_transform()?;
                        let frame = openpnp::capture::capture_rgb(device, &transform)?;
                        client.infer_rgb(task, &frame, &hints)?
                    };
                    if let Some(calibration) = calibration {
                        let frame = calibration.frame(
                            result.image_size_px(),
                            input.object_z_mm,
                            input.camera_z_mm,
                        )?;
                        let measurement = frame.project_detection(&result)?;
                        serde_json::to_writer_pretty(
                            stdout,
                            &serde_json::json!({
                                "detection": result,
                                "frame": frame,
                                "camera_measurement": measurement,
                            }),
                        )?;
                    } else {
                        serde_json::to_writer_pretty(stdout, &result)?;
                    }
                }
            }
            println!();
        }
        Command::Axes {
            machine,
            nozzle,
            x_mm,
            y_mm,
            z_mm,
            rotation_deg,
            gcode_feed_mm_per_min,
            previous_axis,
        } => {
            let kinematics = Kinematics::load(&machine)?;
            let target = Pose {
                x_mm,
                y_mm,
                z_mm,
                rotation_deg,
            };
            let coordinates = kinematics.raw_from_nozzle(&nozzle, target)?;
            let writer = io::stdout().lock();
            if let Some(rate) = gcode_feed_mm_per_min {
                let previous = parse_previous_axes(&machine, &previous_axis)?;
                let config = GcodeConfiguration::load(&machine)?;
                let commands = match previous {
                    Some(previous) => config.preview_absolute_move_with_previous(
                        &nozzle,
                        &coordinates,
                        rate,
                        &previous,
                    )?,
                    None => config.preview_absolute_move(&nozzle, &coordinates, rate)?,
                };
                serde_json::to_writer_pretty(writer, &commands)?;
            } else {
                ensure!(
                    previous_axis.is_empty(),
                    "--previous-axis requires --gcode-feed-mm-per-min"
                );
                serde_json::to_writer_pretty(writer, &coordinates)?;
            }
            println!();
        }
        Command::TipChangePreview {
            machine,
            nozzle,
            tip,
            unload,
            gcode_feed_mm_per_min,
            use_saved_vision_offset,
            previous_axis,
        } => {
            let previous = parse_previous_axes(&machine, &previous_axis)?;
            let path = match (use_saved_vision_offset, previous.as_ref()) {
                (false, None) => openpnp::runtime::preview_tip_change(
                    &machine,
                    &nozzle,
                    &tip,
                    unload,
                    gcode_feed_mm_per_min,
                )?,
                (false, Some(previous)) => openpnp::runtime::preview_tip_change_with_start(
                    &machine,
                    &nozzle,
                    &tip,
                    unload,
                    gcode_feed_mm_per_min,
                    Some(previous),
                )?,
                (true, None) => openpnp::runtime::preview_tip_change_with_saved_vision(
                    &machine,
                    &nozzle,
                    &tip,
                    unload,
                    gcode_feed_mm_per_min,
                )?,
                (true, Some(previous)) => {
                    openpnp::runtime::preview_tip_change_with_saved_vision_and_start(
                        &machine,
                        &nozzle,
                        &tip,
                        unload,
                        gcode_feed_mm_per_min,
                        Some(previous),
                    )?
                }
            };
            serde_json::to_writer_pretty(io::stdout().lock(), &path)?;
            println!();
        }
        #[cfg(feature = "controller")]
        Command::ControllerTipChange {
            machine,
            driver,
            serial_port,
            nozzle,
            tip,
            unload,
            gcode_feed_mm_per_min,
            receipt,
            confirm_prepared,
        } => {
            ensure!(
                confirm_prepared,
                "confirm Safe Z, a clear rack path and the expected physical tip state with --confirm-prepared"
            );
            openpnp::runtime::execute_passive_tip_change(
                openpnp::runtime::PassiveTipChangeOptions {
                    machine: &machine,
                    driver_id: &driver,
                    serial_port: serial_port.as_deref(),
                    nozzle_id: &nozzle,
                    tip_id: &tip,
                    unload,
                    feed_mm_per_min: gcode_feed_mm_per_min,
                    receipt: &receipt,
                },
            )?;
            println!(
                "Motion complete. Verify the physical tip and rack before finalizing {}.",
                receipt.display()
            );
        }
        #[cfg(feature = "controller")]
        Command::FinalizeTipChange {
            machine,
            receipt,
            confirm_tip_state,
        } => {
            ensure!(
                confirm_tip_state,
                "verify the physical tip and rack before using --confirm-tip-state"
            );
            openpnp::runtime::finalize_passive_tip_change(&machine, &receipt)?;
        }
        Command::NozzleFocus {
            images,
            device,
            machine,
            camera,
            tip,
            center_x,
            center_y,
            radius_px,
            expected_diameter_px,
        } => {
            let search = BoreSearch {
                center_px: center_x.zip(center_y).map(|(x, y)| [x, y]),
                radius_px,
                expected_diameter_px,
            };
            let mut results = Vec::with_capacity(images.len());
            if let (Some(device), Some(machine), Some(camera)) = (device, machine, camera) {
                let transform = CameraImageTransform::load(machine, &camera)?;
                let frame = openpnp::capture::capture_rgb(&device, &transform)?;
                let report = inspect_bore(&frame, &tip, search);
                results.push(
                    serde_json::json!({ "camera": camera, "device": device, "inspection": report }),
                );
            }
            for image in images {
                let report = inspect_file(&image, &tip, search)?;
                results.push(
                    serde_json::json!({ "image": image.to_string_lossy(), "inspection": report }),
                );
            }
            serde_json::to_writer_pretty(io::stdout().lock(), &results)?;
            println!();
        }
        Command::CameraDevices { machine } => {
            let devices = openpnp::capture::discover()?;
            let stdout = io::stdout().lock();
            if let Some(machine) = machine {
                let configured = devices.match_directshow_profiles(&machine)?;
                serde_json::to_writer_pretty(
                    stdout,
                    &serde_json::json!({
                        "backend": devices.backend,
                        "devices": devices.devices,
                        "configured": configured,
                    }),
                )?;
            } else {
                serde_json::to_writer_pretty(stdout, &devices)?;
            }
            println!();
        }
        Command::CameraCapture {
            device,
            machine,
            camera,
        } => {
            let transform = CameraImageTransform::load(machine, &camera)?;
            openpnp::capture::capture(&device, &transform, io::stdout().lock())?;
        }
        Command::CameraFrame {
            image,
            machine,
            camera,
        } => {
            CameraImageTransform::load(machine, &camera)?
                .transform_file(image, io::stdout().lock())?;
        }
        Command::TapeVision {
            input,
            mm_per_pixel_x,
            mm_per_pixel_y,
            diameter_mm,
            pitch_mm,
            center_x,
            center_y,
            lateral_distance_mm,
            lateral_tolerance_mm,
            tape_start,
        } => {
            let mm_per_pixel = match input.calibration()? {
                Some(calibration) => {
                    calibration.scale_mm_per_px(input.object_z_mm, input.camera_z_mm)?
                }
                None => [
                    mm_per_pixel_x.context("missing X scale")?,
                    mm_per_pixel_y.context("missing Y scale")?,
                ],
            };
            let options = TapeSearch {
                mm_per_pixel,
                diameter_mm,
                pitch_mm,
                expected_px: center_x.zip(center_y).map(|(x, y)| [x, y]),
                lateral_distance_mm,
                lateral_tolerance_mm,
                allow_center_on_row: tape_start,
            };
            let row = if let Some(image) = &input.image {
                detect_file(image, options)?
            } else {
                let (device, transform) = input.live_transform()?;
                let frame = openpnp::capture::capture_rgb(device, &transform)?;
                detect_row(&frame, options)?
            };
            serde_json::to_writer_pretty(io::stdout().lock(), &row)?;
            println!();
        }
        #[cfg(feature = "controller")]
        Command::ControllerPosition {
            machine,
            driver,
            serial_port,
            wait_for_idle,
            nozzle,
        } => {
            let kinematics = nozzle
                .as_ref()
                .map(|_| Kinematics::load(&machine))
                .transpose()?;
            let query = openpnp::controller::ControllerQuery::load(machine, &driver)?;
            let mut connection = query.connect(serial_port.as_deref())?;
            if wait_for_idle {
                connection.wait_for_motion_completion()?;
            }
            let position = connection.read_position()?;
            if let Some((nozzle, kinematics)) = nozzle.as_deref().zip(kinematics) {
                let (_, pose) = kinematics.checked_nozzle_position(nozzle, &driver, &position)?;
                #[derive(serde::Serialize)]
                struct NozzleReport {
                    #[serde(flatten)]
                    position: openpnp::controller::PositionReport,
                    nozzle_pose: Pose,
                }
                serde_json::to_writer_pretty(
                    io::stdout().lock(),
                    &NozzleReport {
                        position,
                        nozzle_pose: pose,
                    },
                )?;
            } else {
                serde_json::to_writer_pretty(io::stdout().lock(), &position)?;
            }
            println!();
        }
        #[cfg(feature = "controller")]
        Command::ControllerActuator {
            machine,
            actuator,
            serial_port,
        } => {
            use openpnp::controller::{ActuatorQuery, ControllerQuery};
            let actuator = ActuatorQuery::load(&machine, &actuator)?;
            let query = ControllerQuery::load(&machine, actuator.driver_id())?;
            let mut connection = query.connect(serial_port.as_deref())?;
            let reading = connection.read_actuator(&actuator)?;
            serde_json::to_writer_pretty(io::stdout().lock(), &reading)?;
            println!();
        }
        #[cfg(feature = "controller")]
        Command::ControllerJogXy {
            machine,
            driver,
            serial_port,
            x_mm,
            y_mm,
            gcode_feed_mm_per_min,
            home,
            confirm_prepared,
        } => {
            use openpnp::runtime::{SafeXyOptions, jog_xy_at_safe_z};
            ensure!(
                confirm_prepared,
                "controller setup motion requires --confirm-prepared"
            );
            let report = jog_xy_at_safe_z(SafeXyOptions {
                machine: &machine,
                driver_id: &driver,
                serial_port: serial_port.as_deref(),
                x_mm,
                y_mm,
                feed_mm_per_min: gcode_feed_mm_per_min,
                home,
            })?;
            serde_json::to_writer_pretty(io::stdout().lock(), &report)?;
            println!();
        }
        #[cfg(feature = "controller")]
        Command::ControllerRebaseRotation {
            machine,
            driver,
            serial_port,
            confirm_prepared,
        } => {
            ensure!(
                confirm_prepared,
                "rotary coordinate setup requires --confirm-prepared"
            );
            let report = openpnp::runtime::rebase_rotation_at_safe_z(
                &machine,
                &driver,
                serial_port.as_deref(),
            )?;
            serde_json::to_writer_pretty(io::stdout().lock(), &report)?;
            println!();
        }
        #[cfg(feature = "controller")]
        Command::ControllerMeasureFiducial {
            job,
            machine,
            driver,
            serial_port,
            camera,
            device,
            holder,
            fiducial,
            diameter_mm,
            search_radius_mm,
            feed_mm_per_min,
            confirm_prepared,
        } => {
            ensure!(
                confirm_prepared,
                "confirm the homed, unloaded machine and clear work area with --confirm-prepared"
            );
            let plan = load_job(job)?;
            ensure!(
                fiducial.is_none() || holder.len() == 1,
                "--fiducial requires a single --holder"
            );
            let mark = plan
                .fiducials
                .iter()
                .find(|mark| {
                    holder.contains(&mark.holder_id)
                        && fiducial.as_ref().is_none_or(|id| mark.fiducial_id == *id)
                })
                .context("unknown or inactive job fiducial")?;
            let options = openpnp::runtime::FiducialSetupOptions {
                machine: &machine,
                driver_id: &driver,
                serial_port: serial_port.as_deref(),
                camera_id: &camera,
                device: &device,
                mark,
                diameter_mm,
                search_radius_mm,
                feed_mm_per_min,
            };
            let measurements = if fiducial.is_some() {
                vec![openpnp::runtime::measure_fiducial_at_safe_z(options)?]
            } else {
                openpnp::runtime::measure_fiducials_at_safe_z(options, &plan, &holder)?
            };
            write_fiducial_rows(measurements)?;
        }
        #[cfg(feature = "controller")]
        Command::ControllerVisualHome {
            machine,
            driver,
            serial_port,
            device,
            vision_port,
            vision_timeout_seconds,
            max_correction_mm,
            approach_feed_mm_per_min,
            home,
            confirm_prepared,
        } => {
            ensure!(
                confirm_prepared,
                "confirm the machine is unloaded with a clear work area and homed unless --home is set using --confirm-prepared"
            );
            let vision =
                VisionClient::new(vision_port, Duration::from_secs(vision_timeout_seconds))?;
            let report =
                openpnp::runtime::visual_home_at_safe_z(openpnp::runtime::VisualHomeOptions {
                    machine: &machine,
                    driver_id: &driver,
                    serial_port: serial_port.as_deref(),
                    device: &device,
                    vision: &vision,
                    max_correction_mm,
                    approach_feed_mm_per_min,
                    home,
                })?;
            serde_json::to_writer_pretty(io::stdout().lock(), &report)?;
            println!();
        }
        #[cfg(feature = "controller")]
        Command::ConfigureController {
            machine,
            driver,
            output,
            connection,
        } => {
            use openpnp::controller::{ControllerEndpoint, write_controller_configuration};
            let endpoint = match &connection {
                ControllerConnection::Serial { port, baud } => {
                    ControllerEndpoint::Serial { port, baud: *baud }
                }
                ControllerConnection::Tcp { host, port } => {
                    ControllerEndpoint::Tcp { host, port: *port }
                }
            };
            write_controller_configuration(&machine, &output, &driver, endpoint)?;
            println!("{}", output.display());
        }
        Command::Fiducials { job } => {
            let plan = load_job(job)?;
            let mut writer = csv::WriterBuilder::new()
                .has_headers(false)
                .from_writer(io::stdout().lock());
            writer.write_record(["holder_id", "fiducial_id", "x_mm", "y_mm"])?;
            for fiducial in plan.fiducials {
                writer.serialize((
                    fiducial.holder_id,
                    fiducial.fiducial_id,
                    fiducial.pose.x_mm,
                    fiducial.pose.y_mm,
                ))?;
            }
            writer.flush()?;
        }
        Command::CreateJob {
            source,
            output,
            panel,
            bottom,
            x_mm,
            y_mm,
            z_mm,
            rotation_deg,
            check_fiducials,
        } => {
            let (id, kind) = if panel {
                ("Pnl1", MountKind::Panel)
            } else {
                ("Brd1", MountKind::Board)
            };
            create_job(
                output,
                &[JobMount {
                    id: id.into(),
                    source,
                    kind,
                    side: if bottom { Side::Bottom } else { Side::Top },
                    nominal_pose: Pose {
                        x_mm,
                        y_mm,
                        z_mm,
                        rotation_deg,
                    },
                    enabled: true,
                    check_fiducials,
                }],
            )?;
        }
        Command::SetPlacement {
            job,
            output,
            board,
            placement,
            enabled,
            placed,
        } => {
            write_edited_job(
                job,
                output,
                &[PlacementStateChange {
                    board_id: board,
                    placement_id: placement,
                    enabled,
                    placed,
                }],
            )?;
        }
        Command::Plan {
            job,
            format,
            all,
            measurements,
        } => {
            let plan = load_job_with_measurements(job, measurements)?;
            let rows = plan
                .placements
                .iter()
                .filter(|target| all || (target.enabled && !target.already_placed));
            match format {
                Format::Csv => {
                    let mut writer = csv::WriterBuilder::new()
                        .has_headers(false)
                        .from_writer(io::stdout().lock());
                    writer.write_record([
                        "board_id",
                        "placement_id",
                        "part_id",
                        "side",
                        "enabled",
                        "already_placed",
                        "rank",
                        "x_mm",
                        "y_mm",
                        "z_mm",
                        "rotation_deg",
                    ])?;
                    for target in rows {
                        // CSV's serializer supports flat fields, so serialize the pose explicitly.
                        writer.serialize((
                            &target.board_id,
                            &target.placement_id,
                            &target.part_id,
                            target.side,
                            target.enabled,
                            target.already_placed,
                            target.rank,
                            target.pose.x_mm,
                            target.pose.y_mm,
                            target.pose.z_mm,
                            target.pose.rotation_deg,
                        ))?;
                    }
                    writer.flush()?;
                }
                Format::Json => {
                    let rows: Vec<_> = rows.collect();
                    serde_json::to_writer_pretty(io::stdout().lock(), &rows)?;
                    println!();
                }
            }
        }
    }
    Ok(())
}
