//! Compile-time `RenderSlot` and `RenderSlotWith` capture rewriting.
//!
//! Inside `#[tessera]` component bodies, closures passed to `RenderSlot::new`,
//! `RenderSlotWith::new`, or known component slot setters are rewritten into
//! `::__from_captured(captures, move |captures| ...)` calls. This lets the
//! runtime compare captured values via `PartialEq` before invalidating slot
//! readers, while keeping user syntax unchanged.

use std::{
    collections::{HashMap, HashSet},
    env, fs,
    path::Path,
    sync::{Arc, Mutex, OnceLock},
    time::SystemTime,
};

use proc_macro2::{Span, TokenStream, TokenTree};
use quote::{format_ident, quote};
use syn::{
    Block, Expr, ExprCall, ExprClosure, ExprField, ExprMethodCall, Ident, Member, Pat,
    Path as SynPath, Stmt, parse_quote, visit::Visit, visit_mut::VisitMut,
};

const RENDER_SLOTS_MANIFEST_ENV: &str = "TESSERA_RENDER_SLOTS_MANIFEST";

/// Built-in core component slot table used as a fallback when a downstream
/// crate does not run `tessera_build::build()`.
const BUILTIN_SLOTS: &[(&str, &str, &str)] = &[
    // tessera-ui
    ("group", "into_slot", "child"),
    ("layout", "into_slot", "child"),
    ("popup", "into_slot", "child"),
    ("scaled_box", "opt_slot", "child"),
    // tessera-components layout & containers
    ("column", "opt_slot", "children"),
    ("row", "opt_slot", "children"),
    ("boxed", "opt_slot", "children"),
    ("flow_column", "opt_slot", "children"),
    ("flow_row", "opt_slot", "children"),
    ("horizontal_pager", "opt_slot_with", "page_content"),
    ("vertical_pager", "opt_slot_with", "page_content"),
    ("scrollable", "opt_slot", "child"),
    // tessera-components surfaces & glass
    ("surface", "opt_slot", "child"),
    ("glass", "opt_slot", "child"),
    ("glass_group", "opt_slot", "child"),
    ("card", "opt_slot", "content"),
    ("card", "opt_slot", "child"),
    // tessera-components MD3
    ("material_theme", "opt_slot", "child"),
    ("material_theme", "opt_slot", "content"),
    ("app_bar", "opt_slot", "content"),
    ("app_bar_scroll_provider", "opt_slot", "child"),
    ("badge_with_content", "opt_slot", "content"),
    ("badged_box", "opt_slot", "badge"),
    ("badged_box", "opt_slot", "content"),
    ("basic_dialog", "opt_slot", "icon"),
    ("button", "opt_slot", "child"),
    ("button", "opt_slot", "leading_icon"),
    ("button", "opt_slot", "trailing_icon"),
    ("docked_toolbar", "opt_slot", "content"),
    ("floating_toolbar", "opt_slot", "content"),
    ("floating_toolbar", "opt_slot", "leading"),
    ("floating_toolbar", "opt_slot", "trailing"),
    ("menu_anchor", "opt_slot", "anchor_content"),
    ("menu_anchor", "opt_slot_with", "menu_content"),
    (
        "multi_choice_segmented_button_row",
        "opt_slot_with",
        "content",
    ),
    ("navigation_bar", "opt_slot_with", "content"),
    ("navigation_drawer", "opt_slot", "content"),
    ("navigation_rail", "opt_slot", "header"),
    ("navigation_rail", "opt_slot_with", "content"),
    ("pull_refresh", "opt_slot", "child"),
    ("pull_refresh", "opt_slot", "indicator"),
    ("scaffold", "opt_slot", "bottom_bar"),
    ("scaffold", "opt_slot", "content"),
    ("scaffold", "opt_slot", "floating_action_button"),
    ("scaffold", "opt_slot", "snackbar_host"),
    ("scaffold", "opt_slot", "top_bar"),
    ("side_sheet_body", "opt_slot", "content"),
    (
        "single_choice_segmented_button_row",
        "opt_slot_with",
        "content",
    ),
    ("snackbar_host", "opt_slot_with", "snackbar"),
    ("split_button_item", "opt_slot", "content"),
    ("split_button_layout", "opt_slot", "leading_button"),
    ("split_button_layout", "opt_slot", "trailing_button"),
    ("tabs", "opt_slot_with", "content"),
    // tessera-components Cupertino
    ("alert", "opt_slot", "icon"),
    ("button", "opt_slot", "icon"),
    ("button_scope", "opt_slot_with", "child"),
    ("confirmation_dialog", "opt_slot", "icon"),
    ("content_unavailable_view", "opt_slot", "actions"),
    ("content_unavailable_view", "opt_slot", "icon"),
    ("context_menu", "opt_slot", "child"),
    ("context_menu", "opt_slot", "menu"),
    ("control_group", "opt_slot", "content"),
    ("cupertino_theme", "opt_slot", "child"),
    ("disclosure_group", "opt_slot", "content"),
    ("disclosure_group", "opt_slot", "header"),
    ("form", "opt_slot", "content"),
    ("form_section", "opt_slot", "content"),
    ("form_section", "opt_slot", "footer_slot"),
    ("gauge", "opt_slot", "current_value_label"),
    ("gauge", "opt_slot", "label"),
    ("gauge", "opt_slot", "maximum_value_label"),
    ("gauge", "opt_slot", "minimum_value_label"),
    ("grid", "opt_slot", "content"),
    ("group_box", "opt_slot", "child"),
    ("group_box", "opt_slot", "label"),
    ("h_split_view", "opt_slot", "leading"),
    ("h_split_view", "opt_slot", "trailing"),
    ("help", "opt_slot", "child"),
    ("inspector", "opt_slot", "child"),
    ("inspector", "opt_slot", "content"),
    ("label", "opt_slot", "icon"),
    ("labeled_content", "opt_slot", "content"),
    ("list", "opt_slot", "content"),
    ("list_row", "opt_slot", "content"),
    ("list_section", "opt_slot", "content"),
    ("list_section", "opt_slot", "footer_slot"),
    ("menu", "opt_slot", "content"),
    ("menu", "opt_slot", "icon"),
    ("menu_item", "opt_slot", "icon"),
    ("menu_section", "opt_slot", "content"),
    ("navigation_split_view", "opt_slot", "content"),
    ("navigation_split_view", "opt_slot", "detail"),
    ("navigation_split_view", "opt_slot", "sidebar"),
    ("navigation_split_view", "opt_slot", "sidebar_leading"),
    ("navigation_stack", "opt_slot", "actions"),
    ("navigation_stack", "opt_slot", "bottom_accessory"),
    ("navigation_stack", "opt_slot", "content"),
    ("navigation_stack", "opt_slot", "leading"),
    ("navigation_stack", "opt_slot", "search"),
    ("outline_group", "opt_slot_with", "row"),
    ("popover", "opt_slot", "child"),
    ("popover", "opt_slot", "content"),
    ("presentation_host", "opt_slot", "child"),
    ("progress", "opt_slot", "current_value_label"),
    ("progress", "opt_slot", "label"),
    ("progress_view", "opt_slot", "current_value_label"),
    ("progress_view", "opt_slot", "label"),
    ("scroll_view", "opt_slot", "child"),
    ("searchable", "opt_slot", "child"),
    ("searchable", "opt_slot", "suggestions"),
    ("sheet", "opt_slot", "content"),
    ("sheet", "opt_slot", "header"),
    ("slider", "opt_slot", "maximum_value_label"),
    ("slider", "opt_slot", "minimum_value_label"),
    ("stepper", "opt_slot", "label"),
    ("tab_view", "opt_slot_with", "content"),
    ("table", "opt_slot_with", "cell"),
    ("toggle", "opt_slot", "icon"),
    ("toolbar", "opt_slot", "actions"),
    ("toolbar", "opt_slot", "navigation"),
    ("toolbar", "opt_slot", "search"),
    ("toolbar_button", "opt_slot", "icon"),
    ("toolbar_group", "opt_slot", "child"),
    ("toolbar_group", "opt_slot", "content"),
    ("v_split_view", "opt_slot", "bottom"),
    ("v_split_view", "opt_slot", "top"),
];

