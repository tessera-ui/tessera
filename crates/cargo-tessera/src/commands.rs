pub mod android;
mod app_assets;
pub mod apple;
mod application;
mod assets;
pub mod build;
pub mod check;
pub mod dev;
pub mod headless;
pub mod new;
pub mod package;
pub mod plugin;
pub mod profiling;
pub mod skill;
pub mod web;

use std::{
    path::{Path, PathBuf},
    process::Command,
};

use anyhow::{Result, anyhow};
use inquire::{Text, error::CustomUserError, validator::Validation};

/// Find the directory of a package by name in the workspace
pub fn find_package_dir(package_name: &str) -> Result<PathBuf> {
    let metadata = cargo_metadata::MetadataCommand::new().no_deps().exec()?;
    metadata
        .packages
        .iter()
        .find(|package| package.name.as_str() == package_name)
        .and_then(|package| package.manifest_path.parent())
        .map(|path| path.to_path_buf().into_std_path_buf())
        .ok_or_else(|| anyhow!("Package '{package_name}' not found in workspace"))
}

/// Returns the `[app] identifier` of `package`, or of the current package.
pub fn application_identifier(package: Option<&str>) -> Result<String> {
    let metadata = cargo_metadata::MetadataCommand::new().no_deps().exec()?;
    let package = match package {
        Some(name) => metadata
            .packages
            .iter()
            .find(|candidate| candidate.name.as_str() == name),
        None => metadata.root_package(),
    }
    .ok_or_else(|| anyhow!("Select a package with --package or pass --app-id"))?;
    let directory = package
        .manifest_path
        .parent()
        .ok_or_else(|| anyhow!("Missing package directory"))?;
    Ok(
        tessera_build::application::AppConfig::load(directory.as_std_path(), &package.name)?
            .identifier,
    )
}

pub fn prompt_name(kind: &'static str, placeholder: &str) -> Result<String> {
    let validator = move |input: &str| -> Result<Validation, CustomUserError> {
        let trimmed = input.trim();

        if trimmed.is_empty() {
            return Ok(Validation::Invalid(
                format!("{kind} name cannot be empty").into(),
            ));
        }

        if !trimmed
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-' || c == '_')
        {
            return Ok(Validation::Invalid(
                "Only lowercase letters, digits, '-' and '_' are allowed".into(),
            ));
        }

        if !trimmed
            .chars()
            .next()
            .is_some_and(|c| c.is_ascii_lowercase())
        {
            return Ok(Validation::Invalid(
                format!("{kind} name must start with a lowercase letter").into(),
            ));
        }

        if Path::new(trimmed).exists() {
            return Ok(Validation::Invalid(
                format!("Directory '{trimmed}' already exists").into(),
            ));
        }

        Ok(Validation::Valid)
    };

    let name = Text::new(&format!("{kind} name"))
        .with_help_message("lowercase, numbers, '-' or '_', must start with a letter")
        .with_placeholder(placeholder)
        .with_validator(validator)
        .prompt()?;

    Ok(name.trim().to_string())
}

pub(super) fn build_tessera_ui_features(
    profiling_output: Option<&Path>,
    profiling_ipc: Option<&str>,
    debug_dirty_overlay: bool,
    headless: bool,
) -> Vec<String> {
    let mut features = Vec::new();
    if headless {
        features.push("tessera-ui/headless".to_string());
    }
    if profiling_output.is_some() || profiling_ipc.is_some() {
        features.push("tessera-ui/profiling".to_string());
    }
    if debug_dirty_overlay {
        features.push("tessera-ui/debug-dirty-overlay".to_string());
    }
    features
}

pub(super) fn configure_tessera_ui_features(
    cmd: &mut Command,
    features: &[String],
    profiling_output: Option<&Path>,
    profiling_ipc: Option<&str>,
) {
    if !features.is_empty() {
        cmd.arg("--features").arg(features.join(","));
    }
    if let Some(output_path) = profiling_output {
        cmd.env("TESSERA_PROFILING_OUTPUT", output_path);
    }
    if let Some(name) = profiling_ipc {
        cmd.env("TESSERA_PROFILING_IPC", name);
    }
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use super::build_tessera_ui_features;

    #[test]
    fn headless_build_enables_the_tessera_ui_headless_feature() {
        assert_eq!(
            build_tessera_ui_features(None, None, false, true),
            ["tessera-ui/headless"]
        );
        assert!(build_tessera_ui_features(None, None, false, false).is_empty());
    }

    #[test]
    fn headless_build_keeps_other_tessera_ui_feature_overrides() {
        let features =
            build_tessera_ui_features(Some(Path::new("profile.jsonl")), None, true, true);
        assert_eq!(
            features,
            [
                "tessera-ui/headless",
                "tessera-ui/profiling",
                "tessera-ui/debug-dirty-overlay"
            ]
        );
    }
}
