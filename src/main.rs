use std::io;
use std::path::PathBuf;

use anyhow::Result;
use clap::{Parser, Subcommand, ValueEnum};
use openpnp::job::load_job;
use openpnp::machine::MachineConfiguration;
use openpnp::simulation::simulate;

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
    /// Export nominal placement coordinates for an existing OpenPnP job.
    Plan {
        job: PathBuf,
        #[arg(long, value_enum, default_value_t = Format::Csv)]
        format: Format,
        /// Include disabled and already placed components on the active side.
        #[arg(long)]
        all: bool,
    },
}

#[derive(Clone, Copy, ValueEnum)]
enum Format {
    Csv,
    Json,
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
        Command::Plan { job, format, all } => {
            let plan = load_job(job)?;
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