#[derive(Default)]
struct SlotManifest {
    opt_slots: HashSet<(String, String)>,
    opt_slot_withs: HashSet<(String, String)>,
    into_slots: HashSet<(String, String)>,
    req_slots: HashSet<(String, usize)>,
    req_slot_withs: HashSet<(String, usize)>,
    aliases: HashMap<String, String>,
}

impl SlotManifest {
    fn builtin() -> Self {
        let mut manifest = Self::default();
        for &(fn_name, kind, arg) in BUILTIN_SLOTS {
            manifest.insert_entry(kind, fn_name, arg);
        }
        manifest
    }

    fn insert_entry(&mut self, kind: &str, fn_name: &str, arg: &str) {
        match kind {
            "opt_slot" => {
                self.opt_slots
                    .insert((fn_name.to_string(), arg.to_string()));
            }
            "opt_slot_with" => {
                self.opt_slot_withs
                    .insert((fn_name.to_string(), arg.to_string()));
            }
            "into_slot" => {
                self.into_slots
                    .insert((fn_name.to_string(), arg.to_string()));
            }
            "alias" => {
                self.aliases.insert(fn_name.to_string(), arg.to_string());
            }
            "req_slot" => {
                if let Ok(index) = arg.parse::<usize>() {
                    self.req_slots.insert((fn_name.to_string(), index));
                }
            }
            "req_slot_with" => {
                if let Ok(index) = arg.parse::<usize>() {
                    self.req_slot_withs.insert((fn_name.to_string(), index));
                }
            }
            _ => {}
        }
    }

    fn load_for_current_crate() -> Arc<Self> {
        static CACHE: OnceLock<Mutex<HashMap<String, (Option<SystemTime>, Arc<SlotManifest>)>>> =
            OnceLock::new();
        static BUILTIN_ONLY: OnceLock<Arc<SlotManifest>> = OnceLock::new();

        let Ok(manifest_path) = env::var(RENDER_SLOTS_MANIFEST_ENV) else {
            return Arc::clone(BUILTIN_ONLY.get_or_init(|| Arc::new(Self::builtin())));
        };

        let mtime = fs::metadata(Path::new(&manifest_path))
            .ok()
            .and_then(|meta| meta.modified().ok());

        let cache = CACHE.get_or_init(|| Mutex::new(HashMap::new()));
        if let Ok(guard) = cache.lock()
            && let Some((cached_mtime, cached_manifest)) = guard.get(&manifest_path)
            && *cached_mtime == mtime
        {
            return Arc::clone(cached_manifest);
        }

        let mut manifest = Self::builtin();
        if let Ok(content) = fs::read_to_string(&manifest_path) {
            for line in content.lines() {
                let mut parts = line.split('\t');
                if let (Some(kind), Some(fn_name), Some(arg)) =
                    (parts.next(), parts.next(), parts.next())
                {
                    manifest.insert_entry(kind, fn_name, arg);
                }
            }
        }

        let manifest = Arc::new(manifest);
        if let Ok(mut guard) = cache.lock() {
            guard.insert(manifest_path, (mtime, Arc::clone(&manifest)));
        }
        manifest
    }
}

pub(crate) fn rewrite_render_slot_captures(
    block: &mut Block,
    initial_params: &[Ident],
    crate_path: &SynPath,
) {
    let manifest = SlotManifest::load_for_current_crate();
    let mut scope = ScopeStack::default();
    scope.push_frame();
    if let Some(initial) = scope.frames.last_mut() {
        for ident in initial_params {
            initial.insert(ident.to_string());
        }
    }

    let mut rewriter = SlotCaptureRewriter {
        manifest: &manifest,
        crate_path,
        scope,
    };
    rewriter.visit_block_mut(block);
}

#[derive(Default)]
struct ScopeStack {
    frames: Vec<HashSet<String>>,
    builder_frames: Vec<HashMap<String, String>>,
    alias_frames: Vec<HashMap<String, String>>,
}

impl ScopeStack {
    fn push_frame(&mut self) {
        self.frames.push(HashSet::new());
        self.builder_frames.push(HashMap::new());
        self.alias_frames.push(HashMap::new());
    }

    fn pop_frame(&mut self) {
        self.frames.pop();
        self.builder_frames.pop();
        self.alias_frames.pop();
    }

    fn bind_pat(&mut self, pat: &Pat) {
        if let Some(frame) = self.frames.last_mut() {
            collect_pat_bindings(pat, frame);
        }
    }

    fn bind_builder(&mut self, var: String, component: String) {
        if let Some(frame) = self.builder_frames.last_mut() {
            frame.insert(var, component);
        }
    }

    fn clear_builder(&mut self, var: &str) {
        if let Some(frame) = self.builder_frames.last_mut() {
            frame.remove(var);
        }
    }

    fn builder_component(&self, var: &str) -> Option<&str> {
        for frame in self.builder_frames.iter().rev() {
            if let Some(comp) = frame.get(var) {
                return Some(comp.as_str());
            }
        }
        None
    }

