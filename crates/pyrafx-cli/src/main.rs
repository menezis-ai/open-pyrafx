//! `pyrafx` — headless tooling for the PyraFX Show Format.
//!
//! Exit codes: `0` success, `1` validation/plan findings found, `2` I/O,
//! parse or computation failure.

use std::path::PathBuf;
use std::process::ExitCode;

use clap::{Parser, Subcommand, ValueEnum};
use pyrafx_model::PyraFile;
use pyrafx_safety::{PlanDisposition, SafetyPlanError, generate_safety_plan};
use pyrafx_validation::{Severity, ValidationReport, validate};

const EXIT_OK: u8 = 0;
const EXIT_VALIDATION_ERRORS: u8 = 1;
const EXIT_IO_OR_PARSE: u8 = 2;

/// Headless tooling for the PyraFX Show Format (.pyra).
#[derive(Parser)]
#[command(name = "pyrafx", version, about, long_about = None)]
struct Cli {
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    /// Validates a .pyra file (schema, references, channels, safety zones).
    Validate {
        /// Path to the .pyra file.
        file: PathBuf,
        /// Emit the report as JSON.
        #[arg(long)]
        json: bool,
    },
    /// Prints a summary of a .pyra file.
    Inspect {
        /// Path to the .pyra file.
        file: PathBuf,
        /// Emit the summary as JSON.
        #[arg(long)]
        json: bool,
    },
    /// Rewrites a .pyra file in canonical form (sorted keys, NFC, 2-space
    /// indent). Prints to stdout unless --output is given.
    Canonicalize {
        /// Path to the .pyra file.
        file: PathBuf,
        /// Write the canonical form to this file instead of stdout.
        #[arg(long)]
        output: Option<PathBuf>,
    },
    /// Prints the JSON Schema of the format (canonical form).
    Schema {
        /// Also print an OpenPyroDB dataset schema instead of the .pyra
        /// schema: "evidence" or "identity".
        #[arg(long)]
        openpyrodb: Option<String>,
    },
    /// Canonical, identity-based diff between two .pyra shows.
    /// Exit codes: 0 identical, 1 differences found, 2 I/O or parse failure.
    Diff {
        /// Path to the first .pyra file (A side).
        file_a: PathBuf,
        /// Path to the second .pyra file (B side).
        file_b: PathBuf,
        /// Emit the diff as JSON.
        #[arg(long)]
        json: bool,
    },
    /// Exports a .pyra show to a firing dialect (available: generic-csv).
    /// Prints to stdout unless --output is given.
    Export {
        /// Dialect name, e.g. "generic-csv".
        format: String,
        /// Path to the .pyra file.
        file: PathBuf,
        /// Write the export to this file instead of stdout.
        #[arg(long)]
        output: Option<PathBuf>,
    },
    /// Builds a deterministic show-wide safety plan for qualified review.
    /// This is decision support, never a regulatory approval.
    SafetyPlan {
        /// Path to the .pyra file.
        file: PathBuf,
        /// Evidence-backed still-air terminal velocity used by quadratic drag.
        #[arg(long)]
        terminal_velocity_mm_s: i64,
        /// Explicit horizontal buffer added around every impact envelope.
        #[arg(long)]
        margin_mm: i64,
        /// Flat ground-plane altitude in the document's site frame.
        #[arg(long, default_value_t = 0, allow_hyphen_values = true)]
        ground_altitude_mm: i64,
        /// Constant eastward wind component; negative means westward.
        #[arg(long, default_value_t = 0, allow_hyphen_values = true)]
        wind_east_mm_s: i64,
        /// Constant northward wind component; negative means southward.
        #[arg(long, default_value_t = 0, allow_hyphen_values = true)]
        wind_north_mm_s: i64,
        /// Report representation.
        #[arg(long, value_enum, default_value_t = SafetyPlanFormat::Markdown)]
        format: SafetyPlanFormat,
        /// Write the plan to this file instead of stdout.
        #[arg(long)]
        output: Option<PathBuf>,
    },
}

#[derive(Debug, Clone, Copy, ValueEnum)]
enum SafetyPlanFormat {
    Markdown,
    Json,
}

fn main() -> ExitCode {
    let cli = Cli::parse();
    match cli.command {
        Command::Validate { file, json } => cmd_validate(&file, json),
        Command::Inspect { file, json } => cmd_inspect(&file, json),
        Command::Canonicalize { file, output } => cmd_canonicalize(&file, output),
        Command::Schema { openpyrodb } => cmd_schema(openpyrodb.as_deref()),
        Command::Diff {
            file_a,
            file_b,
            json,
        } => cmd_diff(&file_a, &file_b, json),
        Command::Export {
            format,
            file,
            output,
        } => cmd_export(&format, &file, output),
        Command::SafetyPlan {
            file,
            terminal_velocity_mm_s,
            margin_mm,
            ground_altitude_mm,
            wind_east_mm_s,
            wind_north_mm_s,
            format,
            output,
        } => cmd_safety_plan(
            &file,
            terminal_velocity_mm_s,
            margin_mm,
            ground_altitude_mm,
            wind_east_mm_s,
            wind_north_mm_s,
            format,
            output,
        ),
    }
}

