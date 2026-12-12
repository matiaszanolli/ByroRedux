use super::*;
use byroredux_sdk::identity::PrincipalId;
use std::path::{Path, PathBuf};

struct ScriptArchive {
    archive: Archive,
    principal: PrincipalId,
    root: Option<PathBuf>,
    loose: bool,
}

pub(crate) struct ResolvedPex {
    pub(crate) bytes: Vec<u8>,
    pub(crate) principal: PrincipalId,
}

/// A script's `.pex` after the reference-independent work: extracted, parsed,
/// preflighted and decompiled once (#5999), with the archive's principal.
pub(crate) struct CachedPex {
    pub(crate) decompiled: byroredux_scripting::DecompiledPex,
    pub(crate) principal: PrincipalId,
}

/// Per script name (lowercased), the [`CachedPex`] — or `None` for a script no
/// archive holds. Cell load used to extract, parse, preflight and decompile a
/// `.pex` for **every scripted reference** carrying it; only the VM verdict was
/// cached. Provider lowering and recognition depend on per-reference
/// properties and still run per reference, against this shared AST.
#[derive(Default)]
pub(crate) struct DecompiledPexCache(
    std::collections::HashMap<String, Option<std::sync::Arc<CachedPex>>>,
);

impl byroredux_core::ecs::resource::Resource for DecompiledPexCache {}

impl DecompiledPexCache {
    /// Scripts held, decompiled or found in no archive, for the `mem.caches:`
    /// line (MRS-GRW-004).
    pub(crate) fn entry_count(&self) -> usize {
        self.0.len()
    }
}

/// The cached decompile of `script_name`, doing the extraction + decompile on
/// first sight. The first decompile also records the compatibility preflight in
/// the load order's registry (once per script — the registry dedups by
/// fingerprint anyway).
pub(crate) fn decompiled_pex(
    world: &mut byroredux_core::ecs::world::World,
    script_name: &str,
) -> Option<std::sync::Arc<CachedPex>> {
    let key = script_name.to_ascii_lowercase();
    if let Some(hit) = world
        .try_resource::<DecompiledPexCache>()
        .and_then(|cache| cache.0.get(&key).cloned())
    {
        return hit;
    }
    // Scope the provider borrow: extract the owned `.pex` bytes, then drop
    // the resource read before the `&mut World` work below.
    let resolved = {
        let provider = world.try_resource::<ScriptProvider>()?;
        provider.resolve_pex(script_name)
    };
    let cached = resolved.map(|resolved| {
        let mut decompiled = byroredux_scripting::decompile_pex(&resolved.bytes);
        byroredux_scripting::record_compatibility_report(
            world,
            decompiled.fingerprint,
            decompiled.compatibility.take(),
        );
        std::sync::Arc::new(CachedPex {
            decompiled,
            principal: resolved.principal,
        })
    });
    world.init_resource::<DecompiledPexCache>();
    world
        .resource_mut::<DecompiledPexCache>()
        .0
        .insert(key, cached.clone());
    cached
}

/// Searches game archives for compiled Papyrus scripts (`.pex`) by
/// script name. The M47.2 attach path resolves an attached script
/// name — read from a base record's `VMAD` — to its bytecode here, then
/// hands the bytes to `byroredux_scripting::translate_pex`, which
/// decompiles and recognizes them. Held as a World resource so the cell
/// loader's REFR-attach path can reach it without threading a parameter
/// through every spawn call.
///
/// Vanilla scripts live in a dedicated archive — Skyrim's
/// `Skyrim - Misc.bsa`, FO4's `Fallout4 - Misc.ba2`, etc. — passed via
/// the repeatable `--scripts-bsa <path>` flag. An empty provider (no
/// flag) makes every lookup a clean miss, so the attach path simply
/// finds no compiled behavior and falls through, exactly like an
/// unregistered SCPT.
pub(crate) struct ScriptProvider {
    archives: Vec<ScriptArchive>,
}

impl ScriptProvider {
    pub(crate) fn new() -> Self {
        Self {
            archives: Vec::new(),
        }
    }

    /// True when no script archive was supplied — the attach path can
    /// skip the VMAD branch entirely (avoids per-REFR path-building on
    /// loads that never passed `--scripts-bsa`).
    pub(crate) fn is_empty(&self) -> bool {
        self.archives.is_empty()
    }

    /// Resolve a Papyrus script name (e.g. `DA10MainDoorScript`, as
    /// authored in a `VMAD`) to its compiled `.pex` bytes. Normalises to
    /// the archive key `scripts\<lowercase-name>.pex`; a name that
    /// already carries the folder and/or extension is accepted too.
    ///
    /// **Precedence: first-listed `--scripts-bsa` archive wins** on a name
    /// collision (searched in flag order, first hit returned) — list
    /// override/mod archives *before* the vanilla one. This is the
    /// inverse of typical mod-manager load order (there, later = higher
    /// priority) — see #1743 / SCR-D7-03. Returns `None` when no archive
    /// carries the script.
    pub(crate) fn extract_pex(&self, script_name: &str) -> Option<Vec<u8>> {
        self.resolve_pex(script_name).map(|resolved| resolved.bytes)
    }

    pub(crate) fn resolve_pex(&self, script_name: &str) -> Option<ResolvedPex> {
        let name = pex_archive_path(script_name);
        // #4658 — a present-but-corrupt `.pex` is named, not silently missed.
        self.script_candidates(&name).find_map(|(_, source)| {
            source
                .archive
                .extract_or_warn(&name)
                .map(|bytes| ResolvedPex {
                    bytes,
                    principal: source.principal.clone(),
                })
        })
    }

    pub(crate) fn principals(&self) -> impl Iterator<Item = &PrincipalId> {
        self.archives.iter().map(|source| &source.principal)
    }

    fn script_candidates<'a>(&'a self, key: &'a str) -> impl Iterator<Item = (usize, &'a ScriptArchive)> {
        self.archives.iter().enumerate().filter(move |(_, source)| source.archive.contains(key))
    }

    /// The winning tier. A readable higher-priority copy shadows lower tiers. If extraction fails,
    /// resolve an overlapping key in the same order as `resolve_pex`.
    pub(crate) fn source_of(&self, script_name: &str) -> Option<usize> {
        let name = pex_archive_path(script_name);
        let mut candidates = self.script_candidates(&name).peekable();
        let (first, source) = candidates.next()?;
        if candidates.peek().is_none() || source.archive.extract_or_warn(&name).is_some() {
            return Some(first);
        }
        candidates.find_map(|(index, source)| source.archive.extract_or_warn(&name).map(|_| index))
    }

    /// The mod whose probe answer the running script uses. A root groups its loose tier and all of
    /// its mounted archives. An explicitly mounted archive outside the profile is its own group.
    fn probe_source_of(&self, script_name: &str) -> Option<usize> {
        let source = self.source_of(script_name)?;
        Some(self.archives[source].root.as_deref().and_then(|root| self.root_source(root)).unwrap_or(source))
    }

    fn root_source(&self, root: &Path) -> Option<usize> {
        self.archives.iter().position(|source| source.root.as_deref() == Some(root))
    }

    /// Winning compiled scripts in a probe group, for both the VM and preflight.
    fn group_script_paths(&self, index: usize) -> impl Iterator<Item = (&ScriptArchive, &str)> {
        let root = self.archives.get(index).and_then(|source| source.root.as_ref());
        self.archives
            .iter()
            .enumerate()
            .filter(move |(tier, source)| *tier == index || root.is_some_and(|root| source.root.as_ref() == Some(root)))
            .flat_map(move |(tier, source)| {
                let mut paths = source.archive.all_paths();
                paths.sort_unstable();
                paths.into_iter().filter(move |path| {
                    let lower = path.replace('/', "\\").to_ascii_lowercase();
                    lower.starts_with("scripts\\") && lower.ends_with(".pex") && self.source_of(&lower) == Some(tier)
                }).map(move |path| (source, path))
            })
    }

    pub(crate) fn source_scripts(&self, index: usize) -> Vec<Vec<u8>> {
        self.group_script_paths(index)
            .filter_map(|(source, path)| source.archive.extract_or_warn(path))
            .collect()
    }

    pub(crate) fn root_scripts(&self, root: &Path) -> impl Iterator<Item = (String, std::io::Result<Vec<u8>>)> {
        let source = std::fs::canonicalize(root).ok().and_then(|root| self.root_source(&root));
        source.into_iter().flat_map(move |index| self.group_script_paths(index)).map(|(source, path)| {
            let name = path.replace('\\', "/");
            let label = if source.loose {
                name
            } else {
                let archive_name = Path::new(source.archive.path()).file_name().unwrap_or_default();
                format!("{}:{name}", archive_name.to_string_lossy())
            };
            (label, source.archive.extract(path))
        })
    }
}