    fn bind_alias(&mut self, alias: String, orig: String) {
        if let Some(frame) = self.alias_frames.last_mut() {
            frame.insert(alias, orig);
        }
    }

    fn resolve_alias<'a>(&'a self, name: &'a str, manifest: &'a SlotManifest) -> &'a str {
        for frame in self.alias_frames.iter().rev() {
            if let Some(orig) = frame.get(name) {
                return orig.as_str();
            }
        }
        manifest
            .aliases
            .get(name)
            .map(String::as_str)
            .unwrap_or(name)
    }

    fn contains(&self, name: &str) -> bool {
        self.frames.iter().rev().any(|frame| frame.contains(name))
    }
}

fn collect_pat_bindings(pat: &Pat, out: &mut HashSet<String>) {
    match pat {
        Pat::Ident(pat_ident) => {
            let name = pat_ident.ident.to_string();
            let is_unit_variant = pat_ident.by_ref.is_none()
                && pat_ident.mutability.is_none()
                && pat_ident.subpat.is_none()
                && name.starts_with(|c: char| c.is_ascii_uppercase());
            if name != "_" && !is_unit_variant {
                out.insert(name);
            }
            if let Some((_, subpat)) = &pat_ident.subpat {
                collect_pat_bindings(subpat, out);
            }
        }
        Pat::Tuple(pat_tuple) => {
            for elem in &pat_tuple.elems {
                collect_pat_bindings(elem, out);
            }
        }
        Pat::TupleStruct(pat_ts) => {
            for elem in &pat_ts.elems {
                collect_pat_bindings(elem, out);
            }
        }
        Pat::Struct(pat_struct) => {
            for field in &pat_struct.fields {
                collect_pat_bindings(&field.pat, out);
            }
        }
        Pat::Slice(pat_slice) => {
            for elem in &pat_slice.elems {
                collect_pat_bindings(elem, out);
            }
        }
        Pat::Reference(pat_ref) => collect_pat_bindings(&pat_ref.pat, out),
        Pat::Or(pat_or) => {
            for case in &pat_or.cases {
                collect_pat_bindings(case, out);
            }
        }
        Pat::Type(pat_type) => collect_pat_bindings(&pat_type.pat, out),
        Pat::Paren(pat_paren) => collect_pat_bindings(&pat_paren.pat, out),
        Pat::Guard(pat_guard) => collect_pat_bindings(&pat_guard.pat, out),
        _ => {}
    }
}

/// A captured expression path rooted at an outer local variable: either the
/// bare variable itself (`fields` empty) or a disjoint field chain like
/// `theme.typography.label_large`.
#[derive(Clone, Debug, Eq, Hash, PartialEq)]
struct CaptureKey {
    root: String,
    fields: Vec<String>,
}

impl CaptureKey {
    fn is_strict_prefix_of(&self, other: &Self) -> bool {
        self.root == other.root
            && self.fields.len() < other.fields.len()
            && other.fields.starts_with(&self.fields)
    }
}

struct CaptureSpec {
    key: CaptureKey,
    expr: TokenStream,
    binding: Ident,
}

fn member_key(member: &Member) -> String {
    match member {
        Member::Named(ident) => ident.to_string(),
        Member::Unnamed(index) => index.index.to_string(),
    }
}

fn extract_field_chain(expr: &Expr) -> Option<(Ident, Vec<Member>)> {
    let mut members = Vec::new();
    let mut current = expr;
    while let Expr::Field(ef) = current {
        members.push(ef.member.clone());
        current = &ef.base;
    }
    if let Expr::Path(ep) = current
        && ep.qself.is_none()
        && ep.path.leading_colon.is_none()
        && ep.path.segments.len() == 1
        && ep.path.segments[0].arguments.is_none()
    {
        members.reverse();
        return Some((ep.path.segments[0].ident.clone(), members));
    }
    None
}

fn field_chain_tokens(root: &Ident, members: &[Member]) -> TokenStream {
    quote!(#root #(.#members)*)
}

struct FreeVarCollector<'a> {
    outer_scope: &'a ScopeStack,
    inner_scope: ScopeStack,
    inner_bindings: HashSet<String>,
    seen: HashSet<CaptureKey>,
    raw_captures: Vec<(CaptureKey, Ident, Vec<Member>)>,
}

impl<'a> FreeVarCollector<'a> {
    fn new(outer_scope: &'a ScopeStack, initial_inner: &[&Pat]) -> Self {
        let mut inner_scope = ScopeStack::default();
        inner_scope.push_frame();
        let mut inner_bindings = HashSet::new();
        for pat in initial_inner {
            inner_scope.bind_pat(pat);
            collect_pat_bindings(pat, &mut inner_bindings);
        }
        Self {
            outer_scope,
            inner_scope,
            inner_bindings,
            seen: HashSet::new(),
            raw_captures: Vec::new(),
        }
    }

    fn bind_inner_pat(&mut self, pat: &Pat) {
        self.inner_scope.bind_pat(pat);
        collect_pat_bindings(pat, &mut self.inner_bindings);
    }

    fn visit_condition(&mut self, expr: &Expr) {
        match expr {
            Expr::Binary(binary) if matches!(binary.op, syn::BinOp::And(_)) => {
                self.visit_condition(&binary.left);
                self.visit_condition(&binary.right);
            }
            Expr::Let(expr_let) => {
                self.visit_expr(&expr_let.expr);
                self.bind_inner_pat(&expr_let.pat);
            }
            Expr::Paren(paren) => self.visit_condition(&paren.expr),
            Expr::Group(group) => self.visit_condition(&group.expr),
            _ => self.visit_expr(expr),
        }
    }

    fn record_if_outer(&mut self, ident: &Ident, members: Vec<Member>) {
        let name = ident.to_string();
        if !self.inner_scope.contains(&name) && self.outer_scope.contains(&name) {
            let fields = members.iter().map(member_key).collect();
            let key = CaptureKey { root: name, fields };
            if self.seen.insert(key.clone()) {
                self.raw_captures.push((key, ident.clone(), members));
            }
        }
    }

