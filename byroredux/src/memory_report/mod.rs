//! The `mem:` line: the process's memory, what the allocator holds, and the
//! bytes of each memory owner of the Memory Residency PRD's §3.1
//! (MRS-TEL-001, -003, -006; design in `docs/engine/memory-budget.md`
//! § Memory report).
//!
//! The owner walks are proportional to the record index and the world, so they
//! run only for the line (bench summary, `mem` command), never on the per-frame
//! telemetry cadence.

pub(crate) mod allocator;
pub(crate) mod collision;
pub(crate) mod dead_textures;
pub(crate) mod heap_profile;
pub(crate) mod other;
pub(crate) mod process;

use byroredux_core::ecs::World;
use byroredux_renderer::VulkanContext;

pub(crate) use allocator::AllocatorStats;
pub(crate) use process::ProcessMemory;

/// What an owner's bytes are, per the PRD's §3.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Disposition {
    /// Needed for what is on screen or simulated.
    Needed,
    /// Needed later or on demand, held now.
    Deferrable,
    /// A duplicate of bytes held elsewhere, or read by nothing.
    DupDead,
}

impl Disposition {
    fn token(self) -> &'static str {
        match self {
            Self::Needed => "needed",
            Self::Deferrable => "deferrable",
            Self::DupDead => "dupdead",
        }
    }
}

/// One row of the PRD's §3.1, except row 1 (allocator-held), which the line
/// carries as `alloc_free_mib`, and row 15, which Texture Streaming reports.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Owner {
    NavmeshBodies,
    PlacedRefsLoaded,
    PlacedRefsPersistent,
    PlacedRefsPrefab,
    PlacedRefsOther,
    PlacedRefsReleased,
    RecordLocator,
    TerrainRecords,
    OtherRecords,
    PluginBytes,
    WalkerTables,
    GeometryPools,
    Collision,
    UploadQueue,
    IdleClips,
    DeadTextureRoles,
    MaterialIndex,
    Other,
}

impl Owner {
    pub(crate) const COUNT: usize = 18;
    pub(crate) const ALL: [Owner; Self::COUNT] = [
        Self::NavmeshBodies,
        Self::PlacedRefsLoaded,
        Self::PlacedRefsPersistent,
        Self::PlacedRefsPrefab,
        Self::PlacedRefsOther,
        Self::PlacedRefsReleased,
        Self::RecordLocator,
        Self::TerrainRecords,
        Self::OtherRecords,
        Self::PluginBytes,
        Self::WalkerTables,
        Self::GeometryPools,
        Self::Collision,
        Self::UploadQueue,
        Self::IdleClips,
        Self::DeadTextureRoles,
        Self::MaterialIndex,
        Self::Other,
    ];

    /// The field name on the line, before `_mib`.
    pub(crate) fn key(self) -> &'static str {
        match self {
            Self::NavmeshBodies => "navmesh_bodies",
            Self::PlacedRefsLoaded => "placed_refs_loaded",
            Self::PlacedRefsPersistent => "placed_refs_persistent",
            Self::PlacedRefsPrefab => "placed_refs_prefab",
            Self::PlacedRefsOther => "placed_refs_other",
            Self::PlacedRefsReleased => "placed_refs_released",
            Self::RecordLocator => "record_locator",
            Self::TerrainRecords => "terrain_records",
            Self::OtherRecords => "other_records",
            Self::PluginBytes => "plugin_bytes",
            Self::WalkerTables => "walker_tables",
            Self::GeometryPools => "geometry_pools",
            Self::Collision => "collision",
            Self::UploadQueue => "upload_queue",
            Self::IdleClips => "idle_clips",
            Self::DeadTextureRoles => "dead_texture_roles",
            Self::MaterialIndex => "material_index",
            Self::Other => "other",
        }
    }

    /// The disposition today (the left side of §3.1's "today → target").
    pub(crate) fn disposition(self) -> Disposition {
        match self {
            Self::NavmeshBodies
            | Self::GeometryPools
            | Self::Collision
            | Self::DeadTextureRoles => Disposition::DupDead,
            Self::PlacedRefsLoaded
            | Self::PlacedRefsPersistent
            | Self::PlacedRefsPrefab
            | Self::PlacedRefsOther
            | Self::PlacedRefsReleased
            | Self::TerrainRecords
            | Self::WalkerTables
            | Self::IdleClips => Disposition::Deferrable,
            Self::OtherRecords
            | Self::RecordLocator
            | Self::PluginBytes
            | Self::UploadQueue
            | Self::MaterialIndex
            | Self::Other => Disposition::Needed,
        }
    }

    /// Dead texture roles are device memory: printed, but left out of the
    /// host sum the unattributed share is taken against.
    pub(crate) fn is_host(self) -> bool {
        self != Self::DeadTextureRoles
    }

    fn index(self) -> usize {
        Self::ALL.iter().position(|o| *o == self).expect("every owner is in ALL")
    }
}

