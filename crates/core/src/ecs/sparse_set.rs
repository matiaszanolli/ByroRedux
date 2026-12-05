//! Sparse-set storage backend.
//!
//! O(1) insert, O(1) remove (swap-remove trick), O(1) lookup.
//! Iteration is dense but not sorted by EntityId.
//! Best for gameplay logic, AI states, status effects, inventory —
//! anything that mutates frequently.

use super::storage::{Component, ComponentStorage, DynStorage, EntityId};
use std::any::Any;

/// Sentinel written into a [`SparsePages`] slot for "this entity has no
/// component here".
///
/// #2148 — the slot type is `u32`, not `Option<u32>`. `u32` has no niche, so
/// `Option<u32>` costs 8 bytes per slot where a sentinel costs 4.
///
/// `u32::MAX` is safe as the empty marker: it encodes a *dense* index, and the
/// dense arrays are bounded by the live component count, which cannot reach
/// `u32::MAX` without exhausting `EntityId` first.
const EMPTY: u32 = u32::MAX;

const PAGE_BITS: u32 = 10;
/// Entity ids covered by one page of the sparse index (4 KiB of slots).
const PAGE_LEN: usize = 1 << PAGE_BITS;

struct Page {
    /// Slots in this page that are not [`EMPTY`].
    live: u32,
    slots: [u32; PAGE_LEN],
}

/// entity → dense index, split into pages allocated on first use.
///
/// #7718 — the index is addressed by raw `EntityId`, and ids are never reused
/// (#372). As one flat array it kept 4 bytes for every id ever spawned in every
/// sparse storage (168 component types at last count), which grew a long
/// session by about 4 MiB per save-load cycle. A page whose entities are all
/// gone is now given back at the next load boundary ([`Self::release_empty`]);
/// what stays per dead range is one 8-byte page-table entry.
#[derive(Default)]
struct SparsePages {
    pages: Vec<Option<Box<Page>>>,
}

impl SparsePages {
    #[inline]
    fn split(entity: EntityId) -> (usize, usize) {
        let idx = entity as usize;
        (idx >> PAGE_BITS, idx & (PAGE_LEN - 1))
    }

    /// The dense index stored for `entity`, if any.
    #[inline]
    fn get(&self, entity: EntityId) -> Option<u32> {
        let (page, offset) = Self::split(entity);
        let slot = self.pages.get(page)?.as_ref()?.slots[offset];
        (slot != EMPTY).then_some(slot)
    }

    /// Store `dense` for `entity`, allocating its page if needed.
    fn set(&mut self, entity: EntityId, dense: u32) {
        let (page, offset) = Self::split(entity);
        if page >= self.pages.len() {
            self.pages.resize_with(page + 1, || None);
        }
        let page = self.pages[page].get_or_insert_with(|| {
            Box::new(Page {
                live: 0,
                slots: [EMPTY; PAGE_LEN],
            })
        });
        page.live += u32::from(page.slots[offset] == EMPTY);
        page.slots[offset] = dense;
    }

    /// Clear `entity`'s slot, returning what it held. The page stays
    /// allocated, so a component inserted and removed every frame costs no
    /// allocation.
    fn take(&mut self, entity: EntityId) -> Option<u32> {
        let (page, offset) = Self::split(entity);
        let page = self.pages.get_mut(page)?.as_mut()?;
        let slot = std::mem::replace(&mut page.slots[offset], EMPTY);
        if slot == EMPTY {
            return None;
        }
        page.live -= 1;
        Some(slot)
    }

    /// Free every page with no live slot, then the page table's empty tail.
    fn release_empty(&mut self) {
        for page in &mut self.pages {
            if page.as_ref().is_some_and(|p| p.live == 0) {
                *page = None;
            }
        }
        let live_end = self
            .pages
            .iter()
            .rposition(Option::is_some)
            .map_or(0, |i| i + 1);
        self.pages.truncate(live_end);
        self.pages.shrink_to_fit();
    }

    fn clear(&mut self) {
        self.pages = Vec::new();
    }

    /// The page table by capacity plus every allocated page.
    fn heap_bytes(&self) -> usize {
        self.pages.capacity() * std::mem::size_of::<Option<Box<Page>>>()
            + self.pages.iter().flatten().count() * std::mem::size_of::<Page>()
    }

