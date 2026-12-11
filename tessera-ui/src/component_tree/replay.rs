use rustc_hash::FxHashMap as HashMap;
use smallvec::SmallVec;

use crate::{
    NodeId,
    focus::{FocusHandleId, FocusRegistrationKind},
};

use super::{ComponentNode, ComponentTree, NodeRole, sibling_index};

pub(super) struct ReplayCandidate {
    pub(super) id: NodeId,
    pub(super) keeps_link: bool,
}

#[derive(Default)]
pub(super) struct ReplayAncestry {
    pending_children: Vec<(NodeId, PendingChildren)>,
    pub(super) detached_roots: HashMap<NodeId, NodeId>,
    replaced: HashMap<NodeId, Ancestor>,
    reused: Vec<ReusedNode>,
    last_captured: Option<(Option<NodeId>, NodeId, usize)>,
    prev_parent_cache: HashMap<NodeId, ConsumerAncestry>,
    curr_parent_cache: HashMap<NodeId, ConsumerAncestry>,
    same_parent_diff: HashMap<NodeId, (bool, bool)>,
    pub(super) round_mutated: bool,
}

struct ReusedNode {
    root: NodeId,
    prev_parent: Option<NodeId>,
    prev_order: usize,
}

struct PendingChildren {
    first: NodeId,
    end: Option<NodeId>,
}

#[derive(Clone)]
struct Ancestor {
    parent: Option<NodeId>,
    order: usize,
    semantics: Option<(u64, bool, Option<String>)>,
    focus: Option<(FocusHandleId, FocusRegistrationKind)>,
    coordinate_space: Option<u64>,
}

#[derive(Clone, Default, PartialEq, Eq)]
struct ConsumerAncestry {
    // Retained roots are captured every frame; typical depths stay inline.
    order: SmallVec<[usize; 16]>,
    semantics: SmallVec<[(u64, bool, Option<String>); 2]>,
    focus: SmallVec<[(FocusHandleId, FocusRegistrationKind); 2]>,
    coordinate_space: Option<u64>,
}

impl ReplayAncestry {
    pub(super) fn clear_detached(&mut self) {
        fn recycle<T>(entries: &mut HashMap<NodeId, T>) {
            if entries.capacity() > 256 {
                *entries = HashMap::default();
            } else {
                entries.clear();
            }
        }
        recycle(&mut self.detached_roots);
        recycle(&mut self.replaced);
        self.last_captured = None;
        self.pending_children.clear();
        if self.pending_children.capacity() > 256 {
            self.pending_children.shrink_to(256);
        }
    }
}

impl ComponentTree {
    pub(super) fn queue_replay_children(
        &mut self,
        parent: NodeId,
        first: NodeId,
        end: Option<NodeId>,
    ) {
        let pending = &mut self.replay_ancestry.pending_children;
        if let Some((_, children)) = pending.iter_mut().rev().find(|(id, _)| *id == parent) {
            *children = PendingChildren { first, end };
        } else {
            pending.push((parent, PendingChildren { first, end }));
        }
    }

    pub(super) fn preserve_replay_children(&mut self, id: NodeId) {
        if let Some(first) = self.tree[id].first_child() {
            // Retained descendants need the ancestor's old inherited metadata
            // even when the ancestor keeps its arena ID.
            self.mark_replay_round_mutated();
            let previous = self.ancestor(id, true);
            self.replay_ancestry.replaced.insert(id, previous);
            self.queue_replay_children(id, first, None);
        }
    }

    pub(super) fn next_replay_child(&self, parent: NodeId) -> Option<NodeId> {
        self.replay_ancestry
            .pending_children
            .iter()
            .rev()
            .find_map(|(id, children)| (*id == parent).then_some(children.first))
    }

    pub(super) fn detach_replay_suffix(&mut self, parent: NodeId) {
        let children = &mut self.replay_ancestry.pending_children;
        let Some(index) = children.iter().rposition(|(id, _)| *id == parent) else {
            return;
        };
        let (_, pending) = children.remove(index);
        self.mark_replay_round_mutated();
        self.tree[parent].get_mut().layout_children_dirty = true;
        let mut next = Some(pending.first);
        while let Some(child) = next.filter(|&child| Some(child) != pending.end) {
            next = child.next_sibling(&self.tree);
            child.detach(&mut self.tree);
            self.replay_ancestry.detached_roots.insert(child, parent);
        }
    }