/// Loads and parses a `.pyra` file, reporting errors to stderr.
fn load(file: &PathBuf) -> Result<PyraFile, ExitCode> {
    let content = std::fs::read_to_string(file).map_err(|e| {
        eprintln!("error: cannot read {}: {e}", file.display());
        ExitCode::from(EXIT_IO_OR_PARSE)
    })?;
    PyraFile::parse(&content).map_err(|e| {
        eprintln!("error: {}: {e}", file.display());
        ExitCode::from(EXIT_IO_OR_PARSE)
    })
}

fn cmd_validate(file: &PathBuf, json: bool) -> ExitCode {
    let doc = match load(file) {
        Ok(doc) => doc,
        Err(code) => return code,
    };
    let report = validate(&doc);
    if json {
        match serde_json::to_string_pretty(&report) {
            Ok(out) => println!("{out}"),
            Err(e) => {
                eprintln!("error: cannot serialize report: {e}");
                return ExitCode::from(EXIT_IO_OR_PARSE);
            }
        }
    } else {
        print_human_report(&report);
    }
    if report.is_valid() {
        ExitCode::from(EXIT_OK)
    } else {
        ExitCode::from(EXIT_VALIDATION_ERRORS)
    }
}

fn print_human_report(report: &ValidationReport) {
    for d in &report.diagnostics {
        let severity = match d.severity {
            Severity::Error => "error",
            Severity::Warning => "warning",
        };
        println!("{severity} {} {}: {}", d.code, d.path, d.message);
    }
    println!(
        "{} error(s), {} warning(s)",
        report.error_count(),
        report.warning_count()
    );
}

fn cmd_inspect(file: &PathBuf, json: bool) -> ExitCode {
    let doc = match load(file) {
        Ok(doc) => doc,
        Err(code) => return code,
    };
    let summary = build_summary(&doc);
    if json {
        match serde_json::to_string_pretty(&summary) {
            Ok(out) => println!("{out}"),
            Err(e) => {
                eprintln!("error: cannot serialize summary: {e}");
                return ExitCode::from(EXIT_IO_OR_PARSE);
            }
        }
    } else {
        println!("Show:      {}", summary.name);
        println!("Version:   {}", summary.format_version);
        println!(
            "Duration:  {} s ({} µs)",
            summary.duration_us / 1_000_000,
            summary.duration_us
        );
        println!("Tracks:    {}", summary.tracks);
        println!("Cues:      {}", summary.cues);
        println!("Effects:   {}", summary.effects);
        println!("Products:  {}", summary.products);
        println!("Positions: {}", summary.positions);
        println!("Devices:   {}", summary.devices);
        println!("Channels:  {} assigned", summary.channel_assignments);
        println!("Safety:    {} zone(s)", summary.safety_zones);
        println!("Assets:    {}", summary.assets);
    }
    ExitCode::from(EXIT_OK)
}

#[derive(serde::Serialize)]
struct Summary {
    name: String,
    format_version: String,
    duration_us: u64,
    tracks: usize,
    cues: usize,
    effects: usize,
    products: usize,
    positions: usize,
    devices: usize,
    channel_assignments: usize,
    safety_zones: usize,
    assets: usize,
}

fn build_summary(doc: &PyraFile) -> Summary {
    Summary {
        name: doc.show.name.clone(),
        format_version: doc.format_version.clone(),
        duration_us: doc.show.duration.get(),
        tracks: doc.tracks.len(),
        cues: doc.cues.len(),
        effects: doc.effects.len(),
        products: doc.products.len(),
        positions: doc.positions.len(),
        devices: doc.devices.len(),
        channel_assignments: doc.channel_assignments.len(),
        safety_zones: doc.safety_zones.len(),
        assets: doc.assets.len(),
    }
}

fn cmd_canonicalize(file: &PathBuf, output: Option<PathBuf>) -> ExitCode {
    let doc = match load(file) {
        Ok(doc) => doc,
        Err(code) => return code,
    };
    let canonical = match doc.to_canonical_string() {
        Ok(c) => c,
        Err(e) => {
            eprintln!("error: cannot serialize {}: {e}", file.display());
            return ExitCode::from(EXIT_IO_OR_PARSE);
        }
    };
    match output {
        Some(path) => {
            if let Err(e) = std::fs::write(&path, &canonical) {
                eprintln!("error: cannot write {}: {e}", path.display());
                return ExitCode::from(EXIT_IO_OR_PARSE);
            }
        }
        None => print!("{canonical}"),
    }
    ExitCode::from(EXIT_OK)
}

fn cmd_schema(openpyrodb: Option<&str>) -> ExitCode {
    let generated = match openpyrodb {
        None => pyrafx_model::json_schema_string(),
        Some("evidence") => pyrafx_evidence::evidence_schema_string(),
        Some("identity") => pyrafx_identity::identity_schema_string(),
        Some(other) => {
            eprintln!("error: unknown OpenPyroDB schema '{other}' (available: evidence, identity)");
            return ExitCode::from(EXIT_IO_OR_PARSE);
        }
    };
    match generated {
        Ok(schema) => {
            print!("{schema}");
            ExitCode::from(EXIT_OK)
        }
        Err(e) => {
            eprintln!("error: cannot generate schema: {e}");
            ExitCode::from(EXIT_IO_OR_PARSE)
        }
    }
}