    fn finalize(self) -> Vec<CaptureSpec> {
        // Drop any field path covered by a shorter prefix (including bare root).
        let keys: Vec<&CaptureKey> = self.raw_captures.iter().map(|(k, _, _)| k).collect();
        let mut reserved = self.inner_bindings;
        for frame in &self.outer_scope.frames {
            reserved.extend(frame.iter().cloned());
        }
        let mut specs = Vec::new();
        let mut synthetic_index = 0usize;
        for (key, root_ident, members) in &self.raw_captures {
            if keys.iter().any(|other| other.is_strict_prefix_of(key)) {
                continue;
            }
            let (expr, binding) = if members.is_empty() {
                (quote!(#root_ident), root_ident.clone())
            } else {
                let expr = field_chain_tokens(root_ident, members);
                let binding = loop {
                    let candidate = format!("__tessera_cap_{synthetic_index}");
                    synthetic_index += 1;
                    if reserved.insert(candidate.clone()) {
                        break Ident::new(&candidate, root_ident.span());
                    }
                };
                (expr, binding)
            };
            specs.push(CaptureSpec {
                key: key.clone(),
                expr,
                binding,
            });
        }
        specs
    }

    fn scan_macro_tokens(&mut self, tokens: TokenStream) {
        let list: Vec<TokenTree> = tokens.into_iter().collect();
        for idx in 0..list.len() {
            match &list[idx] {
                TokenTree::Group(group) => self.scan_macro_tokens(group.stream()),
                TokenTree::Ident(ident) => {
                    let prev_is_dot_or_colon = idx > 0
                        && matches!(
                            &list[idx - 1],
                            TokenTree::Punct(p) if p.as_char() == '.' || p.as_char() == ':'
                        );
                    let next_is_bang_or_colon = idx + 1 < list.len()
                        && matches!(
                            &list[idx + 1],
                            TokenTree::Punct(p) if p.as_char() == '!' || p.as_char() == ':'
                        );
                    if !prev_is_dot_or_colon && !next_is_bang_or_colon {
                        self.record_if_outer(ident, Vec::new());
                    }
                }
                TokenTree::Literal(lit) => {
                    if let Ok(lit_str) =
                        syn::parse2::<syn::LitStr>(TokenTree::Literal(lit.clone()).into())
                    {
                        self.scan_format_literal(&lit_str);
                    }
                }
                _ => {}
            }
        }
    }
    /// Scans Rust 2021+ implicit format arguments (`"{name}"`, `"{name:?}"`,
    /// `"{:width$}"`) inside string literals passed to macros.
    fn scan_format_literal(&mut self, lit_str: &syn::LitStr) {
        let value = lit_str.value();
        let bytes = value.as_bytes();
        let mut i = 0;
        while i < bytes.len() {
            if bytes[i] == b'{' {
                if i + 1 < bytes.len() && bytes[i + 1] == b'{' {
                    i += 2;
                    continue;
                }
                let start = i + 1;
                let Some(rel_end) = value[start..].find('}') else {
                    break;
                };
                let inside = &value[start..start + rel_end];
                let (arg, spec) = inside.split_once(':').unwrap_or((inside, ""));
                if !arg.is_empty()
                    && !arg.bytes().all(|b| b.is_ascii_digit())
                    && let Ok(mut ident) = syn::parse_str::<Ident>(arg)
                {
                    ident.set_span(lit_str.span());
                    self.record_if_outer(&ident, Vec::new());
                }
                // Width/precision parameters in format specifiers: `{:width$}`, `{:.prec$}`.
                let spec_bytes = spec.as_bytes();
                let mut j = 0;
                while j < spec_bytes.len() {
                    if spec_bytes[j].is_ascii_alphabetic() || spec_bytes[j] == b'_' {
                        let word_start = j;
                        while j < spec_bytes.len()
                            && (spec_bytes[j].is_ascii_alphanumeric() || spec_bytes[j] == b'_')
                        {
                            j += 1;
                        }
                        if j < spec_bytes.len()
                            && spec_bytes[j] == b'$'
                            && let Ok(mut ident) = syn::parse_str::<Ident>(&spec[word_start..j])
                        {
                            ident.set_span(lit_str.span());
                            self.record_if_outer(&ident, Vec::new());
                        }
                    } else {
                        j += 1;
                    }
                }
                i = start + rel_end + 1;
            } else if bytes[i] == b'}' {
                if i + 1 < bytes.len() && bytes[i + 1] == b'}' {
                    i += 2;
                } else {
                    i += 1;
                }
            } else {
                i += 1;
            }
        }
    }
}

impl<'ast> Visit<'ast> for FreeVarCollector<'_> {
    fn visit_block(&mut self, block: &'ast Block) {
        self.inner_scope.push_frame();
        for stmt in &block.stmts {
            match stmt {
                Stmt::Local(local) => {
                    if let Some(init) = &local.init {
                        self.visit_expr(&init.expr);
                        if let Some((_, diverge)) = &init.diverge {
                            self.visit_expr(diverge);
                        }
                    }
                    self.bind_inner_pat(&local.pat);
                }
                Stmt::Item(_) => {}
                Stmt::Expr(expr, _) => self.visit_expr(expr),
                Stmt::Macro(stmt_macro) => self.scan_macro_tokens(stmt_macro.mac.tokens.clone()),
            }
        }
        self.inner_scope.pop_frame();
    }

    fn visit_expr_field(&mut self, expr_field: &'ast ExprField) {
        let expr = Expr::Field(expr_field.clone());
        if let Some((root, members)) = extract_field_chain(&expr)
            && !self.inner_scope.contains(&root.to_string())
            && self.outer_scope.contains(&root.to_string())
        {
            self.record_if_outer(&root, members);
            return;
        }
        syn::visit::visit_expr_field(self, expr_field);
    }

    fn visit_expr_path(&mut self, expr_path: &'ast syn::ExprPath) {
        if expr_path.qself.is_none()
            && expr_path.path.leading_colon.is_none()
            && expr_path.path.segments.len() == 1
            && expr_path.path.segments[0].arguments.is_none()
        {
            self.record_if_outer(&expr_path.path.segments[0].ident, Vec::new());
        }
        syn::visit::visit_expr_path(self, expr_path);
    }

    fn visit_expr_macro(&mut self, expr_macro: &'ast syn::ExprMacro) {
        self.scan_macro_tokens(expr_macro.mac.tokens.clone());
    }

    fn visit_expr_for_loop(&mut self, for_loop: &'ast syn::ExprForLoop) {
        self.visit_expr(&for_loop.expr);
        self.inner_scope.push_frame();
        self.bind_inner_pat(&for_loop.pat);
        self.visit_block(&for_loop.body);
        self.inner_scope.pop_frame();
    }

    fn visit_expr_if(&mut self, expr_if: &'ast syn::ExprIf) {
        self.inner_scope.push_frame();
        self.visit_condition(&expr_if.cond);
        self.visit_block(&expr_if.then_branch);
        self.inner_scope.pop_frame();
        if let Some((_, else_branch)) = &expr_if.else_branch {
            self.visit_expr(else_branch);
        }
    }

    fn visit_expr_while(&mut self, expr_while: &'ast syn::ExprWhile) {
        self.inner_scope.push_frame();
        self.visit_condition(&expr_while.cond);
        self.visit_block(&expr_while.body);
        self.inner_scope.pop_frame();
    }

    fn visit_expr_match(&mut self, expr_match: &'ast syn::ExprMatch) {
        self.visit_expr(&expr_match.expr);
        for arm in &expr_match.arms {
            self.inner_scope.push_frame();
            if let Pat::Guard(pat_guard) = &arm.pat {
                self.bind_inner_pat(&pat_guard.pat);
                self.visit_expr(&pat_guard.guard);
            } else {
                self.bind_inner_pat(&arm.pat);
            }
            self.visit_expr(&arm.body);
            self.inner_scope.pop_frame();
        }
    }

    fn visit_expr_closure(&mut self, closure: &'ast ExprClosure) {
        self.inner_scope.push_frame();
        for input in &closure.inputs {
            self.bind_inner_pat(input);
        }
        self.visit_expr(&closure.body);
        self.inner_scope.pop_frame();
    }

    fn visit_item(&mut self, _: &'ast syn::Item) {}
}

/// Replaces captured field-chain expressions (`theme.typography.label_large`)
/// inside the rewritten closure body with their synthetic capture parameter
/// bindings (`__tessera_cap_0`), respecting inner shadowing.
struct FieldCaptureReplacer<'a> {
    replacements: &'a HashMap<CaptureKey, Ident>,
    inner_scope: ScopeStack,
}

impl<'a> FieldCaptureReplacer<'a> {
    fn new(replacements: &'a HashMap<CaptureKey, Ident>, initial_inner: &[&Pat]) -> Self {
        let mut inner_scope = ScopeStack::default();
        inner_scope.push_frame();
        for pat in initial_inner {
            inner_scope.bind_pat(pat);
        }
        Self {
            replacements,
            inner_scope,
        }
    }

