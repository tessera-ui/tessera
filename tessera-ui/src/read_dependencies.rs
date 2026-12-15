use std::{collections::hash_map::Entry, hash::Hash};

use rustc_hash::{FxHashMap as HashMap, FxHashSet as HashSet};
use smallvec::SmallVec;

use crate::inline_set::InlineSet;

pub(crate) struct ReadDependencies<K, R> {
    readers_by_key: HashMap<K, InlineSet<R>>,
    keys_by_reader: HashMap<R, SmallVec<[K; 1]>>,
}

impl<K, R> Default for ReadDependencies<K, R> {
    fn default() -> Self {
        Self {
            readers_by_key: HashMap::default(),
            keys_by_reader: HashMap::default(),
        }
    }
}

impl<K: Copy + Eq + Hash, R: Copy + Eq + Hash> ReadDependencies<K, R> {
    #[inline]
    pub(crate) fn is_empty(&self) -> bool {
        self.keys_by_reader.is_empty()
    }

    pub(crate) fn record(&mut self, key: K, reader: R) {
        if !InlineSet::insert_at(self.readers_by_key.entry(key), reader) {
            return;
        }
        self.keys_by_reader.entry(reader).or_default().push(key);
    }

    pub(crate) fn readers(&self, key: &K) -> Option<impl Iterator<Item = R> + '_> {
        self.readers_by_key.get(key).map(InlineSet::iter)
    }

    pub(crate) fn remove_reader(&mut self, reader: &R) {
        if self.keys_by_reader.is_empty() {
            return;
        }
        let Some(keys) = self.keys_by_reader.remove(reader) else {
            return;
        };
        for key in keys {
            if let Entry::Occupied(mut entry) = self.readers_by_key.entry(key)
                && entry.get_mut().remove_and_is_empty(reader)
            {
                entry.remove();
            }
        }
    }

    pub(crate) fn remove_readers(&mut self, readers: &HashSet<R>) {
        self.remove_readers_with(readers, |_, _| {});
    }

    pub(crate) fn remove_readers_matching(&mut self, mut predicate: impl FnMut(&R) -> bool) {
        if self.keys_by_reader.is_empty() {
            return;
        }
        let mut touched_keys = HashSet::default();
        self.keys_by_reader.retain(|reader, keys| {
            if predicate(reader) {
                for &key in keys.iter() {
                    touched_keys.insert(key);
                }
                false
            } else {
                true
            }
        });
        for key in touched_keys {
            if let Entry::Occupied(mut entry) = self.readers_by_key.entry(key)
                && entry
                    .get_mut()
                    .retain_and_is_empty(|reader| !predicate(reader))
            {
                entry.remove();
            }
        }
    }

    pub(crate) fn remove_readers_with(
        &mut self,
        readers: &HashSet<R>,
        mut on_key_updated: impl FnMut(K, bool),
    ) {
        if self.keys_by_reader.is_empty() || readers.is_empty() {
            return;
        }
        if readers.len() <= 8 {
            for reader in readers {
                let Some(keys) = self.keys_by_reader.remove(reader) else {
                    continue;
                };
                for key in keys {
                    if let Entry::Occupied(mut entry) = self.readers_by_key.entry(key) {
                        let is_empty = entry.get_mut().remove_and_is_empty(reader);
                        if is_empty {
                            entry.remove();
                        }
                        on_key_updated(key, is_empty);
                    }
                }
            }
            return;
        }

        let mut touched_keys = HashSet::default();
        if self.keys_by_reader.len() <= readers.len() {
            self.keys_by_reader.retain(|reader, keys| {
                if readers.contains(reader) {
                    for &key in keys.iter() {
                        touched_keys.insert(key);
                    }
                    false
                } else {
                    true
                }
            });
        } else {
            for reader in readers {
                let Some(keys) = self.keys_by_reader.remove(reader) else {
                    continue;
                };
                for key in keys {
                    touched_keys.insert(key);
                }
            }
        }

        for key in touched_keys {
            if let Entry::Occupied(mut entry) = self.readers_by_key.entry(key) {
                let is_empty = entry.get_mut().remove_set_and_is_empty(readers);
                if is_empty {
                    entry.remove();
                }
                on_key_updated(key, is_empty);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::ReadDependencies;

    #[test]
    fn removing_a_reader_preserves_other_readers_of_shared_keys() {
        let mut dependencies = ReadDependencies::default();
        dependencies.record("shared", 1);
        dependencies.record("shared", 1);
        dependencies.record("private", 1);
        dependencies.record("shared", 2);
        assert_eq!(
            dependencies
                .readers(&"shared")
                .expect("test fixture provides readers")
                .count(),
            2
        );

        dependencies.remove_reader(&1);
        assert!(
            dependencies
                .readers(&"shared")
                .expect("test fixture provides readers")
                .eq([2])
        );
        assert!(dependencies.readers(&"private").is_none());

        dependencies.record("shared", 1);
        dependencies.remove_reader(&2);
        assert!(
            dependencies
                .readers(&"shared")
                .expect("test fixture provides readers")
                .eq([1])
        );
        dependencies.remove_reader(&1);
        assert!(dependencies.readers(&"shared").is_none());
    }
}
