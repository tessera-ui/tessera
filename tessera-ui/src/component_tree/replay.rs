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
    prev_ancestors: HashMap<NodeId, Ancestor>,
    same_parent_diff: HashMap<NodeId, (bool, bool)>,
    pub(super) round_mutated: bool,
    pub(super) links_mutated: bool,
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

#[derive(Clone, PartialEq, Eq)]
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

fn recycle_node_map<T>(entries: &mut HashMap<NodeId, T>) {
    if entries.capacity() > 2048 {
        *entries = HashMap::default();
    } else {
        entries.clear();
    }
}

impl ReplayAncestry {
    pub(super) fn clear_detached(&mut self) {
        recycle_node_map(&mut self.detached_roots);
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
            if !self.replay_ancestry.replaced.contains_key(&id) {
                let previous = self.ancestor(id, true);
                self.replay_ancestry.replaced.insert(id, previous);
            }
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
        self.mark_replay_links_mutated();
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

    pub(super) fn claim_retained_node_candidate(&mut self, id: NodeId) -> ReplayCandidate {
        if !self.replay_ancestry.pending_children.is_empty()
            && let Some(parent) = self.current_build_node_id()
            && let Some(index) = self
                .replay_ancestry
                .pending_children
                .iter()
                .rposition(|(pid, _)| *pid == parent)
            && self.replay_ancestry.pending_children[index].1.first == id
        {
            let pending = &mut self.replay_ancestry.pending_children[index].1;
            match id.next_sibling(&self.tree) {
                Some(next) if Some(next) != pending.end => pending.first = next,
                _ => {
                    self.replay_ancestry.pending_children.remove(index);
                }
            }
            return ReplayCandidate {
                id,
                keeps_link: true,
            };
        }
        let mut branch = id;
        while !self.replay_ancestry.detached_roots.contains_key(&branch) {
            let Some(parent) = self.tree[branch].parent() else {
                break;
            };
            self.detach_replay_suffix(parent);
            if self.replay_ancestry.detached_roots.contains_key(&branch) {
                break;
            }
            branch = parent;
        }
        ReplayCandidate {
            id,
            keeps_link: false,
        }
    }

    pub(super) fn capture_reused_ancestry(&mut self, root: NodeId) {
        let entry = &self.tree[root];
        let prev_parent = entry
            .parent()
            .or_else(|| self.replay_ancestry.detached_roots.get(&root).copied());
        let (prev_order, same_parent_as_last) = if !self.replay_ancestry.links_mutated {
            let same_parent = matches!(
                self.replay_ancestry.last_captured,
                Some((last_parent, _, _)) if last_parent == prev_parent
            );
            (0, same_parent)
        } else {
            match self.replay_ancestry.last_captured {
                Some((last_parent, last_node, last_order)) if last_parent == prev_parent => (
                    if entry.previous_sibling() == Some(last_node) {
                        last_order + 1
                    } else {
                        sibling_index(root, &self.tree)
                    },
                    true,
                ),
                _ => (sibling_index(root, &self.tree), false),
            }
        };
        self.replay_ancestry.last_captured = Some((prev_parent, root, prev_order));
        if self.replay_ancestry.links_mutated
            && !same_parent_as_last
            && let Some(parent) = prev_parent
        {
            self.ensure_prev_ancestors(parent);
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
            order: if self.replay_ancestry.links_mutated {
                sibling_index(id, &self.tree)
            } else {
                0
            },
            semantics: self
                .metadatas
                .get(&id)
                .and_then(|metadata| metadata.accessibility())
                .map(|semantics| {
                    let (traverses, tooltip) = semantics.descendant_context();
                    (node.instance_key, traverses, tooltip.map(str::to_owned))
                }),
            focus: node
                .interaction_opt()
                .and_then(|interaction| interaction.focus_registration)
                .map(|focus| (focus.id, focus.kind)),
            coordinate_space: (node.layout_coordinate_space && node.role == NodeRole::Layout)
                .then_some(node.instance_key),
        }
    }

    fn consumer_ancestry(&self, root: NodeId, previous: bool) -> ConsumerAncestry {
        let mut result = ConsumerAncestry::default();
        let mut next = Some(root);
        while let Some(id) = next {
            let saved = previous
                .then(|| {
                    self.replay_ancestry
                        .prev_ancestors
                        .get(&id)
                        .or_else(|| self.replay_ancestry.replaced.get(&id))
                })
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

    fn ensure_prev_ancestors(&mut self, root: NodeId) {
        let mut next = Some(root);
        while let Some(id) = next {
            if self.replay_ancestry.prev_ancestors.contains_key(&id) {
                break;
            }
            let ancestor = self
                .replay_ancestry
                .replaced
                .get(&id)
                .cloned()
                .unwrap_or_else(|| self.ancestor(id, true));
            next = ancestor.parent;
            self.replay_ancestry.prev_ancestors.insert(id, ancestor);
        }
    }

    fn diff_same_parent(
        &self,
        parent: NodeId,
        same_parent_diff: &mut HashMap<NodeId, (bool, bool)>,
    ) -> (bool, bool) {
        if let Some(&cached) = same_parent_diff.get(&parent) {
            return cached;
        }
        if !self.replay_ancestry.links_mutated {
            let entry = &self.tree[parent];
            let (anc_changed, anc_coord_changed) = match entry.parent() {
                Some(grandparent) => self.diff_same_parent(grandparent, same_parent_diff),
                None => (false, false),
            };
            let diff = if let Some(prev) = self.replay_ancestry.replaced.get(&parent) {
                let curr = self.ancestor(parent, false);
                let changed = anc_changed || *prev != curr;
                let coord_changed =
                    if prev.coordinate_space.is_some() || curr.coordinate_space.is_some() {
                        prev.coordinate_space != curr.coordinate_space
                    } else {
                        anc_coord_changed
                    };
                (changed, coord_changed)
            } else {
                let node = entry.get();
                let own_coord = node.layout_coordinate_space && node.role == NodeRole::Layout;
                (anc_changed, !own_coord && anc_coord_changed)
            };
            same_parent_diff.insert(parent, diff);
            return diff;
        }
        let curr = self.ancestor(parent, false);
        let diff = match self.replay_ancestry.prev_ancestors.get(&parent) {
            Some(prev) if prev.parent == curr.parent => {
                let (anc_changed, anc_coord_changed) = match curr.parent {
                    Some(grandparent) => self.diff_same_parent(grandparent, same_parent_diff),
                    None => (false, false),
                };
                let changed = anc_changed || *prev != curr;
                let coord_changed =
                    if prev.coordinate_space.is_some() || curr.coordinate_space.is_some() {
                        prev.coordinate_space != curr.coordinate_space
                    } else {
                        anc_coord_changed
                    };
                (changed, coord_changed)
            }
            Some(_) => {
                let prev_full = self.consumer_ancestry(parent, true);
                let curr_full = self.consumer_ancestry(parent, false);
                (
                    prev_full != curr_full,
                    prev_full.coordinate_space != curr_full.coordinate_space,
                )
            }
            None => {
                let curr_full = self.consumer_ancestry(parent, false);
                (true, curr_full.coordinate_space.is_some())
            }
        };
        same_parent_diff.insert(parent, diff);
        diff
    }

    pub(super) fn mark_replay_links_mutated(&mut self) {
        self.replay_ancestry.round_mutated = true;
        if self.replay_ancestry.links_mutated {
            return;
        }
        self.replay_ancestry.links_mutated = true;
        for (&id, anc) in &mut self.replay_ancestry.replaced {
            if self.tree.get(id).is_some_and(|n| !n.is_removed()) {
                anc.order = sibling_index(id, &self.tree);
            }
        }
        for entry in &mut self.replay_ancestry.reused {
            if self.tree.get(entry.root).is_some_and(|n| !n.is_removed()) {
                entry.prev_order = sibling_index(entry.root, &self.tree);
            }
        }
        if !self.replay_ancestry.reused.is_empty() {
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
                self.ensure_prev_ancestors(parent);
            }
        }
        self.replay_ancestry.last_captured = None;
    }

    pub(super) fn mark_replay_round_mutated(&mut self) {
        self.replay_ancestry.round_mutated = true;
    }

    pub(super) fn finish_replay_ancestry(&mut self) {
        let round_mutated = std::mem::take(&mut self.replay_ancestry.round_mutated);
        let links_mutated = self.replay_ancestry.links_mutated;
        self.replay_ancestry.last_captured = None;
        if !round_mutated {
            self.replay_ancestry.links_mutated = false;
            self.replay_ancestry.reused.clear();
            if self.replay_ancestry.reused.capacity() > 2048 {
                self.replay_ancestry.reused.shrink_to(2048);
            }
            recycle_node_map(&mut self.replay_ancestry.prev_ancestors);
            recycle_node_map(&mut self.replay_ancestry.replaced);
            return;
        }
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
            let curr_order = if !links_mutated {
                0
            } else {
                let order = match last_checked {
                    Some((last_parent, last_node, last_order))
                        if last_parent == curr_parent
                            && entry.previous_sibling() == Some(last_node) =>
                    {
                        last_order + 1
                    }
                    _ => sibling_index(root, &self.tree),
                };
                last_checked = Some((curr_parent, root, order));
                order
            };

            let (parent_changed, parent_coord_changed) = if prev_parent == curr_parent {
                if let Some(parent) = curr_parent {
                    self.diff_same_parent(parent, &mut same_parent_diff)
                } else {
                    (false, false)
                }
            } else {
                let prev_full = prev_parent.map(|p| self.consumer_ancestry(p, true));
                let curr_full = curr_parent.map(|p| self.consumer_ancestry(p, false));
                let prev_coord = prev_full.as_ref().and_then(|a| a.coordinate_space);
                let curr_coord = curr_full.as_ref().and_then(|a| a.coordinate_space);
                (prev_full != curr_full, prev_coord != curr_coord)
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
        if reused.capacity() > 2048 {
            reused.shrink_to(2048);
        }
        if same_parent_diff.capacity() > 2048 {
            same_parent_diff = HashMap::default();
        } else {
            same_parent_diff.clear();
        }
        self.replay_ancestry.same_parent_diff = same_parent_diff;
        self.replay_ancestry.reused = reused;
        recycle_node_map(&mut self.replay_ancestry.prev_ancestors);
        recycle_node_map(&mut self.replay_ancestry.replaced);
        self.replay_ancestry.links_mutated = false;
    }
}