/// Everything the `mem:` line prints. `None` is a figure this platform or this
/// session cannot read; it prints as `?`, never as zero.
#[derive(Clone, Debug, Default)]
pub(crate) struct MemoryReport {
    pub(crate) process: Option<ProcessMemory>,
    /// Process VRAM (PRD §2): NVML's per-process used memory
    /// ([`process::process_vram`]).
    pub(crate) vram: Option<u64>,
    /// Device-local `heapUsage` from `VK_EXT_memory_budget`: the engine's own
    /// view of the device, kept beside the definition for devices without NVML.
    pub(crate) vram_heap_usage: Option<u64>,
    pub(crate) allocator: Option<AllocatorStats>,
    /// The last allocator return (MRS-ALC-002). `mallinfo2`'s free count does
    /// not drop when a return releases pages, so the line carries the RSS the
    /// return released beside it.
    pub(crate) last_return: Option<allocator::ReturnRecord>,
    /// Live heap bytes, known only in a `dhat-heap` build (MRS-TEL-003).
    pub(crate) live_heap: Option<u64>,
    /// The session's high water of queued upload bytes (MRS-UPL-002).
    pub(crate) peak_upload_queue: Option<u64>,
    pub(crate) owners: [Option<u64>; Owner::COUNT],
    /// Held placed references that are neither persistent nor a pack-in
    /// template's (MRS-G-007: the index should hold none).
    pub(crate) other_placed_refs: Option<u64>,
    /// The parts of owner row 14 the report summed, kept so the `mem.other:`
    /// line prints what the row was built from instead of walking the storages
    /// again (#7965).
    pub(crate) other: other::OtherParts,
}

impl MemoryReport {
    pub(crate) fn owner(&self, owner: Owner) -> Option<u64> {
        self.owners[owner.index()]
    }

    pub(crate) fn set_owner(&mut self, owner: Owner, bytes: u64) {
        self.owners[owner.index()] = Some(bytes);
    }

    /// Host owners summed; owners not measured count as zero, so they land in
    /// the unattributed share.
    fn host_owner_bytes(&self) -> u64 {
        Owner::ALL
            .iter()
            .filter(|o| o.is_host())
            .filter_map(|o| self.owner(*o))
            .sum()
    }

    /// Host owners and the allocator's free bytes.
    fn attributed_host_bytes(&self) -> u64 {
        self.host_owner_bytes() + self.allocator.map_or(0, |a| a.free)
    }

    /// Host owners as a share of live heap: MRS-TEL-003 asks for it to be
    /// within 15 % of 1 on every acceptance scene.
    pub(crate) fn owner_coverage(&self) -> Option<f64> {
        let live = self.live_heap.filter(|b| *b > 0)?;
        Some(self.host_owner_bytes() as f64 / live as f64)
    }

    /// RSS less every attributed host byte. Signed: the allocator's free count
    /// includes pages already released, so it can exceed what is resident.
    pub(crate) fn unattributed(&self) -> Option<i64> {
        let rss = self.process?.rss as i64;
        Some(rss - self.attributed_host_bytes() as i64)
    }

