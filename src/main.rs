use std::fs::File;
use std::io::{self, BufReader};
use std::path::PathBuf;
use std::time::Duration;

use anyhow::{Context, Result, ensure};
use clap::{Parser, Subcommand, ValueEnum};
use openpnp::alignment::{Alignment, read_measurements};
use openpnp::gcode::GcodeConfiguration;
use openpnp::geometry::Pose;
use openpnp::import::{self, BottomX, PartIds};
use openpnp::job::load_job;
use openpnp::machine::MachineConfiguration;
use openpnp::motion::Kinematics;
use openpnp::simulation::simulate;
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
    /// Simulate feeder and nozzle selection with an existing machine configuration.
    Simulate {
        job: PathBuf,
        /// Directory containing machine.xml, parts.xml and packages.xml.
        #[arg(long)]
        config: PathBuf,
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
        /// Use the component value as the part ID.
        #[arg(long)]
        value_only: bool,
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
    },
    /// Export nominal fiducial coordinates as a measurement CSV template.
    Fiducials { job: PathBuf },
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

#[derive(Clone, Copy, ValueEnum)]
enum Format {
    Csv,
    Json,
}

#[derive(Clone, Copy, PartialEq, ValueEnum)]
enum ImportFormat {
    KicadPos,
    KicadCsv,
    AltiumCsv,
}

#[derive(Subcommand)]
enum VisionCommand {
    /// Read service and model status.
    Health,
    /// Send a PNG camera frame to a task head.
    Infer {
        image: PathBuf,
        #[arg(long, value_enum)]
        task: InferenceTask,
    },
}

#[derive(Clone, Copy, ValueEnum)]
enum InferenceTask {
    BottomVision,
    Homing,
}

fn main() -> Result<()> {
    match Cli::parse().command {
        Command::Inspect { job } => {
            let plan = load_job(job)?;
            println!("Boards: {}", plan.board_count);
            println!("Panels: {}", plan.panel_count);
            println!("Pending placements: {}", plan.pending().count());
            println!("Active fiducials: {}", plan.fiducials.len());
        }
        Command::Simulate { job, config } => {
            let job = load_job(job)?;
            let config = MachineConfiguration::load(config)?;
            let result = simulate(&job, &config)?;
            serde_json::to_writer_pretty(io::stdout().lock(), &result)?;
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
            value_only,
        } => {
            ensure!(
                !inches || format == ImportFormat::KicadCsv,
                "--inches applies to KiCad CSV"
            );
            ensure!(
                !unmirrored_bottom_x || format != ImportFormat::AltiumCsv,
                "--unmirrored-bottom-x applies to KiCad imports"
            );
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
        Command::Vision {
            port,
            timeout_seconds,
            command,
        } => {
            let client = VisionClient::new(port, Duration::from_secs(timeout_seconds))?;
            let stdout = io::stdout().lock();
            match command {
                VisionCommand::Health => serde_json::to_writer_pretty(stdout, &client.health()?)?,
                VisionCommand::Infer { image, task } => {
                    let stream = File::open(&image)
                        .with_context(|| format!("opening {}", image.display()))?;
                    let task = match task {
                        InferenceTask::BottomVision => VisionTask::BottomVision,
                        InferenceTask::Homing => VisionTask::Homing,
                    };
                    let result = client.infer(task, stream, &VisionHints::default())?;
                    serde_json::to_writer_pretty(stdout, &result)?;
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
                let config = GcodeConfiguration::load(machine)?;
                let commands = config.preview_absolute_move(&nozzle, &coordinates, rate)?;
                serde_json::to_writer_pretty(writer, &commands)?;
            } else {
                serde_json::to_writer_pretty(writer, &coordinates)?;
            }
            println!();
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
        Command::Plan {
            job,
            format,
            all,
            measurements,
        } => {
            let mut plan = load_job(job)?;
            if let Some(path) = measurements {
                let reader =
                    File::open(&path).with_context(|| format!("opening {}", path.display()))?;
                let alignment = Alignment::fit(&plan, &read_measurements(reader)?)?;
                plan = alignment.apply(plan)?;
                for (id, rms) in alignment.residuals() {
                    eprintln!("{id}: fiducial fit RMS {rms:.4} mm");
                }
            }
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