    pub(super) fn claim_replay_candidate(
        &mut self,
        instance_key: u64,
        compatible: impl FnOnce(&ComponentNode) -> bool,
    ) -> Option<ReplayCandidate> {
        if self.replay_ancestry.pending_children.is_empty()
            && self.replay_ancestry.detached_roots.is_empty()
        {
            return None;
        }
        if let Some(parent) = self.current_build_node_id()
            && let Some(index) = self
                .replay_ancestry
                .pending_children
                .iter()
                .rposition(|(id, _)| *id == parent)
            && self.tree[self.replay_ancestry.pending_children[index].1.first]
                .get()
                .instance_key
                == instance_key
        {
            let pending = &mut self.replay_ancestry.pending_children[index].1;
            let id = pending.first;
            if !compatible(self.tree[id].get()) {
                return None;
            }
            match id.next_sibling(&self.tree) {
                Some(next) if Some(next) != pending.end => pending.first = next,
                _ => {
                    self.replay_ancestry.pending_children.remove(index);
                }
            }
            return Some(ReplayCandidate {
                id,
                keeps_link: true,
            });
        }
        let id = self.find_node_id_by_instance_key(instance_key)?;
        let mut branch = id;
        while !self.replay_ancestry.detached_roots.contains_key(&branch) {
            let parent = self.tree[branch].parent()?;
            // Reordered children become individually claimable. Detaching a
            // pending suffix once avoids searching it for every moved child.
            self.detach_replay_suffix(parent);
            if self.replay_ancestry.detached_roots.contains_key(&branch) {
                break;
            }
            branch = parent;
        }
        compatible(self.tree[id].get()).then_some(ReplayCandidate {
            id,
            keeps_link: false,
        })
    }

    pub(super) fn capture_reused_ancestry(&mut self, root: NodeId) {
        let entry = &self.tree[root];
        let prev_parent = entry
            .parent()
            .or_else(|| self.replay_ancestry.detached_roots.get(&root).copied());
        let (prev_order, same_parent_as_last) = match self.replay_ancestry.last_captured {
            Some((last_parent, last_node, last_order)) if last_parent == prev_parent => (
                if entry.previous_sibling() == Some(last_node) {
                    last_order + 1
                } else {
                    sibling_index(root, &self.tree)
                },
                true,
            ),
            _ => (sibling_index(root, &self.tree), false),
        };
        self.replay_ancestry.last_captured = Some((prev_parent, root, prev_order));
        if self.replay_ancestry.round_mutated
            && !same_parent_as_last
            && let Some(parent) = prev_parent
        {
            self.ensure_cached_ancestry(parent, true);
        }
        self.replay_ancestry.reused.push(ReusedNode {
            root,
            prev_parent,
            prev_order,
        });
    }

    fn ancestor(&self, id: NodeId, previous: bool) -> Ancestor {
        let entry = &self.tree[id];
        let node = entry.get();
        let parent = entry.parent().or_else(|| {
            previous
                .then(|| self.replay_ancestry.detached_roots.get(&id).copied())
                .flatten()
        });
        Ancestor {
            parent,
            order: sibling_index(id, &self.tree),
            semantics: self
                .metadatas
                .get(&id)
                .and_then(|metadata| metadata.accessibility())
                .map(|semantics| {
                    let (traverses, tooltip) = semantics.descendant_context();
                    (node.instance_key, traverses, tooltip.map(str::to_owned))
                }),
            focus: node
                .interaction()
                .focus_registration
                .map(|focus| (focus.id, focus.kind)),
            coordinate_space: (node.layout_coordinate_space && node.role == NodeRole::Layout)
                .then_some(node.instance_key),
        }
    }

