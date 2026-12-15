use rustc_hash::FxHashMap as HashMap;
use slotmap::{SecondaryMap, SlotMap, new_key_type};
use smallvec::SmallVec;

use crate::{
    NodeId,
    runtime::{InstanceSlotCursor, ReplayNodeSnapshot},
};

use super::{ComponentTree, PreviousBuildNode, ReplayRange, ReplayReplaceContext};

new_key_type! {
    pub(crate) struct CallId;
}

type CallIds = SmallVec<[CallId; 2]>;
pub(super) type CallOutput = SmallVec<[NodeId; 16]>;
const MAX_RECYCLED_CHILDREN_BUFFERS: usize = 64;
const MAX_RECYCLED_CHILDREN_CAPACITY: usize = 4096;

#[derive(Clone, Copy)]
struct CallAncestry {
    parent: Option<CallId>,
    mark: u64,
}

struct CallRecord {
    key: u64,
    logic_id: u64,
    name: &'static str,
    #[cfg(feature = "profiling")]
    profile_source: Option<&'static str>,
    #[cfg(feature = "profiling")]
    profile_callsite: Option<&'static std::panic::Location<'static>>,
    node: Option<NodeId>,
    // Calls declared before node emission are siblings of the node, not its children.
    leading: u32,
    executed_epoch: u32,
    children: CallIds,
    snapshot: Option<ReplayNodeSnapshot>,
    snapshot_epoch: u64,
    slots: Option<Box<InstanceSlotCursor>>,
}

impl CallRecord {
    fn new(key: u64, logic_id: u64, name: &'static str) -> Self {
        Self {
            key,
            logic_id,
            name,
            #[cfg(feature = "profiling")]
            profile_source: None,
            #[cfg(feature = "profiling")]
            profile_callsite: None,
            node: None,
            leading: 0,
            executed_epoch: 0,
            children: CallIds::new(),
            snapshot: None,
            snapshot_epoch: 0,
            slots: None,
        }
    }
}

pub(crate) struct EmittedNode {
    pub(crate) id: NodeId,
    pub(crate) previous: Option<PreviousBuildNode>,
}

struct ActiveCall {
    id: CallId,
    previous_children: CallIds,
    cursor: usize,
    output_paint_marked: bool,
    emitted: Option<EmittedNode>,
}

pub(crate) enum SnapshotUpdate {
    Keep,
    Refresh,
    Replace,
}

pub(crate) struct CachedReplaySnapshot {
    pub(crate) instance_logic_id: u64,
    pub(crate) group_path: crate::runtime::GroupPath,
    pub(crate) instance_key_override: Option<u64>,
    pub(crate) context: Option<crate::context::ContextMap>,
    pub(crate) replay: std::rc::Rc<dyn crate::prop::ErasedComponent>,
}

#[derive(Default)]
pub(super) struct CallTable {
    records: SlotMap<CallId, CallRecord>,
    ancestry: SecondaryMap<CallId, CallAncestry>,
    index: HashMap<u64, CallId>,
    root: Option<CallId>,
    active: Vec<ActiveCall>,
    replay_root: Option<CallId>,
    epoch: u64,
    executed_epoch: u32,
    mark: u64,
    pub(super) executed: Vec<(u64, u64)>,
    pub(super) removed_keys: Vec<u64>,
    pub(super) removed_logic_ids: Vec<u64>,
    retired: Vec<ReplayNodeSnapshot>,
    recycled_children: Vec<CallIds>,
    scratch_output: CallOutput,
    scratch_host_entries: HashMap<NodeId, (usize, NodeId, (u64, CallId))>,
    scratch_by_node: HashMap<NodeId, (u64, CallId)>,
}

impl CallTable {
    pub(super) fn clear(&mut self) {
        self.retired.extend(
            self.records
                .drain()
                .filter_map(|(_, record)| record.snapshot),
        );
        self.ancestry.clear();
        self.index.clear();
        self.root = None;
        self.active.clear();
        self.replay_root = None;
        self.recycled_children.clear();
        self.clear_replay_results();
    }

