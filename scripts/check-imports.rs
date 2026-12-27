#!/usr/bin/env rust-script
//!
//! This script checks and fixes `use` statements in Rust source files
//! to follow specific grouping and sorting rules. It respects .gitignore files.
//!
//! The rules are as follows:
//! 1. Grouped into four categories, in the following strict order:
//!    - Group 1: Standard library (`std`, `core`, `alloc`)
//!    - Group 2: Third-party crates
//!    - Group 3: The crate root (`crate::`)
//!    - Group 4: Submodules of the crate (`super::`, `self::`)
//! 2. There must be exactly one blank line between different groups.
//! 3. Imports within the same group must be contiguous, with no blank lines.
//! 4. Imports within each group must be sorted alphabetically.
//! 5. Imports from the same root path should be merged into a single `use`
//!    statement.
//!
//! ```cargo
//! [package]
//! edition = "2024"
//!
//! [dependencies]
//! syn = { version = "2.0", features = ["full", "extra-traits", "parsing", "visit"] }
//! anyhow = "1.0"
//! proc-macro2 = { version = "1.0", features = ["proc-macro", "span-locations"] }
//! itertools = "0.10"
//! quote = "1.0"
//! clap = { version = "4.0", features = ["derive"] }
//! ignore = "0.4"
//! rayon = "1.10.0"
//! ```

use std::{
    collections::{BTreeMap, HashMap, HashSet},
    fs,
    path::{Path, PathBuf},
    process::Command,
};

use anyhow::{Result, bail};
use clap::Parser;
use ignore::WalkBuilder;
use itertools::Itertools;
use proc_macro2::Span;
use quote::quote;
use rayon::prelude::*;
use syn::{Expr, File, Item, Lit, Meta, UseTree, Visibility, spanned::Spanned, visit::Visit};

/// Checks and fixes `use` statements in Rust files and directories, respecting
/// .gitignore.
#[derive(Parser, Debug)]
#[command(author, version, about, long_about = None, bin_name = "rust-script scripts/check-imports.rs")]
struct Cli {
    /// Run in check mode (do not modify files).
    #[arg(long)]
    check: bool,

    /// The list of files and/or directories to check or fix.
    #[arg(default_value = ".")]
    paths: Vec<PathBuf>,
}

/// Defines the four categories for imports.
#[derive(Debug, PartialEq, Eq, PartialOrd, Ord, Clone, Copy, Hash)]
enum ImportCategory {
    Std,
    Extern,
    Crate,
    Local,
}

/// Stores information about a parsed `use` statement (for checking).
#[derive(Debug, Clone)]
struct UseItemInfo {
    category: ImportCategory,
    sort_key: String,
    span: Span,
    tree: UseTree,
    visibility: Visibility,
    attrs: Vec<syn::Attribute>,
}

/// Stores information about a flattened `use` import (for fixing).
#[derive(Debug, Clone, Eq, PartialEq)]
struct Import {
    attrs: String,
    category: ImportCategory,
    visibility: String,
    path: String,
}

impl PartialOrd for Import {
    fn partial_cmp(&self, other: &Self) -> Option<std::cmp::Ordering> {
        Some(self.cmp(other))
    }
}

impl Ord for Import {
    fn cmp(&self, other: &Self) -> std::cmp::Ordering {
        self.attrs
            .cmp(&other.attrs)
            .then_with(|| self.category.cmp(&other.category))
            .then_with(|| self.visibility.cmp(&other.visibility))
            .then_with(|| self.path.cmp(&other.path))
    }
}

#[derive(Default, Debug)]
struct UseNode {
    children: BTreeMap<String, UseNode>,
    is_terminal: bool,
}

impl UseNode {
    fn insert(&mut self, path: &[String]) {
        if let Some((first, rest)) = path.split_first() {
            self.children.entry(first.clone()).or_default().insert(rest);
        } else {
            self.is_terminal = true;
        }
    }

