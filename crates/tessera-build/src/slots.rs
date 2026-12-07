//! Build-time discovery of `#[tessera]` `RenderSlot` parameters.
//!
//! Scans the package's `src/` tree with `syn` (gracefully skipping files with
//! transient syntax errors) and writes a deterministic TSV manifest to
//! `OUT_DIR/tessera_render_slots.tsv`. The `#[tessera]` proc-macro reads the
//! manifest via `TESSERA_RENDER_SLOTS_MANIFEST` to rewrite `RenderSlot`
//! closures with compile-time capture comparison.

use std::{
    collections::BTreeSet,
    env, fs,
    path::{Path, PathBuf},
};

use anyhow::{Context, Result};
use syn::{FnArg, GenericArgument, Item, Pat, PathArguments, Type};

/// Generated manifest filename written under `OUT_DIR`.
pub const GENERATED_SLOTS_MANIFEST_FILE: &str = "tessera_render_slots.tsv";

/// Environment variable exposing the generated slot manifest path to
/// `tessera-macros`.
pub const RENDER_SLOTS_MANIFEST_ENV: &str = "TESSERA_RENDER_SLOTS_MANIFEST";

pub(crate) fn generate(manifest_dir: &Path, out_dir: &Path) -> Result<()> {
    let mut entries = BTreeSet::new();

    for (key, value) in env::vars() {
        if key.starts_with("DEP_") && key.ends_with("_TESSERA_RENDER_SLOTS_MANIFEST") {
            let dep_path = PathBuf::from(&value);
            if dep_path.is_file() {
                println!("cargo:rerun-if-changed={}", dep_path.display());
                if let Ok(content) = fs::read_to_string(&dep_path) {
                    for line in content.lines() {
                        let trimmed = line.trim();
                        if !trimmed.is_empty() {
                            entries.insert(trimmed.to_string());
                        }
                    }
                }
            }
        }
    }

    let src_dir = manifest_dir.join("src");
    if src_dir.is_dir() {
        let rust_files = collect_rust_files(&src_dir)?;
        for path in rust_files {
            println!("cargo:rerun-if-changed={}", path.display());
            let Ok(source) = fs::read_to_string(&path) else {
                continue;
            };
            let Ok(file) = syn::parse_file(&source) else {
                continue;
            };
            collect_items(&file.items, &mut entries);
        }
    }

    let mut content = String::new();
    for entry in &entries {
        content.push_str(entry);
        content.push('\n');
    }

    let out_path = out_dir.join(GENERATED_SLOTS_MANIFEST_FILE);
    let unchanged = fs::read_to_string(&out_path)
        .map(|existing| existing == content)
        .unwrap_or(false);
    if !unchanged {
        fs::write(&out_path, content)
            .with_context(|| format!("Failed to write {}", out_path.display()))?;
    }
    println!(
        "cargo:rustc-env={RENDER_SLOTS_MANIFEST_ENV}={}",
        out_path.display()
    );
    Ok(())
}

fn collect_rust_files(root: &Path) -> Result<Vec<PathBuf>> {
    let mut files = Vec::new();
    let mut dirs = vec![root.to_path_buf()];
    while let Some(dir) = dirs.pop() {
        println!("cargo:rerun-if-changed={}", dir.display());
        let read_dir = fs::read_dir(&dir)
            .with_context(|| format!("Failed to read directory {}", dir.display()))?;
        for entry in read_dir {
            let entry = entry?;
            let path = entry.path();
            let file_type = entry
                .file_type()
                .with_context(|| format!("Failed to inspect {}", path.display()))?;
            if file_type.is_dir() {
                dirs.push(path);
            } else if file_type.is_file() && path.extension().and_then(|s| s.to_str()) == Some("rs")
            {
                files.push(path);
            }
        }
    }
    files.sort();
    Ok(files)
}

fn collect_items(items: &[Item], entries: &mut BTreeSet<String>) {
    for item in items {
        match item {
            Item::Fn(func) => {
                if has_tessera_component_attr(&func.attrs) {
                    collect_component_slots(func, entries);
                }
            }
            Item::Mod(module) => {
                if let Some((_, nested)) = &module.content {
                    collect_items(nested, entries);
                }
            }
            Item::Use(item_use) => {
                collect_use_aliases(&item_use.tree, entries);
            }
            _ => {}
        }
    }
}

fn collect_use_aliases(tree: &syn::UseTree, entries: &mut BTreeSet<String>) {
    match tree {
        syn::UseTree::Path(path) => collect_use_aliases(&path.tree, entries),
        syn::UseTree::Group(group) => {
            for item in &group.items {
                collect_use_aliases(item, entries);
            }
        }
        syn::UseTree::Rename(rename) => {
            let orig = rename.ident.to_string();
            let alias = rename.rename.to_string();
            if alias != "_" && alias != orig {
                entries.insert(format!("alias\t{alias}\t{orig}"));
            }
        }
        _ => {}
    }
}

