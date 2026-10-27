//! `forge` — command line tools for Bevy Forge scenes.
//!
//! The binary validates and exports `.forge.ron` scenes and scaffolds new Bevy
//! 0.20 projects. Every subcommand prints human readable output by default and
//! supports machine-readable output where the contract asks for it (`--json`).
//!
//! Exit codes:
//!
//! * `0` — success (and `validate` found no errors)
//! * `1` — validation errors or a code generation failure
//! * `2` — usage, I/O, parse errors, or a directory that is not a Bevy project

mod commands;
mod scaffold;

use std::path::PathBuf;
use std::process::ExitCode;

use bevy_forge_core::{ExportFormat, ProjectTemplate};
use clap::{Parser, Subcommand, ValueEnum};

#[derive(Debug, Parser)]
#[command(
    name = "forge",
    version,
    about = "Validate, export and scaffold Bevy Forge scenes for Bevy 0.20 BSN",
    propagate_version = true
)]
struct Cli {
    #[command(subcommand)]
    command: Commands,
}

#[derive(Debug, Subcommand)]
pub(crate) enum Commands {
    /// Create a new Bevy 0.20 project with a starter scene.
    New {
        /// Target directory (must not exist or be empty).
        dir: PathBuf,
        /// Cargo package name; defaults to a sanitised directory name.
        #[arg(long, value_name = "NAME")]
        name: Option<String>,
        /// Starter scene template.
        #[arg(long, value_enum, value_name = "TEMPLATE", default_value_t = TemplateArg::TwoD)]
        template: TemplateArg,
    },
    /// Validate a .forge.ron scene and its asset references.
    Validate {
        /// Scene file to validate.
        scene: PathBuf,
        /// Project root; discovered by walking up from the scene when omitted.
        #[arg(long, value_name = "DIR")]
        project: Option<PathBuf>,
        /// Machine-readable output.
        #[arg(long)]
        json: bool,
    },
    /// Export a scene as Bevy 0.20 BSN or imperative Rust code.
    Export {
        /// Scene file to export.
        scene: PathBuf,
        /// Generated code style.
        #[arg(long, value_enum, value_name = "FORMAT", default_value_t = FormatArg::Bsn)]
        format: FormatArg,
        /// Output file; code is printed to stdout when omitted.
        #[arg(short, long, value_name = "FILE")]
        output: Option<PathBuf>,
        /// Name of the generated Rust function.
        #[arg(long, value_name = "NAME", default_value = "scene")]
        function: String,
    },
    /// Print scene information and validation status.
    Info {
        /// Scene file to inspect.
        scene: PathBuf,
        /// Machine-readable output.
        #[arg(long)]
        json: bool,
    },
    /// List the scenes of a Bevy project, one absolute path per line.
    Scenes {
        /// Bevy project root.
        project: PathBuf,
    },
}

#[derive(Clone, Copy, Debug, ValueEnum)]
pub(crate) enum TemplateArg {
    Empty,
    #[value(name = "2d")]
    TwoD,
    #[value(name = "3d")]
    ThreeD,
}

impl From<TemplateArg> for ProjectTemplate {
    fn from(value: TemplateArg) -> Self {
        match value {
            TemplateArg::Empty => Self::Empty,
            TemplateArg::TwoD => Self::TwoD,
            TemplateArg::ThreeD => Self::ThreeD,
        }
    }
}

#[derive(Clone, Copy, Debug, ValueEnum)]
pub(crate) enum FormatArg {
    Bsn,
    Rust,
}

impl From<FormatArg> for ExportFormat {
    fn from(value: FormatArg) -> Self {
        match value {
            FormatArg::Bsn => Self::Bsn,
            FormatArg::Rust => Self::Rust,
        }
    }
}

fn main() -> ExitCode {
    // Clap handles `--help` (exit 0) and usage errors (exit 2) itself.
    let cli = Cli::parse();
    match commands::run(cli.command) {
        Ok(code) => ExitCode::from(code),
        Err(error) => {
            eprintln!("forge: {error}");
            ExitCode::from(2)
        }
    }
}