    fn format(&self) -> String {
        let mut parts = Vec::new();
        if self.is_terminal {
            parts.push("self".to_string());
        }

        for (name, child) in &self.children {
            if child.is_terminal && child.children.is_empty() {
                parts.push(name.clone());
            } else {
                parts.push(format!("{}::{{{}}}", name, child.format()));
            }
        }
        parts.join(", ")
    }
}

fn main() -> Result<()> {
    let cli = Cli::parse();

    let files_to_process = collect_rs_files(&cli.paths);

    let mut errors = Vec::new();

    let mut fmt_targets = Vec::new();

    for file_path in &files_to_process {
        if let Err(error) = check_design_system_layering(file_path) {
            errors.push(format!("{}: {}", file_path.display(), error));
        }
        let result = if cli.check {
            check_file(file_path)
        } else {
            fix_file(file_path).map(|_| fmt_targets.push(file_path.to_path_buf()))
        };
        if let Err(error) = result {
            errors.push(format!("{}: {}", file_path.display(), error));
        }
    }

    match run_rustfmt_if_needed(cli.check, &files_to_process, &fmt_targets) {
        Ok(failed_batches) => {
            if failed_batches > 0 {
                if cli.check {
                    errors.push(format!(
                        "rustfmt --check reported formatting issues in {} batch(es).",
                        failed_batches
                    ));
                } else {
                    errors.push(format!(
                        "rustfmt reported formatting failures in {} batch(es).",
                        failed_batches
                    ));
                }
            }
        }
        Err(e) => {
            errors.push(format!("Failed to execute rustfmt: {}", e));
        }
    }

    if !errors.is_empty() {
        bail!("Found {} issue(s):\n{}", errors.len(), errors.join("\n"));
    }

    Ok(())
}

fn run_rustfmt_if_needed(
    cli_check: bool,
    check_targets: &[PathBuf],
    fix_targets: &[PathBuf],
) -> Result<usize> {
    let targets = if cli_check {
        check_targets
    } else {
        fix_targets
    };

    if targets.is_empty() {
        return Ok(0);
    }

    let mut manifest_edition_cache = HashMap::new();
    let mut edition_groups: BTreeMap<Option<String>, Vec<PathBuf>> = BTreeMap::new();
    for target in targets {
        let edition = resolve_file_edition(target, &mut manifest_edition_cache)?;
        edition_groups
            .entry(edition)
            .or_default()
            .push(target.clone());
    }

    let mut failed_batches = 0;

    for (edition, grouped_targets) in edition_groups {
        for batch in grouped_targets.chunks(200) {
            let mut cmd = Command::new("rustfmt");
            if let Some(edition) = &edition {
                cmd.arg(format!("--edition={}", edition));
            }
            if cli_check {
                cmd.arg("--check");
            }
            for path in batch {
                cmd.arg(path);
            }

            let status = cmd.status()?;
            if !status.success() {
                failed_batches += 1;
            }
        }
    }

    Ok(failed_batches)
}

fn resolve_file_edition(
    file_path: &Path,
    manifest_edition_cache: &mut HashMap<PathBuf, Option<String>>,
) -> Result<Option<String>> {
    let mut current = file_path.parent();
    while let Some(dir) = current {
        let manifest_path = dir.join("Cargo.toml");
        if manifest_path.exists() {
            if let Some(cached) = manifest_edition_cache.get(&manifest_path) {
                if cached.is_some() {
                    return Ok(cached.clone());
                }
            } else {
                let edition = parse_package_edition(&manifest_path)?;
                manifest_edition_cache.insert(manifest_path.clone(), edition.clone());
                if edition.is_some() {
                    return Ok(edition);
                }
            }
        }
        current = dir.parent();
    }

    Ok(None)
}