impl byroredux_core::ecs::resource::Resource for ScriptProvider {}

/// Version probes group the winning tiers by mod root. Mod events use the winning tier's
/// principal, which is also the saved identity of its script state.
struct ProviderScriptSources;

impl byroredux_scripting::script_sources::ScriptSources for ProviderScriptSources {
    fn source_of(&self, world: &byroredux_core::ecs::world::World, script: &str) -> Option<usize> {
        world.try_resource::<ScriptProvider>()?.probe_source_of(script)
    }

    fn scripts(&self, world: &byroredux_core::ecs::world::World, source: usize) -> Vec<Vec<u8>> {
        world.try_resource::<ScriptProvider>().map(|provider| provider.source_scripts(source)).unwrap_or_default()
    }

    fn principal_of(&self, world: &byroredux_core::ecs::world::World, script: &str) -> Option<PrincipalId> {
        let provider = world.try_resource::<ScriptProvider>()?;
        let source = provider.source_of(script)?;
        provider.archives.get(source).map(|source| source.principal.clone())
    }
}

/// LMC-SCR-010 — install the session's script sources, and the extender version probes
/// (`docs/engine/extender-catalog.md` §7) for a Skyrim or Fallout 4 load order, named by its base master; other
/// games' probes are ObScript commands, not served yet.
pub(crate) fn install_extender_probes(world: &mut byroredux_core::ecs::world::World) {
    world.insert_resource(byroredux_scripting::script_sources::ScriptSourceIndex(Box::new(ProviderScriptSources)));
    let base = world
        .try_resource::<crate::cell_loader::load_order::ActiveLoadOrder>()
        .and_then(|order| order.0.first().cloned());
    let Some(base) = base else {
        return;
    };
    let file = std::path::Path::new(&base).file_name().map_or(base.clone(), |file| file.to_string_lossy().to_lowercase());
    let game = match file.as_str() {
        "skyrim.esm" => "skyrim",
        "fallout4.esm" => "fo4",
        _ => return,
    };
    world.insert_resource(byroredux_scripting::extender_catalog::ExtenderProbes::new(game));
}

/// M47.2 — the [`ScriptProvider`]'s scripts, decompiled on demand and cached,
/// for inlining a quest fragment's calls into its quest's own script. Script
/// type names map to archive keys the way the compiler lays them out
/// (`DN101:QuestScript` → `scripts\dn101\questscript.pex`).
pub(crate) struct ProviderScriptLibrary<'a> {
    provider: &'a ScriptProvider,
    cache: std::cell::RefCell<
        std::collections::HashMap<String, Option<std::sync::Arc<byroredux_scripting::translate::effects::PapyrusScript>>>,
    >,
}

impl<'a> ProviderScriptLibrary<'a> {
    pub(crate) fn new(provider: &'a ScriptProvider) -> Self {
        Self {
            provider,
            cache: Default::default(),
        }
    }
}

impl byroredux_scripting::translate::effects::ScriptLibrary for ProviderScriptLibrary<'_> {
    fn script(&self, name: &str) -> Option<std::sync::Arc<byroredux_scripting::translate::effects::PapyrusScript>> {
        // LMC-UI-002 — the engine's own scripts (its `SKI_ConfigBase`) shadow a mod's of the same name.
        if let Some(engine) = byroredux_scripting::mcm::engine_script(name) {
            return Some(engine);
        }
        let key = name.to_ascii_lowercase().replace(':', "\\");
        if let Some(hit) = self.cache.borrow().get(&key) {
            return hit.clone();
        }
        let decoded = self.provider.extract_pex(&key).and_then(|bytes| {
            byroredux_scripting::translate::effects::decompile_pex_for_library(&bytes)
        });
        self.cache.borrow_mut().insert(key, decoded.clone());
        decoded
    }
}

/// #7624 — a script the VM declines at attach does nothing, so it is said at the default log level, once per script
/// name (the verdict is cached). Naming the mod it came from is LMC-SCR-003's open work (#6672).
fn report_vm_decline(kind: &str, script: &str, why: &dyn std::fmt::Display) {
    log::info!("M47.2: the Papyrus VM declines {kind} script '{script}', so it does not run: {why}");
}

/// M47.2 — per script name, whether the Papyrus VM runs it as a reference
/// script: the events it handles and the scripts its runs need, or `None`.
/// Checked once per session — a script decompiles and checks the same for
/// every reference that carries it.
#[derive(Default)]
pub(crate) struct VmReferenceScriptChecks(std::collections::HashMap<String, VmReferenceScriptCheck>);

/// A script's handled events and the scripts its runs need.
type VmReferenceScriptCheck =
    Option<(Vec<String>, Vec<std::sync::Arc<byroredux_scripting::translate::effects::PapyrusScript>>)>;

impl byroredux_core::ecs::resource::Resource for VmReferenceScriptChecks {}

/// Attach `instance` to `entity` as a reference script the Papyrus VM runs,
/// when the VM runs it ([`byroredux_scripting::check_reference_script`]).
pub(crate) fn attach_vm_reference_script(
    world: &mut byroredux_core::ecs::world::World,
    entity: byroredux_core::ecs::EntityId,
    instance: &byroredux_plugin::esm::records::script_instance::ScriptInstance,
) -> bool {
    // #5998 — the VM reaches a reference script by the reference's FormID: the
    // index (`ReferenceScriptIndex::refresh`) and delivery
    // (`collect_deliveries`) both need `entity_global_form_id`. A non-primary
    // SCOL / PKIN child carries no identity (`stamp_quest_reference` runs for
    // the primary child only, #3016), so an instance attached to it could never
    // run — yet it counted as attached and inflated `scripts_recognized`. Decline
    // it here, before the decompile + check, so the telemetry matches what runs.
    // Every caller stamps identity before it attaches.
    if byroredux_scripting::condition::entity_global_form_id(world, entity).is_none() {
        log::trace!(
            "M47.2: the Papyrus VM skips '{}' on entity {entity:?}: the reference has no FormID to deliver to",
            instance.name,
        );
        return false;
    }
    let key = instance.name.to_ascii_lowercase();
    let cached = world
        .try_resource::<VmReferenceScriptChecks>()
        .and_then(|checks| checks.0.get(&key).cloned());
    let checked = match cached {
        Some(checked) => checked,
        None => {
            let checked = {
                let Some(provider) = world.try_resource::<ScriptProvider>() else {
                    return false;
                };
                let library = ProviderScriptLibrary::new(&provider);
                use byroredux_scripting::translate::effects::ScriptLibrary as _;
                library.script(&instance.name).and_then(|script| {
                    byroredux_scripting::check_reference_script(
                        script,
                        &byroredux_scripting::DELIVERED_EVENTS,
                        Some(&library),
                    )
                    .map_err(|why| report_vm_decline("reference", &instance.name, &why))
                    .ok()
                })
            };
            world.init_resource::<VmReferenceScriptChecks>();
            world
                .resource_mut::<VmReferenceScriptChecks>()
                .0
                .insert(key, checked.clone());
            checked
        }
    };
    let Some((events, scripts)) = checked else {
        return false;
    };
    byroredux_scripting::attach_reference_script(world, entity, instance, events, scripts);
    true
}

