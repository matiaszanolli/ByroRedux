//! Fallout 4 actors' idle pose by animation archetype (M47.2).
//!
//! Actors' behavior graphs are not executed here, but a graph's *start* is data:
//! the humanoid `MTBehavior.hkx` enters `MTIdles`, refers to `DialogueBehavior.hkx`
//! and starts in `PoseA_Idle1` ([`byroredux_hkx::BehaviorGraph::start_clip`]). Which
//! file that name means is the actor's subgraph entry's job (CK *Subgraphs*: the
//! RACE's "Subgraph Data" entry that matches the most of the actor's keywords names
//! the behavior graph and an ordered list of animation folders): the clip is the
//! first folder holding it, so a nervous woman's `Animations\PoseA_Idle1.hkt`
//! resolves to `...\MT\Nervous\Female\PoseA_Idle1.hkx` and a neutral man's to
//! `...\MT\Neutral\PoseA_Idle1.hkx`. `Actor.ChangeAnimArchetype` changes which entry
//! an actor matches, so it changes which file its idle is.
//!
//! A clip is built when an actor first needs it (MRS-ANM-001), not at world setup:
//! [`prepare_archetype_idles`] only readies [`ArchetypeIdleClips`], `systems::archetype_idle_system`
//! [`request`](ArchetypeIdleClips::request)s the entry an actor matches, and the frame's actor-graph
//! step ([`submit_archetype_idles`], [`deliver_archetype_idles`]) builds it. The archive reads and the
//! decodes (behavior graph, rig, clip) run on a worker (`archetype_idle` kind, MRS-ANM-002); only the
//! conversion to an `AnimationClip`, which interns bone names in the `StringPool`, runs on the frame
//! thread, and each build logs both durations.

use super::actor_graph::project_directory;
use super::animation::convert_hkx_clip;
use super::{MeshArchives, TextureProvider};
use crate::worker_pool::{Finished, JobCtx, JobId, JobSpec, Outcome, WorkerPool, ARCHETYPE_IDLE};
use byroredux_core::animation::AnimationClipRegistry;
use byroredux_core::ecs::resource::Resource;
use byroredux_core::ecs::World;
use byroredux_core::string::StringPool;
use byroredux_hkx::{BehaviorGraph, HkxAnimation, HkxSkeleton};
use byroredux_plugin::esm::records::{SubgraphData, SubgraphRole};
use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Instant;

/// The longest a clip's build may hold the frame thread (MRS-ANM-002).
pub(crate) const FRAME_THREAD_BUILD_BUDGET_MS: f64 = 2.0;

/// What a job holds while it decodes: the behavior graph, the rig and the clip, a few MiB for
/// a humanoid (the graph and rig are cached after the first build of a project).
const BUILD_FOOTPRINT: u64 = 16 << 20;

/// A subgraph entry's identity for [`ArchetypeIdleClips`]: its behavior graph and
/// animation folders, case-folded as the archives fold them (#7180).
pub(crate) fn idle_key(entry: &SubgraphData) -> String {
    let mut key = byroredux_core::paths::fold_case(&entry.behavior_graph);
    for folder in &entry.animation_paths {
        key.push('|');
        key.push_str(&byroredux_core::paths::fold_case(folder));
    }
    key
}

/// What the builds learn about a project, kept between them: the idle clip *name* of each behavior
/// graph, the rig of each project, and the file each entry's clip name resolves to. The job owns the
/// lock while it runs; the kind's cap of one means no two contend.
#[derive(Default)]
struct BuildCaches {
    idle_names: HashMap<String, Option<String>>,
    skeletons: HashMap<String, Option<Arc<HkxSkeleton>>>,
    resolved: HashMap<String, Option<String>>,
}

/// Where an `MT` subgraph entry's idle clip stands.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum IdleClip {
    /// Registered under this clip handle.
    Ready(u32),
    /// The entry has no clip: its graph is not a Havok file, did not decode, or the clip is in none of its folders.
    Missing,
    /// Not built yet: [`ArchetypeIdleClips::request`] it.
    NotBuilt,
}

/// The idle clip each `MT` subgraph entry resolves to, built on first need. `NOT_SAVED_BY_DESIGN`:
/// rebuilt from the archives.
#[derive(Default)]
pub(crate) struct ArchetypeIdleClips {
    handles: HashMap<String, Option<u32>>,
    /// Entries asked for and not yet submitted.
    queued: Vec<SubgraphData>,
    /// Keys queued or building: not asked twice.
    requested: HashSet<String>,
    /// The key of each job the pool has not handed back.
    jobs: HashMap<JobId, String>,
    caches: Arc<Mutex<BuildCaches>>,
    /// Moves when a build lands, so `archetype_idle_system`'s pass gate reopens.
    generation: u64,
}