const EXIT_DIFFERENCES: u8 = 1;

fn cmd_diff(file_a: &PathBuf, file_b: &PathBuf, json: bool) -> ExitCode {
    let doc_a = match load(file_a) {
        Ok(doc) => doc,
        Err(code) => return code,
    };
    let doc_b = match load(file_b) {
        Ok(doc) => doc,
        Err(code) => return code,
    };
    let diff = pyrafx_diff::diff_documents(&doc_a, &doc_b);
    if json {
        match serde_json::to_string_pretty(&diff) {
            Ok(out) => println!("{out}"),
            Err(e) => {
                eprintln!("error: cannot serialize diff: {e}");
                return ExitCode::from(EXIT_IO_OR_PARSE);
            }
        }
    } else {
        print!("{}", pyrafx_diff::render_human(&diff));
    }
    if diff.is_identical() {
        ExitCode::from(EXIT_OK)
    } else {
        ExitCode::from(EXIT_DIFFERENCES)
    }
}

fn cmd_export(format: &str, file: &PathBuf, output: Option<PathBuf>) -> ExitCode {
    let Some(exporter) = pyrafx_export::exporter_by_name(format) else {
        eprintln!(
            "error: unknown export format '{format}' (available: {})",
            pyrafx_export::available_dialects().join(", ")
        );
        return ExitCode::from(EXIT_IO_OR_PARSE);
    };
    let doc = match load(file) {
        Ok(doc) => doc,
        Err(code) => return code,
    };
    let rendered = match exporter.export(&doc) {
        Ok(rendered) => rendered,
        Err(e) => {
            eprintln!("error: cannot export {}: {e}", file.display());
            return ExitCode::from(EXIT_IO_OR_PARSE);
        }
    };
    match output {
        Some(path) => {
            if let Err(e) = std::fs::write(&path, &rendered) {
                eprintln!("error: cannot write {}: {e}", path.display());
                return ExitCode::from(EXIT_IO_OR_PARSE);
            }
        }
        None => print!("{rendered}"),
    }
    ExitCode::from(EXIT_OK)
}

#[allow(clippy::too_many_arguments)]
fn cmd_safety_plan(
    file: &PathBuf,
    terminal_velocity_mm_s: i64,
    margin_mm: i64,
    ground_altitude_mm: i64,
    wind_east_mm_s: i64,
    wind_north_mm_s: i64,
    format: SafetyPlanFormat,
    output: Option<PathBuf>,
) -> ExitCode {
    let doc = match load(file) {
        Ok(doc) => doc,
        Err(code) => return code,
    };
    let wind = match pyrafx_physics::WindProfile::new(vec![pyrafx_physics::WindLayer {
        altitude: pyrafx_model::Millimeters::new(ground_altitude_mm),
        velocity: pyrafx_physics::WindVelocity {
            east: pyrafx_model::MmPerSec::new(wind_east_mm_s),
            north: pyrafx_model::MmPerSec::new(wind_north_mm_s),
        },
    }]) {
        Ok(wind) => wind,
        Err(error) => {
            eprintln!("error: cannot build wind profile: {error}");
            return ExitCode::from(EXIT_IO_OR_PARSE);
        }
    };
    let drag = pyrafx_physics::DragModel::Quadratic {
        terminal_velocity: pyrafx_model::MmPerSec::new(terminal_velocity_mm_s),
    };
    let config = pyrafx_physics::FalloutConfig::new(
        pyrafx_model::Millimeters::new(ground_altitude_mm),
        pyrafx_model::Millimeters::new(margin_mm),
    );
    let plan = match generate_safety_plan(&doc, &wind, drag, config) {
        Ok(plan) => plan,
        Err(error) => {
            eprintln!(
                "error: cannot generate safety plan for {}: {error}",
                file.display()
            );
            return if matches!(error, SafetyPlanError::InvalidDocument { .. }) {
                ExitCode::from(EXIT_VALIDATION_ERRORS)
            } else {
                ExitCode::from(EXIT_IO_OR_PARSE)
            };
        }
    };
    let rendered = match format {
        SafetyPlanFormat::Markdown => plan.render_markdown(),
        SafetyPlanFormat::Json => match plan.to_json_string() {
            Ok(json) => json,
            Err(error) => {
                eprintln!("error: cannot serialize safety plan: {error}");
                return ExitCode::from(EXIT_IO_OR_PARSE);
            }
        },
    };
    match output {
        Some(path) => {
            if let Err(error) = std::fs::write(&path, rendered) {
                eprintln!("error: cannot write {}: {error}", path.display());
                return ExitCode::from(EXIT_IO_OR_PARSE);
            }
        }
        None => print!("{rendered}"),
    }
    if plan.disposition == PlanDisposition::Blocked {
        ExitCode::from(EXIT_VALIDATION_ERRORS)
    } else {
        ExitCode::from(EXIT_OK)
    }
}