    fn take_children_buffer(&mut self, min_capacity: usize) -> CallIds {
        if min_capacity <= 2 {
            return CallIds::new();
        }
        if let Some(position) = self
            .recycled_children
            .iter()
            .position(|buffer| buffer.capacity() >= min_capacity)
        {
            return self.recycled_children.swap_remove(position);
        }
        if let Some(mut buffer) = self.recycled_children.pop() {
            buffer.reserve(min_capacity);
            return buffer;
        }
        CallIds::with_capacity(min_capacity)
    }

    fn recycle_children(&mut self, mut buffer: CallIds) {
        if buffer.spilled()
            && buffer.capacity() <= MAX_RECYCLED_CHILDREN_CAPACITY
            && self.recycled_children.len() < MAX_RECYCLED_CHILDREN_BUFFERS
        {
            buffer.clear();
            self.recycled_children.push(buffer);
        }
    }

    fn clear_replay_results(&mut self) {
        self.executed.clear();
        self.removed_keys.clear();
        self.removed_logic_ids.clear();
    }

    fn set_root(&mut self, root: NodeId) {
        let mut record = CallRecord::new(0, 0, "layout");
        record.node = Some(root);
        let id = self.records.insert(record);
        self.ancestry.insert(
            id,
            CallAncestry {
                parent: None,
                mark: 0,
            },
        );
        self.root = Some(id);
    }

    pub(super) fn id(&self, key: u64) -> Option<CallId> {
        self.index.get(&key).copied()
    }

    pub(super) fn live_logic_id(&self, key: u64) -> Option<u64> {
        self.id(key).map(|id| self.records[id].logic_id)
    }

    fn parent_of_new_call(&self, id: Option<CallId>) -> Option<CallId> {
        match id {
            Some(id) if self.replay_root == Some(id) => self.ancestry[id].parent,
            _ => self.active.last().map(|call| call.id).or(self.root),
        }
    }

    fn locate(&mut self, key: u64) -> Option<CallId> {
        if let Some(call) = self.active.last_mut()
            && let Some(&candidate) = call.previous_children.get(call.cursor)
            && self
                .records
                .get(candidate)
                .is_some_and(|record| record.key == key)
        {
            call.cursor += 1;
            return Some(candidate);
        }
        self.id(key)
    }

    fn output(&self, id: CallId, output: &mut CallOutput) {
        let record = &self.records[id];
        let hosted = match record.node {
            Some(_) => &record.children[..record.leading as usize],
            None => &record.children[..],
        };
        for &child in hosted {
            self.output(child, output);
        }
        output.extend(record.node);
    }

    fn first_output(&self, id: CallId) -> Option<NodeId> {
        let record = &self.records[id];
        let hosted = match record.node {
            Some(_) => &record.children[..record.leading as usize],
            None => &record.children[..],
        };
        for &child in hosted {
            if let Some(node) = self.first_output(child) {
                return Some(node);
            }
        }
        record.node
    }

    fn last_output(&self, id: CallId) -> Option<NodeId> {
        let record = &self.records[id];
        if let Some(node) = record.node {
            return Some(node);
        }
        for &child in record.children.iter().rev() {
            if let Some(node) = self.last_output(child) {
                return Some(node);
            }
        }
        None
    }

    fn single_output(&self, id: CallId) -> Option<NodeId> {
        let record = &self.records[id];
        if let Some(node) = record.node
            && record.leading == 0
        {
            return Some(node);
        }
        fn visit(calls: &CallTable, id: CallId, found: &mut Option<NodeId>) -> bool {
            let record = &calls.records[id];
            let hosted = match record.node {
                Some(_) => &record.children[..record.leading as usize],
                None => &record.children[..],
            };
            for &child in hosted {
                if !visit(calls, child, found) {
                    return false;
                }
            }
            if let Some(node) = record.node {
                if found.is_some() {
                    return false;
                }
                *found = Some(node);
            }
            true
        }
        let mut found = None;
        visit(self, id, &mut found).then_some(found).flatten()
    }

    fn inside_node(&self, parent: CallId, child: CallId) -> bool {
        let record = &self.records[parent];
        record.node.is_some() && !record.children[..record.leading as usize].contains(&child)
    }

    pub(super) fn host(&self, id: CallId) -> Option<NodeId> {
        let mut id = id;
        loop {
            let parent = self.ancestry.get(id)?.parent?;
            if self.inside_node(parent, id) {
                return self.records[parent].node;
            }
            id = parent;
        }
    }