    #[cfg(test)]
    fn allocated_pages(&self) -> usize {
        self.pages.iter().flatten().count()
    }
}

pub struct SparseSetStorage<T> {
    /// entity → dense index.
    sparse: SparsePages,
    /// dense index → entity (parallel to `data`).
    dense: Vec<EntityId>,
    /// dense index → component value (parallel to `dense`).
    data: Vec<T>,
    /// Monotonic counter bumped on every structural mutation (insert —
    /// including overwrite/reparent — and remove) when the component opts
    /// into [`Component::TRACK_CHANGES`]. Lets a consumer cheaply answer
    /// "did this storage change shape since I last looked?" without a per-
    /// entity dirty set. Used by transform propagation to detect hierarchy
    /// edits (`Parent` / `Children`) that don't move any `Transform` —
    /// e.g. a reparent that overwrites an existing `Parent` (entity count
    /// unchanged). Stays 0 for non-tracked components (zero overhead).
    structural_gen: u64,
}

impl<T> Default for SparseSetStorage<T> {
    fn default() -> Self {
        Self {
            sparse: SparsePages::default(),
            dense: Vec::new(),
            data: Vec::new(),
            structural_gen: 0,
        }
    }
}

impl<T: Component<Storage = Self>> SparseSetStorage<T> {
    /// Current structural-mutation generation (see [`Self::structural_gen`]).
    /// Compare against a previously-stored value to detect insert/remove
    /// activity since then. Always 0 for components that don't opt into
    /// [`Component::TRACK_CHANGES`].
    pub fn structural_generation(&self) -> u64 {
        self.structural_gen
    }
}

impl<T: Component<Storage = Self>> ComponentStorage<T> for SparseSetStorage<T> {
    fn insert(&mut self, entity: EntityId, component: T) {
        // Structural change (new entry OR overwrite/reparent) — bump the
        // generation for change-tracking consumers. const-false → no-op for
        // non-tracked components.
        if T::TRACK_CHANGES {
            self.structural_gen = self.structural_gen.wrapping_add(1);
        }
        if let Some(slot) = self.sparse.get(entity) {
            // Entity already has this component — overwrite in place.
            self.data[slot as usize] = component;
        } else {
            // New entry: push to the end of the dense arrays.
            let dense_idx = self.dense.len() as u32;
            self.sparse.set(entity, dense_idx);
            self.dense.push(entity);
            self.data.push(component);
        }
    }

    fn remove(&mut self, entity: EntityId) -> Option<T> {
        // Clear the sparse slot for the removed entity.
        let dense_idx = self.sparse.take(entity)? as usize;

        // Structural change — bump generation (only once we know the entity
        // is actually present, matching the `?` early-return above).
        if T::TRACK_CHANGES {
            self.structural_gen = self.structural_gen.wrapping_add(1);
        }

        let last = self.dense.len() - 1;

        if dense_idx == last {
            // Removing the last element — no swap needed.
            self.dense.pop();
            return self.data.pop();
        }

        // Swap-remove: move the last element into the gap.
        let moved_entity = self.dense[last];
        self.dense.swap(dense_idx, last);
        self.data.swap(dense_idx, last);

        self.dense.pop();
        let removed = self.data.pop();

        // Fix up the sparse pointer for the entity that was moved.
        self.sparse.set(moved_entity, dense_idx as u32);

        removed
    }

    fn get(&self, entity: EntityId) -> Option<&T> {
        let slot = self.sparse.get(entity)?;
        self.data.get(slot as usize)
    }

    fn get_mut(&mut self, entity: EntityId) -> Option<&mut T> {
        let slot = self.sparse.get(entity)?;
        self.data.get_mut(slot as usize)
    }

    fn contains(&self, entity: EntityId) -> bool {
        self.sparse.get(entity).is_some()
    }

    fn len(&self) -> usize {
        self.dense.len()
    }