fn has_tessera_component_attr(attrs: &[syn::Attribute]) -> bool {
    attrs.iter().any(|attr| {
        attr.path()
            .segments
            .last()
            .is_some_and(|seg| seg.ident == "tessera" || seg.ident == "shard")
    })
}

fn collect_component_slots(func: &syn::ItemFn, entries: &mut BTreeSet<String>) {
    let fn_name = func.sig.ident.to_string();
    let mut required_pos: usize = 0;

    for arg in &func.sig.inputs {
        let FnArg::Typed(pat_type) = arg else {
            continue;
        };
        let Pat::Ident(pat_ident) = pat_type.pat.as_ref() else {
            continue;
        };
        let param_name = pat_ident.ident.to_string();
        let ty = pat_type.ty.as_ref();

        if is_model_type(ty) {
            continue;
        }

        if let Some(inner) = option_inner_type(ty) {
            if is_render_slot_type(&inner) {
                entries.insert(format!("opt_slot\t{fn_name}\t{param_name}"));
            } else if let Some(arg_ty) = render_slot_with_arg(&inner)
                && !is_unit_type(&arg_ty)
            {
                entries.insert(format!("opt_slot_with\t{fn_name}\t{param_name}"));
            }
        } else {
            if is_render_slot_type(ty) {
                entries.insert(format!("req_slot\t{fn_name}\t{required_pos}"));
            } else if let Some(arg_ty) = render_slot_with_arg(ty)
                && !is_unit_type(&arg_ty)
            {
                entries.insert(format!("req_slot_with\t{fn_name}\t{required_pos}"));
            }
            required_pos += 1;
        }
    }
}

fn option_inner_type(ty: &Type) -> Option<Type> {
    let Type::Path(type_path) = ty else {
        return None;
    };
    let segment = type_path.path.segments.last()?;
    if segment.ident != "Option" {
        return None;
    }
    let PathArguments::AngleBracketed(arguments) = &segment.arguments else {
        return None;
    };
    arguments.args.iter().find_map(|arg| match arg {
        GenericArgument::Type(inner) => Some(inner.clone()),
        _ => None,
    })
}

fn is_model_type(ty: &Type) -> bool {
    let Type::Path(type_path) = ty else {
        return false;
    };
    type_path
        .path
        .segments
        .last()
        .is_some_and(|seg| seg.ident == "Model")
}

fn is_render_slot_type(ty: &Type) -> bool {
    let Type::Path(type_path) = ty else {
        return false;
    };
    type_path
        .path
        .segments
        .last()
        .is_some_and(|seg| seg.ident == "RenderSlot")
}

fn render_slot_with_arg(ty: &Type) -> Option<Type> {
    let Type::Path(type_path) = ty else {
        return None;
    };
    let segment = type_path.path.segments.last()?;
    if segment.ident != "RenderSlotWith" {
        return None;
    }
    let PathArguments::AngleBracketed(arguments) = &segment.arguments else {
        return None;
    };
    arguments.args.iter().find_map(|arg| match arg {
        GenericArgument::Type(inner) => Some(inner.clone()),
        _ => None,
    })
}

fn is_unit_type(ty: &Type) -> bool {
    matches!(ty, Type::Tuple(tuple) if tuple.elems.is_empty())
}

#[cfg(test)]
mod tests {
    use std::fs;

    use tempfile::tempdir;

    use super::*;

    #[test]
    fn scans_component_slots_and_skips_syntax_errors() {
        let dir = tempdir().expect("create tempdir");
        let src = dir.path().join("src");
        let out = dir.path().join("out");
        fs::create_dir_all(&src).expect("create src");
        fs::create_dir_all(&out).expect("create out");

        fs::write(
            src.join("components.rs"),
            r#"
use tessera_ui::{Model, RenderSlot, RenderSlotWith, tessera};

#[tessera]
pub fn my_card(
    _model: Model<()>,
    header: RenderSlot,
    child: Option<RenderSlot>,
    item: Option<RenderSlotWith<usize>>,
    unit_slot: Option<RenderSlotWith<()>>,
) {}
"#,
        )
        .expect("write components.rs");

        // Half-edited file with a syntax error must be skipped cleanly.
        fs::write(src.join("broken.rs"), "pub fn incomplete( {").expect("write broken.rs");

        generate(dir.path(), &out).expect("generate slot manifest");

        let manifest =
            fs::read_to_string(out.join(GENERATED_SLOTS_MANIFEST_FILE)).expect("read manifest");
        let lines: Vec<&str> = manifest.lines().collect();
        assert!(lines.contains(&"req_slot	my_card	0"));
        assert!(lines.contains(&"opt_slot	my_card	child"));
        assert!(lines.contains(&"opt_slot_with	my_card	item"));
        assert!(!lines.iter().any(|line| line.contains("unit_slot")));
    }
}