    fn anchor_after(&self, mut id: CallId) -> Option<NodeId> {
        while let Some(parent) = self.ancestry[id].parent {
            let record = &self.records[parent];
            let index = record.children.iter().position(|&sibling| sibling == id)?;
            let inside = self.inside_node(parent, id);
            let end = if record.node.is_some() && !inside {
                record.leading as usize
            } else {
                record.children.len()
            };
            for &sibling in &record.children[index + 1..end] {
                if let Some(first) = self.first_output(sibling) {
                    return Some(first);
                }
            }
            if inside {
                return None;
            }
            if let Some(node) = record.node {
                return Some(node);
            }
            id = parent;
        }
        None
    }

    fn remove(&mut self, id: CallId) {
        let start = self.removed_keys.len();
        let mut stack = SmallVec::<[CallId; 16]>::new();
        stack.push(id);
        while let Some(current) = stack.pop() {
            let Some(record) = self.records.remove(current) else {
                continue;
            };
            self.ancestry.remove(current);
            self.removed_keys.push(record.key);
            self.removed_logic_ids.push(record.logic_id);
            self.retired.extend(record.snapshot);
            stack.extend(record.children);
        }
        let removed_slice = &self.removed_keys[start..];
        if self.records.len() < removed_slice.len() {
            self.index.clear();
            for (cid, record) in &self.records {
                self.index.insert(record.key, cid);
            }
        } else {
            for &key in removed_slice {
                self.index.remove(&key);
            }
        }
    }
}

impl ComponentTree {
    #[cfg(feature = "profiling")]
    pub(crate) fn set_call_profile_source(
        &mut self,
        id: CallId,
        source: &'static str,
        callsite: Option<&'static std::panic::Location<'static>>,
    ) -> Option<(&'static str, u32)> {
        let record = &mut self.calls.records[id];
        record.profile_source = Some(source);
        if let Some(callsite) = callsite {
            if record.profile_callsite != Some(callsite) {
                self.profiler_dirty_nodes.extend(record.node);
            }
            record.profile_callsite = Some(callsite);
        }
        record
            .profile_callsite
            .map(|location| (location.file(), location.line()))
    }