/// M47.2 — per script name, whether the Papyrus VM runs it as an alias script:
/// the events it handles and the scripts its runs need, or `None`. Checked
/// once per session, like [`VmReferenceScriptChecks`].
#[derive(Default)]
pub(crate) struct VmAliasScriptChecks(std::collections::HashMap<String, VmReferenceScriptCheck>);

impl byroredux_core::ecs::resource::Resource for VmAliasScriptChecks {}

/// The most quests whose alias scripts one frame decompiles and checks.
const ALIAS_CHECKS_PER_FRAME: usize = 4;

/// #6001 — the most *distinct, uncached* alias scripts one frame decompiles and
/// checks. [`ALIAS_CHECKS_PER_FRAME`] bounds quests, but a quest's VMAD alias
/// section can list dozens of distinct scripts, each an archive extraction plus
/// a decompile; the verdict cache only helps repeated names. A quest the budget
/// stops is left unchecked (its finished scripts are cached) and resumes next
/// frame, so it always makes progress.
const ALIAS_SCRIPT_CHECKS_PER_FRAME: usize = 8;

/// A per-frame allowance of expensive checks.
struct ScriptCheckBudget(usize);

impl ScriptCheckBudget {
    /// Spend one check; `false` when the frame's allowance is gone.
    fn try_spend(&mut self) -> bool {
        match self.0.checked_sub(1) {
            Some(left) => {
                self.0 = left;
                true
            }
            None => false,
        }
    }
}

/// Check the alias scripts of the quests that run and have not been checked
/// ([`byroredux_scripting::QuestAliasScripts`]), a few per frame: the scripts
/// of the whole load order would cost a second of load for the quests nothing
/// ever starts.
pub(crate) fn check_running_quest_alias_scripts(world: &byroredux_core::ecs::world::World) {
    // (quest, the quest's VMAD script table keyed by index)
    type PendingScript = (
        byroredux_scripting::QuestFormId,
        std::sync::Arc<Vec<(i16, byroredux_plugin::esm::records::script_instance::ScriptInstance)>>,
    );
    let pending: Vec<PendingScript> = {
        let Some(alias_scripts) = world.try_resource::<byroredux_scripting::QuestAliasScripts>() else {
            return;
        };
        if alias_scripts.is_empty() {
            return;
        }
        let stages = world.resource::<byroredux_scripting::quest_stages::QuestStageState>();
        alias_scripts
            .unchecked()
            .filter(|(quest, _)| stages.is_running(*quest))
            .take(ALIAS_CHECKS_PER_FRAME)
            .map(|(quest, scripts)| (quest, std::sync::Arc::clone(scripts)))
            .collect()
    };
    if pending.is_empty() {
        return;
    }
    let Some(provider) = world.try_resource::<ScriptProvider>() else {
        return;
    };
    if provider.is_empty() {
        // No script archive: nothing can ever be checked.
        drop(provider);
        let mut alias_scripts = world.resource_mut::<byroredux_scripting::QuestAliasScripts>();
        for (quest, _) in pending {
            alias_scripts.set_checked(quest, Vec::new());
        }
        return;
    }
    let library = ProviderScriptLibrary::new(&provider);
    use byroredux_scripting::translate::effects::ScriptLibrary as _;
    let mut results = Vec::new();
    let mut budget = ScriptCheckBudget(ALIAS_SCRIPT_CHECKS_PER_FRAME);
    // Without the verdict cache a deferred quest would redo its finished
    // scripts forever, so the budget only applies when the cache exists.
    let budgeted = world.try_resource::<VmAliasScriptChecks>().is_some();
    'quests: for (quest, raw) in pending {
        let mut checked = Vec::new();
        let mut installed = Vec::new();
        for (alias, instance) in raw.iter() {
            let key = instance.name.to_ascii_lowercase();
            let cached = world
                .try_resource::<VmAliasScriptChecks>()
                .and_then(|checks| checks.0.get(&key).cloned());
            let outcome = match cached {
                Some(outcome) => outcome,
                None => {
                    if budgeted && !budget.try_spend() {
                        // #6001 — out of allowance: leave this quest (and the
                        // rest) unchecked; what was checked is cached.
                        break 'quests;
                    }
                    let outcome = library.script(&instance.name).and_then(|script| {
                        byroredux_scripting::check_alias_script(
                            script,
                            &byroredux_scripting::DELIVERED_ALIAS_EVENTS,
                            Some(&library),
                        )
                        .map_err(|why| report_vm_decline("alias", &instance.name, &why))
                        .ok()
                    });
                    if let Some(mut checks) = world.try_resource_mut::<VmAliasScriptChecks>() {
                        checks.0.insert(key, outcome.clone());
                    }
                    outcome
                }
            };
            let Some((events, scripts)) = outcome else {
                continue;
            };
            installed.extend(scripts);
            checked.push(byroredux_scripting::AliasScript {
                alias: *alias,
                script: instance.name.clone(),
                vmad: std::sync::Arc::new(byroredux_plugin::esm::records::script_instance::ScriptInstanceData {
                    version: 5,
                    object_format: 2,
                    scripts: vec![instance.clone()],
                }),
                events,
            });
        }
        results.push((quest, checked, installed));
    }
    drop(library);
    drop(provider);
    for (quest, checked, installed) in results {
        if !checked.is_empty() {
            log::debug!("M47.2: {} alias script(s) of quest {:08X} run on the Papyrus VM", checked.len(), quest.0);
        }
        let mut fragments = world.resource_mut::<byroredux_scripting::QuestStageFragments>();
        for script in installed {
            fragments.insert_vm_script(script);
        }
        drop(fragments);
        world.resource_mut::<byroredux_scripting::QuestAliasScripts>().set_checked(quest, checked);
    }
}

/// Per script name, whether the Papyrus VM runs it as a quest's own script: the events it handles and
/// the scripts its runs need, or `None`. Checked once per session, like [`VmAliasScriptChecks`].
#[derive(Default)]
pub(crate) struct VmQuestScriptChecks(std::collections::HashMap<String, VmReferenceScriptCheck>);

impl byroredux_core::ecs::resource::Resource for VmQuestScriptChecks {}

/// The most distinct, uncached quest scripts one frame decompiles and checks.
const QUEST_SCRIPT_CHECKS_PER_FRAME: usize = 8;

