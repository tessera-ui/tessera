use crate::NodeId;

#[derive(Clone)]
pub(super) struct DenseNodeMap<T> {
    entries: Vec<(NodeId, T)>,
    indices: Vec<u32>,
}

impl<T> Default for DenseNodeMap<T> {
    fn default() -> Self {
        Self {
            entries: Vec::new(),
            indices: Vec::new(),
        }
    }
}

impl<T> DenseNodeMap<T> {
    #[inline]
    fn slot(id: NodeId) -> usize {
        usize::from(id) - 1
    }

    #[inline]
    fn slot_index(&self, id: NodeId) -> Option<usize> {
        let idx = *self.indices.get(Self::slot(id))?;
        idx.checked_sub(1).map(|index| index as usize)
    }

    #[inline]
    fn index(&self, id: NodeId) -> Option<usize> {
        let index = self.slot_index(id)?;
        (self.entries[index].0 == id).then_some(index)
    }

    #[cold]
    #[inline(never)]
    fn grow_indices(&mut self, slot: usize) {
        self.indices.resize(slot + 1, 0);
    }

    #[inline]
    pub(super) fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    #[inline]
    pub(super) fn len(&self) -> usize {
        self.entries.len()
    }

    #[inline]
    pub(super) fn capacity(&self) -> usize {
        self.entries.capacity().max(self.indices.capacity())
    }

    #[inline]
    pub(super) fn contains_key(&self, id: NodeId) -> bool {
        self.index(id).is_some()
    }

    #[inline]
    pub(super) fn id_at_slot(&self, id: NodeId) -> Option<NodeId> {
        Some(self.entries[self.slot_index(id)?].0)
    }

    #[inline]
    pub(super) fn get(&self, id: NodeId) -> Option<&T> {
        Some(&self.entries[self.index(id)?].1)
    }

    #[inline]
    pub(super) fn get_mut(&mut self, id: NodeId) -> Option<&mut T> {
        let index = self.index(id)?;
        Some(&mut self.entries[index].1)
    }

    #[inline]
    pub(super) fn get_or_insert_with(&mut self, id: NodeId, make: impl FnOnce() -> T) -> &mut T {
        self.get_or_insert_with_flag(id, make).0
    }

    #[inline]
    pub(super) fn get_or_insert_with_flag(
        &mut self,
        id: NodeId,
        make: impl FnOnce() -> T,
    ) -> (&mut T, bool) {
        let slot = Self::slot(id);
        if slot >= self.indices.len() {
            self.grow_indices(slot);
        } else {
            let idx = self.indices[slot];
            if idx != 0 {
                let index = (idx - 1) as usize;
                if self.entries[index].0 == id {
                    return (&mut self.entries[index].1, false);
                }
                self.entries[index] = (id, make());
                return (&mut self.entries[index].1, true);
            }
        }
        let index = self.entries.len();
        self.entries.push((id, make()));
        self.indices[slot] = (index + 1) as u32;
        (&mut self.entries[index].1, true)
    }

    #[inline]
    pub(super) fn insert(&mut self, id: NodeId, value: T) -> &mut T {
        let slot = Self::slot(id);
        if slot >= self.indices.len() {
            self.grow_indices(slot);
        } else {
            let idx = self.indices[slot];
            if idx != 0 {
                let index = (idx - 1) as usize;
                self.entries[index] = (id, value);
                return &mut self.entries[index].1;
            }
        }
        let index = self.entries.len();
        self.entries.push((id, value));
        self.indices[slot] = (index + 1) as u32;
        &mut self.entries[index].1
    }

    #[inline]
    pub(super) fn remove(&mut self, id: NodeId) -> Option<T> {
        let index = self.index(id)?;
        self.indices[Self::slot(id)] = 0;
        let (_, value) = self.entries.swap_remove(index);
        if let Some((moved, _)) = self.entries.get(index) {
            self.indices[Self::slot(*moved)] = (index + 1) as u32;
        }
        Some(value)
    }

    #[inline]
    pub(super) fn clear(&mut self) {
        for (id, _) in self.entries.drain(..) {
            self.indices[Self::slot(id)] = 0;
        }
    }

    #[inline]
    pub(super) fn drain(&mut self) -> impl Iterator<Item = (NodeId, T)> + '_ {
        let indices = &mut self.indices;
        self.entries.drain(..).inspect(move |(id, _)| {
            indices[Self::slot(*id)] = 0;
        })
    }

    #[inline]
    pub(super) fn iter(&self) -> impl Iterator<Item = (NodeId, &T)> {
        self.entries.iter().map(|(id, value)| (*id, value))
    }

    #[inline]
    pub(super) fn keys(&self) -> impl Iterator<Item = NodeId> + '_ {
        self.entries.iter().map(|(id, _)| *id)
    }

    #[inline]
    pub(super) fn values(&self) -> impl Iterator<Item = &T> {
        self.entries.iter().map(|(_, value)| value)
    }

    pub(super) fn values_mut(&mut self) -> impl Iterator<Item = &mut T> {
        self.entries.iter_mut().map(|(_, value)| value)
    }

    pub(super) fn trim_spare_capacity(&mut self) {
        while self.indices.last().is_some_and(|&idx| idx == 0) {
            self.indices.pop();
        }
        if self.indices.len() < self.indices.capacity() / 4 {
            self.indices.shrink_to(self.indices.len() * 2);
        }
        if self.entries.len() < self.entries.capacity() / 4 {
            self.entries.shrink_to(self.entries.len() * 2);
        }
    }
}