    #[cfg(feature = "profiling")]
    pub(super) fn call_profile_source(&self, key: u64) -> Option<&'static str> {
        self.calls.records[self.calls.id(key)?].profile_source
    }

    #[cfg(feature = "profiling")]
    pub(super) fn call_profile_callsite(&self, key: u64) -> Option<(&'static str, u32)> {
        let location = self.calls.records[self.calls.id(key)?].profile_callsite?;
        Some((location.file(), location.line()))
    }
    pub(crate) fn begin_build_root(&mut self) {
        let root = self.add_node(super::ComponentNode::new(
            "__tessera_build_root",
            super::NodeRole::Group,
        ));
        self.calls.set_root(root);
    }

    pub(crate) fn begin_call_epoch(&mut self) {
        self.calls.epoch = self.calls.epoch.wrapping_add(1);
        let mut executed_epoch = self.calls.executed_epoch.wrapping_add(1);
        if executed_epoch == 0 {
            executed_epoch = 1;
        }
        self.calls.executed_epoch = executed_epoch;
    }

    #[inline]
    pub(crate) fn was_executed_this_frame(&self, key: u64) -> bool {
        self.calls
            .id(key)
            .is_some_and(|id| self.calls.records[id].executed_epoch == self.calls.executed_epoch)
    }

    pub(crate) fn take_retired_snapshots(&mut self) -> Vec<ReplayNodeSnapshot> {
        // Let callers drop snapshots after releasing the runtime borrow.
        std::mem::take(&mut self.calls.retired)
    }

    pub(crate) fn has_call(&self, key: u64) -> bool {
        self.calls.index.contains_key(&key)
    }

    pub(crate) fn call_name(&self, key: u64) -> &'static str {
        self.calls
            .id(key)
            .map_or("<missing>", |id| self.calls.records[id].name)
    }

    pub(crate) fn call_snapshot(&self, key: u64) -> Option<&ReplayNodeSnapshot> {
        let id = self.calls.id(key)?;
        self.calls.records[id].snapshot.as_ref()
    }

    #[cfg(feature = "profiling")]
    pub(crate) fn call_subtree_len(&self, key: u64) -> u64 {
        let Some(id) = self.calls.id(key) else {
            return 0;
        };
        let mut output = CallOutput::new();
        self.calls.output(id, &mut output);
        output
            .iter()
            .map(|&id| self.tree[id].get().subtree_len as u64)
            .sum()
    }

    #[cfg(test)]
    pub(crate) fn call_id(&self, key: u64) -> Option<CallId> {
        self.calls.id(key)
    }

    pub(crate) fn plan_dirty_roots(
        &mut self,
        dirty_instance_keys: &rustc_hash::FxHashSet<u64>,
        roots: &mut Vec<(u64, CallId)>,
    ) -> bool {
        roots.clear();
        if roots.capacity() < dirty_instance_keys.len() {
            roots.reserve(dirty_instance_keys.len() - roots.len());
        }
        let calls = &mut self.calls;
        let mut dirty_mark = calls.mark.wrapping_add(1);
        if dirty_mark == 0 {
            dirty_mark = 1;
        }
        let mut clean_mark = dirty_mark.wrapping_add(1);
        if clean_mark == 0 {
            clean_mark = 1;
            dirty_mark = 2;
        }
        calls.mark = clean_mark;

        let mut all_live = true;
        for &key in dirty_instance_keys.iter() {
            let Some(id) = calls.id(key) else {
                all_live = false;
                continue;
            };
            calls.ancestry[id].mark = dirty_mark;
            roots.push((key, id));
        }

        if roots.len() > 1 {
            let root_call = calls.root;
            let ancestry = &mut calls.ancestry;
            let mut path = SmallVec::<[CallId; 16]>::new();
            roots.retain(|&(_, id)| {
                let Some(first_anc) = ancestry[id].parent else {
                    return true;
                };
                if Some(first_anc) == root_call {
                    return true;
                }
                let first_entry = ancestry[first_anc];
                if first_entry.mark == dirty_mark {
                    return false;
                }
                if first_entry.mark == clean_mark {
                    return true;
                }
                path.clear();
                path.push(first_anc);
                let mut cur = first_entry.parent;
                let mut has_dirty_ancestor = false;
                while let Some(anc) = cur {
                    if Some(anc) == root_call {
                        break;
                    }
                    let entry = ancestry[anc];
                    if entry.mark == dirty_mark {
                        has_dirty_ancestor = true;
                        break;
                    }
                    if entry.mark == clean_mark {
                        break;
                    }
                    path.push(anc);
                    cur = entry.parent;
                }
                let mark = if has_dirty_ancestor {
                    dirty_mark
                } else {
                    clean_mark
                };
                for &anc in &path {
                    ancestry[anc].mark = mark;
                }
                !has_dirty_ancestor
            });
        }
        all_live
    }

    pub(crate) fn group_replay_roots(
        &mut self,
        roots: &[(u64, CallId)],
        batches: &mut Vec<SmallVec<[(u64, CallId); 2]>>,
    ) {
        batches.clear();
        if roots.is_empty() {
            return;
        }
        if roots.len() == 1 {
            batches.push(SmallVec::from_elem(roots[0], 1));
            return;
        }
        if roots.len() == 2 {
            let r0 = roots[0];
            let r1 = roots[1];
            let h0 = self.calls.host(r0.1);
            let h1 = self.calls.host(r1.1);
            let Some(host) = h0.filter(|_| h0 == h1) else {
                batches.push(SmallVec::from_elem(r0, 1));
                batches.push(SmallVec::from_elem(r1, 1));
                return;
            };
            if let (Some(n0), Some(n1)) = (
                self.calls.single_output(r0.1),
                self.calls.single_output(r1.1),
            ) && self.tree[n0].parent() == Some(host)
                && self.tree[n1].parent() == Some(host)
            {
                if n0.next_sibling(&self.tree) == Some(n1) {
                    let mut batch = SmallVec::new();
                    batch.push(r0);
                    batch.push(r1);
                    batches.push(batch);
                    return;
                }
                if n1.next_sibling(&self.tree) == Some(n0) {
                    let mut batch = SmallVec::new();
                    batch.push(r1);
                    batch.push(r0);
                    batches.push(batch);
                    return;
                }
            }
            batches.push(SmallVec::from_elem(r0, 1));
            batches.push(SmallVec::from_elem(r1, 1));
            return;
        }
        if batches.capacity() < roots.len() {
            batches.reserve(roots.len() - batches.len());
        }
        let mut host_entries = std::mem::take(&mut self.calls.scratch_host_entries);
        host_entries.clear();
        let mut multi_hosts: SmallVec<[NodeId; 4]> = SmallVec::new();
        let mut by_node = std::mem::take(&mut self.calls.scratch_by_node);
        by_node.clear();
        for &root @ (_, id) in roots {
            let Some(host) = self.calls.host(id) else {
                batches.push(SmallVec::from_elem(root, 1));
                continue;
            };
            // Batched replacement uses one direct child per call to bound the range.
            let Some(node) = self.calls.single_output(id) else {
                batches.push(SmallVec::from_elem(root, 1));
                continue;
            };
            let node_entry = &self.tree[node];
            if node_entry.parent() != Some(host)
                || (node_entry.previous_sibling().is_none() && node_entry.next_sibling().is_none())
            {
                batches.push(SmallVec::from_elem(root, 1));
                continue;
            }
            match host_entries.entry(host) {
                std::collections::hash_map::Entry::Vacant(entry) => {
                    entry.insert((1, node, root));
                }
                std::collections::hash_map::Entry::Occupied(mut entry) => {
                    let (count, first_node, first_root) = *entry.get();
                    if count == 1 {
                        multi_hosts.push(host);
                        by_node.insert(first_node, first_root);
                    }
                    entry.get_mut().0 = count + 1;
                    by_node.insert(node, root);
                }
            }
        }
        for (_, (count, _, root)) in host_entries.drain() {
            if count == 1 {
                batches.push(SmallVec::from_elem(root, 1));
            }
        }
        for host in multi_hosts {
            let mut adjacent = SmallVec::new();
            for child in host.children(&self.tree) {
                if let Some(root) = by_node.remove(&child) {
                    adjacent.push(root);
                } else if !adjacent.is_empty() {
                    batches.push(std::mem::take(&mut adjacent));
                }
            }
            if !adjacent.is_empty() {
                batches.push(adjacent);
            }
        }
        debug_assert!(by_node.is_empty());
        if host_entries.capacity() <= 1024 {
            self.calls.scratch_host_entries = host_entries;
        }
        if by_node.capacity() <= 1024 {
            self.calls.scratch_by_node = by_node;
        }
    }

    pub(crate) fn call_ancestors(&self, key: u64) -> impl Iterator<Item = u64> + '_ {
        self.call_ancestors_of(self.calls.id(key))
    }

    pub(crate) fn call_ancestors_of(&self, id: Option<CallId>) -> impl Iterator<Item = u64> + '_ {
        let start = id.and_then(|id| self.calls.ancestry.get(id)?.parent);
        std::iter::successors(start, |&id| self.calls.ancestry[id].parent)
            .filter(|&id| Some(id) != self.calls.root)
            .map(|id| self.calls.records[id].key)
    }

    pub(crate) fn locate_call(
        &mut self,
        key: u64,
        decide: impl FnOnce(&ReplayNodeSnapshot, bool) -> SnapshotUpdate,
    ) -> (Option<CallId>, SnapshotUpdate) {
        let id = self.calls.locate(key);
        let update = id
            .and_then(|id| {
                let record = &self.calls.records[id];
                let executed = record.snapshot_epoch == self.calls.epoch;
                record
                    .snapshot
                    .as_ref()
                    .map(|snapshot| decide(snapshot, executed))
            })
            .unwrap_or(SnapshotUpdate::Replace);
        (id, update)
    }

    pub(crate) fn replace_or_store_call_snapshot(
        &mut self,
        id: CallId,
        update: impl FnOnce(Option<&mut ReplayNodeSnapshot>) -> Option<ReplayNodeSnapshot>,
    ) {
        let record = &mut self.calls.records[id];
        record.snapshot_epoch = self.calls.epoch;
        if let Some(replacement) = update(record.snapshot.as_mut()) {
            self.calls
                .retired
                .extend(record.snapshot.replace(replacement));
        }
    }

    pub(crate) fn refresh_call_snapshot(
        &mut self,
        id: CallId,
        refresh: impl FnOnce(&mut ReplayNodeSnapshot),
    ) {
        let record = &mut self.calls.records[id];
        record.snapshot_epoch = self.calls.epoch;
        if let Some(snapshot) = &mut record.snapshot {
            refresh(snapshot);
        }
    }

    pub(crate) fn executing_call_slots(
        &mut self,
        logic_id: u64,
    ) -> Option<&mut InstanceSlotCursor> {
        let id = self.calls.active.last()?.id;
        let record = &mut self.calls.records[id];
        if record.logic_id != logic_id {
            return None;
        }
        Some(
            record
                .slots
                .get_or_insert_with(|| Box::new(InstanceSlotCursor::default())),
        )
    }

    pub(crate) fn begin_call(
        &mut self,
        id: Option<CallId>,
        key: u64,
        logic_id: u64,
        name: &'static str,
    ) -> CallId {
        let parent = self.calls.parent_of_new_call(id);
        let inherited_paint = self
            .calls
            .active
            .last()
            .is_some_and(|call| call.output_paint_marked);
        let (id, previous_children, output_paint_marked) = match id {
            Some(id) => {
                let ancestry = &mut self.calls.ancestry[id];
                let prev_parent = ancestry.parent;
                ancestry.parent = parent;
                let (node_is_none, previous_len) = {
                    let record = &self.calls.records[id];
                    (record.node.is_none(), record.children.len())
                };
                let output_paint_marked = if inherited_paint && prev_parent == parent {
                    true
                } else if node_is_none && self.has_emitted_draw_nodes {
                    self.mark_call_output_paint_dirty(id)
                } else {
                    false
                };
                let next_children = self.calls.take_children_buffer(previous_len);
                let record = &mut self.calls.records[id];
                record.logic_id = logic_id;
                // A re-executed call owns only the node it emits this time.
                record.node = None;
                record.leading = 0;
                record.executed_epoch = self.calls.executed_epoch;
                (
                    id,
                    std::mem::replace(&mut record.children, next_children),
                    output_paint_marked,
                )
            }
            None => {
                let mut record = CallRecord::new(key, logic_id, name);
                record.executed_epoch = self.calls.executed_epoch;
                let id = self.calls.records.insert(record);
                self.calls
                    .ancestry
                    .insert(id, CallAncestry { parent, mark: 0 });
                self.calls.index.insert(key, id);
                (id, CallIds::new(), false)
            }
        };
        if self.calls.replay_root != Some(id) {
            self.register_child_call(parent, id);
        }
        self.calls.executed.push((key, logic_id));
        self.calls.active.push(ActiveCall {
            id,
            previous_children,
            cursor: 0,
            output_paint_marked,
            emitted: None,
        });
        id
    }

    // Retained descendants can change their drawing even if their last fragment was empty.
    fn mark_call_output_paint_dirty(&mut self, id: CallId) -> bool {
        fn mark(
            calls: &CallTable,
            tree: &super::ComponentNodeTree,
            metadatas: &mut super::ComponentNodeMetaDatas,
            id: CallId,
        ) -> bool {
            let record = &calls.records[id];
            let hosted = match record.node {
                Some(_) => &record.children[..record.leading as usize],
                None => &record.children[..],
            };
            let mut marked = false;
            for &child in hosted {
                marked |= mark(calls, tree, metadatas, child);
            }
            if let Some(root) = record.node {
                marked = true;
                for descendant in root.descendants(tree) {
                    let node = tree[descendant].get();
                    if node.role == super::NodeRole::Layout && node.has_draw_node() {
                        metadatas.mark_paint_dirty(descendant);
                    }
                }
            }
            marked
        }
        mark(&self.calls, &self.tree, &mut self.metadatas, id)
    }

    fn register_child_call(&mut self, parent: Option<CallId>, id: CallId) {
        if let Some(record) = parent.and_then(|parent| self.calls.records.get_mut(parent)) {
            record.children.push(id);
        }
    }

    pub(crate) fn emit_call_node(&mut self, id: NodeId, previous: Option<PreviousBuildNode>) {
        let call = self
            .calls
            .active
            .last_mut()
            .expect("layout nodes are emitted by an executing call");
        assert!(call.emitted.is_none(), "a call emits at most one node");
        let record = &mut self.calls.records[call.id];
        record.node = Some(id);
        record.leading = u32::try_from(record.children.len()).expect("call child count overflow");
        call.emitted = Some(EmittedNode { id, previous });
    }

    pub(crate) fn executing_call_name(&self) -> &'static str {
        let id = self
            .calls
            .active
            .last()
            .expect("nodes are emitted by an executing call")
            .id;
        self.calls.records[id].name
    }

    pub(crate) fn set_emitted_node_draw<N>(&mut self, draw: N)
    where
        N: crate::modifier::DrawModifierNode + PartialEq,
    {
        self.has_emitted_draw_nodes = true;
        let emitted = self
            .calls
            .active
            .last_mut()
            .and_then(|call| call.emitted.as_mut())
            .expect("draw configures the node emitted by the current component");
        let previous = emitted.previous.as_mut().and_then(|previous| {
            if previous.draw.matches(&draw) {
                previous.draw_reused = true;
                Some(std::mem::take(&mut previous.draw))
            } else {
                None
            }
        });
        self.tree[emitted.id].get_mut().extras_mut().draw_node =
            previous.unwrap_or_else(|| crate::layout::DrawModifierHandle::new(draw));
    }

    /// Marks the node emitted by the executing call as a popup root, keeping
    /// the opening order of a reused popup.
    pub(crate) fn set_emitted_popup(
        &mut self,
        position: Box<dyn crate::popup::ErasedPopupPosition>,
    ) {
        let emitted = self
            .calls
            .active
            .last_mut()
            .and_then(|call| call.emitted.as_mut())
            .expect("popup configures the node emitted by the current component");
        let id = emitted.id;
        let sequence = emitted
            .previous
            .as_ref()
            .and_then(|previous| previous.popup_sequence)
            .unwrap_or_else(|| {
                self.popup_sequence += 1;
                self.popup_sequence
            });
        self.tree[id].get_mut().extras_mut().popup = Some(Box::new(crate::popup::PopupConfig {
            position,
            modal: false,
            dismiss_on_outside_press: true,
            dismiss_on_escape: true,
            dismiss_on_back: true,
            on_dismiss_request: None,
            on_back_preview: None,
            sequence,
        }));
        self.popups.insert(id);
        if let Some(parent) = self.tree[id].parent() {
            self.tree[parent].get_mut().layout_children_dirty = true;
        }
    }

    pub(crate) fn configure_emitted_popup(
        &mut self,
        update: impl FnOnce(&mut crate::popup::PopupConfig),
    ) {
        let id = self
            .executing_call_node()
            .expect("popup setters configure the node emitted by the current component");
        update(
            self.tree[id]
                .get_mut()
                .extras
                .as_deref_mut()
                .and_then(|extras| extras.popup.as_deref_mut())
                .expect("the emitted node is a popup"),
        );
    }

    /// Returns the node emitted by the executing call, if any.
    pub(crate) fn executing_call_node(&self) -> Option<NodeId> {
        self.calls
            .active
            .last()
            .and_then(|call| call.emitted.as_ref())
            .map(|emitted| emitted.id)
    }

    pub(crate) fn finish_call(&mut self) -> Option<EmittedNode> {
        let call = self.calls.active.pop().expect("balanced component calls");
        let calls = &mut self.calls;
        if let Some(slots) = calls.records[call.id].slots.as_deref_mut() {
            slots.finish_epoch();
        }
        if calls.records[call.id].children != call.previous_children {
            calls.mark = calls.mark.wrapping_add(1);
            let mark = calls.mark;
            let current = std::mem::take(&mut calls.records[call.id].children);
            for &child in &current {
                calls.ancestry[child].mark = mark;
            }
            calls.records[call.id].children = current;
            for &stale in &call.previous_children {
                if calls
                    .ancestry
                    .get(stale)
                    .is_some_and(|entry| entry.mark != mark && entry.parent == Some(call.id))
                {
                    calls.remove(stale);
                }
            }
        }
        calls.recycle_children(call.previous_children);
        call.emitted
    }

    fn attach_retained_node(&mut self, node: NodeId) {
        let candidate = self.claim_retained_node_candidate(node);
        self.capture_reused_ancestry(candidate.id);
        if candidate.keeps_link {
            if self.replay_range.is_some() {
                let n = self.tree[node].get();
                self.replay_insertions
                    .retained
                    .push((n.instance_key, n.instance_logic_id));
            }
        } else {
            self.attach_replayed_node(candidate, true);
            self.pop_node();
        }
    }

    pub(crate) fn attach_retained_call(&mut self, id: CallId, logic_id: u64) -> bool {
        let record = &self.calls.records[id];
        if self.calls.replay_root == Some(id) || record.logic_id != logic_id {
            return false;
        }
        if let Some(node) = record.node
            && record.leading == 0
        {
            self.attach_retained_node(node);
        } else {
            let mut output = std::mem::take(&mut self.calls.scratch_output);
            output.clear();
            self.calls.output(id, &mut output);
            for &node in &output {
                self.attach_retained_node(node);
            }
            if output.capacity() <= 512 {
                output.clear();
                self.calls.scratch_output = output;
            }
        }
        let parent = self.calls.parent_of_new_call(Some(id));
        self.calls.ancestry[id].parent = parent;
        self.register_child_call(parent, id);
        true
    }

    pub(crate) fn live_call_snapshot_cached(
        &self,
        id: CallId,
        cached_ctx_ptr: Option<usize>,
    ) -> Option<CachedReplaySnapshot> {
        let snapshot = self.calls.records.get(id)?.snapshot.as_ref()?;
        let context =
            (cached_ctx_ptr != Some(snapshot.context.ptr_addr())).then(|| snapshot.context.clone());
        Some(CachedReplaySnapshot {
            instance_logic_id: snapshot.instance_logic_id,
            group_path: snapshot.group_path,
            instance_key_override: snapshot.instance_key_override,
            context,
            replay: std::rc::Rc::clone(&snapshot.replay),
        })
    }

    pub(crate) fn begin_replace_call(&mut self, id: CallId) -> ReplayReplaceContext {
        self.calls.clear_replay_results();
        let host = self.calls.host(id).expect("replayed call has a host");
        let first = self.calls.first_output(id);
        let next_sibling = match self.calls.last_output(id) {
            Some(last) => last.next_sibling(&self.tree),
            None => self.calls.anchor_after(id),
        };
        self.replay_range = Some(ReplayRange {
            parent: host,
            next_sibling,
        });
        if let Some(first) = first {
            self.queue_replay_children(host, first, next_sibling);
        }
        self.calls.replay_root = Some(id);
        let previous_queue = (!self.node_queue.is_empty()).then(|| self.node_queue.take_vec());
        self.node_queue.push(host);
        ReplayReplaceContext {
            parent_id: host,
            previous_queue,
        }
    }

    pub(crate) fn begin_replace_batch(&mut self, roots: &[(u64, CallId)]) -> ReplayReplaceContext {
        assert!(!roots.is_empty(), "replay batch must contain a call");
        self.calls.clear_replay_results();
        let host = self
            .calls
            .host(roots[0].1)
            .expect("batched calls have a host");
        let first = self
            .calls
            .first_output(roots[0].1)
            .expect("batched call emits a node");
        let last = self
            .calls
            .last_output(roots.last().expect("nonempty batch").1)
            .expect("batched call emits a node");
        debug_assert!(
            roots
                .iter()
                .all(|&(_, id)| self.calls.host(id) == Some(host))
        );
        let next_sibling = last.next_sibling(&self.tree);
        self.replay_range = Some(ReplayRange {
            parent: host,
            next_sibling,
        });
        self.queue_replay_children(host, first, next_sibling);
        self.calls.replay_root = Some(roots[0].1);
        let previous_queue = (!self.node_queue.is_empty()).then(|| self.node_queue.take_vec());
        self.node_queue.push(host);
        ReplayReplaceContext {
            parent_id: host,
            previous_queue,
        }
    }

    pub(crate) fn select_replay_batch_call(&mut self, id: CallId) {
        debug_assert!(self.replay_range.is_some());
        self.calls.replay_root = Some(id);
    }

    pub(super) fn finish_replay_root(&mut self) {
        self.calls.replay_root = None;
    }
}
