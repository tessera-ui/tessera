type BuildScratch = (
    HashSet<u64>,
    HashSet<u64>,
    Vec<u64>,
    HashSet<u64>,
    Vec<(u64, CallId)>,
    Vec<smallvec::SmallVec<[(u64, CallId); 2]>>,
);

thread_local! {
    static BUILD_SCRATCH: std::cell::RefCell<BuildScratch> =
        std::cell::RefCell::new(Default::default());
}

pub(crate) fn clear_build_scratch() {
    let _ = BUILD_SCRATCH.try_with(|cell| {
        *cell.borrow_mut() = Default::default();
    });
}

use std::{fmt::Write as _, sync::Arc, time::Duration};

use rustc_hash::FxHashSet as HashSet;
use tracing::{debug, instrument};

use crate::{
    component_tree::CallId,
    context::{
        begin_recompose_context_slot_epoch, drop_context_slots_for_instance_logic_ids,
        normalize_context_snapshot, remove_context_read_dependencies,
        reset_context_read_dependencies,
    },
    runtime::{
        TesseraRuntime, begin_frame_component_replay_tracking, begin_frame_layout_dirty_tracking,
        begin_recompose_slot_epoch, drop_slots_for_instance_logic_ids,
        finalize_frame_layout_dirty_tracking, recycle_build_invalidation_set,
        release_retired_replay_snapshots, remove_focus_read_dependencies,
        remove_layout_state_read_dependencies, remove_render_slot_read_dependencies,
        remove_state_read_dependencies, reset_focus_read_dependencies,
        reset_render_slot_read_dependencies, reset_state_read_dependencies,
        take_build_invalidations, with_build_dirty_instance_keys,
        with_replay_scope_in_session_reuse_context, with_single_build_dirty_scope,
    },
    time::Instant,
};

#[cfg(feature = "profiling")]
use crate::context::live_context_slot_instance_logic_ids;
#[cfg(feature = "profiling")]
use crate::profiler::BuildMode;
#[cfg(feature = "profiling")]
use crate::runtime::live_slot_instance_logic_ids;

#[cfg(not(feature = "profiling"))]
use crate::context::live_context_slot_instance_logic_ids;
#[cfg(not(feature = "profiling"))]
use crate::runtime::live_slot_instance_logic_ids;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum BuildTreeMode {
    RootRecompose,
    PartialReplay,
    SkipNoInvalidation,
}

#[derive(Clone, Debug)]
pub(crate) struct BuildTreeResult {
    duration: Duration,
    mode: BuildTreeMode,
    #[cfg(feature = "profiling")]
    partial_replay_nodes: Option<u64>,
    #[cfg(feature = "profiling")]
    total_nodes_before_build: Option<u64>,
    #[cfg(feature = "debug-dirty-overlay")]
    had_invalidations: bool,
    #[cfg(feature = "debug-dirty-overlay")]
    dirty_replay_roots: Vec<u64>,
}

impl BuildTreeResult {
    fn root_recompose(duration: Duration) -> Self {
        Self {
            duration,
            mode: BuildTreeMode::RootRecompose,
            #[cfg(feature = "profiling")]
            partial_replay_nodes: None,
            #[cfg(feature = "profiling")]
            total_nodes_before_build: None,
            #[cfg(feature = "debug-dirty-overlay")]
            had_invalidations: false,
            #[cfg(feature = "debug-dirty-overlay")]
            dirty_replay_roots: Vec::new(),
        }
    }

    #[cfg(not(feature = "profiling"))]
    fn partial_replay(duration: Duration) -> Self {
        Self {
            duration,
            mode: BuildTreeMode::PartialReplay,
            #[cfg(feature = "debug-dirty-overlay")]
            had_invalidations: false,
            #[cfg(feature = "debug-dirty-overlay")]
            dirty_replay_roots: Vec::new(),
        }
    }

    #[cfg(feature = "profiling")]
    fn partial_replay(
        duration: Duration,
        partial_replay_nodes: u64,
        total_nodes_before_build: u64,
    ) -> Self {
        Self {
            duration,
            mode: BuildTreeMode::PartialReplay,
            partial_replay_nodes: Some(partial_replay_nodes),
            total_nodes_before_build: Some(total_nodes_before_build),
            #[cfg(feature = "debug-dirty-overlay")]
            had_invalidations: false,
            #[cfg(feature = "debug-dirty-overlay")]
            dirty_replay_roots: Vec::new(),
        }
    }