impl Resource for ArchetypeIdleClips {}

impl ArchetypeIdleClips {
    #[cfg(test)]
    pub(crate) fn for_test(clips: &[(&SubgraphData, u32)]) -> Self {
        Self { handles: clips.iter().map(|(entry, clip)| (idle_key(entry), Some(*clip))).collect(), ..Self::default() }
    }

    pub(crate) fn state(&self, entry: &SubgraphData) -> IdleClip {
        match self.handles.get(&idle_key(entry)) {
            Some(Some(clip)) => IdleClip::Ready(*clip),
            Some(None) => IdleClip::Missing,
            None if !is_havok_graph(&entry.behavior_graph) => IdleClip::Missing,
            None => IdleClip::NotBuilt,
        }
    }

    /// Ask for `entry`'s clip: queued once, built by the next [`submit_archetype_idles`].
    pub(crate) fn request(&mut self, entry: &SubgraphData) {
        let key = idle_key(entry);
        if self.handles.contains_key(&key) || !is_havok_graph(&entry.behavior_graph) || !self.requested.insert(key) {
            return;
        }
        self.queued.push(entry.clone());
    }

    /// Moves each time a build lands (or fails): the idle pass keys on it.
    pub(crate) fn generation(&self) -> u64 {
        self.generation
    }

    pub(crate) fn settle(&mut self, key: String, handle: Option<u32>) {
        self.requested.remove(&key);
        self.handles.insert(key, handle);
        self.generation += 1;
    }
}

/// Ready [`ArchetypeIdleClips`] when the load order has an `MT` subgraph entry whose behavior graph is a Havok
/// file the engine reads; returns how many such entries it has. No clip is built here (MRS-ANM-001).
///
/// No game is named (AIP-WALK-001): an index whose `RACE`s author no `MT` entry, or whose entries name a
/// graph format with no reader, readies nothing.
pub(crate) fn prepare_archetype_idles(world: &mut World) -> usize {
    let (total, readable) = match world.try_resource::<byroredux_scripting::anim_subgraph::SubgraphTable>() {
        Some(table) => table
            .entries_for(SubgraphRole::Mt)
            .fold((0, 0), |(total, readable), entry| (total + 1, readable + usize::from(is_havok_graph(&entry.behavior_graph)))),
        None => return 0,
    };
    if total > readable {
        log::debug!("archetype idle: {} MT entries name a graph format with no reader", total - readable);
    }
    if readable > 0 {
        world.init_resource::<ArchetypeIdleClips>();
        log::info!("Fallout 4 archetype idles: {readable} MT subgraph entries, each built when an actor first needs it");
    }
    readable
}

/// Whether [`submit_archetype_idles`] or [`deliver_archetype_idles`] has something to do. Two resource reads.
pub(crate) fn archetype_idle_work_pending(world: &World) -> bool {
    world.try_resource::<ArchetypeIdleClips>().is_some_and(|clips| !clips.queued.is_empty() || !clips.jobs.is_empty())
}

/// Whether an entry is waiting for a job to be submitted (the archives are needed only then).
pub(crate) fn archetype_idle_submit_pending(world: &World) -> bool {
    world.try_resource::<ArchetypeIdleClips>().is_some_and(|clips| !clips.queued.is_empty())
}

/// The file stem of an animation name a graph's clip carries
/// (`Animations\PoseA_Idle1.hkt` → `posea_idle1`).
fn clip_stem(animation: &str) -> Option<String> {
    let name = animation.rsplit(['\\', '/']).next()?;
    let stem = name.rsplit_once('.').map_or(name, |(stem, _)| stem);
    (!stem.is_empty()).then(|| stem.to_ascii_lowercase())
}

/// Whether an `MT` entry's behavior graph is a Havok file the engine can read (AIP-WALK-001: the data test that
/// replaces a game check). Fallout 4 names `.hkx` behavior graphs; Starfield's entries name `.agx` animation-text
/// tables (`AnimTextData\Tables\Graphs\NPC_MT_Wrapping.agx`, all 43 of its `MT` entries), a format with no reader.
fn is_havok_graph(behavior_graph: &str) -> bool {
    behavior_graph.rsplit_once('.').is_some_and(|(_, extension)| extension.eq_ignore_ascii_case("hkx"))
}