    fn visit_condition(&mut self, expr: &mut Expr) {
        match expr {
            Expr::Binary(binary) if matches!(binary.op, syn::BinOp::And(_)) => {
                self.visit_condition(&mut binary.left);
                self.visit_condition(&mut binary.right);
            }
            Expr::Let(expr_let) => {
                self.visit_expr_mut(&mut expr_let.expr);
                self.inner_scope.bind_pat(&expr_let.pat);
            }
            Expr::Paren(paren) => self.visit_condition(&mut paren.expr),
            Expr::Group(group) => self.visit_condition(&mut group.expr),
            _ => self.visit_expr_mut(expr),
        }
    }
}

impl VisitMut for FieldCaptureReplacer<'_> {
    fn visit_block_mut(&mut self, block: &mut Block) {
        self.inner_scope.push_frame();
        for stmt in &mut block.stmts {
            match stmt {
                Stmt::Local(local) => {
                    if let Some(init) = &mut local.init {
                        self.visit_expr_mut(&mut init.expr);
                        if let Some((_, diverge)) = &mut init.diverge {
                            self.visit_expr_mut(diverge);
                        }
                    }
                    self.inner_scope.bind_pat(&local.pat);
                }
                Stmt::Item(_) => {}
                Stmt::Expr(expr, _) => self.visit_expr_mut(expr),
                Stmt::Macro(_) => {}
            }
        }
        self.inner_scope.pop_frame();
    }

