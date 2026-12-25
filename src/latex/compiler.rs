use std::collections::HashSet;
use std::path::Path;

use crate::latex::packages::{
    build_texinputs_env, collect_cached_preamble_for_source, inject_preamble_for_parse,
    package_cache_dir,
};
use crate::latex::parser::{DocBlock, LatexDoc, lint_latex, parse_document};
use crate::models::{DiagnosticItem, DiagnosticSeverity, TexEngine};

#[allow(dead_code)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CompileStatus {
    CompiledLivePreview,
    CompiledExternalPdf,
    Warning,
    Error,
}

#[derive(Debug, Clone)]
pub struct CompileResult {
    #[allow(dead_code)]
    pub status: CompileStatus,
    pub engine_label: String,
    #[allow(dead_code)]
    pub resolved_engine: TexEngine,
    #[allow(dead_code)]
    pub engine_reason: String,
    pub downloaded_packages: Vec<String>,
    pub missing_packages: Vec<String>,
    pub package_audit: Vec<crate::latex::packages::PackageAuditEntry>,
    pub diagnostics: Vec<DiagnosticItem>,
    pub doc: LatexDoc,
    pub existing_images: HashSet<String>,
}

fn collect_existing_images<'a>(
    project_dir: &Path,
    blocks: &'a [DocBlock],
    visited: &mut HashSet<&'a str>,
    out: &mut HashSet<String>,
) {
    for block in blocks {
        match block {
            DocBlock::Image { path } => {
                if visited.insert(path.as_str()) && project_dir.join(path).exists() {
                    out.insert(path.clone());
                }
            }
            DocBlock::Centered(inner)
            | DocBlock::Abstract(inner)
            | DocBlock::Quote(inner)
            | DocBlock::Theorem { blocks: inner, .. }
            | DocBlock::MultiCols { blocks: inner, .. } => {
                collect_existing_images(project_dir, inner, visited, out);
            }
            DocBlock::List { items, .. } => {
                for item in items {
                    collect_existing_images(project_dir, &item.blocks, visited, out);
                }
            }
            DocBlock::MinipageRow(cols) => {
                for col in cols {
                    collect_existing_images(project_dir, col, visited, out);
                }
            }
            _ => {}
        }
    }
}

fn command_exists(cmd: &str) -> bool {
    crate::latex::packages::hidden_command(cmd)
        .arg("--version")
        .output()
        .map(|o| o.status.success())
        .unwrap_or(false)
}

pub fn compile_project(
    project_dir: &Path,
    main_file: &str,
    source: &str,
    existing_files: &[String],
    engine: TexEngine,
    prefer_external: bool,
) -> CompileResult {
    compile_project_with_reason(
        project_dir,
        main_file,
        source,
        existing_files,
        engine,
        String::new(),
        prefer_external,
    )
}

pub fn compile_project_with_reason(
    project_dir: &Path,
    main_file: &str,
    source: &str,
    existing_files: &[String],
    engine: TexEngine,
    engine_reason: String,
    prefer_external: bool,
) -> CompileResult {
    let pkg_state = collect_cached_preamble_for_source(source, project_dir);
    let engine_explicit = engine_reason.contains("!TEX program") || engine_reason == "Manual selection";
    let effective_engine = if engine_explicit {
        engine
    } else {
        pkg_state.upgraded_engine.unwrap_or(engine)
    };
    let effective_reason = if !engine_explicit && pkg_state.upgraded_engine.is_some() && engine_reason.is_empty() {
        "Required by downloaded package".to_string()
    } else {
        engine_reason
    };
    let parse_source = if pkg_state.macro_preamble.is_empty() {
        std::borrow::Cow::Borrowed(source)
    } else {
        std::borrow::Cow::Owned(inject_preamble_for_parse(source, &pkg_state.macro_preamble))
    };
    let doc = parse_document(&parse_source);
    let mut existing_images = HashSet::new();
    let mut visited_images = HashSet::new();
    collect_existing_images(
        project_dir,
        &doc.blocks,
        &mut visited_images,
        &mut existing_images,
    );
    let mut diagnostics = lint_latex(main_file, source, existing_files);

    if prefer_external && command_exists(effective_engine.command_name()) {
        let build_dir = project_dir.join("build");
        let _ = std::fs::create_dir_all(&build_dir);
        let cache_root = package_cache_dir();
        let texinputs = build_texinputs_env(&cache_root, std::env::var("TEXINPUTS").ok().as_deref());
        let output = crate::latex::packages::hidden_command(effective_engine.command_name())
            .current_dir(project_dir)
            .env("TEXINPUTS", texinputs)
            .arg("-interaction=nonstopmode")
            .arg("-halt-on-error")
            .arg("-output-directory=build")
            .arg(main_file)
            .output();

        if let Ok(out) = output {
            let has_errors = !out.status.success();
            if has_errors {
                diagnostics.push(DiagnosticItem {
                    severity: DiagnosticSeverity::Error,
                    file: main_file.to_string(),
                    line: 1,
                    message: format!("{} exited with non-zero status", effective_engine.label()),
                });
            }
            return CompileResult {
                status: if has_errors {
                    CompileStatus::Error
                } else {
                    CompileStatus::CompiledExternalPdf
                },
                engine_label: effective_engine.label().to_string(),
                resolved_engine: effective_engine,
                engine_reason: effective_reason,
                downloaded_packages: pkg_state.loaded_packages,
                missing_packages: pkg_state.missing_packages,
                package_audit: pkg_state.audit,
                diagnostics,
                doc,
                existing_images,
            };
        }
    }

    let has_err = diagnostics
        .iter()
        .any(|d| d.severity == DiagnosticSeverity::Error);
    let has_warn = diagnostics
        .iter()
        .any(|d| d.severity == DiagnosticSeverity::Warning);
    let status = if has_err {
        CompileStatus::Error
    } else if has_warn {
        CompileStatus::Warning
    } else {
        CompileStatus::CompiledLivePreview
    };

    CompileResult {
        status,
        engine_label: format!("{} (Live)", effective_engine.label()),
        resolved_engine: effective_engine,
        engine_reason: effective_reason,
        downloaded_packages: pkg_state.loaded_packages,
        missing_packages: pkg_state.missing_packages,
        package_audit: pkg_state.audit,
        diagnostics,
        doc,
        existing_images,
    }
}