    fn consumer_ancestry(&self, root: NodeId, previous: bool) -> ConsumerAncestry {
        let cache = if previous {
            &self.replay_ancestry.prev_parent_cache
        } else {
            &self.replay_ancestry.curr_parent_cache
        };
        let mut result = ConsumerAncestry::default();
        let mut next = Some(root);
        while let Some(id) = next {
            if let Some(cached) = cache.get(&id) {
                result.order.extend_from_slice(&cached.order);
                result.semantics.extend(cached.semantics.iter().cloned());
                result.focus.extend_from_slice(&cached.focus);
                if result.coordinate_space.is_none() {
                    result.coordinate_space = cached.coordinate_space;
                }
                break;
            }
            let saved = previous
                .then(|| self.replay_ancestry.replaced.get(&id))
                .flatten();
            let live;
            let ancestor = match saved {
                Some(saved) => saved,
                None => {
                    live = self.ancestor(id, previous);
                    &live
                }
            };
            result.order.push(ancestor.order);
            result.semantics.extend(ancestor.semantics.iter().cloned());
            result.focus.extend(ancestor.focus);
            if result.coordinate_space.is_none() {
                result.coordinate_space = ancestor.coordinate_space;
            }
            next = ancestor.parent;
        }
        result
    }

    fn ensure_cached_ancestry(&mut self, root: NodeId, previous: bool) {
        let already_cached = if previous {
            self.replay_ancestry.prev_parent_cache.contains_key(&root)
        } else {
            self.replay_ancestry.curr_parent_cache.contains_key(&root)
        };
        if already_cached {
            return;
        }
        let mut chain = SmallVec::<[(NodeId, Ancestor); 8]>::new();
        let mut next = Some(root);
        let mut tail: Option<ConsumerAncestry> = None;
        while let Some(id) = next {
            let cached = if previous {
                self.replay_ancestry.prev_parent_cache.get(&id)
            } else {
                self.replay_ancestry.curr_parent_cache.get(&id)
            };
            if let Some(cached) = cached {
                tail = Some(cached.clone());
                break;
            }
            let ancestor = previous
                .then(|| self.replay_ancestry.replaced.get(&id).cloned())
                .flatten()
                .unwrap_or_else(|| self.ancestor(id, previous));
            next = ancestor.parent;
            chain.push((id, ancestor));
        }
        let mut acc = tail.unwrap_or_default();
        for (id, ancestor) in chain.into_iter().rev() {
            let mut cur = ConsumerAncestry::default();
            cur.order.push(ancestor.order);
            cur.order.extend_from_slice(&acc.order);
            if let Some(sem) = ancestor.semantics {
                cur.semantics.push(sem);
            }
            cur.semantics.extend(acc.semantics.iter().cloned());
            if let Some(foc) = ancestor.focus {
                cur.focus.push(foc);
            }
            cur.focus.extend_from_slice(&acc.focus);
            cur.coordinate_space = ancestor.coordinate_space.or(acc.coordinate_space);
            if previous {
                self.replay_ancestry
                    .prev_parent_cache
                    .insert(id, cur.clone());
            } else {
                self.replay_ancestry
                    .curr_parent_cache
                    .insert(id, cur.clone());
            }
            acc = cur;
        }
    }

    pub(super) fn mark_replay_round_mutated(&mut self) {
        if self.replay_ancestry.round_mutated {
            return;
        }
        self.replay_ancestry.round_mutated = true;
        if self.replay_ancestry.reused.is_empty() {
            return;
        }
        let mut last_parent: Option<NodeId> = None;
        let parents: SmallVec<[NodeId; 16]> = self
            .replay_ancestry
            .reused
            .iter()
            .filter_map(|entry| {
                let parent = entry.prev_parent?;
                if last_parent == Some(parent) {
                    return None;
                }
                last_parent = Some(parent);
                Some(parent)
            })
            .collect();
        for parent in parents {
            self.ensure_cached_ancestry(parent, true);
        }
    }

