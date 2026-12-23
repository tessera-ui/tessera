use std::{
    fmt::Write as _,
    fs,
    path::{Path, PathBuf},
};

use anyhow::{Context, Result, bail, ensure};
use fluent_bundle::{FluentBundle, FluentResource};
use unic_langid::LanguageIdentifier;

use crate::I18nConfig;

pub(super) fn generate(root: &Path, config: Option<&I18nConfig>) -> Result<String> {
    let Some(config) = config else {
        return Ok(String::new());
    };
    let directory = root.join(config.dir.as_deref().unwrap_or("locales"));
    println!("cargo:rerun-if-changed={}", directory.display());
    let fallback: LanguageIdentifier = config
        .fallback
        .parse()
        .context("Invalid i18n fallback language")?;
    let sources = catalog_sources(&directory)?;
    let mut has_fallback = false;
    for (locale, files) in &sources {
        let locale_id: LanguageIdentifier = locale
            .parse()
            .with_context(|| format!("Invalid localization locale `{locale}`"))?;
        if locale_id == fallback {
            has_fallback = true;
        }
        let mut bundle = FluentBundle::new(vec![locale_id]);
        for file in files {
            let content = fs::read_to_string(file)
                .with_context(|| format!("Failed to read {}", file.display()))?;
            let resource = match FluentResource::try_new(content) {
                Ok(resource) => resource,
                Err((_, errors)) => {
                    bail!("Invalid Fluent source in {}: {:?}", file.display(), errors);
                }
            };
            if let Err(errors) = bundle.add_resource(resource) {
                bail!(
                    "Duplicate Fluent message in {}: {:?}",
                    file.display(),
                    errors
                );
            }
        }
    }
    ensure!(
        has_fallback,
        "Localization fallback `{fallback}` has no catalog"
    );
    let mut out = String::from(
        "\nmod __tessera_i18n {\n    use tessera_i18n::{Catalog, EmbeddedLoader, langid};\n\n    static LOCALES: &[(&str, &[&str])] = &[\n",
    );
    for (locale, files) in &sources {
        let _ = write!(out, "        ({locale:?}, &[");
        for file in files {
            let path = file.to_string_lossy();
            let _ = write!(out, "include_str!({path:?}), ");
        }
        out.push_str("]),\n");
    }
    let fallback_str = &config.fallback;
    let _ = write!(
        out,
        "    ];\n\n    /// Embedded messages formatted in the current entry's language.\n    pub static I18N: std::sync::LazyLock<Catalog> = std::sync::LazyLock::new(|| {{\n        Catalog::new(EmbeddedLoader::new(LOCALES, langid!({fallback_str:?})), langid!({fallback_str:?}))\n    }});\n\n    /// Registers this package's catalog and language controller with an entry.\n    pub fn i18n() -> Catalog {{\n        I18N.clone()\n    }}\n}}\n\npub use __tessera_i18n::{{I18N, i18n}};\n"
    );
    Ok(out)
}

fn catalog_sources(directory: &Path) -> Result<Vec<(String, Vec<PathBuf>)>> {
    let mut locales = Vec::<(String, Vec<PathBuf>)>::new();
    for entry in fs::read_dir(directory)
        .with_context(|| format!("Failed to read {}", directory.display()))?
    {
        let path = entry?.path();
        let (locale, files) = if path.is_dir() {
            let mut files = Vec::new();
            collect_ftl(&path, &mut files)?;
            (path.file_name(), files)
        } else if path.extension().is_some_and(|extension| extension == "ftl") {
            (path.file_stem(), vec![path.clone()])
        } else {
            continue;
        };
        let Some(locale) = locale.and_then(|name| name.to_str()) else {
            continue;
        };
        if locale.parse::<LanguageIdentifier>().is_err() {
            continue;
        }
        match locales.iter_mut().find(|(name, _)| name == locale) {
            Some((_, existing)) => existing.extend(files),
            None => locales.push((locale.to_owned(), files)),
        }
    }
    for (_, files) in &mut locales {
        files.sort();
    }
    locales.sort();
    Ok(locales)
}

fn collect_ftl(directory: &Path, files: &mut Vec<PathBuf>) -> Result<()> {
    for entry in fs::read_dir(directory)
        .with_context(|| format!("Failed to read {}", directory.display()))?
    {
        let path = entry?.path();
        if path.is_dir() {
            collect_ftl(&path, files)?;
        } else if path.extension().is_some_and(|extension| extension == "ftl") {
            files.push(path);
        }
    }
    Ok(())
}