/// Check the load order's quest scripts for the VM, a few per frame (each is a decompile): the
/// running quests' first, then every other quest's, since a quest script receives `OnInit` at game
/// startup whether its quest runs or not (CK *OnInit*). A quest the budget stops resumes next frame.
pub(crate) fn check_quest_own_scripts(world: &byroredux_core::ecs::world::World) {
    let pending: Vec<(byroredux_scripting::QuestFormId, std::sync::Arc<byroredux_plugin::esm::records::script_instance::ScriptInstanceData>)> = {
        // #7471 — the table is copied out (it is an `Arc`) and both guards dropped before quest state is read: the
        // VM's MCM natives read these two while the quest write guards are held.
        let (instances, mut unchecked) = {
            let (Some(instances), Some(own)) = (
                world.try_resource::<byroredux_scripting::QuestScriptInstances>(),
                world.try_resource::<byroredux_scripting::QuestOwnScripts>(),
            ) else {
                return;
            };
            let unchecked: Vec<byroredux_scripting::QuestFormId> = own.unchecked(&instances).collect();
            (std::sync::Arc::clone(&instances.0), unchecked)
        };
        if unchecked.is_empty() {
            return;
        }
        {
            let stages = world.resource::<byroredux_scripting::quest_stages::QuestStageState>();
            unchecked.sort_unstable_by_key(|quest| (!stages.is_running(*quest), quest.0));
        }
        unchecked
            .into_iter()
            .take(QUEST_SCRIPT_CHECKS_PER_FRAME)
            .map(|quest| (quest, std::sync::Arc::new(instances[&quest].clone())))
            .collect()
    };
    let Some(provider) = world.try_resource::<ScriptProvider>() else {
        return;
    };
    if provider.is_empty() {
        drop(provider);
        let mut own = world.resource_mut::<byroredux_scripting::QuestOwnScripts>();
        for (quest, _) in pending {
            own.set_checked(quest, Vec::new());
        }
        return;
    }
    let library = ProviderScriptLibrary::new(&provider);
    use byroredux_scripting::translate::effects::ScriptLibrary as _;
    let mut budget = ScriptCheckBudget(QUEST_SCRIPT_CHECKS_PER_FRAME);
    let mut results = Vec::new();
    'quests: for (quest, vmad) in pending {
        let mut checked = Vec::new();
        let mut installed = Vec::new();
        for instance in &vmad.scripts {
            let key = instance.name.to_ascii_lowercase();
            let cached = world.try_resource::<VmQuestScriptChecks>().and_then(|checks| checks.0.get(&key).cloned());
            let outcome = match cached {
                Some(outcome) => outcome,
                None => {
                    if !budget.try_spend() {
                        break 'quests;
                    }
                    let outcome = library.script(&instance.name).and_then(|script| {
                        byroredux_scripting::check_quest_script(
                            script,
                            &byroredux_scripting::DELIVERED_QUEST_EVENTS,
                            Some(&library),
                        )
                        .map_err(|why| report_vm_decline("quest", &instance.name, &why))
                        .ok()
                    });
                    if let Some(mut checks) = world.try_resource_mut::<VmQuestScriptChecks>() {
                        checks.0.insert(key, outcome.clone());
                    }
                    outcome
                }
            };
            let Some((events, scripts)) = outcome else {
                continue;
            };
            // The chain the run resolves through: each parent is among the scripts it needs.
            let mut extends = Vec::new();
            let mut parent = library
                .script(&instance.name)
                .and_then(|script| script.parent.as_ref().map(|p| p.node.0.to_ascii_lowercase()));
            while let Some(name) = parent.filter(|_| extends.len() < 16) {
                parent = scripts
                    .iter()
                    .find(|script| script.name.node.0.eq_ignore_ascii_case(&name))
                    .and_then(|script| script.parent.as_ref().map(|p| p.node.0.to_ascii_lowercase()));
                extends.push(name);
            }
            installed.extend(scripts);
            checked.push(byroredux_scripting::QuestScript {
                extends,
                script: instance.name.clone(),
                vmad: std::sync::Arc::new(byroredux_plugin::esm::records::script_instance::ScriptInstanceData {
                    version: vmad.version,
                    object_format: vmad.object_format,
                    scripts: vec![instance.clone()],
                }),
                events,
            });
        }
        results.push((quest, checked, installed));
    }
    drop(library);
    drop(provider);
    for (quest, checked, installed) in results {
        if !checked.is_empty() {
            log::debug!("{} script(s) of quest {:08X} run on the Papyrus VM", checked.len(), quest.0);
        }
        let mut fragments = world.resource_mut::<byroredux_scripting::QuestStageFragments>();
        for script in installed {
            fragments.insert_vm_script(script);
        }
        drop(fragments);
        world.resource_mut::<byroredux_scripting::QuestOwnScripts>().set_checked(quest, checked);
    }
}

/// Normalise a Papyrus script name to its archive key: lowercase,
/// backslash-separated, under the `scripts\` folder with a `.pex`
/// extension. A name authored with the folder and/or extension already
/// present (or with forward slashes) is accepted unchanged in meaning.
pub(crate) fn pex_archive_path(script_name: &str) -> String {
    // A Fallout 4 / Starfield script name carries its namespace with colons
    // (`Fragments:Quests:QF_FC05_001F0267`): each is a folder in the archive.
    let mut name = script_name.replace(['/', ':'], "\\").to_ascii_lowercase();
    if !name.ends_with(".pex") {
        name.push_str(".pex");
    }
    if !name.starts_with("scripts\\") {
        name = format!("scripts\\{name}");
    }
    name
}

/// Portable package identity for legacy scripts supplied by one archive.
/// The filename is stable across installations; its hash keeps the principal
/// compact and disambiguates archive names that normalize to the same slug.
pub(crate) fn legacy_script_principal(path: &str) -> PrincipalId {
    let filename = path.replace('\\', "/");
    let filename = filename.rsplit('/').next().unwrap_or(&filename);
    let lowercase = filename.to_ascii_lowercase();
    let stem = lowercase
        .strip_suffix(".bsa")
        .or_else(|| lowercase.strip_suffix(".ba2"))
        .unwrap_or(&lowercase);
    let mut slug = String::with_capacity(stem.len().min(64));
    let mut separator = false;
    for byte in stem.bytes() {
        if byte.is_ascii_alphanumeric() {
            slug.push(char::from(byte));
            separator = false;
        } else if !separator && !slug.is_empty() {
            slug.push('-');
            separator = true;
        }
        if slug.len() == 64 {
            break;
        }
    }
    while slug.ends_with('-') {
        slug.pop();
    }
    if slug.is_empty() {
        slug.push_str("archive");
    }
    let hash = byroredux_core::hash::fnv1a_64(lowercase.as_bytes());
    PrincipalId::new(format!("legacy.scripts.{slug}.{hash:016x}"))
        .expect("generated legacy script principal must satisfy the SDK identity grammar")
}