/// The clip file, the rig and the clip a build decoded.
type Decoded = (Option<String>, Option<Arc<HkxSkeleton>>, Option<HkxAnimation>);

/// One entry's decode, owning what it reads.
struct BuildJob {
    key: String,
    entry: SubgraphData,
    archives: MeshArchives,
    caches: Arc<Mutex<BuildCaches>>,
}

/// What a job hands back.
struct Built {
    /// The clip file the entry resolved to; `None`: the entry has no clip.
    path: Option<String>,
    skeleton: Option<Arc<HkxSkeleton>>,
    animation: Option<HkxAnimation>,
    worker_ms: f64,
}

impl BuildJob {
    fn run(self) -> Built {
        let started = Instant::now();
        let (path, skeleton, animation) = self.decode().unwrap_or((None, None, None));
        Built { path, skeleton, animation, worker_ms: started.elapsed().as_secs_f64() * 1000.0 }
    }

    fn decode(&self) -> Option<Decoded> {
        let archives = &self.archives;
        let entry = &self.entry;
        let directory = project_directory(&entry.behavior_graph)?;
        let mut caches = self.caches.lock().unwrap_or_else(PoisonError::into_inner);
        let name = caches
            .idle_names
            .entry(byroredux_core::paths::fold_case(&entry.behavior_graph))
            .or_insert_with(|| {
                let graph = load_graph(archives, &super::canonical_mesh_key(&entry.behavior_graph))?;
                let mut loader = |reference: &str| {
                    let path = super::canonical_mesh_key(&format!("{directory}\\{}", reference.trim_start_matches(['\\', '/'])));
                    load_graph(archives, &path)
                };
                graph.start_clip(&mut loader).map(|clip| clip.animation)
            })
            .clone()?;
        let stem = clip_stem(&name)?;
        let path = caches
            .resolved
            .entry(format!("{}|{stem}", self.key))
            .or_insert_with(|| {
                entry
                    .animation_paths
                    .iter()
                    .map(|folder| super::canonical_mesh_key(&format!("{folder}\\{stem}.hkx")))
                    .find(|path| archives.has_mesh(path))
            })
            .clone()?;
        log::debug!("archetype idle: {:?} -> '{path}'", entry.animation_paths.first());
        let skeleton = caches
            .skeletons
            .entry(directory.clone())
            .or_insert_with(|| {
                let bytes = archives.extract_mesh(&super::canonical_mesh_key(&format!("{directory}\\characterassets\\skeleton.hkx")))?;
                byroredux_hkx::decode_skeleton(&bytes)
                    .map_err(|error| log::warn!("archetype idle: skeleton of '{directory}' did not decode: {error}"))
                    .ok()
                    .map(Arc::new)
            })
            .clone()?;
        drop(caches);
        let animation = byroredux_hkx::decode_animation(&archives.extract_mesh(&path)?)
            .map_err(|error| log::warn!("archetype idle: clip '{path}' did not decode: {error}"))
            .ok()?;
        Some((Some(path), Some(skeleton), Some(animation)))
    }
}

/// Queue a job for each entry asked for since the last call (MRS-ANM-002: the reads and decodes run on a worker).
pub(crate) fn submit_archetype_idles(world: &World, provider: &TextureProvider) {
    let Some(mut clips) = world.try_resource_mut::<ArchetypeIdleClips>() else { return };
    if clips.queued.is_empty() {
        return;
    }
    let queued = std::mem::take(&mut clips.queued);
    let Some(pool) = world.try_resource::<WorkerPool>() else {
        // No pool: nothing builds a clip. Say so once per entry and stop asking.
        for entry in queued {
            log::warn!("archetype idle: no worker pool; '{}' has no idle clip", entry.behavior_graph);
            clips.settle(idle_key(&entry), None);
        }
        return;
    };
    let archives = provider.mesh_archive_snapshot();
    for entry in queued {
        let key = idle_key(&entry);
        let job = BuildJob { key: key.clone(), entry, archives: archives.clone(), caches: Arc::clone(&clips.caches) };
        match pool.submit(ARCHETYPE_IDLE, JobSpec::new(BUILD_FOOTPRINT), move |_: &JobCtx| job.run()) {
            Ok(id) => {
                clips.jobs.insert(id, key);
            }
            Err(error) => {
                log::warn!("archetype idle: build of '{key}' refused: {error:?}");
                clips.settle(key, None);
            }
        }
    }
}

