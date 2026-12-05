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
}

impl OtherParts {
    /// Size every part. Walks every storage and cached import, so it is for a
    /// report, not a frame.
    pub(crate) fn take(world: &World) -> Self {
        let mut audio = byroredux_core::ecs::OwnershipSnapshot::default();
        crate::ownership_sample::sample_ecs_owners(world, &mut audio);
        Self {
            ecs_storage: world.storage_heap_bytes() as u64,
            nif_import_cache: world
                .try_resource::<crate::cell_loader::NifImportRegistry>()
                .map_or(0, |registry| registry.heap_bytes() as u64),
            scene_import_cache: world
                .try_resource::<crate::scene_import_cache::SceneImportCache>()
                .map_or(0, |cache| cache.heap_bytes() as u64),
            audio_caches: audio.sound_cache_bytes + audio.voice_cache_bytes,
            archive_tables: crate::asset_provider::resident_archive_table_bytes(),
        }
    }

    pub(crate) fn total(&self) -> u64 {
        self.ecs_storage
            + self.nif_import_cache
            + self.scene_import_cache
            + self.audio_caches
            + self.archive_tables
    }

    /// `mem.other:` and each part in MiB, for the `mem` command.
    pub(crate) fn line(&self) -> String {
        let parts = [
            ("ecs_storage", self.ecs_storage),
            ("nif_import_cache", self.nif_import_cache),
            ("scene_import_cache", self.scene_import_cache),
            ("audio_caches", self.audio_caches),
            ("archive_tables", self.archive_tables),
        ];
        let mut line = String::from("mem.other:");
        for (key, bytes) in parts {
            line.push_str(&format!(" {key}_mib={}", super::mib(Some(bytes))));
        }
        line
    }
}