    fn skip_no_invalidation() -> Self {
        Self {
            duration: Duration::ZERO,
            mode: BuildTreeMode::SkipNoInvalidation,
            #[cfg(feature = "profiling")]
            partial_replay_nodes: None,
            #[cfg(feature = "profiling")]
            total_nodes_before_build: None,
            #[cfg(feature = "debug-dirty-overlay")]
            had_invalidations: false,
            #[cfg(feature = "debug-dirty-overlay")]
            dirty_replay_roots: Vec::new(),
        }
    }

    #[cfg(feature = "debug-dirty-overlay")]
    fn with_dirty_replay_info(
        mut self,
        had_invalidations: bool,
        dirty_replay_roots: Vec<u64>,
    ) -> Self {
        self.had_invalidations = had_invalidations;
        self.dirty_replay_roots = dirty_replay_roots;
        self
    }

    pub(crate) fn mode(&self) -> BuildTreeMode {
        self.mode
    }

    pub(crate) fn duration(&self) -> Duration {
        self.duration
    }

    pub(crate) fn absorb_retry(&mut self, retry: Self) {
        self.duration += retry.duration;
        self.mode = retry.mode;
        #[cfg(feature = "profiling")]
        {
            self.partial_replay_nodes = retry.partial_replay_nodes;
            self.total_nodes_before_build = retry.total_nodes_before_build;
        }
        #[cfg(feature = "debug-dirty-overlay")]
        {
            self.had_invalidations = retry.had_invalidations;
            self.dirty_replay_roots = retry.dirty_replay_roots;
        }
    }

    #[cfg(feature = "debug-dirty-overlay")]
    pub(crate) fn had_invalidations(&self) -> bool {
        self.had_invalidations
    }

    #[cfg(feature = "debug-dirty-overlay")]
    pub(crate) fn dirty_replay_roots(&self) -> &[u64] {
        &self.dirty_replay_roots
    }

    #[cfg(feature = "profiling")]
    pub(crate) fn partial_replay_nodes(&self) -> Option<u64> {
        self.partial_replay_nodes
    }

    #[cfg(feature = "profiling")]
    pub(crate) fn total_nodes_before_build(&self) -> Option<u64> {
        self.total_nodes_before_build
    }
}

#[cfg(feature = "profiling")]
impl BuildTreeResult {
    pub(crate) fn profiler_build_mode(&self) -> BuildMode {
        match self.mode {
            BuildTreeMode::RootRecompose => BuildMode::RootRecompose,
            BuildTreeMode::PartialReplay => BuildMode::PartialReplay,
            BuildTreeMode::SkipNoInvalidation => BuildMode::SkipNoInvalidation,
        }
    }
}

fn plan_dirty_replay_in(
    component_tree: &mut crate::component_tree::ComponentTree,
    dirty_instance_keys: &Arc<HashSet<u64>>,
    roots: &mut Vec<(u64, CallId)>,
    batches: &mut Vec<smallvec::SmallVec<[(u64, CallId); 2]>>,
) -> Option<Arc<HashSet<u64>>> {
    let all_live = component_tree.plan_dirty_roots(dirty_instance_keys, roots);
    component_tree.group_replay_roots(roots, batches);
    if all_live && roots.len() == dirty_instance_keys.len() {
        return None;
    }
    Some(if all_live {
        Arc::clone(dirty_instance_keys)
    } else {
        Arc::new(
            dirty_instance_keys
                .iter()
                .copied()
                .filter(|&key| component_tree.has_call(key))
                .collect(),
        )
    })
}

fn missing_replay_snapshot_panic_message(instance_key: u64) -> String {
    let mut message = String::new();
    let _ = writeln!(
        message,
        "missing replay snapshot for dirty instance key {instance_key}; this violates replay invariants"
    );

    TesseraRuntime::with(|runtime| {
        let tree = &runtime.component_tree;
        let _ = writeln!(message, "call ancestry (self -> root):");
        let ancestry = tree
            .has_call(instance_key)
            .then_some(instance_key)
            .into_iter()
            .chain(tree.call_ancestors(instance_key));
        for key in ancestry {
            let _ = writeln!(message, "  - {}[key={key}]", tree.call_name(key));
        }
    });

    message
}