/// Take back the builds the worker has finished: convert each decoded clip (the frame thread's part, logged
/// against [`FRAME_THREAD_BUILD_BUDGET_MS`]) and register it. Returns how many landed.
pub(crate) fn deliver_archetype_idles(world: &World) -> usize {
    let mut finished: Vec<Finished<Built>> = Vec::new();
    match world.try_resource::<WorkerPool>() {
        Some(pool) => {
            pool.apply(ARCHETYPE_IDLE, |job: Finished<Built>| finished.push(job));
        }
        None => return 0,
    }
    let landed = finished.len();
    for job in finished {
        let Some(key) = world.try_resource_mut::<ArchetypeIdleClips>().and_then(|mut clips| clips.jobs.remove(&job.id)) else {
            continue;
        };
        let handle = match job.outcome {
            Outcome::Failed => {
                log::warn!("archetype idle: the build of '{key}' panicked; the entry has no idle clip");
                None
            }
            Outcome::Done(built) => register(world, built),
        };
        if let Some(mut clips) = world.try_resource_mut::<ArchetypeIdleClips>() {
            clips.settle(key, handle);
        }
    }
    landed
}

/// Convert and register one decoded clip; the frame-thread half of a build.
fn register(world: &World, built: Built) -> Option<u32> {
    let Built { path, skeleton, animation, worker_ms } = built;
    let (Some(path), Some(skeleton), Some(animation)) = (path, skeleton, animation) else {
        log::info!("archetype idle build: no clip worker_ms={worker_ms:.2} frame_thread_ms=0.00 on_frame_thread=false");
        return None;
    };
    let started = Instant::now();
    let existing = world.resource::<AnimationClipRegistry>().get_by_path(&path);
    let handle = match existing {
        Some(handle) => handle,
        None => {
            let clip = {
                let mut pool = world.resource_mut::<StringPool>();
                convert_hkx_clip(&path, "idle", &skeleton, &animation, &mut pool, false, None)
            };
            world.resource_mut::<AnimationClipRegistry>().get_or_insert_by_path(path.clone(), || clip)
        }
    };
    let frame_ms = started.elapsed().as_secs_f64() * 1000.0;
    // MRS-ANM-002: each build's duration and where it ran. The decode ran on the worker; only the
    // conversion ran here, and that is what the bound is on.
    log::info!("archetype idle build: '{path}' worker_ms={worker_ms:.2} frame_thread_ms={frame_ms:.2} on_frame_thread=false");
    if frame_ms > FRAME_THREAD_BUILD_BUDGET_MS {
        log::warn!("archetype idle build: '{path}' held the frame thread {frame_ms:.2} ms, over {FRAME_THREAD_BUILD_BUDGET_MS} ms");
    }
    Some(handle)
}