fn parse_package_edition(manifest_path: &Path) -> Result<Option<String>> {
    let content = fs::read_to_string(manifest_path)?;

    let mut in_package = false;
    for line in content.lines() {
        let trimmed = line.trim();

        if trimmed.starts_with('[') && trimmed.ends_with(']') {
            in_package = trimmed == "[package]";
            continue;
        }

        if !in_package {
            continue;
        }

        if let Some(rest) = trimmed.strip_prefix("edition") {
            let rest = rest.trim_start();
            if !rest.starts_with('=') {
                continue;
            }
            let value = rest[1..].trim_start();
            if let Some(value) = value.strip_prefix('"') {
                if let Some(end_idx) = value.find('"') {
                    return Ok(Some(value[..end_idx].to_string()));
                }
            }
        }
    }

    Ok(None)
}

fn collect_rs_files(paths: &[PathBuf]) -> Vec<PathBuf> {
    paths
        .par_iter()
        .flat_map(|path| {
            WalkBuilder::new(path)
                .build()
                .filter_map(Result::ok)
                .filter(|e| e.file_type().map_or(false, |ft| ft.is_file()))
                .filter(|e| e.path().extension().map_or(false, |ext| ext == "rs"))
                .filter(|e| !is_in_nested_repo(e.path(), path))
                .map(|e| e.into_path())
                .collect::<Vec<_>>()
        })
        .collect()
}

/// Returns `true` when `file` lives inside a repository nested under `root`
/// (e.g. a git submodule). Those repositories are owned by other projects, so
/// this check must not lint or rewrite their files.
fn is_in_nested_repo(file: &Path, root: &Path) -> bool {
    let root = if root.is_file() {
        root.parent().unwrap_or(root)
    } else {
        root
    };
    file.parent()
        .into_iter()
        .flat_map(Path::ancestors)
        .take_while(|dir| *dir != root)
        .any(|dir| dir.join(".git").exists())
}

fn import_blocks(ast: &File) -> impl DoubleEndedIterator<Item = &[Item]> {
    ast.items
        .split(|item| !matches!(item, Item::Use(_)))
        .filter(|items| !items.is_empty())
}

/// Collects imports from the AST, deduplicates and sorts them, then formats
/// the final imports block for insertion. This function centralizes the
/// collect -> sort -> dedup -> format pipeline.
fn collect_and_format_imports(items: &[Item], local_mods: &HashSet<String>) -> Result<String> {
    let mut collected_imports = collect_imports(items, local_mods)?;
    collected_imports.sort();
    collected_imports.dedup();
    Ok(format_imports_from_collected(collected_imports)
        .trim()
        .to_string())
}

fn fix_file(path: &Path) -> Result<bool> {
    let content = fs::read_to_string(path)?;
    let formatted = fix_imports(&content)?;
    if formatted == content {
        return Ok(false);
    }
    fs::write(path, formatted)?;
    Ok(true)
}

fn fix_imports(content: &str) -> Result<String> {
    let ast = syn::parse_file(content)?;
    if import_blocks(&ast).next().is_none() {
        return Ok(content.to_owned());
    }
    let local_mods = find_local_modules(&ast);
    let mut lines = content.lines().map(String::from).collect::<Vec<_>>();
    for items in import_blocks(&ast).rev() {
        let imports = items
            .iter()
            .filter_map(|item| match item {
                Item::Use(item) => Some(item),
                _ => None,
            })
            .collect::<Vec<_>>();
        let removed = collect_use_item_lines(&imports);
        let first = *removed.iter().min().expect("nonempty import block");
        let mut line = 0;
        lines.retain(|_| {
            line += 1;
            !removed.contains(&line)
        });
        lines.insert(first - 1, collect_and_format_imports(items, &local_mods)?);
    }
    Ok(lines.join("\n") + "\n")
}