    fn visit_expr_mut(&mut self, expr: &mut Expr) {
        if matches!(expr, Expr::Field(_))
            && let Some((root, members)) = extract_field_chain(expr)
        {
            let root_name = root.to_string();
            if !self.inner_scope.contains(&root_name) {
                let fields: Vec<String> = members.iter().map(member_key).collect();
                let key = CaptureKey {
                    root: root_name,
                    fields,
                };
                if let Some(binding) = self.replacements.get(&key) {
                    *expr = parse_quote!(#binding);
                    return;
                }
            }
        }
        syn::visit_mut::visit_expr_mut(self, expr);
    }

    fn visit_expr_for_loop_mut(&mut self, for_loop: &mut syn::ExprForLoop) {
        self.visit_expr_mut(&mut for_loop.expr);
        self.inner_scope.push_frame();
        self.inner_scope.bind_pat(&for_loop.pat);
        self.visit_block_mut(&mut for_loop.body);
        self.inner_scope.pop_frame();
    }

    fn visit_expr_if_mut(&mut self, expr_if: &mut syn::ExprIf) {
        self.inner_scope.push_frame();
        self.visit_condition(&mut expr_if.cond);
        self.visit_block_mut(&mut expr_if.then_branch);
        self.inner_scope.pop_frame();
        if let Some((_, else_branch)) = &mut expr_if.else_branch {
            self.visit_expr_mut(else_branch);
        }
    }

    fn visit_expr_while_mut(&mut self, expr_while: &mut syn::ExprWhile) {
        self.inner_scope.push_frame();
        self.visit_condition(&mut expr_while.cond);
        self.visit_block_mut(&mut expr_while.body);
        self.inner_scope.pop_frame();
    }

    fn visit_expr_match_mut(&mut self, expr_match: &mut syn::ExprMatch) {
        self.visit_expr_mut(&mut expr_match.expr);
        for arm in &mut expr_match.arms {
            self.inner_scope.push_frame();
            if let Pat::Guard(pat_guard) = &mut arm.pat {
                self.inner_scope.bind_pat(&pat_guard.pat);
                self.visit_expr_mut(&mut pat_guard.guard);
            } else {
                self.inner_scope.bind_pat(&arm.pat);
            }
            self.visit_expr_mut(&mut arm.body);
            self.inner_scope.pop_frame();
        }
    }

    fn visit_expr_closure_mut(&mut self, closure: &mut ExprClosure) {
        self.inner_scope.push_frame();
        for input in &closure.inputs {
            self.inner_scope.bind_pat(input);
        }
        self.visit_expr_mut(&mut closure.body);
        self.inner_scope.pop_frame();
    }

    fn visit_item_mut(&mut self, _: &mut syn::Item) {}
}

/// Builds a nested tuple of at most 8 elements per level so `Clone` and
/// `PartialEq` hold for arbitrary numbers of captured values.
fn chunked_tuple_tokens(items: &[TokenStream]) -> TokenStream {
    if items.len() <= 8 {
        quote!((#(#items,)*))
    } else {
        let chunks: Vec<TokenStream> = items.chunks(8).map(chunked_tuple_tokens).collect();
        quote!((#(#chunks,)*))
    }
}

struct SlotCaptureRewriter<'a> {
    manifest: &'a SlotManifest,
    crate_path: &'a SynPath,
    scope: ScopeStack,
}

impl SlotCaptureRewriter<'_> {
    fn prepare_slot_closure(&self, closure: &ExprClosure, is_with: bool) -> Option<(Expr, Expr)> {
        if closure.asyncness.is_some() || closure.capture.is_none() {
            return None;
        }
        if !is_with && !closure.inputs.is_empty() {
            return None;
        }
        if is_with && closure.inputs.len() != 1 {
            return None;
        }

        let initial_inner: Vec<&Pat> = closure.inputs.iter().collect();
        let mut collector = FreeVarCollector::new(&self.scope, &initial_inner);
        collector.visit_expr(&closure.body);
        let specs = collector.finalize();
        if specs.is_empty() {
            return None;
        }

        let mut body = (*closure.body).clone();

        // Replace disjoint field-chain captures inside `body` with their
        // synthetic parameter bindings.
        let mut field_replacements = HashMap::new();
        for spec in &specs {
            if !spec.key.fields.is_empty() {
                field_replacements.insert(spec.key.clone(), spec.binding.clone());
            }
        }
        if !field_replacements.is_empty() {
            let mut replacer = FieldCaptureReplacer::new(&field_replacements, &initial_inner);
            replacer.visit_expr_mut(&mut body);
        }

        // Recursively rewrite nested RenderSlot closures inside this closure's body.
        let mut nested_scope = ScopeStack::default();
        nested_scope.push_frame();
        if let Some(frame) = nested_scope.frames.last_mut() {
            for spec in &specs {
                frame.insert(spec.binding.to_string());
            }
            for pat in &closure.inputs {
                collect_pat_bindings(pat, frame);
            }
        }
        let mut nested_rewriter = SlotCaptureRewriter {
            manifest: self.manifest,
            crate_path: self.crate_path,
            scope: nested_scope,
        };
        nested_rewriter.visit_expr_mut(&mut body);

        let expr_items: Vec<TokenStream> = specs.iter().map(|s| s.expr.clone()).collect();
        let pat_items: Vec<TokenStream> = specs
            .iter()
            .map(|s| {
                let b = &s.binding;
                quote!(#b)
            })
            .collect();
        let expr_tuple = chunked_tuple_tokens(&expr_items);
        let pat_tuple = chunked_tuple_tokens(&pat_items);
        let output = &closure.output;

        let captures_expr: Expr = parse_quote!(#expr_tuple);
        let closure_expr: Expr = if is_with {
            let Some(arg_pat) = closure.inputs.first() else {
                return None;
            };
            parse_quote!(move |#pat_tuple, #arg_pat| #output #body)
        } else {
            parse_quote!(move |#pat_tuple| #output #body)
        };
        Some((captures_expr, closure_expr))
    }

    fn rewrite_slot_closure(
        &self,
        closure: &ExprClosure,
        ctor_path: TokenStream,
        ctor_method_span: Span,
        is_with: bool,
    ) -> Option<Expr> {
        let (captures_expr, closure_expr) = self.prepare_slot_closure(closure, is_with)?;
        let from_captured = Ident::new("__from_captured", ctor_method_span);
        Some(parse_quote! {
            #ctor_path::#from_captured(#captures_expr, #closure_expr)
        })
    }

    fn visit_condition_mut(&mut self, expr: &mut Expr) {
        match expr {
            Expr::Binary(binary) if matches!(binary.op, syn::BinOp::And(_)) => {
                self.visit_condition_mut(&mut binary.left);
                self.visit_condition_mut(&mut binary.right);
            }
            Expr::Let(expr_let) => {
                self.visit_expr_mut(&mut expr_let.expr);
                self.scope.bind_pat(&expr_let.pat);
            }
            Expr::Paren(paren) => self.visit_condition_mut(&mut paren.expr),
            Expr::Group(group) => self.visit_condition_mut(&mut group.expr),
            _ => self.visit_expr_mut(expr),
        }
    }

    fn try_rewrite_explicit_ctor_call(&mut self, call: &mut ExprCall) -> Option<Expr> {
        if call.args.len() != 1 {
            return None;
        }
        let Expr::Path(func_path) = call.func.as_ref() else {
            return None;
        };
        let segs = &func_path.path.segments;
        if segs.len() < 2 {
            return None;
        }
        let last = &segs[segs.len() - 1];
        let prev = &segs[segs.len() - 2];
        if last.ident != "new" {
            return None;
        }
        let is_with = if prev.ident == "RenderSlot" {
            false
        } else if prev.ident == "RenderSlotWith" {
            true
        } else {
            return None;
        };

        let Expr::Closure(closure) = &call.args[0] else {
            return None;
        };

        let mut prefix = func_path.path.clone();
        prefix.segments.pop();
        prefix.segments.pop_punct();
        let ctor_path = quote!(#prefix);
        self.rewrite_slot_closure(closure, ctor_path, last.ident.span(), is_with)
    }
}

fn collect_local_use_aliases(tree: &syn::UseTree, scope: &mut ScopeStack) {
    match tree {
        syn::UseTree::Path(path) => collect_local_use_aliases(&path.tree, scope),
        syn::UseTree::Group(group) => {
            for item in &group.items {
                collect_local_use_aliases(item, scope);
            }
        }
        syn::UseTree::Rename(rename) => {
            let orig = rename.ident.to_string();
            let alias = rename.rename.to_string();
            if alias != "_" && alias != orig {
                scope.bind_alias(alias, orig);
            }
        }
        _ => {}
    }
}

fn root_call_fn_name(
    mut expr: &Expr,
    scope: &ScopeStack,
    manifest: &SlotManifest,
) -> Option<String> {
    loop {
        match expr {
            Expr::MethodCall(mc) => expr = &mc.receiver,
            Expr::Call(call) => {
                if let Expr::Path(path) = call.func.as_ref() {
                    let raw = path.path.segments.last()?.ident.to_string();
                    return Some(scope.resolve_alias(&raw, manifest).to_string());
                }
                return None;
            }
            Expr::Path(path)
                if path.qself.is_none()
                    && path.path.leading_colon.is_none()
                    && path.path.segments.len() == 1
                    && path.path.segments[0].arguments.is_none() =>
            {
                let var = path.path.segments[0].ident.to_string();
                return scope.builder_component(&var).map(str::to_string);
            }
            Expr::If(expr_if) => {
                if let Some(Stmt::Expr(tail, None)) = expr_if.then_branch.stmts.last() {
                    expr = tail;
                } else {
                    return None;
                }
            }
            Expr::Block(expr_block) => {
                if let Some(Stmt::Expr(tail, None)) = expr_block.block.stmts.last() {
                    expr = tail;
                } else {
                    return None;
                }
            }
            Expr::Paren(paren) => expr = &paren.expr,
            Expr::Group(group) => expr = &group.expr,
            _ => return None,
        }
    }
}

impl VisitMut for SlotCaptureRewriter<'_> {
    fn visit_block_mut(&mut self, block: &mut Block) {
        self.scope.push_frame();
        for stmt in &mut block.stmts {
            match stmt {
                Stmt::Local(local) => {
                    let mut bound_component = None;
                    if let Some(init) = &mut local.init {
                        self.visit_expr_mut(&mut init.expr);
                        bound_component = root_call_fn_name(&init.expr, &self.scope, self.manifest);
                        if let Some((_, diverge)) = &mut init.diverge {
                            self.visit_expr_mut(diverge);
                        }
                    }
                    self.scope.bind_pat(&local.pat);
                    if let Pat::Ident(pat_ident) = &local.pat {
                        let var_name = pat_ident.ident.to_string();
                        if var_name != "_" {
                            if let Some(component) = bound_component {
                                self.scope.bind_builder(var_name, component);
                            } else {
                                self.scope.clear_builder(&var_name);
                            }
                        }
                    }
                }
                Stmt::Item(syn::Item::Use(item_use)) => {
                    collect_local_use_aliases(&item_use.tree, &mut self.scope);
                }
                Stmt::Item(_) => {}
                Stmt::Expr(expr, _) => self.visit_expr_mut(expr),
                Stmt::Macro(_) => {}
            }
        }
        self.scope.pop_frame();
    }

    fn visit_expr_mut(&mut self, expr: &mut Expr) {
        if let Expr::Call(call) = expr
            && let Some(rewritten) = self.try_rewrite_explicit_ctor_call(call)
        {
            *expr = rewritten;
            return;
        }
        syn::visit_mut::visit_expr_mut(self, expr);
    }

    fn visit_expr_call_mut(&mut self, call: &mut ExprCall) {
        self.visit_expr_mut(&mut call.func);
        let fn_name = match call.func.as_ref() {
            Expr::Path(path) => path.path.segments.last().map(|s| {
                self.scope
                    .resolve_alias(&s.ident.to_string(), self.manifest)
                    .to_string()
            }),
            _ => None,
        };
        let crate_path = self.crate_path;
        for (idx, arg) in call.args.iter_mut().enumerate() {
            if let Some(ref name) = fn_name {
                let key = (name.clone(), idx);
                let has_req_slot = self.manifest.req_slots.contains(&key);
                let has_req_slot_with = self.manifest.req_slot_withs.contains(&key);
                if (has_req_slot || has_req_slot_with)
                    && let Expr::Closure(closure) = arg
                {
                    let is_with = if has_req_slot && closure.inputs.is_empty() {
                        false
                    } else if has_req_slot_with && closure.inputs.len() == 1 {
                        true
                    } else {
                        has_req_slot_with && !has_req_slot
                    };
                    let ctor_path = if is_with {
                        quote!(#crate_path::RenderSlotWith)
                    } else {
                        quote!(#crate_path::RenderSlot)
                    };
                    if let Some(rewritten) =
                        self.rewrite_slot_closure(closure, ctor_path, Span::call_site(), is_with)
                    {
                        *arg = rewritten;
                        continue;
                    }
                }
            }
            self.visit_expr_mut(arg);
        }
    }

    fn visit_expr_method_call_mut(&mut self, mc: &mut ExprMethodCall) {
        self.visit_expr_mut(&mut mc.receiver);

        if mc.args.len() == 1
            && let Some(root_fn) = root_call_fn_name(&mc.receiver, &self.scope, self.manifest)
        {
            let method_name = mc.method.to_string();
            let key = (root_fn, method_name);
            let has_opt_slot = self.manifest.opt_slots.contains(&key);
            let has_opt_slot_with = self.manifest.opt_slot_withs.contains(&key);
            let is_into_slot =
                !has_opt_slot && !has_opt_slot_with && self.manifest.into_slots.contains(&key);

            if (has_opt_slot || has_opt_slot_with)
                && let Expr::Closure(closure) = &mc.args[0]
            {
                let is_with = if has_opt_slot && closure.inputs.is_empty() {
                    false
                } else if has_opt_slot_with && closure.inputs.len() == 1 {
                    true
                } else {
                    has_opt_slot_with && !has_opt_slot
                };
                if let Some((captures_expr, closure_expr)) =
                    self.prepare_slot_closure(closure, is_with)
                {
                    let span: Span = mc.method.span();
                    mc.method = format_ident!("__tessera_captured_{}", mc.method, span = span);
                    mc.args.clear();
                    mc.args.push(captures_expr);
                    mc.args.push(closure_expr);
                    return;
                }
            }
            if is_into_slot
                && let Expr::Closure(closure) = &mc.args[0]
                && let Some(rewritten) = self.rewrite_slot_closure(
                    closure,
                    {
                        let crate_path = self.crate_path;
                        quote!(#crate_path::RenderSlot)
                    },
                    mc.method.span(),
                    false,
                )
            {
                mc.args[0] = rewritten;
                return;
            }
        }

        for arg in &mut mc.args {
            self.visit_expr_mut(arg);
        }
    }

    fn visit_expr_for_loop_mut(&mut self, for_loop: &mut syn::ExprForLoop) {
        self.visit_expr_mut(&mut for_loop.expr);
        self.scope.push_frame();
        self.scope.bind_pat(&for_loop.pat);
        self.visit_block_mut(&mut for_loop.body);
        self.scope.pop_frame();
    }

    fn visit_expr_if_mut(&mut self, expr_if: &mut syn::ExprIf) {
        self.scope.push_frame();
        self.visit_condition_mut(&mut expr_if.cond);
        self.visit_block_mut(&mut expr_if.then_branch);
        self.scope.pop_frame();
        if let Some((_, else_branch)) = &mut expr_if.else_branch {
            self.visit_expr_mut(else_branch);
        }
    }

    fn visit_expr_while_mut(&mut self, expr_while: &mut syn::ExprWhile) {
        self.scope.push_frame();
        self.visit_condition_mut(&mut expr_while.cond);
        self.visit_block_mut(&mut expr_while.body);
        self.scope.pop_frame();
    }

    fn visit_expr_match_mut(&mut self, expr_match: &mut syn::ExprMatch) {
        self.visit_expr_mut(&mut expr_match.expr);
        for arm in &mut expr_match.arms {
            self.scope.push_frame();
            if let Pat::Guard(pat_guard) = &mut arm.pat {
                self.scope.bind_pat(&pat_guard.pat);
                self.visit_expr_mut(&mut pat_guard.guard);
            } else {
                self.scope.bind_pat(&arm.pat);
            }
            self.visit_expr_mut(&mut arm.body);
            self.scope.pop_frame();
        }
    }

    fn visit_expr_closure_mut(&mut self, closure: &mut ExprClosure) {
        self.scope.push_frame();
        for input in &closure.inputs {
            self.scope.bind_pat(input);
        }
        self.visit_expr_mut(&mut closure.body);
        self.scope.pop_frame();
    }

    fn visit_item_mut(&mut self, _: &mut syn::Item) {}
}

#[cfg(test)]
mod tests {
    use syn::parse_quote;

    use super::*;

    #[test]
    fn collects_implicit_format_argument_captures() {
        let mut scope = ScopeStack::default();
        scope.frames.push(
            ["index", "shown", "width", "val", "escaped"]
                .into_iter()
                .map(String::from)
                .collect(),
        );

        let closure: ExprClosure = parse_quote! {
            move || {
                let _a = format!("Item {index}");
                let _b = format!("{{escaped}} {shown:?} {:width$}", val);
                let _c = format!("{0} {unknown}", val);
            }
        };

        let mut collector = FreeVarCollector::new(&scope, &[]);
        collector.visit_expr(&closure.body);
        let captured_names: Vec<String> = collector
            .finalize()
            .into_iter()
            .map(|spec| spec.key.root)
            .collect();

        assert_eq!(captured_names, vec!["index", "shown", "width", "val"]);
    }

    fn captured_keys(scope_names: &[&str], body: Expr) -> Vec<(String, Vec<String>)> {
        let mut scope = ScopeStack::default();
        scope
            .frames
            .push(scope_names.iter().map(|name| (*name).to_owned()).collect());
        let mut collector = FreeVarCollector::new(&scope, &[]);
        collector.visit_expr(&body);
        collector
            .finalize()
            .into_iter()
            .map(|spec| (spec.key.root, spec.key.fields))
            .collect()
    }

    #[test]
    fn let_chain_bindings_shadow_outer_names_in_condition_and_branch() {
        let body: Expr = parse_quote! {
            {
                if let Some(theme) = lookup() && theme.flag {
                    consume(theme.value);
                } else {
                    consume(outer.value);
                }
            }
        };
        let keys = captured_keys(&["theme", "outer"], body);
        assert_eq!(
            keys,
            vec![("outer".to_owned(), vec!["value".to_owned()])],
            "let-chain bindings must hide outer fields in the condition and branch"
        );
    }

    #[test]
    fn match_guards_contribute_free_variables() {
        let body: Expr = parse_quote! {
            {
                match item {
                    Some(found) if found == expected => consume(found),
                    _ => {}
                }
            }
        };
        let keys = captured_keys(&["item", "expected"], body);
        let roots: Vec<_> = keys.into_iter().map(|(root, _)| root).collect();
        assert_eq!(roots, vec!["item", "expected"]);
    }

    #[test]
    fn field_replacer_respects_let_chain_and_match_guard_scopes() {
        let mut replacements = HashMap::new();
        replacements.insert(
            CaptureKey {
                root: "theme".to_owned(),
                fields: vec!["flag".to_owned()],
            },
            Ident::new("__tessera_cap_0", Span::call_site()),
        );

        let mut shadowed: Expr = parse_quote! {
            {
                if let Some(theme) = lookup() && theme.flag {
                    consume(theme.value);
                }
            }
        };
        FieldCaptureReplacer::new(&replacements, &[]).visit_expr_mut(&mut shadowed);
        let rendered = quote!(#shadowed).to_string();
        assert!(
            !rendered.contains("__tessera_cap_0"),
            "a let-chain binding must shadow the outer field capture: {rendered}"
        );

        let mut guarded: Expr = parse_quote! {
            {
                match item {
                    Some(value) if value == theme.flag => consume(value),
                    _ => {}
                }
            }
        };
        FieldCaptureReplacer::new(&replacements, &[]).visit_expr_mut(&mut guarded);
        let rendered = quote!(#guarded).to_string();
        assert!(
            rendered.contains("value == __tessera_cap_0"),
            "a match guard must replace captured field chains: {rendered}"
        );
    }

    struct UniqueClosureInputs;

    impl<'ast> syn::visit::Visit<'ast> for UniqueClosureInputs {
        fn visit_expr_closure(&mut self, closure: &'ast ExprClosure) {
            let mut seen = HashSet::new();
            for input in &closure.inputs {
                let mut bindings = HashSet::new();
                collect_pat_bindings(input, &mut bindings);
                for binding in bindings {
                    assert!(
                        seen.insert(binding.clone()),
                        "closure input binds `{binding}` more than once"
                    );
                }
            }
            syn::visit::visit_expr_closure(self, closure);
        }
    }

    #[test]
    fn nested_slot_captures_avoid_outer_and_user_bindings() {
        let mut block: Block = parse_quote! {
            {
                let __tessera_cap_0 = make_token();
                let theme = make_theme();
                surface().child(move || {
                    let entry = make_entry();
                    row().children(move || {
                        render(theme.typography.body, entry.flag, __tessera_cap_0);
                    });
                });
            }
        };
        let crate_path: SynPath = parse_quote!(::tessera_ui);
        rewrite_render_slot_captures(&mut block, &[], &crate_path);

        let tokens = quote!(#block);
        let rendered = tokens.to_string();
        assert!(
            rendered.contains("__tessera_captured_children"),
            "{rendered}"
        );
        let parsed: Block = syn::parse2(tokens).expect("rewritten block parses");
        let mut visitor = UniqueClosureInputs;
        syn::visit::Visit::visit_block(&mut visitor, &parsed);
    }

    #[test]
    fn rewrites_let_bound_builder_layout_child_and_use_alias() {
        let mut block: Block = parse_quote! {
            {
                use md3::surface as my_card;
                let value = 42u32;
                let card = my_card().modifier(m);
                card.child(move || {
                    let _ = value;
                });
                let node = layout(Stack);
                node.child(move || {
                    let _ = value;
                });
            }
        };
        let crate_path: SynPath = parse_quote!(::tessera_ui);
        rewrite_render_slot_captures(&mut block, &[], &crate_path);
        let rendered = quote!(#block).to_string();
        assert!(rendered.contains("__tessera_captured_child"), "{rendered}");
        assert!(
            rendered.contains("RenderSlot :: __from_captured"),
            "{rendered}"
        );
    }
}