/// Populate the [`byroredux_scripting::QuestStageFragments`] table from a
/// merged index's QUST `VMAD` fragment bindings — the M47.2 runtime
/// keystone. For every quest carrying stage→`Fragment_N` bindings, resolve
/// its compiled `QF_` `.pex` once (via the [`ScriptProvider`]), decompile,
/// lower each bound fragment body to canonical effects, and register them
/// keyed by `(quest, stage)` for `quest_fragment_dispatch_system`.
///
/// No-op when no `--scripts-bsa` archive is present (nothing to
/// decompile) or on pre-Papyrus games (empty `fragments`). #3161 — the
/// `is_populated()` self-guard below makes this run once per **session**
/// (process lifetime), not once per cell load: the walk is idempotent but
/// not cheap (845 quests on Skyrim, a per-quest `HashMap` build and an
/// archive `extract_pex` per script name), so a later cell load's call is
/// a guarded no-op rather than a re-walk.
pub(crate) fn populate_quest_fragments(
    world: &mut byroredux_core::ecs::world::World,
    index: &byroredux_plugin::esm::records::EsmIndex,
) {
    // #3161 — self-guard rather than trusting each call site to guard.
    // The walk is idempotent but not cheap (845 quests on Skyrim, a
    // per-quest `HashMap` build and an archive `extract_pex` per script
    // name), and it now has more than one caller.
    if world
        .resource::<byroredux_scripting::QuestStageFragments>()
        .is_populated()
    {
        return;
    }
    world
        .resource_mut::<byroredux_scripting::QuestStageFragments>()
        .mark_populated();

    // Fast-out before any per-quest work when no script archive was
    // supplied (the common mesh-only / FO3-FNV case).
    let have_archive = world
        .try_resource::<ScriptProvider>()
        .is_some_and(|p| !p.is_empty());
    if !have_archive {
        return;
    }
    // #3939 — `servable_catalog`, not `catalog`: lowering against aliases the
    // dispatcher has no callback to serve turns a provider call into a
    // barrier that is later dropped along with its tail, mid-fragment, after
    // the prefix already mutated quest state. Declining at the boundary is
    // the consistent outcome.
    let providers = world
        .resource::<byroredux_scripting::PapyrusProviderRuntime>()
        .servable_catalog();

    // M47.2 — own the provider for the walk (re-inserted below) so the
    // callee library can read it while the fragment table is written,
    // without a provider guard held across that write.
    let Some(script_provider) = world.remove_resource::<ScriptProvider>() else {
        return;
    };
    let library = ProviderScriptLibrary::new(&script_provider);
    let mut total = 0usize;
    let mut quests_with_fragments = 0usize;
    for (&form_id, quest) in index.quests.iter() {
        if quest.fragments.is_empty() {
            continue;
        }
        quests_with_fragments += 1;
        // Register the quest's own VMAD scripts-section (its declared
        // `Quest Property` bindings) so a fragment's cross-quest
        // `Property`-targeted effect can resolve at dispatch time,
        // independent of whether any fragment below lowers successfully.
        if let Some(vmad) = &quest.script_instance {
            let mut frags = world.resource_mut::<byroredux_scripting::QuestStageFragments>();
            frags.insert_vmad(byroredux_scripting::QuestFormId(form_id), vmad.clone());
        }
        // All of a quest's fragments share one QF_ script, but group by
        // script name defensively (and resolve each `.pex` once).
        // The log-entry index is read as the stage's QSDT item only for Skyrim's version-2 fragment
        // section, where it was checked against MQ101; Fallout 4 and Starfield bindings run ungated.
        let log_entries_bound = quest.script_instance.as_ref().is_some_and(|vmad| vmad.version < 6);
        let mut by_script: std::collections::HashMap<&str, Vec<byroredux_scripting::FragmentBinding<'_>>> =
            std::collections::HashMap::new();
        for f in &quest.fragments {
            by_script
                .entry(f.script_name.as_str())
                .or_default()
                .push(byroredux_scripting::FragmentBinding {
                    stage: f.stage,
                    function: f.fragment_name.as_str(),
                    log_entry: u32::try_from(f.log_entry).ok().filter(|_| log_entries_bound),
                });
        }
        for (script_name, bindings) in by_script {
            // Scope the provider borrow: extract owned `.pex` bytes, then
            // drop the resource read before the `&mut` resource access.
            let Some(resolved) = script_provider.resolve_pex(script_name) else {
                log::trace!(
                    "M47.2 quest-fragment: .pex '{script_name}' not in archive (quest {form_id:08X})"
                );
                continue;
            };
            let translation = {
                let mut frags = world.resource_mut::<byroredux_scripting::QuestStageFragments>();
                byroredux_scripting::populate_owned_quest_fragments_from_pex_detailed_with_providers(
                    &mut frags,
                    byroredux_scripting::QuestFormId(form_id),
                    &resolved.bytes,
                    &bindings,
                    byroredux_scripting::OwnedFragmentProviders::new(
                        &providers,
                        &resolved.principal,
                    )
                    .with_library(&library),
                )
            };
            total += translation.inserted;
            byroredux_scripting::record_compatibility_report(
                world,
                translation.fingerprint,
                translation.compatibility,
            );
        }
    }
    drop(library);
    world.insert_resource(script_provider);
    if total > 0 {
        log::info!(
            "M47.2: populated {total} quest-stage fragments from {quests_with_fragments} scripted quests"
        );
    } else {
        log::debug!("M47.2: no quest-stage fragment lowered ({quests_with_fragments} scripted quests with bindings)");
    }
}

/// Populate lowered `SCEN` lifecycle fragments from the compiled `SF_` scripts
/// referenced by each scene's VMAD fragment table.
pub(crate) fn populate_scene_fragments(
    world: &mut byroredux_core::ecs::world::World,
    index: &byroredux_plugin::esm::records::EsmIndex,
) -> usize {
    let have_archive = world
        .try_resource::<ScriptProvider>()
        .is_some_and(|provider| !provider.is_empty());
    if !have_archive {
        return 0;
    }
    // #3939 — `servable_catalog`, not `catalog`: lowering against aliases the
    // dispatcher has no callback to serve turns a provider call into a
    // barrier that is later dropped along with its tail, mid-fragment, after
    // the prefix already mutated quest state. Declining at the boundary is
    // the consistent outcome.
    let providers = world
        .resource::<byroredux_scripting::PapyrusProviderRuntime>()
        .servable_catalog();
    // M47.2 — own the provider for the walk (re-inserted below) so the
    // script library can classify quest-script-typed properties.
    let Some(script_provider) = world.remove_resource::<ScriptProvider>() else {
        return 0;
    };
    let library = ProviderScriptLibrary::new(&script_provider);
    // M47.2 — the scripts the Papyrus VM needs for the scene fragments it
    // runs, installed once the walk is done.
    let vm_scripts = std::cell::RefCell::new(Vec::new());

    let mut total = 0;
    for (&scene_form_id, scene) in &index.scenes {
        let Some(quest_form_id) = scene.quest_form_id else {
            continue;
        };
        if scene.fragments.is_empty() {
            continue;
        }
        let mut by_script: std::collections::HashMap<
            &str,
            Vec<(
                byroredux_plugin::esm::records::script_instance::SceneFragmentEvent,
                &str,
            )>,
        > = std::collections::HashMap::new();
        for fragment in &scene.fragments {
            by_script
                .entry(fragment.script_name.as_str())
                .or_default()
                .push((fragment.event, fragment.fragment_name.as_str()));
        }
        for (script_name, bindings) in by_script {
            let resolved = script_provider.resolve_pex(script_name);
            let Some(resolved) = resolved else {
                log::trace!(
                    "scene-fragment: .pex '{script_name}' not in archive (scene {scene_form_id:08X})"
                );
                continue;
            };
            let translation = {
                let mut fragments = world.resource_mut::<byroredux_scripting::SceneFragments>();
                byroredux_scripting::populate_owned_scene_fragments_from_pex_detailed_with_providers(
                    &mut fragments,
                    scene_form_id,
                    byroredux_scripting::QuestFormId(quest_form_id),
                    scene.script_instance.as_ref(),
                    &resolved.bytes,
                    &bindings,
                    byroredux_scripting::OwnedFragmentProviders::new(
                        &providers,
                        &resolved.principal,
                    )
                    .with_library(&library)
                    .with_vm_scripts(&vm_scripts),
                )
            };
            total += translation.inserted;
            byroredux_scripting::record_compatibility_report(
                world,
                translation.fingerprint,
                translation.compatibility,
            );
        }
    }
    drop(library);
    world.insert_resource(script_provider);
    install_vm_scripts(world, vm_scripts.into_inner());
    total
}

/// M47.2 — install the scripts a scene or INFO walk's Papyrus VM fragments
/// need where the VM reads them.
fn install_vm_scripts(
    world: &mut byroredux_core::ecs::world::World,
    scripts: Vec<std::sync::Arc<byroredux_scripting::translate::effects::PapyrusScript>>,
) {
    if scripts.is_empty() {
        return;
    }
    let mut fragments = world.resource_mut::<byroredux_scripting::QuestStageFragments>();
    for script in scripts {
        fragments.insert_vm_script(script);
    }
}