fn format_imports_from_collected(imports: Vec<Import>) -> String {
    fn format_with_attrs(attrs: &str, imports: &[Import]) -> String {
        imports
            .iter()
            .map(|import| {
                let keyword = if import.visibility.is_empty() {
                    "use".to_string()
                } else {
                    format!("{} use", import.visibility)
                };
                format!("{}\n{} {};", attrs, keyword, import.path)
            })
            .join("\n")
    }

    fn merge_path_groups(group: impl IntoIterator<Item = Import>, visibility: &str) -> String {
        let mut path_groups: BTreeMap<String, UseNode> = BTreeMap::new();
        for import in group {
            let path_parts: Vec<_> = import.path.split("::").map(String::from).collect();
            if let Some((root, rest)) = path_parts.split_first() {
                path_groups.entry(root.clone()).or_default().insert(rest);
            }
        }

        path_groups
            .into_iter()
            .map(|(root, node)| {
                let keyword = if visibility.is_empty() {
                    "use".to_string()
                } else {
                    format!("{} use", visibility)
                };
                if node.is_terminal && node.children.is_empty() {
                    format!("{} {};", keyword, root)
                } else {
                    format!("{} {}::{{{}}};", keyword, root, node.format())
                }
            })
            .join("\n")
    }

    fn format_without_attrs(imports: Vec<Import>) -> String {
        imports
            .into_iter()
            .group_by(|import| (import.category, import.visibility.clone()))
            .into_iter()
            .sorted_by_key(|(key, _)| key.clone())
            .map(|((_category, visibility), group)| merge_path_groups(group, &visibility))
            .join("\n\n")
    }

    imports
        .into_iter()
        .group_by(|import| import.attrs.clone())
        .into_iter()
        .map(|(attrs, group)| {
            let imports: Vec<_> = group.collect();
            if !attrs.is_empty() {
                return format_with_attrs(&attrs, &imports);
            }
            format_without_attrs(imports)
        })
        .join("\n\n")
}

fn get_path_idents(tree: &UseTree) -> Vec<&syn::Ident> {
    let mut idents = Vec::new();
    let mut current_tree = tree;
    while let UseTree::Path(path) = current_tree {
        idents.push(&path.ident);
        current_tree = &path.tree;
    }
    if let UseTree::Name(name) = current_tree {
        idents.push(&name.ident);
    }
    idents
}

fn format_use_tree(tree: &UseTree) -> String {
    match tree {
        UseTree::Path(p) => format!("{}::{}", p.ident, format_use_tree(&p.tree)),
        UseTree::Name(n) => n.ident.to_string(),
        UseTree::Rename(r) => format!("{} as {}", r.ident, r.rename),
        UseTree::Glob(_) => "*".to_string(),
        UseTree::Group(g) => {
            let items = g.items.iter().map(format_use_tree).join(", ");
            format!("{{{}}}", items)
        }
    }
}

fn prefix_to_string(prefix: &Vec<&syn::Ident>) -> String {
    prefix.iter().map(|s| s.to_string()).join("::")
}

