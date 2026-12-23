use std::{
    env, fs,
    path::{Path, PathBuf},
    process::{Command, ExitStatus},
};

use anyhow::{Context, Result, bail, ensure};
use heck::ToLowerCamelCase;
use serde_json::{Value, json};
use tessera_build::AssetBackend;

use crate::output;

use super::{app_assets, application::Application};

pub fn execute(
    release: bool,
    target: Option<&str>,
    package: Option<&str>,
    binary: Option<&str>,
    formats: &[String],
) -> Result<()> {
    ensure!(
        Command::new("cargo")
            .args(["packager", "--version"])
            .output()
            .context("Install cargo-packager with `cargo install cargo-packager --locked`")?
            .status
            .success(),
        "Install cargo-packager with `cargo install cargo-packager --locked`"
    );
    let mut app = Application::new(package, binary)?;
    let config = &mut app.config;
    let configured_target: Option<String> = config
        .get("targetTriple")
        .map(|value| serde_json::from_value(value.clone()))
        .transpose()?
        .flatten();
    let target = target.or(configured_target.as_deref());
    if target.is_some_and(|target| {
        target.contains("android") || target.contains("ios") || target.contains("wasm")
    }) {
        bail!("Use the Android, iOS or Web build command for this target");
    }
    let executable = app.build(release, target, None, AssetBackend::Platform)?;
    let inferred_target = executable
        .strip_prefix(app.target_dir.as_path())
        .ok()
        .and_then(|path| {
            let mut parts = path.components();
            let target = parts.next()?;
            let profile = parts.next()?;
            (profile.as_os_str() == "debug" || profile.as_os_str() == "release")
                .then(|| target.as_os_str().to_str())
                .flatten()
        });
    let host;
    let target = match target.or(inferred_target) {
        Some(target) => target,
        None => {
            let rustc = env::var_os("RUSTC").unwrap_or_else(|| "rustc".into());
            let version = Command::new(rustc)
                .arg("-vV")
                .output()
                .context("Failed to run rustc -vV")?;
            ensure!(
                version.status.success(),
                "rustc -vV failed: {}",
                String::from_utf8_lossy(&version.stderr).trim()
            );
            host = String::from_utf8(version.stdout)?;
            host.lines()
                .find_map(|line| line.strip_prefix("host: "))
                .context("Missing host target in rustc -vV output")?
        }
    };
    let out = app.output_dir();
    let linux = target.contains("linux");
    let (binary, binary_dir) = if linux {
        let binary = app.identity.linux_launcher_name();
        let directory = out.join("bin");
        fs::create_dir_all(&directory)?;
        fs::copy(&executable, directory.join(&binary))?;
        (binary, directory)
    } else {
        (
            app.binary.clone(),
            executable
                .parent()
                .context("Missing binary directory")?
                .to_path_buf(),
        )
    };
    let macos = target.ends_with("-apple-darwin");
    let icons = app_assets::desktop(&app.identity, &out.join("icons"), macos)?;
    if target.contains("windows") {
        let ico = icons
            .iter()
            .find(|path| path.extension().is_some_and(|ext| ext == "ico"))
            .context("Missing generated Windows icon")?;
        set_default(&mut app.config, "nsis", "installerIcon", json!(ico))?;
    }
    app.config["icons"] = json!(icons);
    let config = &mut app.config;
    config["binaries"] = json!([{ "path": binary, "main": true }]);
    config["binariesDir"] = json!(binary_dir);
    config["outDir"] = json!(out);
    config["targetTriple"] = json!(target);
    if linux {
        set_default(
            config,
            "deb",
            "packageName",
            json!(app.identity.identifier.to_ascii_lowercase()),
        )?;
    }
    let assets = executable.with_extension("resources").join("tessera");
    if assets.is_dir() {
        if config
            .get("resources")
            .is_none_or(|resources| resources.is_null())
        {
            config["resources"] = json!([]);
        }
        config["resources"]
            .as_array_mut()
            .context("packager.resources must be an array")?
            .push(json!({ "src": assets, "target": "tessera" }));
    }
    let config_json = serde_json::to_string(&config)?;
    let package_dir = app
        .package
        .manifest_path
        .parent()
        .context("Missing package directory")?
        .as_std_path();
    let check_appimage_apprun = linux && includes_appimage(formats);
    let appimage_tools = check_appimage_apprun.then(|| appimage_tools_dir(&out));
    if let Some(dir) = &appimage_tools {
        ensure_cached_apprun_executable(dir)?;
    }
    output::status("Packaging", app.package.name.as_str());
    let mut status = run_packager(&config_json, package_dir, formats)?;
    if !status.success()
        && let Some(dir) = &appimage_tools
        && ensure_cached_apprun_executable(dir)?
    {
        // cargo-packager caches AppRun with mode 0764, which copies as 0744 under
        // umask 0022 and fails newer appimagetool permission checks on a cold cache.
        status = run_packager(&config_json, package_dir, formats)?;
    }
    ensure!(status.success(), "Application packaging failed");
    output::status("Finished", out.display().to_string());
    Ok(())
}

