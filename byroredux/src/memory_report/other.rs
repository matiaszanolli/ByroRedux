//! Owner row 14 of the Memory Residency PRD's §3.1, "other": the parts the
//! report can size (MRS-TEL-001). The UI's own allocations (Ruffle, egui) are
//! not reachable from here and stay in the unattributed bytes.

use byroredux_core::ecs::World;

/// What row 14 holds, by part.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct OtherParts {
    /// Component storages' own arrays and index pages, by capacity.
    pub(crate) ecs_storage: u64,
    /// The cell loader's cached NIF imports.
    pub(crate) nif_import_cache: u64,
    /// The loose-NIF and actor scene import cache.
    pub(crate) scene_import_cache: u64,
    /// Decoded sound and voice PCM.
    pub(crate) audio_caches: u64,
    /// Opened archives' file tables.
    pub(crate) archive_tables: u64,
    /// The string pool: interned text and its per-entry index, a lower bound
    /// (`StringPool::heap_bytes`). Grows with the distinct names the content
    /// holds and never shrinks (MRS-GRW-004).
    pub(crate) string_pool: u64,
    /// The mesh and static BLAS slot tables, indexed by mesh handle: 8 bytes
    /// per handle ever issued in each, plus the live entries (MRS-GRW-004).
    /// GPU-side, so read from the last ownership sample (at most one cadence
    /// old), which the console command also has. `None` until a sample with a
    /// renderer has run (the first second, or a run with no renderer): the
    /// sample's zero then means unmeasured, and prints as `?` (#7966). With a
    /// renderer the tables are never empty, so a measured figure is non-zero.
    pub(crate) handle_slot_tables: Option<u64>,
}

impl OtherParts {
    /// Size every part. Walks every storage and cached import, so it is for a
    /// report, not a frame.
    pub(crate) fn take(world: &World) -> Self {
        // #7965 — the two sound caches are read directly. This used to run the
        // whole ECS owner sample for these two figures.
        let audio_caches = world
            .try_resource::<byroredux_audio::SoundCache>()
            .map_or(0, |cache| cache.bytes_estimate() as u64)
            + world
                .try_resource::<byroredux_audio::VoiceSoundCache>()
                .map_or(0, |cache| cache.bytes_estimate() as u64);
        Self {
            ecs_storage: world.storage_heap_bytes() as u64,
            nif_import_cache: world
                .try_resource::<crate::cell_loader::NifImportRegistry>()
                .map_or(0, |registry| registry.heap_bytes() as u64),
            scene_import_cache: world
                .try_resource::<crate::scene_import_cache::SceneImportCache>()
                .map_or(0, |cache| cache.heap_bytes() as u64),
            audio_caches,
            archive_tables: crate::asset_provider::resident_archive_table_bytes(),
            string_pool: world
                .try_resource::<byroredux_core::string::StringPool>()
                .map_or(0, |pool| pool.heap_bytes() as u64),
            handle_slot_tables: world
                .try_resource::<byroredux_core::ecs::OwnershipTelemetry>()
                .map(|t| t.current.handle_slot_table_bytes)
                .filter(|&bytes| bytes > 0),
        }
    }

    pub(crate) fn total(&self) -> u64 {
        self.ecs_storage
            + self.nif_import_cache
            + self.scene_import_cache
            + self.audio_caches
            + self.archive_tables
            + self.string_pool
            + self.handle_slot_tables.unwrap_or(0)
    }

    /// `mem.other:` and each part in MiB, for the `mem` command.
    pub(crate) fn line(&self) -> String {
        let parts = [
            ("ecs_storage", Some(self.ecs_storage)),
            ("nif_import_cache", Some(self.nif_import_cache)),
            ("scene_import_cache", Some(self.scene_import_cache)),
            ("audio_caches", Some(self.audio_caches)),
            ("archive_tables", Some(self.archive_tables)),
            ("string_pool", Some(self.string_pool)),
            ("handle_slot_tables", self.handle_slot_tables),
        ];
        let mut line = String::from("mem.other:");
        for (key, bytes) in parts {
            line.push_str(&format!(" {key}_mib={}", super::mib(bytes)));
        }
        line
    }
}

/// Entries held by the caches that outlive a cell unload and are keyed by
/// content, not sized in bytes (MRS-GRW-004): their value types carry no heap
/// accounting, and what bounds them is the number of distinct keys the load
/// order holds, which is what a soak should see level off.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct CacheEntries {
    /// `ActorGraphCache`: graphs, behaviors and skeletons.
    pub(crate) actor_graphs: u64,
    /// `ObjectGraphCache`: resolved projects plus stuck entities.
    pub(crate) object_graphs: u64,
    /// `DecompiledPexCache`: scripts.
    pub(crate) decompiled_pex: u64,
    /// `ObjectSequenceStore`: models with a sequence table.
    pub(crate) object_sequences: u64,
}