fn format_visibility(vis: &Visibility) -> String {
    match vis {
        Visibility::Public(_) => "pub".to_string(),
        Visibility::Restricted(r) => quote!(#r).to_string(),
        Visibility::Inherited => String::new(),
    }
}

/// Format a slice of attributes into the string representation used by the
/// import formatting pipeline.
///
/// - `doc` attributes are converted into `///` or `//!` style comments
///   preserving inner/outer style.
/// - Other attributes are stringified via `quote!(#attr).to_string()`.
fn format_attrs(attrs: &[syn::Attribute]) -> String {
    attrs
        .iter()
        .map(|attr| {
            if attr.path().is_ident("doc") {
                if let Meta::NameValue(nv) = &attr.meta {
                    if let Expr::Lit(expr_lit) = &nv.value {
                        if let Lit::Str(lit_str) = &expr_lit.lit {
                            let comment_content = lit_str.value();
                            return if matches!(attr.style, syn::AttrStyle::Inner(_)) {
                                format!("//! {}", comment_content.trim())
                            } else {
                                format!("/// {}", comment_content.trim())
                            };
                        }
                    }
                }
            }
            quote!(#attr).to_string()
        })
        .join("\n")
}

fn collect_imports(items: &[Item], local_mods: &HashSet<String>) -> Result<Vec<Import>> {
    let mut imports = Vec::new();
    for item in items {
        if let Item::Use(use_item) = item {
            let visibility = format_visibility(&use_item.vis);
            let attrs = format_attrs(&use_item.attrs);

            if use_item.attrs.is_empty() {
                collect_paths_from_tree(&use_item.tree, vec![], &mut |path_str, path_idents| {
                    let category = classify_path(&path_idents, local_mods);
                    imports.push(Import {
                        attrs: attrs.clone(),
                        visibility: visibility.clone(),
                        category,
                        path: path_str,
                    });
                });
            } else {
                let category = classify_path(&get_path_idents(&use_item.tree), local_mods);
                imports.push(Import {
                    attrs,
                    visibility,
                    category,
                    path: format_use_tree(&use_item.tree),
                });
            }
        }
    }
    Ok(imports)
}

fn collect_paths_from_tree<'a>(
    tree: &'a UseTree,
    prefix: Vec<&'a syn::Ident>,
    callback: &mut dyn FnMut(String, Vec<&'a syn::Ident>),
) {
    match tree {
        UseTree::Path(path) => {
            let mut current_prefix = prefix.clone();
            current_prefix.push(&path.ident);
            collect_paths_from_tree(&path.tree, current_prefix, callback);
        }
        UseTree::Name(name) => {
            let mut current_prefix = prefix;
            let path_str = if name.ident == "self" {
                prefix_to_string(&current_prefix)
            } else {
                current_prefix.push(&name.ident);
                prefix_to_string(&current_prefix)
            };
            if !path_str.is_empty() {
                callback(path_str, current_prefix);
            }
        }
        UseTree::Rename(rename) => {
            let mut current_prefix = prefix.clone();
            current_prefix.push(&rename.ident);
            let path_str = format!(
                "{} as {}",
                prefix_to_string(&current_prefix),
                rename.rename.to_string()
            );
            callback(path_str, current_prefix);
        }
        UseTree::Glob(_) => {
            let path_str = if prefix.is_empty() {
                "*".to_string()
            } else {
                format!("{}::*", prefix_to_string(&prefix))
            };
            if !prefix.is_empty() {
                callback(path_str, prefix);
            }
        }
        UseTree::Group(group) => {
            for t in &group.items {
                collect_paths_from_tree(t, prefix.clone(), callback);
            }
        }
    }
}

fn check_file(path: &Path) -> Result<()> {
    let content = fs::read_to_string(path)?;
    let ast = syn::parse_file(&content)?;
    let local_mods = find_local_modules(&ast);
    for items in import_blocks(&ast) {
        let use_items = collect_and_classify_uses(items, &local_mods)?;
        check_group_order(&use_items)?;
        check_intra_group_sorting(&use_items)?;
        check_blank_lines(&use_items)?;
        check_merge_status(&use_items)?;
    }

    Ok(())
}

/// Rejects non-test `crate::md3` imports from components outside the `md3`
/// design system.
fn check_design_system_layering(path: &Path) -> Result<()> {
    let path = path.to_string_lossy().replace('\\', "/");
    let Some((_, relative)) = path.split_once("crates/tessera-components/src/") else {
        return Ok(());
    };
    let stem = relative
        .rsplit('/')
        .next()
        .unwrap_or(relative)
        .trim_end_matches(".rs");
    let ast = syn::parse_file(&fs::read_to_string(&path)?)?;
    let forbidden: &[&str] = if relative == "md3.rs" || relative.starts_with("md3/") {
        &["experiment", "cupertino"]
    } else if relative == "experiment/cupertino.rs" || relative.starts_with("experiment/cupertino/")
    {
        &["md3"]
    } else {
        &[]
    };
    if !forbidden.is_empty() {
        let mut boundary = DesignSystemBoundary {
            forbidden,
            line: None,
        };
        boundary.visit_file(&ast);
        if let Some(line) = boundary.line {
            bail!("Line {line}: md3 and cupertino must not reference each other, including tests.");
        }
    }
    if relative == "md3.rs"
        || relative.starts_with("md3/")
        || stem == "tests"
        || stem == "test_utils"
        || stem.ends_with("_tests")
    {
        return Ok(());
    }
    if let Some(line) = md3_import_line(&ast.items) {
        bail!("Line {line}: only the md3 design system and tests may import `crate::md3`.");
    }
    Ok(())
}

struct DesignSystemBoundary<'a> {
    forbidden: &'a [&'a str],
    line: Option<usize>,
}