/// O(1) sparse-set backed by a contiguous `Vec<NodeId>` and dense index table.
/// Eliminates hashing for hot per-frame `NodeId` dirty/changed sets.
#[derive(Clone, Default)]
pub(crate) struct DenseNodeSet {
    items: Vec<NodeId>,
    indices: Vec<u32>,
}

impl DenseNodeSet {
    #[inline]
    fn slot(id: NodeId) -> usize {
        usize::from(id) - 1
    }

    #[inline]
    pub(crate) fn is_empty(&self) -> bool {
        self.items.is_empty()
    }

    #[inline]
    pub(crate) fn len(&self) -> usize {
        self.items.len()
    }

    #[inline]
    pub(crate) fn capacity(&self) -> usize {
        self.items.capacity().max(self.indices.capacity())
    }

    #[inline]
    pub(crate) fn as_slice(&self) -> &[NodeId] {
        &self.items
    }

    #[inline]
    pub(crate) fn contains(&self, id: &NodeId) -> bool {
        let slot = Self::slot(*id);
        let Some(&idx) = self.indices.get(slot) else {
            return false;
        };
        idx != 0 && self.items[(idx - 1) as usize] == *id
    }

    #[cold]
    #[inline(never)]
    fn grow_indices(&mut self, slot: usize) {
        self.indices.resize(slot + 1, 0);
    }

    #[inline]
    pub(crate) fn insert(&mut self, id: NodeId) -> bool {
        let slot = Self::slot(id);
        if slot >= self.indices.len() {
            self.grow_indices(slot);
        } else {
            let idx = self.indices[slot];
            if idx != 0 {
                if self.items[(idx - 1) as usize] == id {
                    return false;
                }
                self.items[(idx - 1) as usize] = id;
                return true;
            }
        }
        self.items.push(id);
        self.indices[slot] = self.items.len() as u32;
        true
    }

    #[inline]
    pub(crate) fn remove(&mut self, id: &NodeId) -> bool {
        let slot = Self::slot(*id);
        let Some(&idx) = self.indices.get(slot) else {
            return false;
        };
        if idx == 0 {
            return false;
        }
        let pos = (idx - 1) as usize;
        if self.items[pos] != *id {
            return false;
        }
        self.indices[slot] = 0;
        let last = self.items.pop().expect("non-empty DenseNodeSet");
        if pos < self.items.len() {
            self.items[pos] = last;
            self.indices[Self::slot(last)] = idx;
        }
        true
    }

    #[inline]
    pub(crate) fn clear(&mut self) {
        for id in self.items.drain(..) {
            self.indices[Self::slot(id)] = 0;
        }
    }

    #[inline]
    pub(crate) fn iter(&self) -> std::slice::Iter<'_, NodeId> {
        self.items.iter()
    }

    pub(crate) fn drain(&mut self) -> impl Iterator<Item = NodeId> + '_ {
        let indices = &mut self.indices;
        self.items.drain(..).inspect(move |&id| {
            indices[Self::slot(id)] = 0;
        })
    }

    pub(crate) fn retain(&mut self, mut keep: impl FnMut(&NodeId) -> bool) {
        let mut i = 0;
        while i < self.items.len() {
            let id = self.items[i];
            if keep(&id) {
                i += 1;
            } else {
                self.indices[Self::slot(id)] = 0;
                let last = self.items.pop().expect("non-empty DenseNodeSet");
                if i < self.items.len() {
                    self.items[i] = last;
                    self.indices[Self::slot(last)] = (i + 1) as u32;
                }
            }
        }
    }
}

impl Extend<NodeId> for DenseNodeSet {
    fn extend<T: IntoIterator<Item = NodeId>>(&mut self, iter: T) {
        for id in iter {
            self.insert(id);
        }
    }
}

impl FromIterator<NodeId> for DenseNodeSet {
    fn from_iter<T: IntoIterator<Item = NodeId>>(iter: T) -> Self {
        let mut set = Self::default();
        set.extend(iter);
        set
    }
}

impl<'a> IntoIterator for &'a DenseNodeSet {
    type Item = &'a NodeId;
    type IntoIter = std::slice::Iter<'a, NodeId>;

    fn into_iter(self) -> Self::IntoIter {
        self.items.iter()
    }
}