impl CacheEntries {
    pub(crate) fn take(world: &World) -> Self {
        Self {
            actor_graphs: world
                .try_resource::<crate::asset_provider::ActorGraphCache>()
                .map_or(0, |c| c.entry_count() as u64),
            object_graphs: world
                .try_resource::<crate::asset_provider::ObjectGraphCache>()
                .map_or(0, |c| c.entry_count() as u64),
            decompiled_pex: world
                .try_resource::<crate::asset_provider::DecompiledPexCache>()
                .map_or(0, |c| c.entry_count() as u64),
            object_sequences: world
                .try_resource::<crate::cell_loader::object_sequences::ObjectSequenceStore>()
                .map_or(0, |c| c.entry_count() as u64),
        }
    }

    /// `mem.caches:` and each count, for the `mem` command and the bench.
    pub(crate) fn line(&self) -> String {
        format!(
            "mem.caches: actor_graph_entries={} object_graph_entries={} decompiled_pex_entries={} object_sequence_entries={}",
            self.actor_graphs, self.object_graphs, self.decompiled_pex, self.object_sequences
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The soak turns every `mem:` continuation line into columns and fails
    /// when the key set changes mid-run, so the lines print the same keys
    /// whether or not a cache's resource exists yet (MRS-GRW-004).
    #[test]
    fn the_cache_lines_print_every_key_with_no_resources() {
        let world = World::new();
        assert_eq!(
            CacheEntries::take(&world).line(),
            "mem.caches: actor_graph_entries=0 object_graph_entries=0 decompiled_pex_entries=0 object_sequence_entries=0"
        );
        let other = OtherParts::take(&world).line();
        for key in ["string_pool_mib=", "handle_slot_tables_mib="] {
            assert!(other.contains(key), "{key} in {other}");
        }
    }

    /// #7965 — a `mem` report walks the ECS storages once: `OtherParts::take`
    /// reads the two sound caches itself instead of running the whole owner
    /// sample, and every printer of `mem.other:` takes the parts the report
    /// already holds instead of calling `take` again.
    #[test]
    fn a_report_takes_the_other_parts_once() {
        let other = include_str!("other.rs");
        let take = &other[other.find("pub(crate) fn take(world: &World) -> Self").unwrap()..];
        let take = &take[..take.find("\n    }\n").unwrap()];
        assert!(!take.contains("sample_ecs_owners"), "the sound caches are read directly");
        assert!(
            include_str!("mod.rs").contains("report.other = other::OtherParts::take(world);"),
            "collect keeps the parts it summed"
        );
        for caller in [
            include_str!("../commands/memory.rs"),
            include_str!("../app_events/harness.rs"),
        ] {
            assert!(
                !caller.contains("OtherParts::take"),
                "a caller prints `report.other` rather than walking the storages again"
            );
        }
    }

    /// #7966 — the slot tables are read from the last ownership sample, whose
    /// default is all zeros: before a sample with a renderer has run the part is
    /// unmeasured and prints `?`, not `0.0`, and counts nothing in the row total.
    #[test]
    fn slot_tables_are_unmeasured_until_a_sample_has_run() {
        let mut world = World::new();
        world.insert_resource(byroredux_core::ecs::OwnershipTelemetry::default());
        let parts = OtherParts::take(&world);
        assert_eq!(parts.handle_slot_tables, None);
        assert!(parts.line().contains("handle_slot_tables_mib=?"), "{}", parts.line());
        world
            .resource_mut::<byroredux_core::ecs::OwnershipTelemetry>()
            .current
            .handle_slot_table_bytes = 3 << 20;
        let parts = OtherParts::take(&world);
        assert_eq!(parts.handle_slot_tables, Some(3 << 20));
        assert!(parts.line().contains("handle_slot_tables_mib=3.0"), "{}", parts.line());
    }

    /// The new parts count toward row 14, so they leave the unattributed share.
    #[test]
    fn the_string_pool_and_slot_tables_count_in_the_row_total() {
        let parts = OtherParts {
            string_pool: 5,
            handle_slot_tables: Some(7),
            ..OtherParts::default()
        };
        assert_eq!(parts.total(), 12);
    }

    #[test]
    fn the_cache_counts_follow_what_each_cache_holds() {
        let mut world = World::new();
        world.insert_resource(crate::asset_provider::DecompiledPexCache::default());
        world.insert_resource(crate::cell_loader::object_sequences::ObjectSequenceStore::default());
        let counts = CacheEntries::take(&world);
        assert_eq!((counts.decompiled_pex, counts.object_sequences), (0, 0));
    }
}