    pub(super) fn finish_replay_ancestry(&mut self) {
        let round_mutated = std::mem::take(&mut self.replay_ancestry.round_mutated);
        self.replay_ancestry.last_captured = None;
        if !round_mutated {
            self.replay_ancestry.reused.clear();
            if self.replay_ancestry.reused.capacity() > 512 {
                self.replay_ancestry.reused.shrink_to(512);
            }
            if self.replay_ancestry.prev_parent_cache.capacity() > 256 {
                self.replay_ancestry.prev_parent_cache = HashMap::default();
            } else {
                self.replay_ancestry.prev_parent_cache.clear();
            }
            return;
        }
        self.replay_ancestry.curr_parent_cache.clear();
        let mut reused = std::mem::take(&mut self.replay_ancestry.reused);
        let mut same_parent_diff = std::mem::take(&mut self.replay_ancestry.same_parent_diff);
        same_parent_diff.clear();
        let mut last_checked: Option<(Option<NodeId>, NodeId, usize)> = None;
        for ReusedNode {
            root,
            prev_parent,
            prev_order,
        } in reused.drain(..)
        {
            if self.tree.get(root).is_none_or(|node| node.is_removed()) {
                continue;
            }
            let entry = &self.tree[root];
            let curr_parent = entry.parent();
            let curr_order = match last_checked {
                Some((last_parent, last_node, last_order))
                    if last_parent == curr_parent
                        && entry.previous_sibling() == Some(last_node) =>
                {
                    last_order + 1
                }
                _ => sibling_index(root, &self.tree),
            };
            last_checked = Some((curr_parent, root, curr_order));

            let (parent_changed, parent_coord_changed) = if prev_parent == curr_parent {
                if let Some(parent) = curr_parent {
                    if let Some(&cached) = same_parent_diff.get(&parent) {
                        cached
                    } else {
                        self.ensure_cached_ancestry(parent, false);
                        let curr = self
                            .replay_ancestry
                            .curr_parent_cache
                            .get(&parent)
                            .expect("cached curr");
                        let prev = self.replay_ancestry.prev_parent_cache.get(&parent);
                        let diff = match prev {
                            Some(prev) => {
                                (curr != prev, curr.coordinate_space != prev.coordinate_space)
                            }
                            None => (true, curr.coordinate_space.is_some()),
                        };
                        same_parent_diff.insert(parent, diff);
                        diff
                    }
                } else {
                    (false, false)
                }
            } else {
                let prev_coord = prev_parent.and_then(|parent| {
                    self.replay_ancestry
                        .prev_parent_cache
                        .get(&parent)
                        .and_then(|ancestry| ancestry.coordinate_space)
                });
                let curr_coord = curr_parent.and_then(|parent| {
                    if !self.replay_ancestry.curr_parent_cache.contains_key(&parent) {
                        let computed = self.consumer_ancestry(parent, false);
                        self.replay_ancestry
                            .curr_parent_cache
                            .insert(parent, computed);
                    }
                    self.replay_ancestry
                        .curr_parent_cache
                        .get(&parent)
                        .and_then(|ancestry| ancestry.coordinate_space)
                });
                let parent_changed = match (
                    prev_parent.and_then(|p| self.replay_ancestry.prev_parent_cache.get(&p)),
                    curr_parent.and_then(|p| self.replay_ancestry.curr_parent_cache.get(&p)),
                ) {
                    (Some(a), Some(b)) => a != b,
                    (None, None) => false,
                    _ => true,
                };
                (parent_changed, prev_coord != curr_coord)
            };

            if parent_coord_changed {
                let node = self.tree[root].get();
                let own_coord = node.layout_coordinate_space && node.role == NodeRole::Layout;
                if !own_coord {
                    self.pending_position_observers.extend(
                        root.descendants(&self.tree)
                            .filter(|id| self.position_observer_nodes.contains(id)),
                    );
                }
            }
            if parent_changed || curr_order != prev_order {
                tracing::debug!(
                    target: "tessera_ui::replay",
                    fn_name = %self.tree[root].get().fn_name,
                    prev_order,
                    curr_order,
                    parent_changed,
                    "retained_ancestry_changed"
                );
                self.changed_frame_nodes
                    .extend(root.descendants(&self.tree));
            }
        }
        if reused.capacity() > 512 {
            reused.shrink_to(512);
        }
        if same_parent_diff.capacity() > 256 {
            same_parent_diff = HashMap::default();
        } else {
            same_parent_diff.clear();
        }
        self.replay_ancestry.same_parent_diff = same_parent_diff;
        self.replay_ancestry.reused = reused;
        if self.replay_ancestry.prev_parent_cache.capacity() > 256 {
            self.replay_ancestry.prev_parent_cache = HashMap::default();
        } else {
            self.replay_ancestry.prev_parent_cache.clear();
        }
        if self.replay_ancestry.curr_parent_cache.capacity() > 256 {
            self.replay_ancestry.curr_parent_cache = HashMap::default();
        } else {
            self.replay_ancestry.curr_parent_cache.clear();
        }
    }
}