    fn iter(&self) -> Box<dyn Iterator<Item = (EntityId, &T)> + '_> {
        Box::new(self.dense.iter().copied().zip(self.data.iter()))
    }

    fn iter_mut(&mut self) -> Box<dyn Iterator<Item = (EntityId, &mut T)> + '_> {
        Box::new(self.dense.iter().copied().zip(self.data.iter_mut()))
    }
}

impl<T: Component<Storage = Self>> DynStorage for SparseSetStorage<T> {
    fn remove_entity_erased(&mut self, entity: EntityId) {
        <Self as ComponentStorage<T>>::remove(self, entity);
    }

    fn contains_erased(&self, entity: EntityId) -> bool {
        <Self as ComponentStorage<T>>::contains(self, entity)
    }

    fn remove_entities_erased(&mut self, entities: &[EntityId]) {
        debug_assert!(entities.windows(2).all(|pair| pair[0] < pair[1]));
        // #2397 — the one optimization this override exists to add over the
        // trait default: skip the batch entirely when this storage holds no
        // components at all. An exterior unload fans thousands of victims to
        // every registered storage, and most `SparseSetStorage<T>` instances
        // hold none of them (168 sparse component types vs. 10 packed at
        // last count, of which only 4 packed types are production
        // components — re-derive with `grep -rn 'type Storage =
        // \(SparseSet\|Packed\)Storage' --include='*.rs' .` rather than
        // trusting these numbers), so this turns a guaranteed O(victims)
        // empty-storage probe into O(1).
        if self.dense.is_empty() {
            return;
        }
        for &entity in entities {
            <Self as ComponentStorage<T>>::remove(self, entity);
        }
    }

    fn clear_erased(&mut self) {
        self.sparse.clear();
        self.dense.clear();
        self.data.clear();
        // #2148 — `clear()` keeps capacity, so a save-load that replaces the
        // whole entity population would otherwise hand back nothing. This is
        // the one place a full release is unambiguously right: the storage is
        // known empty and the next population starts from scratch.
        self.dense.shrink_to_fit();
        self.data.shrink_to_fit();
        self.structural_gen = self.structural_gen.wrapping_add(1);
    }

    fn heap_bytes(&self) -> usize {
        self.sparse.heap_bytes()
            + self.dense.capacity() * std::mem::size_of::<EntityId>()
            + self.data.capacity() * std::mem::size_of::<T>()
    }

    fn release_unused_index(&mut self) {
        self.sparse.release_empty();
    }

    fn as_any(&self) -> &dyn Any {
        self
    }

    fn as_any_mut(&mut self) -> &mut dyn Any {
        self
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Health(f32);
    impl Component for Health {
        type Storage = SparseSetStorage<Self>;
    }

    #[test]
    fn insert_and_get() {
        let mut s = SparseSetStorage::<Health>::default();
        s.insert(5, Health(100.0));
        s.insert(10, Health(50.0));

        assert_eq!(s.get(5).unwrap().0, 100.0);
        assert_eq!(s.get(10).unwrap().0, 50.0);
        assert!(s.get(0).is_none());
        assert_eq!(s.len(), 2);
    }

    #[test]
    fn overwrite() {
        let mut s = SparseSetStorage::<Health>::default();
        s.insert(3, Health(100.0));
        s.insert(3, Health(75.0));
        assert_eq!(s.get(3).unwrap().0, 75.0);
        assert_eq!(s.len(), 1);
    }

    #[test]
    fn swap_remove() {
        let mut s = SparseSetStorage::<Health>::default();
        s.insert(0, Health(10.0));
        s.insert(1, Health(20.0));
        s.insert(2, Health(30.0));

        // Remove the first — entity 2 should swap into slot 0.
        let removed = s.remove(0).unwrap();
        assert_eq!(removed.0, 10.0);
        assert!(!s.contains(0));
        assert_eq!(s.len(), 2);

        // Entity 1 and 2 should still be intact.
        assert_eq!(s.get(1).unwrap().0, 20.0);
        assert_eq!(s.get(2).unwrap().0, 30.0);
    }

    #[test]
    fn remove_last() {
        let mut s = SparseSetStorage::<Health>::default();
        s.insert(0, Health(10.0));
        s.remove(0);
        assert!(s.is_empty());
    }

    #[test]
    fn remove_nonexistent() {
        let mut s = SparseSetStorage::<Health>::default();
        assert!(s.remove(999).is_none());
    }

    #[test]
    fn iter_all() {
        let mut s = SparseSetStorage::<Health>::default();
        s.insert(3, Health(30.0));
        s.insert(1, Health(10.0));
        s.insert(7, Health(70.0));

        let mut pairs: Vec<_> = s.iter().map(|(e, h)| (e, h.0 as u32)).collect();
        pairs.sort_by_key(|&(e, _)| e);
        assert_eq!(pairs, vec![(1, 10), (3, 30), (7, 70)]);
    }

    #[test]
    fn iter_mut_modify() {
        let mut s = SparseSetStorage::<Health>::default();
        s.insert(0, Health(100.0));
        s.insert(1, Health(200.0));

        for (_entity, health) in s.iter_mut() {
            health.0 *= 2.0;
        }

        assert_eq!(s.get(0).unwrap().0, 200.0);
        assert_eq!(s.get(1).unwrap().0, 400.0);
    }
}

/// #2148 / ECS-2507-02 — the sparse index is sized by the monotonic
/// `EntityId` high-water mark, so it needs both a cheaper slot and a way to
/// give the tail back.
#[cfg(test)]
mod sparse_footprint_tests {
    use super::*;
    use crate::ecs::storage::{Component, ComponentStorage, DynStorage};