fn run_packager(config_json: &str, package_dir: &Path, formats: &[String]) -> Result<ExitStatus> {
    let mut command = Command::new("cargo");
    command
        .arg("packager")
        .arg("--config")
        .arg(config_json)
        .current_dir(package_dir);
    if !formats.is_empty() {
        command.arg("--formats").arg(formats.join(","));
    }
    Ok(command.status()?)
}

fn includes_appimage(formats: &[String]) -> bool {
    formats.is_empty()
        || formats
            .iter()
            .any(|format| matches!(format.as_str(), "default" | "all" | "appimage"))
}

fn appimage_tools_dir(out: &Path) -> PathBuf {
    dirs::cache_dir()
        .unwrap_or_else(|| out.to_path_buf())
        .join(".cargo-packager")
        .join("AppImage")
}

#[cfg(unix)]
fn ensure_cached_apprun_executable(tools_dir: &Path) -> Result<bool> {
    use std::os::unix::fs::PermissionsExt;

    if !tools_dir.is_dir() {
        return Ok(false);
    }
    let mut changed = false;
    for entry in fs::read_dir(tools_dir)? {
        let entry = entry?;
        let path = entry.path();
        let Some(name) = path.file_name().and_then(|name| name.to_str()) else {
            continue;
        };
        if !name.starts_with("AppRun-") {
            continue;
        }
        let metadata = entry.metadata()?;
        if !metadata.is_file() {
            continue;
        }
        let mode = metadata.permissions().mode() & 0o7777;
        if (mode & 0o755) != 0o755 {
            fs::set_permissions(&path, fs::Permissions::from_mode(0o755))?;
            changed = true;
        }
    }
    Ok(changed)
}

#[cfg(not(unix))]
fn ensure_cached_apprun_executable(_tools_dir: &Path) -> Result<bool> {
    Ok(false)
}

fn set_default(config: &mut Value, section: &str, key: &str, value: Value) -> Result<()> {
    if config[section].is_null() {
        config[section] = json!({});
    }
    let table = config[section]
        .as_object_mut()
        .with_context(|| format!("packager.{section} must be a table"))?;
    if !table
        .keys()
        .any(|existing| existing.to_lower_camel_case() == key)
    {
        table.insert(key.into(), value);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn detects_when_appimage_format_is_enabled() {
        assert!(includes_appimage(&[]));
        assert!(includes_appimage(&["default".into()]));
        assert!(includes_appimage(&["all".into()]));
        assert!(includes_appimage(&["deb".into(), "appimage".into()]));
        assert!(!includes_appimage(&["deb".into(), "pacman".into()]));
    }

    #[cfg(unix)]
    #[test]
    fn updates_cached_apprun_permissions_to_0755() {
        use std::os::unix::fs::PermissionsExt;

        let dir = tempfile::tempdir().unwrap();
        assert!(!ensure_cached_apprun_executable(&dir.path().join("missing")).unwrap());

        let apprun = dir.path().join("AppRun-x86_64");
        fs::write(&apprun, b"apprun").unwrap();
        fs::set_permissions(&apprun, fs::Permissions::from_mode(0o764)).unwrap();

        let other = dir.path().join("linuxdeploy-x86_64.AppImage");
        fs::write(&other, b"linuxdeploy").unwrap();
        fs::set_permissions(&other, fs::Permissions::from_mode(0o764)).unwrap();

        assert!(ensure_cached_apprun_executable(dir.path()).unwrap());
        assert_eq!(
            fs::metadata(&apprun).unwrap().permissions().mode() & 0o7777,
            0o755
        );
        assert_eq!(
            fs::metadata(&other).unwrap().permissions().mode() & 0o7777,
            0o764
        );
        assert!(!ensure_cached_apprun_executable(dir.path()).unwrap());
    }
}