/// Populate lowered `INFO` response fragments (the `TIF_` topic-info
/// scripts) from each dialogue's `VMAD` fragment bindings — the #5152
/// sibling of [`populate_quest_fragments`] and `populate_scene_fragments`,
/// dispatched when the dialogue selection speaks a line. The OnBegin
/// binding drives stage-advance-on-speak; the OnEnd binding rides along
/// for the selection-change and conversation-close paths.
///
/// Session-gated like the quest walk: vanilla Skyrim carries 5 257
/// INFO-bound fragments (one `TIF_` script per INFO, so one archive
/// extract each), and a legitimately-empty table (no `--scripts-bsa`,
/// pre-Papyrus game) must not re-walk every cell load.
pub(crate) fn populate_info_fragments(
    world: &mut byroredux_core::ecs::world::World,
    index: &byroredux_plugin::esm::records::EsmIndex,
) {
    if world
        .resource::<byroredux_scripting::DialogueInfoFragments>()
        .is_populated()
    {
        return;
    }
    world
        .resource_mut::<byroredux_scripting::DialogueInfoFragments>()
        .mark_populated();

    let have_archive = world
        .try_resource::<ScriptProvider>()
        .is_some_and(|provider| !provider.is_empty());
    if !have_archive {
        return;
    }
    // #3939 — the servable catalog, for the same boundary-decline reason
    // the quest and scene walks document.
    let providers = world
        .resource::<byroredux_scripting::PapyrusProviderRuntime>()
        .servable_catalog();
    // M47.2 — own the provider for the walk (re-inserted below) so the
    // script library can classify quest-script-typed properties.
    let Some(script_provider) = world.remove_resource::<ScriptProvider>() else {
        return;
    };
    let library = ProviderScriptLibrary::new(&script_provider);
    // M47.2 — as the scene walk: the Papyrus VM's scripts.
    let vm_scripts = std::cell::RefCell::new(Vec::new());

    let mut infos_with_bindings = 0usize;
    let mut total = 0usize;
    for dialogue in index.dialogues.values() {
        // The owning-quest precedence the dialogue selection itself uses.
        let Some(&context) = dialogue.quest_refs.first() else {
            continue;
        };
        for info in &dialogue.infos {
            if info.script_fragments.is_empty() {
                continue;
            }
            infos_with_bindings += 1;
            let vmad = info.script_instance.clone();
            // Every INFO fragment binding names the same TIF_ script, but
            // group defensively like the quest walk.
            let mut by_script: std::collections::HashMap<&str, Vec<(bool, &str)>> =
                std::collections::HashMap::new();
            for fragment in &info.script_fragments {
                by_script
                    .entry(fragment.script_name.as_str())
                    .or_default()
                    .push((fragment.on_begin, fragment.fragment_name.as_str()));
            }
            for (script_name, bindings) in by_script {
                let resolved = script_provider.resolve_pex(script_name);
                let Some(resolved) = resolved else {
                    log::trace!(
                        "info-fragment: .pex '{script_name}' not in archive (info {:#08X})",
                        info.form_id
                    );
                    continue;
                };
                let inserted = {
                    let mut fragments =
                        world.resource_mut::<byroredux_scripting::DialogueInfoFragments>();
                    byroredux_scripting::populate_owned_info_fragments_from_pex_with_providers(
                        &mut fragments,
                        info.form_id,
                        byroredux_scripting::QuestFormId(context),
                        vmad.as_ref(),
                        &resolved.bytes,
                        &bindings,
                        byroredux_scripting::OwnedFragmentProviders::new(
                            &providers,
                            &resolved.principal,
                        )
                        .with_library(&library)
                        .with_vm_scripts(&vm_scripts),
                    )
                };
                total += inserted;
            }
        }
    }
    drop(library);
    world.insert_resource(script_provider);
    install_vm_scripts(world, vm_scripts.into_inner());
    if total > 0 {
        log::info!(
            "M47.2: populated {total} INFO response fragments from {infos_with_bindings} bound infos"
        );
    }
}

/// One record's fragment bindings as a populate walk reads them: its FormID,
/// its fragment script's properties, and each binding's (event, script name,
/// function name).
type RecordBindings<'a, E> = (u32, Option<&'a byroredux_plugin::esm::records::script_instance::ScriptInstanceData>, Vec<(E, &'a str, &'a str)>);

/// M47.2 — install the Papyrus VM's fragments for records that bind a fragment
/// script (packages, terminals), grouped by script and checked by the VM.
/// Session-gated like the INFO walk: it runs once per `table`. Returns the
/// number of bindings installed.
fn populate_record_fragments<E: Copy + Send + Sync + 'static>(
    world: &mut byroredux_core::ecs::world::World,
    records: Vec<RecordBindings<'_, E>>,
) -> usize {
    use byroredux_scripting::translate::effects::ScriptLibrary as _;
    if world.resource::<byroredux_scripting::FragmentTable<E>>().is_populated() {
        return 0;
    }
    world
        .resource_mut::<byroredux_scripting::FragmentTable<E>>()
        .mark_populated();
    if world
        .try_resource::<ScriptProvider>()
        .is_none_or(|provider| provider.is_empty())
    {
        return 0;
    }
    let Some(script_provider) = world.remove_resource::<ScriptProvider>() else {
        return 0;
    };
    let library = ProviderScriptLibrary::new(&script_provider);
    let mut vm_scripts = Vec::new();
    let mut fragments = byroredux_scripting::FragmentTable::<E>::default();
    let mut total = 0usize;
    for (form_id, vmad, bindings) in records {
        let mut by_script: std::collections::HashMap<&str, Vec<_>> = std::collections::HashMap::new();
        for (event, script_name, function) in bindings {
            by_script.entry(script_name).or_default().push((event, function));
        }
        for (script_name, bindings) in by_script {
            let Some(script) = library.script(script_name) else {
                continue;
            };
            total += byroredux_scripting::populate_fragments(
                &mut fragments,
                form_id,
                vmad,
                script,
                &bindings,
                &library,
                &mut |needed| vm_scripts.push(needed),
            );
        }
    }
    drop(library);
    world.insert_resource(script_provider);
    install_vm_scripts(world, vm_scripts);
    fragments.mark_populated();
    world.insert_resource(fragments);
    total
}

/// M47.2 — the package (`PF_`) fragments each `PACK`'s `VMAD` binds, for the
/// package-transition dispatcher.
pub(crate) fn populate_package_fragments(
    world: &mut byroredux_core::ecs::world::World,
    index: &byroredux_plugin::esm::records::EsmIndex,
) {
    let records = index
        .packages
        .iter()
        .filter(|(_, package)| !package.script_fragments.is_empty())
        .map(|(&form_id, package)| {
            let bindings = package
                .script_fragments
                .iter()
                .map(|f| (f.event, f.script_name.as_str(), f.fragment_name.as_str()))
                .collect();
            (form_id, package.script_instance.as_ref(), bindings)
        })
        .collect();
    let total = populate_record_fragments(world, records);
    if total > 0 {
        log::info!("M47.2: installed {total} package fragments");
    }
}

/// M47.2 — the perk (`PRKF_`) fragments each Fallout 4 / Starfield perk binds to
/// its entries, for the perk-entry dispatcher.
pub(crate) fn populate_perk_fragments(
    world: &mut byroredux_core::ecs::world::World,
    index: &byroredux_plugin::esm::records::EsmIndex,
) {
    let records = index
        .perks
        .iter()
        .filter(|(_, perk)| !perk.script_fragments.is_empty())
        .map(|(&form_id, perk)| {
            let bindings = perk
                .script_fragments
                .iter()
                .map(|f| (byroredux_scripting::PerkEntryId(f.index), f.script_name.as_str(), f.fragment_name.as_str()))
                .collect();
            (form_id, None, bindings)
        })
        .collect();
    let total = populate_record_fragments(world, records);
    if total > 0 {
        log::info!("M47.2: installed {total} perk fragments");
    }
}

/// M47.2 — the terminal (`TERM_`) fragments each Fallout 4 / Starfield
/// terminal binds to its menu items, for the terminal-selection dispatcher.
pub(crate) fn populate_terminal_fragments(
    world: &mut byroredux_core::ecs::world::World,
    index: &byroredux_plugin::esm::records::EsmIndex,
) {
    let records = index
        .terminals
        .iter()
        .filter(|(_, terminal)| !terminal.script_fragments.is_empty())
        .map(|(&form_id, terminal)| {
            let bindings = terminal
                .script_fragments
                .iter()
                .map(|f| (byroredux_scripting::TerminalItem(f.index), f.script_name.as_str(), f.fragment_name.as_str()))
                .collect();
            (form_id, terminal.script_instance.as_ref(), bindings)
        })
        .collect();
    let total = populate_record_fragments(world, records);
    if total > 0 {
        log::info!("M47.2: installed {total} terminal fragments");
    }
}