    struct Tag(u32);
    impl Component for Tag {
        type Storage = SparseSetStorage<Self>;
    }

    /// The whole point of the sentinel. `u32` has no niche, so `Option<u32>`
    /// pays 8 bytes for 4 bytes of payload.
    #[test]
    fn sparse_slot_is_four_bytes_not_eight() {
        assert_eq!(std::mem::size_of::<u32>(), 4);
        assert_eq!(
            std::mem::size_of::<Option<u32>>(),
            8,
            "if this ever becomes 4, Option<u32> gained a niche and the \
             sentinel could go back to being an Option",
        );
    }

    /// The sentinel must not be reachable as a real dense index. It can't be:
    /// dense length is bounded by the live component count, which is bounded
    /// by the entity count, which exhausts `EntityId` (also u32) first.
    #[test]
    fn empty_sentinel_is_outside_the_dense_index_range() {
        assert_eq!(EMPTY, u32::MAX);
        assert_eq!(
            std::mem::size_of::<EntityId>(),
            std::mem::size_of::<u32>(),
            "EntityId widening would let dense outgrow the sentinel",
        );
    }

    /// #7718 — an insert far above zero allocates the one page it lands in,
    /// not an index up to the id.
    #[test]
    fn a_high_entity_id_costs_one_page() {
        let mut s = SparseSetStorage::<Tag>::default();
        s.insert(5_000_000, Tag(1));
        assert_eq!(s.sparse.allocated_pages(), 1);
        assert_eq!(s.get(5_000_000).map(|t| t.0), Some(1));
        assert!(s.get(0).is_none(), "an unallocated page holds nothing");
        assert!(s.get(5_000_001).is_none());
        assert!(s.get(u32::MAX - 1).is_none(), "past the page table");
    }

    /// Insert high, remove, release: the page and the table must come back.
    #[test]
    fn release_frees_pages_with_nothing_live() {
        let mut s = SparseSetStorage::<Tag>::default();
        s.insert(10_000, Tag(1));
        s.remove(10_000);
        assert_eq!(
            s.sparse.allocated_pages(),
            1,
            "remove alone keeps the page, so per-frame churn never allocates",
        );

        s.release_unused_index();
        assert_eq!(s.sparse.allocated_pages(), 0);
        assert!(s.sparse.pages.is_empty());
    }

    /// A release must never disturb a live entry, including one below, and
    /// one above, a freed page.
    #[test]
    fn release_preserves_live_entries_and_their_dense_indices() {
        let mut s = SparseSetStorage::<Tag>::default();
        s.insert(5, Tag(50));
        s.insert(5_000, Tag(51));
        s.insert(9_000, Tag(90));
        s.remove(5_000);

        s.release_unused_index();

        assert_eq!(s.sparse.allocated_pages(), 2, "only the dead page goes");
        assert_eq!(s.get(5).map(|t| t.0), Some(50));
        assert_eq!(s.get(9_000).map(|t| t.0), Some(90));
        assert!(!s.contains(5_000), "the removed entity stays absent");
        assert_eq!(s.len(), 2, "dense arrays are untouched by the release");

        // And a freed page must be usable again.
        s.insert(5_000, Tag(52));
        assert_eq!(s.get(5_000).map(|t| t.0), Some(52));
        assert_eq!(s.get(5).map(|t| t.0), Some(50));
    }