impl DesignSystemBoundary<'_> {
    fn check(&mut self, path: &[String], span: Span) {
        if matches!(
            path.first().map(String::as_str),
            Some("crate" | "tessera_components")
        ) && path[1..]
            .iter()
            .map(String::as_str)
            .take(self.forbidden.len())
            .eq(self.forbidden.iter().copied())
        {
            self.line.get_or_insert(span.start().line);
        }
    }
}

impl<'ast> Visit<'ast> for DesignSystemBoundary<'_> {
    fn visit_item_use(&mut self, item: &'ast syn::ItemUse) {
        for path in collect_use_paths(&item.tree) {
            self.check(
                &path.iter().map(ToString::to_string).collect::<Vec<_>>(),
                item.span(),
            );
        }
    }

    fn visit_path(&mut self, path: &'ast syn::Path) {
        self.check(
            &path
                .segments
                .iter()
                .map(|segment| segment.ident.to_string())
                .collect::<Vec<_>>(),
            path.span(),
        );
        syn::visit::visit_path(self, path);
    }
}

fn md3_import_line(items: &[Item]) -> Option<usize> {
    items.iter().find_map(|item| {
        let attrs = match item {
            Item::Use(item) => &item.attrs,
            Item::Mod(item) => &item.attrs,
            _ => return None,
        };
        if attrs
            .iter()
            .any(|attr| attr.path().is_ident("cfg") && quote!(#attr).to_string().contains("test"))
        {
            return None;
        }
        match item {
            Item::Use(item) => collect_use_paths(&item.tree)
                .iter()
                .any(|path| path.len() > 1 && path[0] == "crate" && path[1] == "md3")
                .then(|| item.span().start().line),
            Item::Mod(item) => item
                .content
                .as_ref()
                .and_then(|(_, items)| md3_import_line(items)),
            _ => None,
        }
    })
}

fn check_merge_status(items: &[UseItemInfo]) -> Result<()> {
    for i in 1..items.len() {
        let prev = &items[i - 1];
        let curr = &items[i];

        if can_merge(prev, curr) {
            if let (Some(prev_root), Some(curr_root)) =
                (get_path_root(&prev.tree), get_path_root(&curr.tree))
            {
                if prev_root == curr_root {
                    bail!(
                        "Line {}: Imports can be merged. `use {}...` should be merged with the previous line.",
                        curr.span.start().line,
                        curr_root
                    );
                }
            }
        }
    }
    Ok(())
}

fn get_path_root(tree: &UseTree) -> Option<String> {
    match tree {
        UseTree::Path(p) => Some(p.ident.to_string()),
        _ => None,
    }
}

fn can_merge(prev: &UseItemInfo, curr: &UseItemInfo) -> bool {
    prev.attrs.is_empty()
        && curr.attrs.is_empty()
        && prev.category == curr.category
        && curr.span.start().line == prev.span.end().line + 1
}

fn intra_group_out_of_order(prev: &UseItemInfo, curr: &UseItemInfo) -> bool {
    curr.attrs.is_empty()
        && prev.attrs.is_empty()
        && curr.category == prev.category
        && format_visibility(&curr.visibility) == format_visibility(&prev.visibility)
        && curr.sort_key < prev.sort_key
}

fn find_local_modules(ast: &File) -> HashSet<String> {
    ast.items
        .iter()
        .filter_map(|item| {
            if let Item::Mod(mod_item) = item {
                Some(mod_item.ident.to_string())
            } else {
                None
            }
        })
        .collect()
}

/// Collect all identifier-path vectors from a `use` item's tree.
/// Returns a Vec of Vecs where each inner Vec is the sequence of idents for a
/// path. Example: for `use a::{b, c::d};` this returns `[["a","b"],
/// ["a","c","d"]]`.
fn collect_use_paths(tree: &UseTree) -> Vec<Vec<&syn::Ident>> {
    let mut paths = Vec::new();
    collect_paths_from_tree(tree, vec![], &mut |_, path_idents| paths.push(path_idents));
    paths
}

fn collect_use_item_lines(use_items: &[&syn::ItemUse]) -> HashSet<usize> {
    // Collect all line numbers occupied by `use` items and their attributes.
    // This ensures that when we replace the imports block we remove the entire
    // original `use` statements including any preceding attributes (e.g.
    // cfg/doc).
    let mut lines = HashSet::new();
    for item in use_items {
        // Include attribute lines attached to the use item.
        for attr in &item.attrs {
            let start = attr.span().start().line;
            let end = attr.span().end().line;
            for ln in start..=end {
                lines.insert(ln);
            }
        }
        // Include the lines spanned by the use item itself.
        let start = item.span().start().line;
        let end = item.span().end().line;
        for ln in start..=end {
            lines.insert(ln);
        }
    }
    lines
}

/// Build a single UseItemInfo from the original use item and the collected
/// paths.
fn build_use_item_info(
    use_item: &syn::ItemUse,
    paths: Vec<Vec<&syn::Ident>>,
    local_mods: &HashSet<String>,
) -> Option<UseItemInfo> {
    if paths.is_empty() {
        return None;
    }
    let category = classify_path(&paths[0], local_mods);
    let sort_key = paths
        .iter()
        .map(|p| {
            p.iter()
                .map(|s| s.to_string())
                .collect::<Vec<_>>()
                .join("::")
        })
        .min()
        .unwrap_or_default();

    Some(UseItemInfo {
        category,
        sort_key,
        span: use_item.span(),
        tree: use_item.tree.clone(),
        visibility: use_item.vis.clone(),
        attrs: use_item.attrs.clone(),
    })
}

fn collect_and_classify_uses(
    items: &[Item],
    local_mods: &HashSet<String>,
) -> Result<Vec<UseItemInfo>> {
    let mut final_items = Vec::new();
    for item in items {
        if let Item::Use(use_item) = item {
            let paths = collect_use_paths(&use_item.tree);
            if let Some(info) = build_use_item_info(use_item, paths, local_mods) {
                final_items.push(info);
            }
        }
    }
    Ok(final_items)
}

fn classify_path<'a>(
    path_segments: &[&'a syn::Ident],
    local_mods: &HashSet<String>,
) -> ImportCategory {
    if let Some(first_seg) = path_segments.first() {
        let first_seg_str = first_seg.to_string();
        match first_seg_str.as_str() {
            "std" | "core" | "alloc" => ImportCategory::Std,
            "crate" => ImportCategory::Crate,
            "super" | "self" => ImportCategory::Local,
            _ if local_mods.contains(&first_seg_str) => ImportCategory::Local,
            _ if first_seg_str
                .chars()
                .next()
                .map_or(false, |c| c.is_ascii_lowercase()) =>
            {
                ImportCategory::Extern
            }
            _ => ImportCategory::Local,
        }
    } else {
        ImportCategory::Extern
    }
}

fn check_group_order(items: &[UseItemInfo]) -> Result<()> {
    for i in 1..items.len() {
        if items[i].attrs.is_empty() && items[i - 1].attrs.is_empty() {
            if items[i].category < items[i - 1].category {
                bail!(
                    "Line {}: Incorrect import group order. `{}` should not come after `{}`.",
                    items[i].span.start().line,
                    items[i].sort_key,
                    items[i - 1].sort_key,
                );
            }
        }
    }
    Ok(())
}

fn check_intra_group_sorting(items: &[UseItemInfo]) -> Result<()> {
    for i in 1..items.len() {
        let prev = &items[i - 1];
        let curr = &items[i];
        if intra_group_out_of_order(prev, curr) {
            bail!(
                "Line {}: Imports within a group are not sorted alphabetically. `{}` should not come after `{}`.",
                curr.span.start().line,
                curr.sort_key,
                prev.sort_key,
            );
        }
    }
    Ok(())
}

fn check_blank_lines(items: &[UseItemInfo]) -> Result<()> {
    for i in 1..items.len() {
        let prev = &items[i - 1];
        let curr = &items[i];

        if prev.attrs.is_empty() && curr.attrs.is_empty() {
            let prev_end_line = prev.span.end().line;
            let curr_start_line = curr.span.start().line;

            if curr.category != prev.category
                || format_visibility(&curr.visibility) != format_visibility(&prev.visibility)
            {
                if curr_start_line != prev_end_line + 2 {
                    bail!(
                        "Line {}: A blank line is required between groups. Incorrect spacing between `{}` and `{}`.",
                        curr.span.start().line,
                        prev.sort_key,
                        curr.sort_key
                    );
                }
            } else {
                if curr_start_line > prev_end_line + 1 {
                    bail!(
                        "Line {}: No blank lines are allowed within the same import group. Incorrect spacing between `{}` and `{}`.",
                        curr.span.start().line,
                        prev.sort_key,
                        curr.sort_key
                    );
                }
            }
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fixing_imports_preserves_macro_reexport_order_and_comments() {
        let source = "use std::path::Path;\n// Keep this note.\nuse std::fmt::Debug;\n\nmacro_rules! local { () => {} }\n\npub(crate) use local;\n";
        let output = fix_imports(source).unwrap();
        let ast = syn::parse_file(&output).unwrap();
        assert!(matches!(&ast.items[0], Item::Use(_)));
        assert!(matches!(&ast.items[1], Item::Macro(_)));
        assert!(matches!(&ast.items[2], Item::Use(_)));
        assert!(output.contains("// Keep this note."));
        let local_mods = find_local_modules(&ast);
        for items in import_blocks(&ast) {
            let imports = collect_and_classify_uses(items, &local_mods).unwrap();
            check_intra_group_sorting(&imports).unwrap();
            check_blank_lines(&imports).unwrap();
        }
    }

    #[test]
    fn md3_imports_are_reported_outside_test_modules_only() {
        let source = "#[cfg(test)]\nmod tests {\n    use crate::md3::text::text;\n}\n\nmod inner {\n    use crate::{boxed::boxed, md3::theme::TextStyle};\n}\n";
        let ast = syn::parse_file(source).unwrap();
        assert_eq!(md3_import_line(&ast.items), Some(7));

        let source = "use crate::modifier::ModifierExt as _;\n#[cfg(all(test, not(target_family = \"wasm\")))]\nuse crate::md3::text::text;\n";
        let ast = syn::parse_file(source).unwrap();
        assert_eq!(md3_import_line(&ast.items), None);
    }

    #[test]
    fn design_system_boundaries_reject_grouped_imports_and_qualified_calls_in_tests() {
        for (source, forbidden, expected) in [
            (
                "use crate::{boxed::boxed, experiment::cupertino::text};",
                &["experiment", "cupertino"][..],
                Some(1),
            ),
            (
                "#[cfg(test)]\nmod tests { fn app() { crate::md3::text::text(\"Label\"); } }",
                &["md3"][..],
                Some(2),
            ),
            (
                "fn app() { tessera_components::experiment::cupertino::text::text(\"Label\"); }",
                &["experiment", "cupertino"][..],
                Some(1),
            ),
            (
                "use crate::{text_shared::text_node, pipelines::text};",
                &["md3"][..],
                None,
            ),
        ] {
            let ast = syn::parse_file(source).unwrap();
            let mut boundary = DesignSystemBoundary {
                forbidden,
                line: None,
            };
            boundary.visit_file(&ast);
            assert_eq!(boundary.line, expected);
        }
    }
}