fn load_graph(archives: &MeshArchives, path: &str) -> Option<BehaviorGraph> {
    let bytes = archives.extract_mesh(path)?;
    byroredux_hkx::decode_behavior_graph(&bytes)
        .map_err(|error| log::warn!("archetype idle: graph '{path}' did not decode: {error}"))
        .ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// AIP-WALK-001 -- the data test: FO4's `.hkx` graphs are read, Starfield's `.agx` tables are not.
    #[test]
    fn only_a_havok_graph_is_read() {
        assert!(is_havok_graph(r"Actors\Character\Behaviors\MTBehavior.hkx"));
        assert!(is_havok_graph("actors/character/behaviors/MTBehavior.HKX"));
        assert!(!is_havok_graph(r"AnimTextData\Tables\Graphs\NPC_MT_Wrapping.agx"));
        assert!(!is_havok_graph("hkx"));
        assert!(!is_havok_graph(""));
    }

    #[test]
    fn project_directory_is_the_part_before_the_behaviors_folder() {
        assert_eq!(
            project_directory(r"Actors\Character\Behaviors\MTBehavior.hkx").as_deref(),
            Some(r"actors\character")
        );
        assert_eq!(
            project_directory(r"meshes\actors\dogmeat\behaviors\dogmeatdefault.hkx").as_deref(),
            Some(r"actors\dogmeat")
        );
        assert_eq!(project_directory(r"Actors\Character\MTBehavior.hkx"), None);
    }

    #[test]
    fn clip_stem_drops_the_folder_and_extension() {
        assert_eq!(clip_stem(r"Animations\PoseA_Idle1.hkt").as_deref(), Some("posea_idle1"));
        assert_eq!(clip_stem("Idle").as_deref(), Some("idle"));
        assert_eq!(clip_stem(r"Animations\").as_deref(), None);
    }

    #[test]
    fn the_key_names_the_graph_and_every_folder_in_order() {
        let entry = SubgraphData {
            actor_keywords: vec![1],
            behavior_graph: r"Actors\Character\Behaviors\MTBehavior.hkx".into(),
            animation_paths: vec![r"A\Nervous".into(), r"A\Neutral".into()],
            target_keywords: Vec::new(),
            role: SubgraphRole::Mt,
            first_person: false,
        };
        let swapped = SubgraphData { animation_paths: vec![r"A\Neutral".into(), r"A\Nervous".into()], ..entry.clone() };
        assert_ne!(idle_key(&entry), idle_key(&swapped), "the folder order is the search order");
        assert_eq!(idle_key(&entry), idle_key(&entry.clone()));
    }

    fn mt_entry(graph: &str, folder: &str) -> SubgraphData {
        SubgraphData {
            actor_keywords: Vec::new(),
            behavior_graph: graph.into(),
            animation_paths: vec![folder.into()],
            target_keywords: Vec::new(),
            role: SubgraphRole::Mt,
            first_person: false,
        }
    }

    /// MRS-ANM-001 -- an entry is not built until something asks; asking twice queues it once, and
    /// a landed build (or a failed one) moves the generation the idle pass keys on.
    #[test]
    fn an_entry_is_built_when_first_asked_for_and_only_once() {
        let entry = mt_entry(r"Actors\Character\Behaviors\MTBehavior.hkx", r"A\Neutral");
        let mut clips = ArchetypeIdleClips::default();
        assert_eq!(clips.state(&entry), IdleClip::NotBuilt);
        assert!(clips.queued.is_empty(), "nothing is built or queued before an actor needs it");
        clips.request(&entry);
        clips.request(&entry);
        assert_eq!(clips.queued.len(), 1, "queued once");
        assert_eq!(clips.state(&entry), IdleClip::NotBuilt, "queued is not built");
        let before = clips.generation();
        clips.settle(idle_key(&entry), Some(7));
        assert_eq!(clips.state(&entry), IdleClip::Ready(7));
        assert!(clips.generation() > before, "a landed build reopens the idle pass");
        clips.request(&entry);
        assert_eq!(clips.queued.len(), 1, "a built entry is not asked for again");
    }

    /// A failed build settles the entry as having no clip, and an entry whose graph has no reader
    /// never reaches the queue.
    #[test]
    fn a_failed_or_unreadable_entry_is_missing_not_queued() {
        let entry = mt_entry(r"Actors\Character\Behaviors\MTBehavior.hkx", r"A\Neutral");
        let mut clips = ArchetypeIdleClips::default();
        clips.request(&entry);
        clips.settle(idle_key(&entry), None);
        assert_eq!(clips.state(&entry), IdleClip::Missing);

        let table = mt_entry(r"AnimTextData\Tables\Graphs\NPC_MT_Wrapping.agx", r"A\Neutral");
        assert_eq!(clips.state(&table), IdleClip::Missing);
        clips.request(&table);
        assert_eq!(clips.queued.len(), 1, "only the first entry was queued");
    }

    /// Setup readies the resource when a Havok `MT` entry exists and builds nothing (MRS-ANM-001).
    #[test]
    fn setup_readies_the_resource_without_building() {
        use byroredux_plugin::esm::records::{EsmIndex, RaceRecord};
        let mut index = EsmIndex::default();
        index.races.insert(
            1,
            RaceRecord {
                form_id: 1,
                subgraph_data: vec![mt_entry(r"Actors\Character\Behaviors\MTBehavior.hkx", "Neutral")],
                ..Default::default()
            },
        );
        let mut world = World::new();
        assert_eq!(prepare_archetype_idles(&mut world), 0, "no subgraph table: nothing to ready");
        byroredux_scripting::anim_subgraph::install_subgraph_table(&mut world, &index);
        assert_eq!(prepare_archetype_idles(&mut world), 1);
        let clips = world.resource::<ArchetypeIdleClips>();
        assert!(clips.handles.is_empty() && clips.queued.is_empty() && clips.jobs.is_empty());
        assert!(!archetype_idle_work_pending(&world));
    }
}