    /// Swap-remove moves an entry from another page; its slot must follow.
    #[test]
    fn swap_remove_across_pages_repoints_the_moved_entry() {
        let mut s = SparseSetStorage::<Tag>::default();
        s.insert(1, Tag(10));
        s.insert(40_000, Tag(20));
        s.remove(1);
        s.release_unused_index();
        assert_eq!(s.get(40_000).map(|t| t.0), Some(20));
        s.insert(40_000, Tag(21));
        assert_eq!(s.len(), 1, "an overwrite must not add a second entry");
    }

    /// The despawn-heavy cycle: entities spawn at ever-higher ids while a few
    /// long-lived ones stay at the bottom, and the pages in between must not
    /// pile up.
    #[test]
    fn load_unload_cycle_does_not_accumulate_pages() {
        let mut s = SparseSetStorage::<Tag>::default();
        s.insert(0, Tag(0));
        let mut next: EntityId = 1;

        for _cycle in 0..8 {
            let base = next;
            for i in 0..5_000 {
                s.insert(base + i, Tag(i));
            }
            next = base + 5_000;
            // The newest few stay live, as the loaded cell's entities do.
            for i in 0..4_990 {
                s.remove(base + i);
            }
            s.release_unused_index();
            assert!(
                s.sparse.allocated_pages() <= 3,
                "{} pages after a cycle ending at id {next}",
                s.sparse.allocated_pages(),
            );
            for i in 4_990..5_000 {
                s.remove(base + i);
            }
        }

        s.release_unused_index();
        assert_eq!(s.len(), 1);
        assert_eq!(s.sparse.allocated_pages(), 1, "only the long-lived page");
    }

    /// `clear_erased` is the save-load path; it must return capacity, not just
    /// length, or a load leaves the previous population's footprint behind.
    #[test]
    fn clear_erased_releases_capacity() {
        let mut s = SparseSetStorage::<Tag>::default();
        for i in 0..5_000 {
            s.insert(i, Tag(i));
        }
        assert!(s.sparse.allocated_pages() >= 5);

        s.clear_erased();

        assert_eq!(s.sparse.pages.capacity(), 0);
        assert_eq!(s.dense.capacity(), 0);
        assert_eq!(s.data.capacity(), 0);
    }

    // ── remove_entities_erased early-out (#2397) ────────────────────────

    #[test]
    fn remove_entities_erased_removes_every_victim() {
        let mut s = SparseSetStorage::<Tag>::default();
        for i in 0..5u32 {
            s.insert(i, Tag(i));
        }
        let victims = [1u32, 3];
        s.remove_entities_erased(&victims);

        assert_eq!(s.len(), 3);
        assert!(s.get(1).is_none());
        assert!(s.get(3).is_none());
        assert_eq!(s.get(0).unwrap().0, 0);
        assert_eq!(s.get(2).unwrap().0, 2);
        assert_eq!(s.get(4).unwrap().0, 4);
    }

    #[test]
    fn remove_entities_erased_on_empty_storage_is_a_no_op() {
        // #2397 — the early-out this override exists to add: a storage that
        // holds none of the victims (the common case during an exterior
        // unload, where most `SparseSetStorage<T>` types are irrelevant to
        // the despawned batch) must return without touching `sparse`/`dense`
        // at all, not walk the victim slice probing an empty dense array.
        let mut s = SparseSetStorage::<Tag>::default();
        let victims = [10u32, 20, 30];
        s.remove_entities_erased(&victims);

        assert_eq!(s.len(), 0);
        assert!(s.dense.is_empty());
        assert!(
            s.sparse.pages.is_empty(),
            "empty storage must stay untouched, not grow `sparse` to probe absent victims"
        );
    }
}