/// Install every parsed Skyrim+ `SCEN` definition and its referenced
/// `DIAL`/`INFO` topics into the ECS runtime.
///
/// The scripting crate deduplicates by FormID and preserves existing player
/// state, so this is safe on cell transitions and repeated load-order parses.
/// It intentionally does not require a script archive: SCEN phase/action data
/// and VMAD function bindings are carried by the plugin record itself.
pub(crate) fn populate_quest_trigger_approaches(
    world: &mut byroredux_core::ecs::world::World,
    index: &byroredux_plugin::esm::records::EsmIndex,
) -> usize {
    let mut candidates = Vec::new();
    // Walk cell.references directly instead of calling locate_refr per reference
    // (MRS-IDX-010): avoids allocating two strings per interior reference.
    // Only decode released cells through the plugin decoder.
    for cell in index.cells.cells.values().chain(index.cells.exterior_cells.values().flat_map(|g| g.values())) {
        for placed in cell.references.iter().filter(|r| r.form_id != 0) {
            if placed.primitive.is_some() && let Some(instance) = placed.script_instance.as_ref() {
                candidates.push((placed.form_id, placed.position, instance.clone()));
            }
        }
        // Also decode released references through the plugin decoder
        if cell.references_released {
            let decoder = index.plugin_sources.get(cell.source.plugin as usize)?.as_ref()?;
            for placed in cell.references.iter().filter(|r| r.form_id != 0) {
                if let Ok(Some(decoded)) = decoder.decode(cell.source, cell.group_type) {
                    if decoded.form_id != 0 && decoded.primitive.is_some() && let Some(instance) = placed.script_instance.as_ref() {
                        // Avoid duplicates from the resident references pass
                        if !candidates.iter().any(|c| c.0 == decoded.form_id) {
                            candidates.push((decoded.form_id, placed.position, instance.clone()));
                        }
                    }
}
}
}

    let mut installed = 0;
    for (reference_form_id, position, instance) in candidates {
        for script in instance
            .scripts
            .iter()
            .filter(|script| script.name.to_ascii_lowercase().contains("trig"))
        {
            let bytes = {
                let Some(provider) = world.try_resource::<ScriptProvider>() else {
                    return installed;
                };
                provider.extract_pex(&script.name)
            };
            let Some(bytes) = bytes else {
                continue;
            };
            let translation = byroredux_scripting::translate_pex_detailed(
                &bytes,
                index.game,
                Some(&instance),
                None,
            );
            byroredux_scripting::record_compatibility_report(
                world,
                translation.fingerprint,
                translation.compatibility,
            );
            let Some(recognized) = translation.recognized else {
                continue;
            };
            let probe = world.spawn();
            (recognized.spawn)(world, probe);
            let advance = world
                .get::<byroredux_scripting::papyrus_demo::quest_advance::QuestAdvanceOnActivate>(
                    probe,
                )
                .map(|advance| advance.clone());
            world.despawn(probe);
            let Some(advance) = advance else {
                continue;
            };
            if !matches!(
                advance.activator_gate,
                byroredux_scripting::papyrus_demo::quest_advance::ActivatorGate::BaseForm(_)
            ) {
                continue;
            }
            byroredux_scripting::papyrus_demo::quest_advance::install_quest_trigger_approach(
                world,
                reference_form_id,
                byroredux_core::math::Vec3::from_array(
                    byroredux_core::math::coord::zup_to_yup_pos(position),
                ),
                advance,
            );
            installed += 1;
            break;
        }
    }
    installed
}

/// M47.3 — install the ObScript object and item script tables if this world has none yet.
///
/// An interior load spawns its references *before* [`crate::scene::populate_scene_runtime`] runs (that
/// happens in the job's `finish`), and a reference's script attaches as it spawns — so on the
/// first interior load of a session the table the attach asks for did not exist, and no object
/// script ran in that cell (found live: `obscript.objects` listed none in a cell full of them,
/// the trace saying "table: None"). The interior job calls this once its records are parsed;
/// [`crate::scene::populate_scene_runtime`] still refreshes the tables on every load.
pub(crate) fn ensure_obscript_tables(
    world: &mut byroredux_core::ecs::world::World,
    index: &byroredux_plugin::esm::records::EsmIndex,
) {
    if world
        .try_resource::<byroredux_scripting::obscript_objects::ObScriptObjectTable>()
        .is_some()
    {
        return;
    }
    byroredux_scripting::obscript_objects::install_object_scripts(world, &index.scripts);
    byroredux_scripting::obscript_objects::install_item_scripts(world, index);
    byroredux_scripting::magic_effects::install_effect_scripts(world, &index.scripts);
}

/// Build a [`ScriptProvider`] from CLI arguments. Accepts repeated
/// `--scripts-bsa <path>` flags so modded script archives can layer over
/// the vanilla one (first hit wins, so list overrides before the base).
/// Loose `scripts\` files come first, the highest-priority root first: a
/// loose file outranks any archive (LMC-AST-010), and a mod's loose `.pex`
/// overrides a vanilla script as it does in the game (LMC-AST-005). Each loose
/// tier's principal is its root's directory name, as an archive's is its file
/// stem; a root with no loose script adds nothing. Silently returns an empty
/// provider when there is neither a flag nor a loose script.
pub(crate) fn build_script_provider(args: &[String]) -> ScriptProvider {
    let mut provider = ScriptProvider::new();
    let roots: Vec<_> = crate::asset_provider::loose_dirs(args).into_iter()
        .filter_map(|dir| Some((std::fs::canonicalize(&dir).ok()?, dir)))
        .collect();
    for (root, dir, loose) in roots.iter()
        .rev()
        .filter_map(|(root, dir)| Archive::open_loose(dir).map(|loose| (root, dir, loose)))
    {
        if loose.all_paths().iter().any(|path| path.starts_with("scripts\\")) {
            log::info!("Loose scripts layered from '{}'", dir.display());
            provider.archives.push(ScriptArchive {
                archive: loose,
                principal: legacy_script_principal(&dir.to_string_lossy()),
                root: Some(root.clone()),
                loose: true,
            });
        }
    }
    let mut i = 0;
    while i < args.len() {
        if args[i] == "--scripts-bsa"
            && let Some(path) = args.get(i + 1) {
                match Archive::open(path) {
                    Ok(a) => {
                        log::info!("Opened script archive: '{path}'");
                        let directory = Path::new(path).parent().filter(|dir| !dir.as_os_str().is_empty()).unwrap_or(Path::new("."));
                        let root = std::fs::canonicalize(directory).ok()
                            .filter(|directory| roots.iter().any(|(root, _)| root == directory));
                        provider.archives.push(ScriptArchive {
                            archive: a,
                            principal: legacy_script_principal(path),
                            root,
                            loose: false,
                        });
                    }
                    Err(e) => log::warn!("Failed to open script archive '{path}': {e}"),
                }
                i += 2;
                continue;
            }
        i += 1;
    }
    provider
}

#[cfg(test)]
mod tests {
    /// #7471 — the VM's MCM natives read the quest script tables while the quest write guards are held, so the
    /// per-frame check reads quest state with neither table guarded. The held-pair blocks record the natives'
    /// order; the lock-order detector fails the check if it nests either table around `QuestStageState`.
    #[test]
    fn the_quest_script_check_reads_quest_state_with_no_script_table_guard_held() {
        use byroredux_plugin::esm::records::script_instance::ScriptInstanceData;
        use byroredux_scripting::quest_stages::{QuestFormId, QuestStageState};
        use byroredux_scripting::{QuestOwnScripts, QuestScriptInstances};
        let mut world = byroredux_core::ecs::world::World::new();
        let instance = ScriptInstanceData { version: 5, object_format: 2, scripts: Vec::new() };
        world.insert_resource(QuestScriptInstances(std::sync::Arc::new([(QuestFormId(0x900), instance)].into())));
        world.insert_resource(QuestOwnScripts::default());
        world.insert_resource(QuestStageState::default());
        {
            let _stages = world.resource_mut::<QuestStageState>();
            let _own = world.resource::<QuestOwnScripts>();
        }
        {
            let _stages = world.resource_mut::<QuestStageState>();
            let _instances = world.resource::<QuestScriptInstances>();
        }

        super::check_quest_own_scripts(&world);
    }

    /// #5998 — a reference without a FormID can never be delivered to, so the VM
    /// attach declines before it spends a decompile + check on it. Driving the
    /// positive path needs a script archive; pin the order at the source: the
    /// identity gate precedes the verdict cache and the provider lookup.
    #[test]
    fn the_vm_reference_attach_declines_an_identityless_reference_first() {
        let production = byroredux_core::source_scan::production_text(include_str!("script.rs"));
        let attach = &production[production
            .find("pub(crate) fn attach_vm_reference_script")
            .expect("attach present")..];
        let gate = attach
            .find("condition::entity_global_form_id(world, entity).is_none()")
            .expect("the identity gate (#5998)");
        let cache = attach.find("VmReferenceScriptChecks").expect("verdict cache lookup");
        let provider = attach.find("ScriptProvider>()").expect("provider lookup");
        assert!(gate < cache && gate < provider, "the gate must come before any decompile work");
    }

    /// #7624 — every script the VM declines at attach is reported through `report_vm_decline`, never swallowed at a
    /// level the default filter drops.
    #[test]
    fn a_script_the_vm_declines_is_reported() {
        let production = byroredux_core::source_scan::production_text(include_str!("script.rs"));
        for (check, kind) in [("check_reference_script(", "reference"), ("check_alias_script(", "alias"), ("check_quest_script(", "quest")] {
            let after = &production[production.find(check).unwrap_or_else(|| panic!("{check} present"))..];
            let reported = format!("report_vm_decline(\"{kind}\"");
            let report = after.find(&reported).unwrap_or_else(|| panic!("{check} reports its decline"));
            assert!(report < 400, "{check}: the report belongs to this check");
        }
        let helper = &production[production.find("fn report_vm_decline").expect("helper")..];
        let level = helper.find("log::info!").expect("reported at the default level");
        assert!(level < 200);
    }

    /// #6001 — the allowance is spent per uncached script, runs out after
    /// `ALIAS_SCRIPT_CHECKS_PER_FRAME`, and the check loop spends it before
    /// every decompile + check (the quest loop stops, the quest resumes next frame).
    #[test]
    fn alias_script_checks_are_budgeted_per_script_not_per_quest() {
        let mut budget = super::ScriptCheckBudget(super::ALIAS_SCRIPT_CHECKS_PER_FRAME);
        for spent in 0..super::ALIAS_SCRIPT_CHECKS_PER_FRAME {
            assert!(budget.try_spend(), "check {spent} is inside the allowance");
        }
        assert!(!budget.try_spend(), "the allowance is exhausted");
        assert!(!budget.try_spend(), "and stays exhausted");

        let production = byroredux_core::source_scan::production_text(include_str!("script.rs"));
        let system = &production[production
            .find("pub(crate) fn check_running_quest_alias_scripts")
            .expect("alias checker present")..];
        let spend = system.find("budget.try_spend()").expect("the loop spends the budget");
        let check = system.find("check_alias_script(").expect("the loop checks the script");
        assert!(spend < check, "the budget must be spent before the decompile + check");
    }

    use super::*;

    /// #3161 — the walk latches on a dedicated flag, not on `is_empty()`.
    ///
    /// `is_empty()` reads only the `map` half of a resource the walk fills in
    /// two independent halves, so a session whose VMAD side populated but
    /// whose `.pex` side resolved nothing — a wrong or missing
    /// `--scripts-bsa` — re-ran the whole 845-quest walk on every exterior
    /// cell `begin`. Both maps are empty here, the case where `is_empty()`
    /// stays true forever, so a regression to that guard makes the second
    /// call re-walk and this assertion fail.
    #[test]
    fn the_quest_fragment_walk_does_not_repeat_when_it_found_nothing() {
        let mut world = byroredux_core::ecs::World::new();
        byroredux_scripting::register(&mut world);
        let index = byroredux_plugin::esm::records::EsmIndex::default();

        populate_quest_fragments(&mut world, &index);
        let frags = world.resource::<byroredux_scripting::QuestStageFragments>();
        assert!(frags.is_empty(), "nothing to lower without an archive");
        assert!(frags.is_populated(), "but the walk is latched as done");
        drop(frags);

        // A second call must early-out on the latch, not on `is_empty()` —
        // which is still true and would wave it straight back through.
        populate_quest_fragments(&mut world, &index);
        assert!(world
            .resource::<byroredux_scripting::QuestStageFragments>()
            .is_populated());
    }

    /// Regression for #3939. Every production seam that lowers against the
    /// provider catalog must read `servable_catalog`, never `catalog`: the
    /// latter can return a non-empty `engine_compatibility()` catalog with
    /// no live callback behind it — `PapyrusProviderRuntime::default()` does
    /// exactly that, and so does every early return in
    /// `load_requested_extensions` that exits before the callback is synced.
    /// A fragment lowered that way turns a provider call into a barrier that
    /// dispatch later drops together with its tail, after the prefix has
    /// already mutated quest state.
    ///
    /// Source scan because the alternative is booting the extension host
    /// with a deliberately broken manifest set; the distinction is one
    /// method name at three call sites, which is exactly what a scan is for.
    #[test]
    fn every_lowering_seam_reads_the_servable_catalog() {
        const SEAMS: [(&str, &str); 2] = [
            ("asset_provider/script.rs", include_str!("script.rs")),
            (
                "cell_loader/references/attach.rs",
                include_str!("../cell_loader/references/attach.rs"),
            ),
        ];
        // Composed at runtime so this test's own body cannot satisfy — or
        // trip — the scan it performs.
        let unservable = format!("{}{}", ".catalog", "()");
        let servable = format!("{}{}", ".servable_catalog", "()");

        // Anchored on each mention of the runtime type rather than on a
        // leading `split("#[cfg(test)]")`: `attach.rs` interleaves test
        // modules from line 335, so a prefix scan would stop before its
        // seam at 702 and pass vacuously — the exact failure mode #3442
        // found in `draw.rs`.
        let anchor = format!("{}{}", "PapyrusProvider", "Runtime");
        let mut seams = 0usize;
        for (name, source) in SEAMS {
            for (index, _) in source.match_indices(anchor.as_str()) {
                let window = &source[index..(index + 240).min(source.len())];
                if window.contains(servable.as_str()) {
                    seams += 1;
                    continue;
                }
                assert!(
                    !window.contains(unservable.as_str()),
                    "{name} lowers against the raw provider catalog. With no \
                     live callback that catalog is unservable, and the \
                     fragment it lowers strands its own tail at dispatch \
                     instead of declining (#3939)"
                );
            }
        }
        assert!(
            seams >= 3,
            "expected the three production lowering seams, found {seams} — \
             re-derive this pin (#3939)"
        );
    }

    /// A namespaced Fallout 4 / Starfield script name is a folder path in the archive:
    /// every `Fragments:Quests:QF_*` quest fragment script used to be "not in archive".
    #[test]
    fn a_namespaced_script_name_maps_to_its_archive_folders() {
        assert_eq!(
            pex_archive_path("Fragments:Quests:QF_FC05_001F0267"),
            r"scripts\fragments\quests\qf_fc05_001f0267.pex"
        );
        assert_eq!(pex_archive_path("DA10MainDoorScript"), r"scripts\da10maindoorscript.pex");
        assert_eq!(pex_archive_path(r"scripts\a\b.pex"), r"scripts\a\b.pex");
    }
}
