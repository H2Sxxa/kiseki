//! Offline `.dmk` compiler, validator, and `.kir` bytecode inspector for `kiseki`.

use std::fmt::Write as _;
use std::fs;
use std::path::{Path, PathBuf};

use kiseki_dsl::{
    CompileBudget, DslError, FsModuleResolver, compile_file_to_program, lint_module,
    parse_dmk_with_resolver,
};
use kiseki_ir::{CURRENT_SCHEMA_VERSION, IrError, KirProgram, TrajectoryPrimitive};
use thiserror::Error;

/// Errors returned by `kiseki-cli` offline commands.
#[derive(Debug, Error)]
pub enum CliError {
    /// Invalid CLI arguments or unknown subcommand.
    #[error("usage error: {0}")]
    Usage(String),

    /// Filesystem read/write failure.
    #[error("I/O error on '{path}': {source}")]
    Io {
        /// Path involved in the failed operation.
        path: String,
        /// Underlying I/O error.
        #[source]
        source: std::io::Error,
    },

    /// `.dmk` compilation failed (carries optional actionable authoring hint).
    #[error("{message}")]
    Compile {
        /// Formatted error message including any actionable hint.
        message: String,
    },

    /// `.kir` header or bytecode validation failed.
    #[error("IR bytecode error: {0}")]
    Ir(#[from] IrError),

    /// MCP stdio server failed.
    #[error("MCP server error: {0}")]
    Mcp(#[from] kiseki_mcp::McpError),
}

impl From<DslError> for CliError {
    fn from(err: DslError) -> Self {
        let message = match err.hint() {
            Some(hint) => format!("{err}\n{hint}"),
            None => err.to_string(),
        };
        Self::Compile { message }
    }
}

/// Compiles `input_dmk` to versioned `.kir` bytecode at `output_kir` and returns a summary line.
pub fn compile_file(input_dmk: &Path, output_kir: &Path) -> Result<String, CliError> {
    if !input_dmk.exists() {
        let _ = fs::read_to_string(input_dmk).map_err(|source| CliError::Io {
            path: input_dmk.display().to_string(),
            source,
        })?;
    }
    let program =
        compile_file_to_program(input_dmk, CompileBudget::default(), &std::collections::HashMap::new())?;
    let bytes = program.encode()?;

    if let Some(parent) = output_kir.parent()
        && !parent.as_os_str().is_empty()
    {
        fs::create_dir_all(parent).map_err(|source| CliError::Io {
            path: parent.display().to_string(),
            source,
        })?;
    }
    fs::write(output_kir, &bytes).map_err(|source| CliError::Io {
        path: output_kir.display().to_string(),
        source,
    })?;

    let total_spawns = program.total_instance_count()?;
    Ok(format!(
        "compiled '{}' -> '{}' (schema {}, {} templates, {} emit_ops, {} spawns, {} bytes)",
        input_dmk.display(),
        output_kir.display(),
        program.schema,
        program.templates.len(),
        program.emit_ops.len(),
        total_spawns,
        bytes.len()
    ))
}

/// Validates `input_dmk` syntax, Lipschitz bounds, and resource budgets without emitting files.
pub fn check_file(input_dmk: &Path) -> Result<String, CliError> {
    let source = fs::read_to_string(input_dmk).map_err(|source| CliError::Io {
        path: input_dmk.display().to_string(),
        source,
    })?;
    let path_str = input_dmk.to_string_lossy().replace('\\', "/");
    let empty = std::collections::HashMap::new();
    let module = parse_dmk_with_resolver(&source, &path_str, &empty, &FsModuleResolver)?;
    let program = kiseki_dsl::lower_module(&module)?;
    let max_l = program
        .templates
        .iter()
        .map(|t| t.sdf.lipschitz_bound().value())
        .fold(0.0_f64, f64::max);

    let total_spawns = program.total_instance_count()?;
    let warnings = lint_module(&module);
    let mut out = format!(
        "ok '{}' (schema {}, {} templates, {} emit_ops, {} spawns, max L <= {:.4}, {} bindings, {} required tags)",
        input_dmk.display(),
        program.schema,
        program.templates.len(),
        program.emit_ops.len(),
        total_spawns,
        max_l,
        program.manifest.bindings.len(),
        program.manifest.required_tags.len()
    );
    for w in warnings {
        let _ = write!(out, "\nwarning (line {}): {}", w.line, w.message);
    }
    Ok(out)
}

/// Validates and inspects a compiled `.kir` bytecode file, returning a human-readable report.
pub fn inspect_file(input_kir: &Path) -> Result<String, CliError> {
    let bytes = fs::read(input_kir).map_err(|source| CliError::Io {
        path: input_kir.display().to_string(),
        source,
    })?;
    let header = KirProgram::decode_header(&bytes)?;
    let program = KirProgram::decode(&bytes, CURRENT_SCHEMA_VERSION)?;

    let mut static_n = 0usize;
    let mut linear_n = 0usize;
    let mut accel_n = 0usize;
    let mut arc_n = 0usize;
    let mut hermite_n = 0usize;
    let mut max_l = 0.0_f64;

    for tpl in &program.templates {
        max_l = max_l.max(tpl.sdf.lipschitz_bound().value());
        match tpl.trajectory {
            TrajectoryPrimitive::Static { .. } => static_n += 1,
            TrajectoryPrimitive::Linear { .. } => linear_n += 1,
            TrajectoryPrimitive::ConstantAcceleration { .. } => accel_n += 1,
            TrajectoryPrimitive::CircularArc { .. } => arc_n += 1,
            TrajectoryPrimitive::CubicHermite { .. } => hermite_n += 1,
        }
    }

    let mut out = String::new();
    let _ = writeln!(out, "file: {}", input_kir.display());
    let _ = writeln!(out, "schema: {}", header.schema);
    let _ = writeln!(
        out,
        "size: {} bytes (payload: {} bytes)",
        bytes.len(),
        header.bytecode_len
    );
    let _ = writeln!(
        out,
        "templates: {} (static={}, linear={}, accel={}, arc={}, hermite={})",
        program.templates.len(),
        static_n,
        linear_n,
        accel_n,
        arc_n,
        hermite_n
    );
    let total_spawns = program.total_instance_count()?;
    let _ = writeln!(
        out,
        "emit_ops: {} (burst_ops={})",
        program.emit_ops.len(),
        program.burst_ops.len()
    );
    let _ = writeln!(out, "spawns: {total_spawns}");
    let _ = writeln!(out, "max_lipschitz: L <= {max_l:.4}");
    let _ = writeln!(
        out,
        "manifest: {} bindings, {} required tags",
        program.manifest.bindings.len(),
        program.manifest.required_tags.len()
    );
    for b in &program.manifest.bindings {
        let req = if b.required { "required" } else { "optional" };
        match b.default_value {
            Some(v) => {
                let _ = writeln!(out, "  - {req} {:?} {} = {}", b.kind, b.symbol, v);
            }
            None => {
                let _ = writeln!(out, "  - {req} {:?} {}", b.kind, b.symbol);
            }
        }
    }
    for tag in &program.manifest.required_tags {
        let _ = writeln!(out, "  - requires tag({tag})");
    }

    Ok(out)
}

/// Parses and executes a CLI argument vector (excluding argv[0]).
pub fn run_cli(args: &[String]) -> Result<String, CliError> {
    let Some(cmd) = args.first().map(String::as_str) else {
        return Err(CliError::Usage(usage_text().to_string()));
    };

    match cmd {
        "compile" => {
            let input = args
                .get(1)
                .ok_or_else(|| CliError::Usage("compile requires <input.dmk>".to_string()))?;
            let input_path = PathBuf::from(input);
            let output_path = if let Some(flag) = args.get(2) {
                if flag != "-o" {
                    return Err(CliError::Usage(format!(
                        "unexpected argument '{flag}' (expected '-o <output.kir>')"
                    )));
                }
                let out = args
                    .get(3)
                    .ok_or_else(|| CliError::Usage("'-o' requires an output path".to_string()))?;
                PathBuf::from(out)
            } else {
                input_path.with_extension("kir")
            };
            compile_file(&input_path, &output_path)
        }
        "check" => {
            let input = args
                .get(1)
                .ok_or_else(|| CliError::Usage("check requires <input.dmk>".to_string()))?;
            check_file(Path::new(input))
        }
        "inspect" => {
            let input = args
                .get(1)
                .ok_or_else(|| CliError::Usage("inspect requires <input.kir>".to_string()))?;
            inspect_file(Path::new(input))
        }
        "mcp" => {
            kiseki_mcp::run_stdio_server()?;
            Ok(String::new())
        }
        "-h" | "--help" | "help" => Ok(usage_text().to_string()),
        other => Err(CliError::Usage(format!(
            "unknown command '{other}'\n{}",
            usage_text()
        ))),
    }
}

fn usage_text() -> &'static str {
    "Usage:\n  kiseki compile <input.dmk> [-o <output.kir>]\n  kiseki check <input.dmk>\n  kiseki inspect <input.kir>\n  kiseki mcp"
}