struct BuildRootNodeGuard;

impl Drop for BuildRootNodeGuard {
    fn drop(&mut self) {
        TesseraRuntime::with_mut(|runtime| runtime.component_tree.pop_node());
    }
}

fn push_build_root_node() -> BuildRootNodeGuard {
    TesseraRuntime::with_mut(|runtime| runtime.component_tree.begin_build_root());
    BuildRootNodeGuard
}

#[instrument(level = "debug", skip(entry_point))]
pub(crate) fn build_component_tree<F: Fn() -> Output, Output>(entry_point: &F) -> BuildTreeResult {
    let run_root_recompose = || {
        let recomposed_state_instance_logic_ids = live_slot_instance_logic_ids();
        let recomposed_context_instance_logic_ids = live_context_slot_instance_logic_ids();
        let tree_timer = Instant::now();
        debug!("Building component tree...");
        reset_focus_read_dependencies();
        reset_render_slot_read_dependencies();
        reset_state_read_dependencies();
        reset_context_read_dependencies();
        TesseraRuntime::with_mut(|runtime| runtime.component_tree.clear());
        begin_frame_component_replay_tracking();
        begin_frame_layout_dirty_tracking();
        begin_recompose_slot_epoch();
        begin_recompose_context_slot_epoch();
        let _phase_guard = crate::runtime::push_phase(crate::runtime::RuntimePhase::Build);
        let _root_guard = push_build_root_node();
        crate::component_call::with_pending_scope(|| {
            entry_point();
        });
        crate::nested_scroll::flush_attachment_changes();
        release_retired_replay_snapshots();
        finalize_frame_layout_dirty_tracking();
        // Build-time feedback must not become layout-settling work in this frame.
        let deferred = take_build_invalidations();
        crate::runtime::defer_build_invalidations(&deferred.dirty_instance_keys);
        recycle_build_invalidation_set(
            deferred.dirty_instance_keys,
            deferred.cross_instance_dirty_instance_keys,
        );
        crate::runtime::recycle_recomposed_slots_for_instance_logic_ids(
            &recomposed_state_instance_logic_ids,
        );
        crate::context::recycle_recomposed_context_slots_for_instance_logic_ids(
            &recomposed_context_instance_logic_ids,
        );
        let build_tree_cost = tree_timer.elapsed();
        debug!("Component tree built in {build_tree_cost:?}");
        BuildTreeResult::root_recompose(build_tree_cost)
    };

    let (tree_is_empty, density_changed) = TesseraRuntime::with_mut(|runtime| {
        let density_changed = runtime.component_tree.refresh_scale_factor();
        (runtime.component_tree.tree().is_empty(), density_changed)
    });
    let initial_invalidations = take_build_invalidations();
    recycle_build_invalidation_set(
        Default::default(),
        initial_invalidations.cross_instance_dirty_instance_keys,
    );
    let dirty_instance_keys = Arc::new(initial_invalidations.dirty_instance_keys);
    #[cfg(feature = "debug-dirty-overlay")]
    let had_invalidations = !dirty_instance_keys.is_empty();
    let result = with_build_dirty_instance_keys(Arc::clone(&dirty_instance_keys), || {
        // Density affects values resolved during build as well as cached
        // measurements.
        if tree_is_empty || density_changed {
            let result = run_root_recompose();
            #[cfg(feature = "debug-dirty-overlay")]
            let result = result.with_dirty_replay_info(had_invalidations, Vec::new());
            return result;
        }

        if dirty_instance_keys.is_empty() {
            debug!("Skipping component tree build: no invalidations");
            let result = BuildTreeResult::skip_no_invalidation();
            #[cfg(feature = "debug-dirty-overlay")]
            let result = result.with_dirty_replay_info(false, Vec::new());
            return result;
        }

        let (
            mut stale_instance_keys,
            mut stale_instance_logic_ids,
            mut recomposed_instance_logic_ids,
            mut deferred_backwards_instance_keys,
            mut dirty_roots,
            mut replay_batches,
        ) = BUILD_SCRATCH.with(|cell| std::mem::take(&mut *cell.borrow_mut()));
        let (mut live_dirty_instance_keys, replace_result) = TesseraRuntime::with_mut(|runtime| {
            let live = plan_dirty_replay_in(
                &mut runtime.component_tree,
                &dirty_instance_keys,
                &mut dirty_roots,
                &mut replay_batches,
            );
            let replace_result = if dirty_roots.is_empty() {
                None
            } else {
                Some(runtime.component_tree.take_replay_replace_result())
            };
            (live, replace_result)
        });
        let Some(mut replace_result) = replace_result else {
            BUILD_SCRATCH.with(|cell| {
                *cell.borrow_mut() = (
                    stale_instance_keys,
                    stale_instance_logic_ids,
                    recomposed_instance_logic_ids,
                    deferred_backwards_instance_keys,
                    dirty_roots,
                    replay_batches,
                );
            });
            debug!("Skipping component tree build: no dirty replay roots");
            let result = BuildTreeResult::skip_no_invalidation();
            #[cfg(feature = "debug-dirty-overlay")]
            let result = result.with_dirty_replay_info(had_invalidations, Vec::new());
            return result;
        };

        let tree_timer = Instant::now();
        debug!("Building dirty subtrees with replay...");
        begin_frame_component_replay_tracking();
        begin_frame_layout_dirty_tracking();
        begin_recompose_slot_epoch();
        begin_recompose_context_slot_epoch();
        let _phase_guard = crate::runtime::push_phase(crate::runtime::RuntimePhase::Build);
        stale_instance_keys.clear();
        stale_instance_logic_ids.clear();
        recomposed_instance_logic_ids.clear();
        deferred_backwards_instance_keys.clear();
        let capacity = dirty_instance_keys.len().saturating_mul(4);
        if recomposed_instance_logic_ids.capacity() < capacity {
            recomposed_instance_logic_ids.reserve(capacity);
        }
        let mut pending_dirty_instance_keys = Arc::clone(&dirty_instance_keys);
        let mut replace_result_recycled = false;
        #[cfg(feature = "debug-dirty-overlay")]
        let mut replay_roots_for_debug = Vec::new();
        #[cfg(feature = "profiling")]
        let mut replayed_nodes = 0_u64;
        #[cfg(feature = "profiling")]
        let total_nodes_before_build =
            TesseraRuntime::with(|runtime| runtime.component_tree.tree().len() as u64);

        // Executed boundaries cannot replay again in this frame. Forward slot
        // dependencies may span more rounds than their nesting depth suggests;
        // only backwards writes need to be deferred to the next frame.
        let mut last_normalized_context: Option<(usize, crate::context::ContextMap)> = None;
        loop {
            if tracing::enabled!(target: "tessera_ui::replay", tracing::Level::DEBUG) {
                let dirty = TesseraRuntime::with(|runtime| {
                    let keys = live_dirty_instance_keys
                        .as_ref()
                        .unwrap_or(&pending_dirty_instance_keys);
                    keys.iter()
                        .map(|&key| (key, runtime.component_tree.call_name(key)))
                        .collect::<Vec<_>>()
                });
                tracing::debug!(target: "tessera_ui::replay", ?dirty, "replay_dirty_boundaries");
            }
            if dirty_roots.is_empty() {
                break;
            }
            #[cfg(feature = "debug-dirty-overlay")]
            replay_roots_for_debug.extend(dirty_roots.iter().map(|&(key, _)| key));

            let replay_session =
                crate::RuntimeSession::current().expect("a runtime session must be active");
            let disjoint_roots = live_dirty_instance_keys.is_none();
            let run_replay_batches = || {
                let globals = replay_session.runtime_globals();
                {
                    struct BatchContextGuard<'a> {
                        session: &'a crate::RuntimeSession,
                        saved: Option<crate::context::ContextMap>,
                    }
                    impl Drop for BatchContextGuard<'_> {
                        fn drop(&mut self) {
                            if let Some(saved) = self.saved.take() {
                                self.session.execution_context().borrow_mut().context_map = saved;
                            }
                        }
                    }
                    let mut batch_ctx_guard = BatchContextGuard {
                        session: &replay_session,
                        saved: None,
                    };
                    let mut installed_ctx_ptr: Option<usize> = None;
                    let replay_trace =
                        tracing::enabled!(target: "tessera_ui::replay", tracing::Level::DEBUG);
                    for batch in &replay_batches {
                        let detach_timer = replay_trace.then(Instant::now);
                        let cached_ptr = last_normalized_context.as_ref().map(|(ptr, _)| *ptr);
                        let (first_snapshot, replace_context) =
                            globals.with_runtime_mut(|runtime| {
                                let tree = &mut runtime.component_tree;
                                let (instance_key, call) = batch[0];
                                let snapshot = tree
                                    .live_call_snapshot_cached(call, cached_ptr)
                                    .unwrap_or_else(|| {
                                        panic!(
                                            "{}",
                                            missing_replay_snapshot_panic_message(instance_key)
                                        )
                                    });
                                let context = if batch.len() == 1 {
                                    tree.begin_replace_call(call)
                                } else {
                                    tree.begin_replace_batch(batch)
                                };
                                (snapshot, context)
                            });
                        let detach_ns = detach_timer.map(|timer| timer.elapsed().as_nanos());
                        let mut first_snapshot = Some(first_snapshot);
                        let compose_timer = replay_trace.then(Instant::now);
                        for (index, &(instance_key, call)) in batch.iter().enumerate() {
                            let replay_snapshot = if index == 0 {
                                first_snapshot.take().expect("first replay snapshot")
                            } else {
                                let cached_ptr =
                                    last_normalized_context.as_ref().map(|(ptr, _)| *ptr);
                                globals.with_runtime_mut(|runtime| {
                                    let tree = &mut runtime.component_tree;
                                    tree.select_replay_batch_call(call);
                                    tree.live_call_snapshot_cached(call, cached_ptr)
                                        .unwrap_or_else(|| {
                                            panic!(
                                                "{}",
                                                missing_replay_snapshot_panic_message(instance_key)
                                            )
                                        })
                                })
                            };
                            #[cfg(feature = "profiling")]
                            {
                                replayed_nodes = replayed_nodes.saturating_add(
                                    globals.with_runtime(|runtime| {
                                        runtime.component_tree.call_subtree_len(instance_key)
                                    }),
                                );
                            }
                            if let Some(ctx) = replay_snapshot.context {
                                let ptr = ctx.ptr_addr();
                                let normalized = normalize_context_snapshot(&ctx);
                                last_normalized_context = Some((ptr, normalized));
                                installed_ctx_ptr = None;
                            }
                            let (cached_ptr, normalized_ctx) = last_normalized_context
                                .as_ref()
                                .expect("normalized context was just populated");
                            if installed_ctx_ptr != Some(*cached_ptr) {
                                let mut exec_ctx = replay_session.execution_context().borrow_mut();
                                if !exec_ctx.context_map.ptr_eq(normalized_ctx) {
                                    let prev = std::mem::replace(
                                        &mut exec_ctx.context_map,
                                        normalized_ctx.clone(),
                                    );
                                    if batch_ctx_guard.saved.is_none() {
                                        batch_ctx_guard.saved = Some(prev);
                                    }
                                }
                                installed_ctx_ptr = Some(*cached_ptr);
                            }
                            with_replay_scope_in_session_reuse_context(
                                &replay_session,
                                replay_snapshot.instance_logic_id,
                                replay_snapshot.group_path,
                                replay_snapshot.instance_key_override,
                                disjoint_roots.then_some(instance_key),
                                || replay_snapshot.replay.run(),
                            );
                        }
                        let compose_ns = compose_timer.map(|timer| timer.elapsed().as_nanos());

                        let attach_timer = replay_trace.then(Instant::now);
                        globals.with_runtime_mut(|runtime| {
                            runtime
                                .component_tree
                                .finish_replace_subtree(replace_context, &mut replace_result)
                        });
                        if replay_trace {
                            tracing::debug!(
                                target: "tessera_ui::replay",
                                first_instance_key = batch[0].0,
                                batch_size = batch.len(),
                                detach_ns,
                                compose_ns,
                                attach_ns = attach_timer.map(|timer| timer.elapsed().as_nanos()),
                                inserted = replace_result.inserted_count(),
                                reused = replace_result.retained_count(),
                                "replay_batch_cpu"
                            );
                        }
                        recomposed_instance_logic_ids.extend(replace_result.recomposed_logic_ids());

                        if !replace_result.removed_instance_keys.is_empty() {
                            stale_instance_keys
                                .extend(replace_result.removed_instance_keys.iter().copied());
                        }
                        if !replace_result.removed_instance_logic_ids.is_empty() {
                            stale_instance_logic_ids
                                .extend(replace_result.removed_instance_logic_ids.iter().copied());
                        }
                    }
                }
            };
            if let Some(live_keys) = live_dirty_instance_keys.take() {
                with_build_dirty_instance_keys(live_keys, run_replay_batches);
            } else {
                with_single_build_dirty_scope(run_replay_batches);
            }

            crate::nested_scroll::flush_attachment_changes();
            let mut round_invalidations = take_build_invalidations();
            if round_invalidations.dirty_instance_keys.is_empty()
                && round_invalidations
                    .cross_instance_dirty_instance_keys
                    .is_empty()
                && dirty_roots.len() == pending_dirty_instance_keys.len()
            {
                let mut recycled_replace = Some(replace_result);
                TesseraRuntime::with_mut(|runtime| {
                    runtime.component_tree.finish_replay_round();
                    if let Some(rr) = recycled_replace.take() {
                        runtime.component_tree.recycle_replay_replace_result(rr);
                    }
                });
                recycle_build_invalidation_set(
                    round_invalidations.dirty_instance_keys,
                    round_invalidations.cross_instance_dirty_instance_keys,
                );
                replace_result = Default::default();
                replace_result_recycled = true;
                break;
            }
            let next_live = TesseraRuntime::with_mut(|runtime| {
                let tree = &mut runtime.component_tree;
                tree.finish_replay_round();
                // A write from another component after an instance was rebuilt in
                // this frame means that instance observed a stale value. It cannot
                // be replayed again in this frame (its replay snapshot
                // is only recorded once the frame finishes), so it is
                // deferred to the next frame.
                if !round_invalidations
                    .cross_instance_dirty_instance_keys
                    .is_empty()
                {
                    deferred_backwards_instance_keys.extend(
                        round_invalidations
                            .cross_instance_dirty_instance_keys
                            .drain()
                            .filter(|&instance_key| tree.was_executed_this_frame(instance_key)),
                    );
                }
                let has_stale = !stale_instance_keys.is_empty();
                let still_pending = |instance_key: &u64| {
                    (!has_stale || !stale_instance_keys.contains(instance_key))
                        && !tree.was_executed_this_frame(*instance_key)
                };
                let prev_all_done = pending_dirty_instance_keys
                    .iter()
                    .all(|key| !still_pending(key));
                if prev_all_done {
                    let mut next = round_invalidations.dirty_instance_keys;
                    next.retain(still_pending);
                    if next.is_empty() {
                        return Err((next, round_invalidations.cross_instance_dirty_instance_keys));
                    }
                    let prev = std::mem::replace(&mut pending_dirty_instance_keys, Arc::new(next));
                    let recycled_prev = Arc::try_unwrap(prev).unwrap_or_default();
                    let live = plan_dirty_replay_in(
                        tree,
                        &pending_dirty_instance_keys,
                        &mut dirty_roots,
                        &mut replay_batches,
                    );
                    Ok((
                        live,
                        recycled_prev,
                        round_invalidations.cross_instance_dirty_instance_keys,
                    ))
                } else {
                    let pending = Arc::make_mut(&mut pending_dirty_instance_keys);
                    pending.extend(round_invalidations.dirty_instance_keys.drain());
                    pending.retain(still_pending);
                    if pending.is_empty() {
                        return Err((
                            round_invalidations.dirty_instance_keys,
                            round_invalidations.cross_instance_dirty_instance_keys,
                        ));
                    }
                    let live = plan_dirty_replay_in(
                        tree,
                        &pending_dirty_instance_keys,
                        &mut dirty_roots,
                        &mut replay_batches,
                    );
                    Ok((
                        live,
                        round_invalidations.dirty_instance_keys,
                        round_invalidations.cross_instance_dirty_instance_keys,
                    ))
                }
            });
            match next_live {
                Ok((live, recycled_dirty, recycled_cross)) => {
                    recycle_build_invalidation_set(recycled_dirty, recycled_cross);
                    live_dirty_instance_keys = live;
                }
                Err((recycled_dirty, recycled_cross)) => {
                    recycle_build_invalidation_set(recycled_dirty, recycled_cross);
                    break;
                }
            }
        }

        if !replace_result_recycled {
            TesseraRuntime::with_mut(|runtime| {
                runtime
                    .component_tree
                    .recycle_replay_replace_result(replace_result)
            });
        }
        release_retired_replay_snapshots();
        finalize_frame_layout_dirty_tracking();
        if !stale_instance_keys.is_empty() {
            remove_focus_read_dependencies(&stale_instance_keys);
            remove_render_slot_read_dependencies(&stale_instance_keys);
            remove_state_read_dependencies(&stale_instance_keys);
            remove_layout_state_read_dependencies(&stale_instance_keys);
            crate::runtime::remove_build_invalidations(&stale_instance_keys);
            deferred_backwards_instance_keys
                .retain(|instance_key| !stale_instance_keys.contains(instance_key));
            remove_context_read_dependencies(&stale_instance_keys);
        }
        if !deferred_backwards_instance_keys.is_empty() {
            crate::runtime::defer_build_invalidations(&deferred_backwards_instance_keys);
        }
        if !stale_instance_logic_ids.is_empty() {
            drop_slots_for_instance_logic_ids(&stale_instance_logic_ids);
            drop_context_slots_for_instance_logic_ids(&stale_instance_logic_ids);
        }
        if !recomposed_instance_logic_ids.is_empty() {
            crate::runtime::recycle_recomposed_slots_for_instance_logic_ids(
                &recomposed_instance_logic_ids,
            );
            crate::context::recycle_recomposed_context_slots_for_instance_logic_ids(
                &recomposed_instance_logic_ids,
            );
        }
        stale_instance_keys.clear();
        stale_instance_logic_ids.clear();
        recomposed_instance_logic_ids.clear();
        deferred_backwards_instance_keys.clear();
        dirty_roots.clear();
        replay_batches.clear();
        if recomposed_instance_logic_ids.capacity() <= 16_384
            && dirty_roots.capacity() <= 4096
            && replay_batches.capacity() <= 4096
        {
            BUILD_SCRATCH.with(|cell| {
                *cell.borrow_mut() = (
                    stale_instance_keys,
                    stale_instance_logic_ids,
                    recomposed_instance_logic_ids,
                    deferred_backwards_instance_keys,
                    dirty_roots,
                    replay_batches,
                );
            });
        }
        if let Ok(pending_set) = Arc::try_unwrap(pending_dirty_instance_keys) {
            recycle_build_invalidation_set(pending_set, Default::default());
        }
        let build_tree_cost = tree_timer.elapsed();
        debug!("Dirty subtree replay finished in {build_tree_cost:?}");
        #[cfg(feature = "profiling")]
        {
            let result = BuildTreeResult::partial_replay(
                build_tree_cost,
                replayed_nodes,
                total_nodes_before_build,
            );
            #[cfg(feature = "debug-dirty-overlay")]
            let result =
                result.with_dirty_replay_info(had_invalidations, replay_roots_for_debug.clone());
            result
        }
        #[cfg(not(feature = "profiling"))]
        {
            let result = BuildTreeResult::partial_replay(build_tree_cost);
            #[cfg(feature = "debug-dirty-overlay")]
            let result =
                result.with_dirty_replay_info(had_invalidations, replay_roots_for_debug.clone());
            result
        }
    });
    if let Ok(dirty_set) = Arc::try_unwrap(dirty_instance_keys) {
        recycle_build_invalidation_set(dirty_set, Default::default());
    }
    result
}