    /// The one-line machine-readable form.
    pub(crate) fn line(&self) -> String {
        let mut line = String::from("mem:");
        let mut field = |key: &str, value: Option<u64>| {
            line.push_str(&format!(" {key}_mib={}", mib(value)));
        };
        field("rss", self.process.map(|p| p.rss));
        field("peak_rss", self.process.map(|p| p.peak_rss));
        field("swap", self.process.map(|p| p.swap));
        field("vram", self.vram);
        field("vram_heap_usage", self.vram_heap_usage);
        field("alloc_free", self.allocator.map(|a| a.free));
        field("alloc_in_use", self.allocator.map(|a| a.in_use));
        let unattributed = self.unattributed();
        line.push_str(&format!(
            " unattributed_mib={}",
            unattributed.map_or("?".to_owned(), |b| format!("{:.1}", b as f64 / MIB))
        ));
        let share = unattributed
            .zip(self.process)
            .filter(|(_, p)| p.rss > 0)
            .map(|(u, p)| format!("{:.3}", u as f64 / p.rss as f64));
        line.push_str(&format!(" unattributed_share={}", share.as_deref().unwrap_or("?")));
        line.push_str(&format!(
            " last_return_ms={} last_return_drop_mib={}",
            self.last_return
                .map_or("?".to_owned(), |r| format!("{:.2}", r.duration_us as f64 / 1000.0)),
            self.last_return
                .map_or("?".to_owned(), |r| format!("{:.1}", r.rss_drop as f64 / MIB)),
        ));
        let mut field = |key: &str, value: Option<u64>| {
            line.push_str(&format!(" {key}_mib={}", mib(value)));
        };
        field("live_heap", self.live_heap);
        field("peak_upload_queue", self.peak_upload_queue);
        line.push_str(&format!(
            " placed_refs_other={}",
            self.other_placed_refs.map_or("?".to_owned(), |count| count.to_string())
        ));
        line.push_str(&format!(
            " owner_coverage={}",
            self.owner_coverage().map_or("?".to_owned(), |c| format!("{c:.3}"))
        ));
        for owner in Owner::ALL {
            line.push_str(&format!(
                " {}_mib={}:{}",
                owner.key(),
                mib(self.owner(owner)),
                owner.disposition().token()
            ));
        }
        line
    }
}

const MIB: f64 = 1024.0 * 1024.0;

fn mib(bytes: Option<u64>) -> String {
    bytes.map_or("?".to_owned(), |b| format!("{:.1}", b as f64 / MIB))
}

/// Collect a report. `renderer` is `None` for the console command, which has
/// only the `World`; the device-side figures then come from the last
/// telemetry sample.
pub(crate) fn collect(world: &World, renderer: Option<&VulkanContext>) -> MemoryReport {
    use byroredux_renderer::vulkan::allocator::GpuMemoryBudget;
    let vram_heap_usage = match renderer {
        Some(ctx) => ctx.live_memory_budget().map(|(usage, _)| usage),
        None => world
            .try_resource::<GpuMemoryBudget>()
            .and_then(|b| b.live_heap_usage_bytes),
    };
    let mut report = MemoryReport {
        process: ProcessMemory::read(),
        vram: process::process_vram(),
        vram_heap_usage,
        allocator: allocator::stats(),
        last_return: allocator::last_return(),
        live_heap: heap_profile::live_heap_bytes(),
        peak_upload_queue: None,
        owners: [None; Owner::COUNT],
        other_placed_refs: None,
        other: other::OtherParts::default(),
    };
    sample_record_index(&mut report);
    // Rows 8 and 10: read now with a renderer, else from the last ownership
    // telemetry sample (at most one cadence old).
    let (pools, queue) = match renderer {
        Some(ctx) => (
            ctx.mesh_registry.host_geometry_pool_bytes(),
            ctx.texture_registry.pending_dds_upload_bytes(),
        ),
        None => world
            .try_resource::<byroredux_core::ecs::OwnershipTelemetry>()
            .map_or((0, 0), |t| (t.current.geometry_pool_bytes, t.current.upload_queue_bytes)),
    };
    report.set_owner(Owner::Collision, collision::CollisionCensus::take(world).bytes() as u64);
    if let Some(clips) = world.try_resource::<byroredux_core::animation::AnimationClipRegistry>() {
        report.set_owner(Owner::IdleClips, clips.heap_bytes() as u64);
    }
    report.set_owner(Owner::MaterialIndex, crate::asset_provider::resident_material_index_bytes());
    report.other = other::OtherParts::take(world);
    report.set_owner(Owner::Other, report.other.total());
    // Row 12 needs the texture registry, so the console (no device) prints `?`.
    if let Some(ctx) = renderer {
        report.set_owner(Owner::DeadTextureRoles, dead_textures::dead_role_texture_bytes(world, ctx));
    }
    if let Some(bytes) = *WALKER_TABLE_BYTES.lock().unwrap_or_else(|e| e.into_inner()) {
        report.set_owner(Owner::WalkerTables, bytes.max(0) as u64);
    }
    report.set_owner(Owner::GeometryPools, pools);
    report.set_owner(Owner::UploadQueue, queue);
    report.peak_upload_queue = Some(UPLOAD_QUEUE_PEAK.load(std::sync::atomic::Ordering::Relaxed));
    report
}

/// Owner row 7: the bytes the whole-index walkers' tables hold, summed over
/// every build. A rebuild replaces the tables it installs, so its delta is the
/// new size less the old and the sum stays the current size.
static WALKER_TABLE_BYTES: std::sync::Mutex<Option<i64>> = std::sync::Mutex::new(None);

/// Build the whole-index walkers' tables in `build` and record what they hold
/// (owner row 7). An estimate, like row 5: whatever another thread allocates or
/// frees meanwhile is counted with them.
pub(crate) fn measure_walker_tables<R>(build: impl FnOnce() -> R) -> R {
    let (result, retained) = allocator::retained_by(build);
    if let Some(retained) = retained {
        let mut total = WALKER_TABLE_BYTES.lock().unwrap_or_else(|e| e.into_inner());
        *total = Some(total.unwrap_or(0) + retained);
    }
    result
}

/// The session's high water of queued upload bytes (MRS-UPL-002).
static UPLOAD_QUEUE_PEAK: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

/// Record the upload queue's size after a texture was queued (MRS-UPL-002).
pub(crate) fn note_upload_queue_bytes(bytes: u64) {
    UPLOAD_QUEUE_PEAK.fetch_max(bytes, std::sync::atomic::Ordering::Relaxed);
}

/// PRD §3.1 rows 2–6, from the session's resident record index.
fn sample_record_index(report: &mut MemoryReport) {
    // The parse runs on the frame thread, as does this report, so no plugin is
    // held whole while the report is taken (row 6).
    report.set_owner(Owner::PluginBytes, 0);
    let Some((index, index_bytes)) = crate::cell_loader::load_order::resident_record_index()
    else {
        // No load order was parsed (a loose-NIF session): the index holds nothing.
        for owner in [
            Owner::NavmeshBodies,
            Owner::PlacedRefsLoaded,
            Owner::PlacedRefsPersistent,
            Owner::PlacedRefsPrefab,
            Owner::PlacedRefsOther,
            Owner::PlacedRefsReleased,
            Owner::RecordLocator,
            Owner::TerrainRecords,
            Owner::OtherRecords,
        ] {
            report.set_owner(owner, 0);
        }
        report.other_placed_refs = Some(0);
        return;
    };
    let bytes = index.heap_bytes_by_owner();
    report.set_owner(Owner::NavmeshBodies, bytes.navmesh_bodies as u64);
    // MRS-G-007 splits held references into loaded-cell and persistent ones.
    // The index holds none for a loaded cell: a load reads them into the job
    // that spawns them, and the index is immutable once shared.
    report.set_owner(Owner::PlacedRefsLoaded, 0);
    report.set_owner(Owner::PlacedRefsPersistent, bytes.placed_refs_persistent as u64);
    report.set_owner(Owner::PlacedRefsPrefab, bytes.placed_refs_prefab as u64);
    report.set_owner(Owner::PlacedRefsOther, bytes.placed_refs_other as u64);
    report.set_owner(Owner::PlacedRefsReleased, bytes.placed_refs_released as u64);
    report.set_owner(Owner::RecordLocator, index.cells.locator_heap_bytes() as u64);
    report.other_placed_refs = Some(bytes.other_refs as u64);
    report.set_owner(Owner::TerrainRecords, bytes.terrain as u64);
    // Row 5 is the index's total less rows 2–4; unknown where the total is.
    if let Some(total) = index_bytes {
        let rows = (bytes.navmesh_bodies + bytes.total_placed_refs() + bytes.terrain) as u64;
        report.set_owner(Owner::OtherRecords, total.saturating_sub(rows));
    }
}

/// RSS and VRAM at one instant, for the per-load deltas of MRS-TEL-002.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct MemoryMark {
    rss: Option<u64>,
    vram: Option<u64>,
}

impl MemoryMark {
    pub(crate) fn now() -> Self {
        Self { rss: ProcessMemory::read().map(|p| p.rss), vram: process::process_vram() }
    }

    /// `rss_mib=… rss_delta_mib=… vram_mib=… vram_delta_mib=…` against an
    /// earlier mark; a figure either mark lacks prints as `?`.
    pub(crate) fn delta_since(self, start: MemoryMark) -> String {
        let delta = |now: Option<u64>, then: Option<u64>| {
            now.zip(then).map_or("?".to_owned(), |(now, then)| {
                format!("{:+.1}", (now as f64 - then as f64) / MIB)
            })
        };
        format!(
            "rss_mib={} rss_delta_mib={} vram_mib={} vram_delta_mib={}",
            mib(self.rss),
            delta(self.rss, start.rss),
            mib(self.vram),
            delta(self.vram, start.vram)
        )
    }
}

#[cfg(test)]
mod tests;
