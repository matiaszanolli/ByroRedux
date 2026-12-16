//! Extracted from `save_io.rs`'s inline `mod tests` (#2407 / TD1-004).
//! Production code there is ~1030 LOC; the test bulk alone pushed the
//! file past 3000. Split by topic, contents unchanged.

use super::*;

/// Recursively collect every `.rs` file under `dir`. Panics on an
/// unreadable directory — a moved/renamed scan root should fail loud,
/// not silently scan nothing (same posture as the `SAVE_TYPE_SOURCES`
/// guard in the sibling `serde_default_guard_tests`).
///
/// `pub(super)` (rather than private) so the sibling `round_trip_tests`
/// module can reuse this and [`discover_scan_roots`] instead of
/// duplicating the walk — see SAVE-D1-2026-08-30-02 / #3793.
pub(super) fn collect_rs_files(dir: &std::path::Path, out: &mut Vec<std::path::PathBuf>) {
    let entries = std::fs::read_dir(dir).unwrap_or_else(|e| {
        panic!(
            "SAVE-D1-12 guard can't read directory {} ({e}); a scan root \
             moved — see discover_scan_roots.",
            dir.display()
        )
    });
    for entry in entries {
        let path = entry
            .expect("SAVE-D1-12 guard: unreadable dir entry")
            .path();
        if path.is_dir() {
            collect_rs_files(&path, out);
        } else if path.extension().is_some_and(|ext| ext == "rs") {
            out.push(path);
        }
    }
}

/// #3497 (SAVE-D1-2026-08-27-03) — discovered, not hardcoded. The guard
/// used to scan a fixed `SCAN_ROOTS: &[&str]` list; that has a strong
/// defence against a root *moving* (`collect_rs_files`'s panic above, and
/// the `!found.is_empty()` assert below) but none against a root that was
/// never added — `crates/sdk` shipped with a live `impl Resource for
/// StudioSession` and sat unscanned until this fix, silently narrowing
/// what the ledger actually covers relative to the workspace.
///
/// Enumerates every `crates/*/src` directory from the workspace root, plus
/// `byroredux/src` itself, so a new crate is scanned automatically the
/// moment it exists — no second commit has to remember to widen a list.
/// [`NOT_SCANNED`] is the deliberate escape hatch for a crate that must be
/// excluded for a real structural reason; today nothing needs it; every
/// crate's `impl Component`/`impl Resource` surface is either registered
/// or carries a `NOT_SAVED_BY_DESIGN` entry, so there is no blind spot
/// left to open by omission.
pub(super) fn discover_scan_roots(manifest: &std::path::Path) -> Vec<std::path::PathBuf> {
    let workspace_crates = manifest.join("../crates");
    let mut roots = vec![manifest.join("src")];
    let entries = std::fs::read_dir(&workspace_crates).unwrap_or_else(|e| {
        panic!(
            "SAVE-D1-12 guard can't read {} ({e}); the workspace crates/ \
             directory moved — update discover_scan_roots.",
            workspace_crates.display()
        )
    });
    for entry in entries {
        let path = entry
            .expect("SAVE-D1-12 guard: unreadable crates/ entry")
            .path();
        if !path.is_dir() {
            continue;
        }
        let name = path.file_name().and_then(|n| n.to_str()).unwrap_or("");
        if NOT_SCANNED.iter().any(|(excluded, _)| *excluded == name) {
            continue;
        }
        let src = path.join("src");
        if src.is_dir() {
            roots.push(src);
        }
    }
    roots.sort();
    roots
}

/// See [`discover_scan_roots`]. Empty today — kept as the named place a
/// future genuinely-must-exclude crate goes, with a reason, rather than
/// silently dropping out of the enumeration.
const NOT_SCANNED: &[(&str, &str)] = &[];

/// #3497 — pins the discovery mechanism itself, not just its downstream
/// effect. `crates/sdk` is the crate that shipped unscanned (`21a840d5`)
/// and prompted this fix; a hardcoded-list regression (someone reverting
/// to `SCAN_ROOTS` and forgetting a crate again) fails here directly
/// rather than only showing up as a missing allowlist entry two tests
/// away.
#[test]
fn discover_scan_roots_finds_every_workspace_crate_and_byroredux() {
    let manifest = std::path::Path::new(env!("CARGO_MANIFEST_DIR"));
    let roots = discover_scan_roots(manifest);

    let has_suffix = |suffix: &str| {
        roots
            .iter()
            .any(|r| r.to_string_lossy().replace('\\', "/").ends_with(suffix))
    };
    assert!(
        has_suffix("crates/sdk/src"),
        "the crate that motivated #3497 must be discovered: {roots:?}"
    );
    assert!(
        has_suffix("byroredux/src"),
        "byroredux's own src must always be scanned: {roots:?}"
    );
    // A handful of longstanding crates, as a sanity check that discovery
    // isn't accidentally scoped to only the newest addition.
    for known in [
        "crates/core/src",
        "crates/scripting/src",
        "crates/plugin/src",
    ] {
        assert!(has_suffix(known), "{known} missing from {roots:?}");
    }
}

/// Extract `X` from an `impl Component for X` / `impl Resource for X`
/// line — including a fully-qualified trait path
/// (`impl byroredux_core::ecs::Resource for X`; #5255: eight such impls
/// were invisible to the two literal prefixes and classified nowhere).
/// Leading whitespace stripped first — every real impl in this tree sits
/// at module level with no indentation, but this tolerates one anyway.
/// Returns `None` for a non-matching line. A generic type
/// (`impl Component for Foo<T>`) would capture just `Foo`, which is
/// fine — no generic Component/Resource impl exists in the scanned
/// directories today.
fn impl_target_type(line: &str) -> Option<&str> {
    let trimmed = line.trim_start();
    let rest = trimmed.strip_prefix("impl")?;
    // Word boundary: `impl` must be followed by whitespace or a generic
    // header, not an identifier that merely starts with it.
    if !rest.starts_with('<') && !rest.starts_with(char::is_whitespace) {
        return None;
    }
    // Tolerate a generic-parameter list (`impl<T> Component for X`) —
    // depth-matched, since the header's `<…>` may itself nest.
    let rest = if rest.starts_with('<') {
        let mut depth = 0usize;
        let mut end = None;
        for (i, byte) in rest.bytes().enumerate() {
            match byte {
                b'<' => depth += 1,
                b'>' => {
                    depth -= 1;
                    if depth == 0 {
                        end = Some(i + 1);
                        break;
                    }
                }
                _ => {}
            }
        }
        rest[end?..].trim_start()
    } else {
        rest.trim_start()
    };
    // The trait may be a `::`-qualified path; only the final segment
    // decides whether this is a Component/Resource impl at all.
    let (trait_path, target) = rest.split_once(" for ")?;
    match trait_path.rsplit("::").next()? {
        "Component" | "Resource" => {}
        _ => return None,
    }
    let end = target
        .find(|c: char| !(c.is_ascii_alphanumeric() || c == '_'))
        .unwrap_or(target.len());
    (end > 0).then(|| &target[..end])
}

/// Is the attribute opening at `src[at..]` a test-only gate — `#[cfg(test)]`
/// or `#[cfg(all(test, …))]` — and if so, where does it end?
fn test_gate_attribute_end(src: &str, at: usize) -> Option<usize> {
    let rest = &src[at..];
    ["#[cfg(test)]", "#[cfg(all(test,", "#[cfg(all(test ,"]
        .iter()
        .find(|gate| rest.starts_with(**gate))?;
    // Bracket-match the attribute itself (`#[` … `]`).
    let mut depth = 0usize;
    for (offset, byte) in rest.bytes().enumerate() {
        match byte {
            b'[' => depth += 1,
            b']' => {
                depth -= 1;
                if depth == 0 {
                    return Some(at + offset + 1);
                }
            }
            _ => {}
        }
    }
    None
}

/// Length of the string/char literal or comment starting at `bytes[i]`,
/// or `None` when `bytes[i]` opens none (so braces inside literals and
/// comments never count toward item nesting). Lifetimes (`'a`) are not
/// char literals and return `None`.
fn skip_literal_or_comment(bytes: &[u8], i: usize) -> Option<usize> {
    let at = |k: usize| bytes.get(i + k).copied();
    match (bytes[i], at(1)) {
        (b'/', Some(b'/')) => Some(
            bytes[i..]
                .iter()
                .position(|b| *b == b'\n')
                .unwrap_or(bytes.len() - i),
        ),
        (b'/', Some(b'*')) => {
            let mut depth = 0usize;
            let mut k = i;
            while k + 1 < bytes.len() {
                if bytes[k] == b'/' && bytes[k + 1] == b'*' {
                    depth += 1;
                    k += 2;
                } else if bytes[k] == b'*' && bytes[k + 1] == b'/' {
                    depth -= 1;
                    k += 2;
                    if depth == 0 {
                        return Some(k - i);
                    }
                } else {
                    k += 1;
                }
            }
            Some(bytes.len() - i)
        }
        (b'r', Some(b'"' | b'#')) if i == 0 || !bytes[i - 1].is_ascii_alphanumeric() => {
            let hashes = bytes[i + 1..].iter().take_while(|b| **b == b'#').count();
            if bytes.get(i + 1 + hashes) != Some(&b'"') {
                return None;
            }
            let body = i + 2 + hashes;
            let close: Vec<u8> = std::iter::once(b'"')
                .chain(std::iter::repeat_n(b'#', hashes))
                .collect();
            let end = bytes[body..]
                .windows(close.len())
                .position(|w| w == close.as_slice())
                .map_or(bytes.len(), |p| body + p + close.len());
            Some(end - i)
        }
        (b'"', _) => {
            let mut k = i + 1;
            while k < bytes.len() {
                match bytes[k] {
                    b'\\' => k += 2,
                    b'"' => return Some(k + 1 - i),
                    _ => k += 1,
                }
            }
            Some(bytes.len() - i)
        }
        (b'\'', Some(b'\\')) => bytes[i + 2..]
            .iter()
            .skip(1)
            .position(|b| *b == b'\'')
            .map(|p| p + 4),
        (b'\'', Some(_)) if at(2) == Some(b'\'') => Some(3),
        _ => None,
    }
}

/// #4705 — `src` with every test-gated item removed: each
/// `#[cfg(test)]` / `#[cfg(all(test, …))]` attribute through the end of
/// the item it gates — a braced item to its matching `}`, anything else
/// to its `;` or `,`, or to the enclosing close it sits before (a gated
/// struct field or match arm). The guard used to keep only
/// `src.split("#[cfg(test)]").next()`, so every production item below a
/// file's first mid-file test gate was invisible to it (39 impls, 5 of
/// them never classified). A whole-file `#![cfg(test)]` yields nothing.
fn strip_test_gated_items(src: &str) -> String {
    if src.contains("#![cfg(test)]") {
        return String::new();
    }
    let bytes = src.as_bytes();
    let mut out = String::with_capacity(src.len());
    let mut copied = 0;
    let mut i = 0;
    while i < bytes.len() {
        if let Some(len) = skip_literal_or_comment(bytes, i) {
            i += len.max(1);
            continue;
        }
        let Some(attribute_end) = (bytes[i] == b'#')
            .then(|| test_gate_attribute_end(src, i))
            .flatten()
        else {
            i += 1;
            continue;
        };
        out.push_str(&src[copied..i]);
        let mut depth = 0usize;
        let mut k = attribute_end;
        let end = loop {
            if k >= bytes.len() {
                break bytes.len();
            }
            if let Some(len) = skip_literal_or_comment(bytes, k) {
                k += len.max(1);
                continue;
            }
            match bytes[k] {
                b'{' | b'(' | b'[' => depth += 1,
                b'}' | b')' | b']' if depth == 0 => break k,
                b'}' => {
                    depth -= 1;
                    if depth == 0 {
                        break k + 1;
                    }
                }
                b')' | b']' => depth -= 1,
                b';' | b',' if depth == 0 => break k + 1,
                _ => {}
            }
            k += 1;
        };
        // Keep the removed range's line breaks so every surviving line
        // keeps its source line number in the guard's `file:line` report.
        out.extend(src[i..end].bytes().filter(|b| *b == b'\n').map(char::from));
        copied = end;
        i = end;
    }
    out.push_str(&src[copied..]);
    out
}

/// #4705 — the stripper the guard below scans through. A mid-file test
/// module must hide only itself: the pre-fix first-occurrence split lost
/// every production impl after it.
#[test]
fn test_gated_items_are_stripped_without_hiding_what_follows() {
    let fixture = r##"
impl Component for Before {}
#[cfg(test)]
mod mid_file_tests {
    struct Fixture;
    impl Component for Fixture {}
    const BRACES: &str = "}}}";
    const RAW: &str = r#"}"#;
    const CLOSE: char = '}';
    // a stray } in a comment
    /* and { in a block comment */
}
impl Resource for AfterModule {}
#[cfg(test)]
impl Resource for GatedImpl {}
#[cfg(all(test, feature = "inspect"))]
fn gated_fn<'a>(x: &'a str) -> &'a str { x }
struct Mixed {
    #[cfg(test)]
    probe: u32,
    kept: u32,
}
#[cfg(test)]
mod declared_tests;
impl Component for AfterEverything {}
"##;
    let stripped = strip_test_gated_items(fixture);
    let names: Vec<_> = stripped.lines().filter_map(impl_target_type).collect();
    assert_eq!(
        names,
        ["Before", "AfterModule", "AfterEverything"],
        "{stripped}"
    );
    assert!(stripped.contains("kept: u32") && !stripped.contains("probe"));
    assert!(!stripped.contains("declared_tests") && !stripped.contains("gated_fn"));
    assert!(strip_test_gated_items("#![cfg(test)]\nimpl Component for X {}").is_empty());
    // Line numbers survive the strip: the guard reports `file:line`.
    let line_of = |text: &str, needle: &str| text.lines().position(|l| l.contains(needle));
    assert_eq!(
        line_of(&stripped, "AfterEverything"),
        line_of(fixture, "AfterEverything")
    );
}

/// #5255 — discovery must see fully-qualified trait paths, not just the
/// two literal prefixes. Eight production impls
/// (`impl byroredux_core::ecs::Resource for GracefulExitRequested`, …)
/// sat outside the old matcher and were classified nowhere — the next
/// fully-qualified impl that DID need saving would have passed the guard
/// silently.
#[test]
fn qualified_impl_paths_are_discovered() {
    let fixture = r##"
impl byroredux_core::ecs::Resource for Qualified {}
impl crate::ecs::Component for AlsoQualified {}
impl<T> byroredux_core::ecs::Component for GenericType<T> {}
impl std::ops::Drop for NotAComponent {}
impl Default for NotEither {}
impl SomeTrait for Neither {}
"##;
    let names: Vec<_> = fixture.lines().filter_map(impl_target_type).collect();
    assert_eq!(
        names,
        ["Qualified", "AlsoQualified", "GenericType"],
        "a qualified `impl …::(Component|Resource) for X` line must yield X; \
         non-Component/Resource impls must stay undiscovered: {names:?}"
    );
}

/// #2295 (SAVE-D1-12) — registry-completeness guard, generalized past
/// the NPC-spawn-stamped surface
/// `npc_spawn_stamped_components_are_saved_or_intentionally_rederived`
/// (sibling `round_trip_tests`) covers. Scans every
/// `.rs` file under the three directories where gameplay-relevant ECS
/// state is defined for a top-level `impl Component for X` / `impl
/// Resource for X` line, and requires each `X` found to be EITHER
/// registered in [`build_save_registry`] OR listed in
/// [`NOT_SAVED_BY_DESIGN`] with a one-line reason — never both, never
/// neither. Same manually-maintained-allowlist philosophy as
/// `REDERIVED_NOT_SAVED` above and `MUTABLE_DELTA_COLUMNS`'s `AUDITED`
/// tripwire; static source scan, not reflection (Rust has none).
///
/// This guard exists because the NPC-spawn-stamped guard has zero
/// visibility into components a *system* inserts later during gameplay
/// (script recognition, condition evaluation, package/scene execution)
/// — precisely the class `TwoStateActivator`/`ScriptVariables`/
/// `ActorControlState`/`Dead` all belong to (#2291/#1834/#2292/#2293).
/// Building this guard's allowlist (2026-08-05) surfaced 7 genuine,
/// previously-untracked save gaps on the first pass — filed as
/// #2378-#2382 rather than fixed inline here, since each needs its own
/// per-field delta-safety review before registration (matching the
/// care #1834/#2291/#2292 each took). They're allowlisted below with a
/// `KNOWN GAP` reason, not silently blessed as safe, so this guard
/// passes today without hiding the debt it found.
#[test]
fn every_component_or_resource_impl_is_saved_or_explicitly_allowlisted() {
    /// A type is safe to omit from `build_save_registry` when either:
    /// - it's write-once at spawn/NIF-import/cell-load from static
    ///   ESM/NIF data, so a reload deterministically re-derives it
    ///   (the `REDERIVED_NOT_SAVED` / `*Behavior`-vs-`*State` pattern);
    /// - it's GPU/physics/render-derived, rebuilt from other
    ///   already-saved state every load or every frame (the
    ///   `GlobalTransform`/`MeshHandle`/`TextureHandle` class
    ///   `build_save_registry`'s own doc already names);
    /// - it's a one-shot event/request/command/batch marker drained
    ///   every frame (transient, per `build_save_registry`'s doc);
    /// - it's forward-latent: no live (non-test) insertion site exists
    ///   in the codebase today, so nothing is lost by a save/load —
    ///   same posture as `Dead` (#2293). Register the moment a real
    ///   system starts inserting it.
    /// - it's a KNOWN GAP: a real runtime mutator exists with no
    ///   reload re-derivation path, tracked by a filed issue and
    ///   deliberately NOT fixed in the same commit that discovered it.
    ///
    /// Verified 2026-08-05 against real (non-`#[cfg(test)]`) insertion
    /// sites for every entry — see the individual reasons.
    const NOT_SAVED_BY_DESIGN: &[(&str, &str)] = &[
        // ── M-LIGHT reference rungs (#6600) ─────────────────────────
        ("CornellMeshSources", "CPU copies of a Cornell reference rung's uploaded meshes, held only for --export-mitsuba; rebuilt by the rung's scene setup and keyed by session-local mesh handles"),
        // ── LMC-ID-005 Virtual legacy index ──────────────────────────
        ("LegacyObscriptVirtualLegacyIndex", "overflow-safe virtual load-order index for OBSE/xNVSE/Papyrus compatibility calls (GetModIndex, GetModByName, GetNthModName, GetFormFromFile); rebuilt from the active load order's slots and ContentCatalog on every cell load, contains no session state that must persist"),
        ("CornellTextureSources", "CPU copies of a Cornell reference rung's registered textures, held only for --export-mitsuba; rebuilt by the rung's scene setup and keyed by session-local texture handles"),
        ("RungMeasurements", "a Cornell reference rung's measurement geometry and optional uniform-sky radiance, rebuilt by scene setup for --export-mitsuba"),
        ("ReferenceSkyOnly", "a Cornell sky rung's marker that the directional sun is off (M-LIGHT RLT-REF-019), inserted by the rung's scene setup each launch"),
        ("ReferenceEnvironment", "a Cornell reference scene's marker that its sky has no ground under it, inserted by the scene setup each launch"),
        ("HarnessCameraFov", "a Cornell reference rung's camera field of view (the environment rung's 90° faces), inserted by the rung's scene setup each launch"),
        ("BenchMover", "a bench-only moving blocker (RLT-SHD-010) placed by step_bench_movers from the bench frame index; spawned only by the penumbra-moving reference rung, which has no save path"),
        // ── Player-spellcasting (PSC-CST-008, #7079) ─────────────────
        ("SpellCastModel", "the Oblivion spell-cast rules, re-derived at load from the profile's spell_cast row and the load order's GMSTs by install_spell_cast_model; saving it would freeze a mod's tuning across loads"),
        ("BowModel", "the Oblivion / Skyrim bow rules, re-derived at load from the profile's bow row and the load order's GMSTs by install_bow_model; saving it would freeze a mod's tuning across loads"),
        ("BlockModel", "the block rules, re-derived at load from the character profile and game settings"),
        ("ArmorRatingModel", "the Oblivion armor-rating and weapon-resistance rules, re-derived at load from the profile's armor_rating row and fMaxArmorRating by install_armor_rating_model"),
        ("FallModel", "the Oblivion fall-damage rules, re-derived at load from the profile's fall row and the load order's fJumpFall* GMSTs by install_fall_model"),
        ("FallTracker", "the player's fall clock (the time spent below the takeoff height); `place_character_body`, which the load's pose restore and every teleport go through, resets it, so a load ends any fall in flight (#7227)"),
        ("CastState", "session state of the cast (the casting interval's remaining seconds and the last report for cast.status); a load starts with no cast in flight (the load drain resets it, #7230)"),
        ("BowState", "session state of the bow (the draw held so far, the interval's remaining seconds, the last report for bow.status); a load starts with no draw in flight (the load drain resets it, #7230)"),
        // ── #6350 VATS session state ────────────────────────────────
        ("VatsModel", "re-derived at load from the load order's GMSTs by build_vats_model; saving it would freeze a mod's tuning across load-order changes"),
        ("VatsState", "transient targeting-mode state (mode + scan + queue), keyed by the session's EntityIds; an in-process load ends it in discard_outgoing_session_requests (#6508) so the loaded world is never frozen on stale ids, a cold start never has one — the AP pool persists through ActorValues"),
        ("VatsClock", "per-frame unscaled-dt escape hatch stamped in app_events; meaningless across sessions"),
        ("VatsAttackClips", "clip-registry handles looked up per weapon animation; re-resolved by step_vats_playback on demand"),
        ("VatsCameraModels", "camera meshes parsed per archive path; re-read by step_vats_playback on demand"),
        ("VatsCameraRig", "the staged VATS shot, rewritten from VatsState every frame; saves are refused during VATS"),
        ("VatsAttackTake", "the animation take a VATS playback is on; playback is never saved and the take system restores it the frame playback ends"),
        ("ActorTimeOverrides", "per-frame actor rates, rewritten every frame by vats_attack_anim_system"),
        ("VatsActionContext", "per-attack GetVATSValue context, rewritten at every playback attack before anything reads it; meaningless outside playback"),
        // ── crates/core/src outside ecs/components/ (#3166) ───────
        ("StringPool", "serialized specially as Snapshot.strings so FixedString symbol order is restored before component columns"),
        ("CommandRegistry", "boot-time function-pointer command table; reconstructed by command registration and not serializable gameplay state"),
        ("RootMotionDelta", "per-frame animation output consumed and cleared by movement systems"),
        ("RootMotionYaw", "per-frame animation output (the extracted turn, #6241) consumed and cleared by graph_root_motion_system"),
        ("AnimationClipRegistry", "asset registry rebuilt from NIF/KF/KFM content; numeric handles are session-local"),
        // ── byroredux/src/extensions/ (#3843 exposed these) ───────
        ("ExtensionHostSlot", "the live Arc<Mutex<ExtensionHost>> owner: function pointers into loaded sandbox modules and session-local SDK handles, neither serializable nor meaningful across a process. Extension state that IS durable persists separately through capture_extension_state/restore_extension_state, which writes authored-identity rows rather than runtime handles"),
        ("SessionEventQueue", "a single frame's pending session events, drained by extension_session_dispatch_system on the tick that enqueued them; a save taken at a frame boundary has nothing queued, and a queued event names transient entity handles anyway"),
        ("SettingsRegistry", "user preferences persist independently in settings.toml and are installed before scene setup"),
        ("AfflictionStatus", "forward-latent: affliction_tick_system has no production scheduler registration; classify as gameplay state when activated"),
        ("CharacterRuleset", "immutable game-profile rules, constructed on first cell load (byroredux/src/cell_loader/references/mod.rs), not at boot, and rebuilt when a live load changes the load order (`discard_stale_load_order_caches`, SAVE-2)"),
        ("ScriptKilledCorpseForms", "derived once per load order from the parsed masters over every cell (#5248), like CharacterRuleset beside it; the dead-state facts it stamps persist through the saved reference rows, and the set is rebuilt on first cell load"),
        ("LoadOrderBasis", "names the load order the once-built load-order-resolved resources (CharacterRuleset, PoolRegenConfig, VatsModel, LimbEffects, MeleeDamageConfig, ScriptKilledCorpseForms) were built against, so a live load that re-parses different masters rebuilds them (SAVE-2); describes this process's build, never saved"),
        ("MeleeDamageConfig", "immutable Fallout combat tuning, idempotently constructed alongside CharacterRuleset on first cell load, not at boot; absent on games authoring no MeleeDamage AVIF (#3092)"),
        ("Background", "derived character-creation metadata: re-created with the actor, and on the player rewritten from the saved CharacterIdentity by player_identity_sync_system (systems/character.rs): its race, and since v144 the class a script's SetClass gave (CharacterIdentity.class_form_id, #7348), so the saved column is the source of truth for both. A class a script gave another actor is not saved (only the player has an identity)"),
        ("PoolRegenAccumulator", "fractional fixed-step carry only; canonical pool values live in saved ActorValues and carry is safely re-seeded"),
        ("PoolRegenConfig", "immutable game-profile regeneration tuning, re-derived from the current load order for Fallout AP or Oblivion pools; never saved"),
        ("CombatSoundRequests", "diagnostic per-kind count of combat feedback one-shots requested this session (#5148), surfaced by combat.status for the P2 smoke gate; meaningless across a load"),
        ("MetricsSnapshot", "diagnostic telemetry sampled from current storages each frame"),
        ("GameProfileRegistry", "static per-game profile table installed at boot"),
        ("SystemList", "scheduler introspection snapshot rebuilt from the installed scheduler at boot"),
        ("SchedulerAccessReport", "scheduler access diagnostics rebuilt from system declarations at boot"),
        ("ScreenshotBridge", "one-shot renderer/debug-server screenshot handoff"),
        ("DepthCaptureBridge", "one-shot renderer/console depth-capture handoff (#3308); holds Arcs into renderer-owned staging state that does not survive a device teardown, and a captured depth field describes one frame's camera pose rather than any world state"),
        ("CinematicReAdoption", "pending cell re-adoption list for released cinematic convoys (#3817); holds session-local EntityIds like the HorseTetherState rows that queued them, and purge_cinematic_retention_state releases the list's roots and their full Children closure through release_entities ahead of the teardown so no ghost survives a session replacement (#5379, #5490)"),
        ("DeltaTime", "per-frame scheduler input overwritten from the current frame clock"),
        ("LoadingCoverClock", "per-frame wall-clock advance while the loading cover is up (#5306), overwritten from the frame clock like DeltaTime"),
        ("TotalTime", "process-session elapsed time used for animation/effects, restarted rather than persisted"),
        ("EngineConfig", "boot/CLI engine configuration, not mutable gameplay state"),
        ("DebugStats", "per-frame diagnostic counters"),
        ("ScratchTelemetry", "per-frame scratch-allocation telemetry"),
        ("UpscalerTelemetry", "renderer telemetry rebuilt every frame"),
        ("TextureResidencyTelemetry", "M39 renderer telemetry rebuilt on the telemetry sample"),
        ("CpuFrameTimings", "per-frame performance telemetry"),
        ("SkinCoverageStats", "renderer coverage telemetry recomputed from current draws"),
        ("ImageHealth", "swapchain/frame health telemetry"),
        ("RtIntegrityStats", "ray-tracing integrity telemetry recomputed from renderer state"),
        ("GiCacheStats", "radiance-cache telemetry (RCG-DBG-003) recomputed from renderer state"),
        ("ShadowMaskCensus", "shadow-ray visibility-mask telemetry recomputed from the current TLAS gather (#3305)"),
        ("LodCoverageStats", "LOD diagnostic telemetry recomputed from resident content (#3166)"),
        ("TerrainSeamStats", "terrain diagnostic telemetry recomputed from resident tiles"),
        ("TerrainPatchState", "TSD-4.1 terrain patch slots reassigned from the camera every frame, plus the session-only on/off and amplitude/range of `terrain.patches` (#7152)"),
        ("SyntheticHeights", "per-session seam verdicts for the opt-in synthetic static height prototype (#6817), keyed by normal-map path; the generated maps persist in the on-disk height cache and a load re-derives each verdict on first use"),
        ("LegacyMaskWorker", "the sources found to carry no specular mask (RLT-IBL-012, rev 71), a session memo; a load re-derives what its materials still want on first use"),
        ("WorkerPool", "the engine's worker threads, queues and counters (PRD worker-pool, WKP-POOL-005): closures and thread handles that cannot be serialised and hold nothing the world needs; a load re-derives whatever its materials still want"),
        ("TerrainHeightService", "session cache of generated terrain height maps and their pool jobs (#6195); the maps themselves persist in the on-disk cache, keyed by source-texture bytes"),
        ("SelectedRef", "debug-console selection using session-local entity identity"),
        ("SkinSlotPool", "GPU bone-palette allocation bookkeeping rebuilt as skinned meshes spawn"),
        ("OwnershipTracker", "derived entity-ownership index rebuilt by spawn/stamp paths"),
        ("OwnershipTelemetry", "diagnostic counters derived from OwnershipTracker"),
        ("PendingDebugLoadSlot", "one-shot debug load request drained between frames"),
        ("PendingUpscalerSwitch", "one-shot renderer configuration request"),
        ("SchedulerSystemTimings", "per-system performance telemetry"),
        ("FormIdPool", "stable FormIdPairs are serialized by the special form-id column; session-local handles are re-interned into a fresh pool"),
        // ── newly-covered scripting/audio/plugin roots (#3166) ─────
        ("QuestAliasReadinessGateRegistry", "static engine-supplied quest-alias gate definitions rebuilt from installed quest content"),
        ("SceneFragments", "static lowered SCEN VMAD fragment definitions rebuilt from plugin data on scene installation"),
        ("DialogueInfoFragments", "static lowered INFO (TIF_) VMAD fragment definitions rebuilt from plugin data by the session populate walk (#5152)"),
        // ── Story Manager (#5366) ───────────────────────────────────
        ("StoryEvent", "one-frame Pattern-B marker drained by story_manager_dispatch_system at its head; carries session-local EntityIds only (#2672)"),
        ("InventoryItemForms", "the load order's inventory item base FormIDs (ALCH/AMMO/ARMO/BOOK/INGR/KEYM/MISC/NOTE/SLGM/WEAP); rebuilt from record_types at load-order install every boot. The created-object grants it gates are saved through QuestAliasInjectionState's inventory_grants ledger"),
        ("PendingScriptStoryEvents", "script-raised story events queued for the Story Manager dispatcher, drained the frame they are raised; a load discards a Late-raised one (SAVE-3)"),
        ("AuthoredMapMarkers", "map markers' REFR FNAM visibility / travel flags; rebuilt from the load order by install_map_markers every boot"),
        ("ActorBaseTraits", "Authored sex and voice come from the load order. SKSE voice overrides change live NPC bases for the session"),
        ("ScriptGame", "the load order's game kind, set by install_actor_value_names every boot"),
        ("ScriptExtender", "the load order's extender dialect, set by install_actor_value_names every boot"),
        ("ActorValueNames", "Papyrus actor-value names to AVIF FormIDs; rebuilt from the load order by install_actor_value_names every boot"),
        ("ExperienceRules", "Fallout kill-experience bands and health share; rebuilt from the load order's GMSTs by install_experience_rules every boot"),
        ("PlayerDamageDealt", "the player's damage on each actor still standing, for the kill-experience share; mid-fight session state"),
        ("XpModifierRules", "Game.RewardPlayerXP's fXPModBase / fXPModMult; rebuilt from the load order's GMSTs by install_xp_modifier_rules every boot"),
        ("PendingPlayerXp", "script RewardPlayerXP grants queued after the quest guards drop, drained by scripted_experience_system the same or the next frame; a load discards it (#6239)"),
        ("AuthoredRelationships", "the load order's RELA relationship ranks; rebuilt from the records by install_relationships every boot"),
        ("MessageCatalog", "the load order's MESG messages, display names and global editor IDs; rebuilt from the records by install_message_catalog every boot"),
        ("SubgraphTable", "RACE subgraph entries, the AnimArchetype keywords and gender flags; rebuilt from the records by install_subgraph_table every boot"),
        ("DestructionTable", "base objects' DEST/DSTD stages; rebuilt from the records by install_destruction_table every boot"),
        ("SoundEditorIds", "sound descriptor editor id -> form; rebuilt from the records by install_sound_editor_ids every boot"),
        ("GraphSequences", "the placed NIF's sequence clips for a behavior graph; re-derived from the NIF at placement"),
        ("ActivateParentTable", "parent -> children activation edges and the parent-activate-only set; rebuilt from the REFR records by install_activate_parent_table every boot"),
        ("PendingParentActivations", "activations waiting out their XAPR delay; transient"),
        ("ProjectileMuzzle", "the model's ProjectileNode position, stamped from the NIF at spawn; re-derived at every cell load"),
        ("PendingActorGraphs", "actors waiting for their behavior graph; re-queued by archetype_idle_system"),
        ("ActorGraphCache", "behavior graphs resolved for actor subgraph entries; rebuilt from the archives"),
        ("ActorClipProvider", "archives an interior session resolves actor clips from"),
        ("ArchetypeIdle", "marker of the idle clip archetype_idle_system gave an actor; re-derived from the actor's keywords and the archives"),
        ("ConsoleWalk", "an actor.walk debugging aid with a lifetime of seconds"),
        ("GraphLocomotion", "an actor's smoothed speed and moveStart/moveStop state for its behavior graph; re-derived from the next frames' displacement"),
        ("ArchetypeIdleSeen", "the archetype overrides the last idle pass saw; a pass after a load runs once more"),
        ("StoryLocationMemo", "the cell kind, LCTN and CLOC key last derived and the contexts they came from; re-derived on the first frame after a load"),
        ("ArchetypeIdleClips", "the idle clip of each MT subgraph entry; rebuilt from the archives at every world setup"),
        ("TrapContacts", "which trap/actor pairs touched last tick; re-derived from the physics world every tick"),
        ("PendingDetectionEvents", "CreateDetectionEvent calls the detection tick drains each frame (capped); a load discards it in discard_outgoing_session_requests"),
        ("PendingProjectileLaunches", "Weapon.Fire requests awaiting the host; drained the frame they are made"),
        ("ActiveProjectiles", "projectiles in flight; transient — a saved game restarts with none in the air, as the game resets traps on load, and a load discards the outgoing session's (#7229)"),
        ("FormFacts", "LMC-SCR-004 — Skyrim base forms' signatures and the names, weights, keywords and models SKSE's Form reads answer from; rebuilt from the records by install_form_facts every boot"),
        ("KeywordTable", "base objects' keywords (an actor's with its race's); rebuilt from the records by install_keyword_table every boot"),
        ("PendingBarterMenu", "a script's ShowBarterMenu request, consumed by the app the frame it is raised"),
        ("BarterRules", "the load order's vendor factions, merchant containers, buy/sell lists and barter GMSTs; rebuilt by install_barter_rules every boot"),
        ("ActiveBarter", "the open barter session; player save ingresses are blocked while the page is open. A remote / overlay-console save can still run then and captures the stand-in merchant container, which loads back as an unresolved row that park_unresolved_snapshot_rows parks (#5054)"),
        ("ButtonPresses", "an ObScript quest's answered message-box button until its GetButtonPressed reads it; UI state, gone with the box"),
        ("PendingScriptMessages", "script Message.Show / Debug.Notification output, routed to notifications and the message-box queue the frame it is raised"),
        ("QuestScriptInstances", "every quest's VMAD, for quest-script bodies inlined into INFO and scene fragments; rebuilt from the QUST records by install_quest_script_instances every boot"),
        ("PersistentCellWindow", "the grid window the worldspace persistent root partitioned its CELL by (#6076); rebuilt by begin_worldspace_persistent_cell on every worldspace entry, including the save-load reload"),
        ("AuthoredDisabledReferences", "the load order's initially-disabled references (the cell loader's own rule); rebuilt from the REFRs by install_authored_disabled_references every boot"),
        ("PendingScriptKills", "script Kill requests queued after the quest guards drop, drained by scripted_kill_system the same or the next frame"),
        ("EncumbranceRules", "the CarryWeight / InventoryWeight AVIFs and the over-encumbered movement effect; rebuilt from the load order by install_encumbrance_rules every boot"),
        ("LimbEffects", "the crippled-limb settings (leg speed, arm spread and melee) and the four limb-condition AVIF ids; rebuilt from the load order beside VatsModel on every boot"),
        ("PlayerEncumbrance", "the player's carried weight against Carry Weight; re-derived from the inventory by encumbrance_system every frame"),
        ("BleedoutRules", "fEssentialDeathTime / fEssentialHealthPercentReGain; rebuilt from the load order (else the engine defaults) by install_bleedout_rules every boot"),
        ("ActorProtection", "an actor's base Essential / Protected ACBS flags; stamped from the load order at every spawn"),
        ("DamageThresholdRules", "New Vegas DT rules (the DT actor value, fMinDamMultiplier, armor DT); rebuilt from the load order by install_damage_threshold_rules every boot"),
        ("CreatedReferenceEntities", "the live entity of each spawned created reference; re-derived by step_created_references spawning into loaded cells"),
        ("PendingNonArmorEquips", "weapon equips scripts asked for (EquipItem of a non-armor); drained by drain_script_weapon_equips the frame they are raised; a load discards them (SAVE-3)"),
        ("PendingRelocations", "actor moves raised this frame (a Travel hop, a scripted move); drained by step_actor_relocations into the saved ActorRelocations ledger; a load discards the outgoing session's (#6927)"),
        ("RelocatedSpawning", "the relocated actors the reference loader is spawning right now (#6852); present only for that call"),
        ("SaveReloadTeardown", "a zero-sized marker present only while a save load's cell reload runs inside without_parked_state, holding off depart_unwatched (XCT-OFF-001); nothing to persist"),
        ("CrossSpaceHop", "a traveler's chosen load door toward another space (XCT-ROUTE-001); chosen again after a load: travel_system routes a traveler met with a saved TravelState and no hop once per session and rejoins its door (#7686)"),
        ("MoviePlaying", "whether the movie player has a movie on screen (BIK-PRES-006); written by the app every frame, a load starts no movie"),
        ("PendingActorMoves", "scripted MoveTo / MoveToPackageLocation moves whose ends have no body (XCT-LOC-004/006); drained by step_actor_relocations the frame they are raised; a load discards the outgoing session's (#6927)"),
        ("FollowUpTopics", "the INFO → topic lookup a line's follow-ups resolve through (#7115); derived from the records, rebuilt per load order"),
        ("TravelIndex", "the load-door routing graph and the interior-persistent actor list (#6852); derived from the records, rebuilt per load order"),
        ("TravelReports", "why each actor last failed to route (XCT-RPT-001); routes are chosen again from the packages after a load, and a load discards the outgoing session's reasons (#6927)"),
        ("DoorFade", "an actor's fade at a load door (XCT-ROUTE-008); presentation, a load restores actors opaque"),
        ("RealizingPlacementRoots", "the withheld roots the reference loader fills while step_enabled_placements runs it (#5065); present only for that call"),
        ("ActiveLoadOrder", "the load order of the last cell-load entry point; republished by install_form_resolver on every load"),
        ("ExplicitStartPin", "session flag set from the --cell/--grid launch arguments, released by the first key or mouse press; never gameplay state"),
        ("LeveledItemLists", "the load order's leveled item lists for AddItem of a list; rebuilt from the records by install_actor_value_names every boot"),
        ("ChargenSession", "the character-creation screens asked for and the one open: a menu, presentation state (GUI-EVT-005); a load opens none"),
        ("PlayerBodyRebuildRequest", "a one-frame request to assemble the player's body again after a sex or race change; a cold load assembles it from the saved CharacterIdentity and a live load raises it when the restored identity differs (INC4-2)"),
        ("NewGameStart", "session flag set once from the launch arguments (no named location, or --new-game, and no --load); gates the opening quests an original executable starts on a new game; never gameplay state"),
        ("PlayerMoveRequest", "a fragment's player MoveTo destination, drained by step_player_move_request the frame it is written, after the load drain; a load discards it (#6239)"),
        ("LocationTable", "the load order's LCTN hierarchy, keywords and cell / editor-location maps; rebuilt by install_location_table every boot"),
        ("PlayerLocation", "the location of the cell the player occupies; republished from the loaded cell every frame by story_change_location_system"),
        ("QuestScriptVariableDefaults", "the numeric property values each quest VMAD authors; rebuilt from the load order by install_quest_script_variables every boot. The saved half is QuestScriptVariables (the scripted writes), kept separate so a save load cannot wipe these"),
        ("PerkEntryTable", "immutable fold of every PERK's value-math entry-point entries; rebuilt from the load order by install_perk_entry_points every boot, same posture as SmTree (the saved half is the actor's ranked Perks component)"),
        ("SmTree", "immutable fold of the parsed SMBN/SMEN/SMQN node map; rebuilt from the load order by install_story_manager every boot, same posture as NavmeshTile"),
        ("StoryLocationCursor", "session-local CLOC change-detection cursor; reset by execute_pending_save_loads on every in-process load (#5435), so every load — like a fresh boot — raises one CLOC with L1 = None"),
        ("StoryClock", "total game hours derived every frame from the saved GameTimeRes (#5366 Phase 3)"),
        ("ConversationHold", "an NPC-to-NPC random conversation in progress (partner, phase); a load drops the conversation and the ambient package system re-selects both actors packages (M43)"),
        ("CraftingBook", "Skyrim COBJ recipes and the bench keywords of every FURN base; rebuilt from the load order by install_crafting every boot (M43)"),
        ("ActiveCrafting", "the bench whose crafting page is open; a menu session. The load drain ends it (#6574) — it names the outgoing world's bench entity (M43)"),
        ("CraftingRequest", "a bench the player just activated, waiting for the app to open its page; taken in render_one_frame after the save/load drain of the same tick, so a load discards it (#6574) (M43)"),
        ("CraftingSession", "the crafting transaction's ticket generation, its one pending preview, the page snapshot cache and the build and evaluation counters; a menu session whose tickets expire whenever end_crafting runs (the load drain calls it, #6574), so no preview or request survives a restore (CRFT-SAVE-003); the counters restart with the process (M43)"),
        ("ScriptCrafting", "the workbench-script commit arms the crafting transaction owns and its function pointer; rebuilt from the load order by install_crafting with the catalog (#7657)"),
        ("PendingDroppedItems", "dropped items whose REMP story event waits for the created reference to spawn (seconds); the created reference itself is saved, and a load discards the queue (#6574) so an id from the abandoned timeline cannot raise REMP for a reference the restored allocator hands out again (M43)"),
        ("RandomConversationState", "ambient NPC-to-NPC conversation attempt timers (30-60 s) and pair cooldowns; a load re-arms them like a fresh boot, and which ADIA a post-load pick raises is not state anything reads back (M43)"),
        ("DeadBodyState", "the DEAD discovery scan's pass clock and the bodies already found, keyed by placed reference so a stream respawn keeps them (#7709); a load re-arms the scan, so a body found before the save can be found once more (the node's reset window bounds how often that starts a quest) (M43)"),
        ("JailEscapeWatch", "whether the player has been seen inside the jail cell of the sentence being served, so the frames before the move to the cell lands are not an escape; a load re-observes the cell (M43)"),
        ("TerminalBases", "the base forms of the load order's TERM records, to tell a hackable terminal from a lock; rebuilt from the records every boot (M43)"),
        ("LockpickItem", "the base form of the player's picks (BobbyPin / Lockpick); rebuilt from the load order by install_lockpick_item every boot (M43)"),
        ("AimWeapons", "weapon bases that use ammo, the data difference the aim state reads; rebuilt from the load order by install_aim_weapons every boot (M43)"),
        ("IronSightsState", "whether the player is holding the aim button with a gun; held input re-read every frame (M43)"),
        ("ComplexSceneObject", "the base form of the DOBJ CMPX Complex Scene Object; rebuilt from the load order every boot (M43)"),
        ("MineBook", "every proximity-mine projectile of the load order (trigger distance, fuse, blast), by PROJ FormID; rebuilt from the records every boot (M43)"),
        ("PendingMineHits", "mine blast hits waiting a frame for their target's HitEvent slot (#6540); a load discards the queue (M43)"),
        ("MineClock", "the mine trigger scan's cadence timer; a load restarts it (M43) (the load drain resets it, #7230)"),
        ("ArmedMine", "a placed mine that has been tripped and is burning its fuse; a load restores the mine as placed (M43)"),
        ("SpentMine", "a mine that has gone off this session; the persistent half is the enable ledger entry it writes (M43)"),
        ("AttractionBook", "the attraction keywords with their rules and the object / NPC bases that carry them; rebuilt from the records every boot (M43)"),
        ("AttractionState", "per-pair attraction reaction timers and the scan clock; ambient scheduling a load re-arms (M43)"),
        ("TemperingItem", "whether the item being improved is enchanted, set for the length of one condition evaluation and cleared; never outlives a call (M43)"),
        ("ModdedItem", "the keywords of the item a modification is being judged for, set for the length of one condition evaluation and cleared; never outlives a call (crafting-support PRD CRFT-GATE-005)"),
        ("WeaponSubject", "the scratch entity an attacker's weapon base form is lent to for one perk composition; it holds nothing between compositions, same posture as TemperingSubject"),
        ("WeaponSkillTable", "each weapon base's skill, re-derived from the load order by install_perk_entry_points every boot, same posture as PerkEntryTable"),
        ("TemperingSubject", "the scratch entity an item's base form is lent to so item-tab perk conditions have a subject; created at boot (M43)"),
        ("ArmorBook", "every armor record's base rating and type (Skyrim only), for the armor damage reduction; rebuilt from the records every boot (M43)"),
        ("ArmorModel", "the profile's armor-rating tuning (Skyrim) with the load order's fArmor* / fMaxArmorRating GMST overlay, installed by install_armor_book on every load — derived configuration (#6567)"),
        ("StoryManagerRng", "selection RNG for random node policies (#5366 Phase 3); which radiant a post-load pick chooses is not state anything reads back"),
        // ── Dialogue trees (#5367) ──────────────────────────────────
        ("DialogueRandomState", "selection RNG; which greeting an old save rolled is not state anything reads back"),
        ("Greeted", "#7693 — marks a Dialogue package's finished greeting across a stream respawn (ActorStreamSnapshot.greeted); not saved, so a load re-greets once, as a package-owned ForceGreetDirective does (the directive column saves only the ones no package owns, #7695)"),
        ("AudioWorld", "owns live kira manager/handles and is reconstructed as process audio infrastructure"),
        ("AudioListener", "derived marker attached to the active camera during scene setup"),
        ("AudioEmitter", "decoded asset/handle payload rebuilt from authored sound data when its source spawns"),
        ("OneShotSound", "one-frame dispatch marker removed immediately after audio playback begins"),
        ("SoundCache", "decoded audio asset cache repopulated on demand"),
        (
            "SoundFailures",
            "static audio decode diagnostics for the current engine session",
        ),
        ("VoiceSoundCache", "byte-budgeted voice decode LRU (#5382) — decodes repopulate on demand and eviction resets recency, neither of which a save should freeze"),
        ("DataStore", "defined, never inserted: the Redux-native manifest/DataStore loader has no production caller (#5609)"),
        // ── crates/core/src/ecs/components/ ─────────────────────────
        ("ActiveCamera", "set once at scene/cell setup (scene.rs), no gameplay mutator reassigns it"),
        ("AnimatedAlpha", "per-frame output re-derived every tick from saved AnimationPlayer/AnimationStack"),
        ("AnimatedAmbientColor", "per-frame output re-derived every tick from saved AnimationPlayer/AnimationStack"),
        ("AnimatedDiffuseColor", "per-frame output re-derived every tick from saved AnimationPlayer/AnimationStack"),
        ("AnimatedEmissiveColor", "per-frame output re-derived every tick from saved AnimationPlayer/AnimationStack"),
        ("AnimatedMorphWeights", "per-frame output re-derived every tick from saved AnimationPlayer/AnimationStack"),
        ("AnimatedShaderColor", "per-frame output re-derived every tick from saved AnimationPlayer/AnimationStack"),
        ("AnimatedShaderFloat", "per-frame output re-derived every tick from saved AnimationPlayer/AnimationStack"),
        ("AnimatedSpecularColor", "per-frame output re-derived every tick from saved AnimationPlayer/AnimationStack"),
        ("AnimatedTextureFlip", "per-frame output re-derived every tick from saved AnimationPlayer/AnimationStack; handles are bindless texture indices re-resolved by attach_animation_sinks on load, same as the spawn path"),
        ("AnimatedUvTransform", "per-frame output re-derived every tick from saved AnimationPlayer/AnimationStack"),
        ("AnimatedVisibility", "per-frame output re-derived every tick from saved AnimationPlayer/AnimationStack"),
        ("AttachPoints", "write-once NIF-import data, no runtime mutator (no query_mut/get_mut site exists)"),
        ("Billboard", "write-once at NIF/spawn time, no runtime mutator"),
        ("SpeedTreeWind", "neutral (1.0, 0.0) canopy response rebuilt with the SpeedTree import and consumed by the shared weather-wind system; TREE.CNAM is parsed but deliberately not read into it until a citable field layout lands (#3190)"),
        ("BSBound", "NIF-import-derived AABB, debug-inspection only, never mutated"),
        ("BSXFlags", "write-once from NIF root extra data, no runtime mutator"),
        ("Camera", "only field ever runtime-mutated (aspect) is re-derived from the live window size on resize"),
        ("CellFormId", "set once per cell load straight from the ESM CELL record's FormID, no runtime mutator"),
        ("CellRoot", "stamped once per entity at cell load, idempotent across reloads of the same cell"),
        ("ChildAttachConnections", "write-once NIF-import data, no runtime mutator, same file/pattern as AttachPoints"),
        ("CollisionShape", "NIF/Havok-derived static geometry, only read by physics sync to register Rapier colliders"),
        ("CombustionState", "one-shot cosmetic VFX clock keyed on ABSOLUTE engine time (start_time_seconds); the volume it times out-lives its authored lifetime by under a few seconds, and a restored start stamp would read as already-expired or replay a fireball against an unrelated clock — same posture as ParticleEmitter"),
        ("EscortBehavior","active-package-derived config rebuilt at spawn and replaced by ambient_ai_package_system; mutable companion EscortState is registered"),
        ("CreatureAttack", "already covered by the NPC-spawn-stamped guard's own REDERIVED_NOT_SAVED list above (#3762) — write-once at NPC spawn from the CREA record's DATA.Damage, no runtime mutator"),
        ("FactionRanks", "already covered by the NPC-spawn-stamped guard's own REDERIVED_NOT_SAVED list above (#1835)"),
        ("FogVolume", "converted once at cell/scene load from static XCLL/WTHR/NiFogProperty data, only read by the froxel injector"),
        ("FollowBehavior", "active-package-derived config rebuilt at spawn and replaced by ambient_ai_package_system; mutable companion FollowState is registered"),
        ("Furniture", "write-once at NIF import (BSFurnitureMarker), only ever read, never query_mut'd"),
        ("AuthoredSleepFurniture", "rebuilt from the base FURN keywords when a reference is placed"),
        ("GlobalTransform", "recomputed every frame from saved Transform + Parent by transform_propagation_system; its own doc says \"never written by user code\""),
        ("GroundCoverPalette", "EXAL-derived (#2369): re-resolved from the worldspace identity + its GRAS records at every worldspace entry by install_ground_cover; saving it would pin a stale palette across a plugin change"),
        ("GuardBehavior", "active-package-derived config rebuilt at spawn and replaced by ambient_ai_package_system; mutable companion GuardState is registered"),
        ("UseWeaponPackageBehavior", "active-package-derived config rebuilt at spawn and replaced by ambient_ai_package_system; the volleys it starts are NOT_SAVED_BY_DESIGN like UseWeaponRun"),
        ("UseWeaponPackageStarted", "one-shot guard of the active UseWeapon package; re-armed with the behavior at spawn, so a load re-requests the volleys"),
        ("FindPackageBehavior", "active-package-derived config rebuilt at spawn and replaced by ambient_ai_package_system; taken items persist through the picked-up tombstones"),
        ("FindProgress", "a Find run's target and count; a stream respawn keeps its count and completion (ActorStreamSnapshot.find_progress, #7708), but a load restarts the hunt, and what was already taken stays taken through the tombstones"),
        ("AmbushBehavior", "active-package-derived gate rebuilt at spawn and replaced by ambient_ai_package_system; stateless, read by the hostility pass"),
        ("FleePackageBehavior", "active-package-derived config rebuilt at spawn and replaced by ambient_ai_package_system; stateless, so there is no companion to register"),
        ("LocalBound", "write-once at NIF import/mesh spawn, read-only thereafter to derive WorldBound"),
        // Material: FIXED — registered (#2378 / SAVE-D1-13), no longer
        // allowlisted here.
        ("MaterialTextureDebugInfo", "cold-path material provenance used only by mat.dump; deterministically rebuilt from NIF/TXST translation at mesh spawn"),
        ("PendingLegacyMask", "transient marker (RLT-IBL-012, rev 71) on a spawned material whose derived specular-mask pair the worker has not delivered; the entities that carry it are rebuilt by the load's own spawns, which attach a fresh one where a pair is still wanted"),
        ("MeshHandle", "GPU MeshRegistry index, explicitly named in this file's own exclusion doc, rebuilt from the mesh path every reload"),
        ("ParticleEmitter", "per-particle simulation state (positions/velocities/ages) is purely cosmetic VFX with no gameplay/script hooks; re-seeds from static rate/shape config within under a second of reload"),
        ("PatrolBehavior", "active-package-derived config rebuilt at spawn and replaced by ambient_ai_package_system; mutable companion PatrolState is registered"),
        ("PhysicsSourceForm", "write-once at bhk-shape spawn; its own doc says \"read only by diagnostics\", never mutated"),
        ("SynthesizedCollider", "write-once marker at fallback-collider spawn, read only by the collision census (MRS-TEL-004); the collider it marks is rebuilt from render geometry whenever the placement spawns"),
        ("PrecombinedMesh", "write-once at precombine spawn (EX-15 / #2369), idempotent across reloads of the same cell — same category as CellRoot/RenderLayer, split out purely so world.owners can track precombine geometry as its own reclaim class"),
        ("RenderDebugControl", "operator-only renderer diagnostics and one-frame probe handoff state; deliberately resets to the default view on process start/load"),
        ("RenderLayer", "every insert site is one-shot at cell-load/NPC-spawn via pure classifier functions, no runtime mutator"),
        ("RigidBodyData", "rebuilt from the NIF collision tree whenever a placement spawns; a script's SetMotionType, the one runtime mutation that must persist, is carried by the ReferenceMotionTypeState ledger and applied at spawn (#6237) — a saved column could never overlay it (its carriers are PhysicsSourceForm collision entities, never FormIdComponent)"),
        ("SandboxBehavior", "active-package-derived config rebuilt at spawn and replaced by ambient_ai_package_system; only read by sandbox_seat_system"),
        ("CreatureActor", "spawn-derived actor-kind marker from the CREA record or NPC_ race keywords, stamped again on each spawn"),
        ("PackageAnchorOverride", "derived from the active package's location and rebuilt at spawn or package reselection"),
        ("EatBehavior", "active-package-derived config rebuilt at spawn and replaced by ambient_ai_package_system; the seated pose it ends in is NOT carried by a live load (Seated is registered for restore_world only, not the live overlay): the actor respawns standing and re-derives it by re-walking and re-seating through eat_sleep_system"),
        ("SleepBehavior", "active-package-derived config rebuilt at spawn and replaced by ambient_ai_package_system; the seated pose it ends in is NOT carried by a live load (Seated is registered for restore_world only, not the live overlay): the actor respawns standing and re-derives it by re-walking and re-seating through eat_sleep_system"),
        ("EatSleepState", "one-shot walk destination re-resolved on the next tick after any load from the same PLDT anchor (#5391: a reference or the EditorPlacement resolve to the same point; near-current-location is where the restored actor stands); the arrival it guards is Seated, which is registered for restore_world only (not the live-load overlay), so after a live load the actor re-walks from this destination and re-seats"),
        ("EditorPlacement", "the actor's authored ACHR/ACRE position (#5391), re-stamped from the ESM at every NPC spawn and never moved"),
        ("SceneFlags", "write-once at NIF import/cell spawn; its one mutator method (set_culled) is unused in production"),
        ("SkinnedMesh", "GPU skeleton-binding handle, same exclusion class as MeshHandle, rebuilt from skeleton resolution every import"),
        ("SubmersionState", "fully recomputed every frame from saved Transform + WaterPlane/WaterVolume by submersion_system"),
        ("TextureHandle", "GPU TextureRegistry index, explicitly named in this file's own exclusion doc, re-resolved by path every load"),
        ("TravelBehavior", "active-package-derived config rebuilt at spawn and replaced by ambient_ai_package_system; mutable companion TravelState is registered"),
        ("WanderBehavior", "active-package-derived config rebuilt at spawn and replaced by ambient_ai_package_system; mutable companion WanderState is registered"),
        ("WaterContact", "per-tick physics-derived output recomputed from body pose + WaterVolume; persistent breath/drowning carry lives in the saved CharacterController"),
        ("WaterCurrentVolume", "static REFR.XWCU + XPRM-derived current volume rebuilt during cell reference load, never runtime-mutated"),
        ("WaterFlow", "static per-cell flow vector set once from WATR wind_direction or authored NAM0 velocity at cell load, no runtime mutator"),
        ("WaterPlane", "static per-cell water geometry+material set once from XCWT/WATR at cell load, no runtime mutator"),
        ("WaterVolume", "static per-cell AABB set once from XCLW/cell floor data at cell load, no runtime mutator"),
        ("WaterSurfaceMesh", "static world-space triangles of a placed mesh-water surface, rebuilt from the NIF at spawn alongside its WaterVolume, no runtime mutator"),
        ("WaterBedField", "static grid of water depth and shoreward direction sampled from the cell's LAND heightfield at plane spawn (the same samples baked into the mesh vertex colours), no runtime mutator"),
        ("WaterLodInfo", "diagnostic-only worldspace LOD provenance rebuilt with the render-only LOD entity and removed on unload"),
        ("WaterNoiseMapHandles", "GPU bindless noise-texture handles rebuilt from WATR NAM2/NAM3/NAM4 paths at cell load; released on unload and never save-relevant"),
        ("WindField", "EXAL-derived (#2369): re-translated from the live WeatherDataRes wind byte at every worldspace entry; the saved WTHR state it derives from is what carries forward"),
        ("GroundCoverDimmer", "EXAL-derived (#4057): re-translated from the live WeatherDataRes `grass_dimmer` at every worldspace entry and rewritten by `weather_system` each frame, exactly as WindField above; the saved WTHR state it derives from is what carries forward"),
        ("WorldBound", "per-frame bound recomputed from saved LocalBound + GlobalTransform, same exclusion class as GlobalTransform"),
        // ── crates/scripting/src/ ────────────────────────────────────
        ("ActivateEvent", "one-shot event marker drained every frame by event_cleanup_system"),
        ("DefaultActivation", "one-frame door verdict riding an ActivateEvent (door runtime), drained with it by event_cleanup_system"),
        ("NativeActivation", "one-shot flag riding an ActivateEvent (Activate(…, true)), drained with it by event_cleanup_system"),
        // ActorCinematicState: FIXED — registered (#2380 / SAVE-D1-15),
        // no longer allowlisted here.
        ("ActorStats", "forward-latent — no live production insert site exists outside tests"),
        ("AnimationTextKeyEvents", "one-shot event marker drained every frame by event_cleanup_system"),
        ("CameraShakeCommand", "one-shot command marker drained every frame by event_cleanup_system"),
        // CinematicPresentationState: FIXED — registered (#2380 /
        // SAVE-D1-15), no longer allowlisted here.
        ("CompatibilityRegistry", "session diagnostic aggregate rebuilt from compatibility reports while PEX content is scanned; no gameplay authority or mutable script state"),
        ("ControllerRumbleCommand", "one-shot command marker drained every frame by event_cleanup_system"),
        ("DialogueLineCompletionBatch", "one-shot presentation-ingress batch, snapshotted+drained every tick"),
        ("DialoguePlayback", "documented #1696-style rationale on the type itself (#2294)"),
        ("DialoguePresentationEventBatch", "one-shot presentation batch, drained at the start of every tick before being repopulated the same tick"),
        ("ItemEventBatch", "one-shot item-transfer event batch: read mid-frame by loot_appearance::queue_gear_releases (#5028), then drained by event_cleanup_system at end of frame"),
        ("DialogueRegistry", "populated once from parsed DIAL/INFO ESM records, only ever read afterward"),
        ("DialogueQuestPriorities", "authored QUST priorities installed once per load (#5271), only ever read afterward — same posture as DialogueRegistry"),
        ("DialogueQuestConditions", "authored QUST dialogue gates installed once per load (#5734), only ever read afterward — same posture as DialogueQuestPriorities"),
        ("Dlc2Ttr4aPlayerScript", "forward-latent — no live production spawn site exists outside tests/examples"),
        ("EquipItemCatalog", "populated once at cell/plugin load, only ever read afterward"),
        ("EvaluatePackageRequest", "one-shot ingress marker, drained every tick by scene_package_system"),
        ("ReleasePackageHold", "#7243 — one-shot companion of an explicit EvaluatePackageRequest, taken by ambient_ai_package_system on its next pass"),
        ("AmbientPackageRequestsSeen", "#7291 — the EvaluatePackage requests the ambient pass read this frame; rewritten by every ambient pass before scene_package_system reads it"),
        ("ExtensionScriptFunctionInvoker", "process-local authenticated host callback republished after extension activation; Arc function pointers are neither portable nor save state"),
        // FragmentExecutionQueue: FIXED — registered (#2381 /
        // SAVE-D1-16), no longer allowlisted here.
        ("HitEvent", "one-shot event marker drained every frame by event_cleanup_system"),
        ("HitShots", "#6440 — shot count riding beside a HitEvent, drained with it every frame by event_cleanup_system"),
        ("HitParts", "VATS-LIMB-002 - per-shot body-part strikes riding beside a HitEvent, drained with it every frame by event_cleanup_system"),
        ("SplashEvent", "one-shot water-surface event marker drained every frame by event_cleanup_system"),
        ("RippleEvent", "one-frame water-surface event marker drained every frame by event_cleanup_system"),
        // HorseTetherState: FIXED — registered (#2380 / SAVE-D1-15), no
        // longer allowlisted here.
        ("KeystoneInventory", "forward-latent — its only mutator only fires for MG07LabyrinthianDoor entities, which have no live production spawn site"),
        ("MG07LabyrinthianDoor", "forward-latent — no live production spawn site exists outside tests, despite its systems being scheduler-wired"),
        ("CellSkinStatus", "#7741 — what a placed model's skin got (bound or rigid, by reason), stamped by the cell loader at every spawn for skin.coverage; re-derived"),
        ("BehaviorGraphRef", "M47.2 — the behavior-graph project a placed NIF names, stamped by the cell loader at every spawn; authored data, re-derived"),
        ("ObjectAnimationGraph", "M47.2 — a placed prop's running behavior-graph state machine, re-attached in its start state at every spawn; the props' own OnLoad scripts replay PlayAnimation from their saved script state (the game's design: its graphs reset on load too)"),
        ("ObjectGraphCache", "M47.2 — decoded behavior graphs and their registered clips, rebuilt from the archives; process-lifetime cache"),
        ("HavokImpulseRequest", "one-shot request, applied and drained same-tick by scripted_havok_impulse_system"),
        ("HavokImpulseRules", "M47.2 — fGameplayImpulse* settings for ApplyHavokImpulse; rebuilt from the load order every boot"),
        ("MotionTypeChangeRequest", "one-shot request, applied and drained same-tick by its own consumer system"),
        ("OnCellLoadEvent", "one-shot event marker drained every frame by event_cleanup_system"),
        ("OnDeathEvent", "M47.2 — one-shot death marker (Papyrus OnDeath), drained by its owning consumer reference_script_event_system (Pattern B)"),
        ("OnInitEvent", "one-shot script-attachment marker drained every frame by event_cleanup_system"),
        ("EquipmentEventBatch", "one-shot equipment transition batch drained every frame by event_cleanup_system"),
        ("OnTriggerEnterEvent", "one-shot event marker drained every frame by event_cleanup_system"),
        ("OnTriggerLeaveEvent", "one-shot event marker drained every frame by event_cleanup_system"),
        ("OnUpdateEvent", "one-shot event marker drained every frame by event_cleanup_system"),
        ("PapyrusProviderProgram", "write-once source/PEX translation attached from static script content on load; only suspended mutable tails live in the saved PapyrusProviderContinuationQueue"),
        ("PapyrusModEventRuntime", "transient per-instance extender-compatible registrations and same-frame delivery queue; scripts refresh registrations from OnInit/OnLoad after world replacement, and raw EntityIds must not cross saves"),
        ("PapyrusProviderRuntime", "process-local live provider catalog plus authenticated host callback rebuilt after extension activation; callback pointers are not save state"),
        ("PendingFragmentActivations", "one-frame handoff queue (#2654) drained every frame by fragment_activation_flush_system; deliberately transient for the same reason ActivateEvent above is — it holds raw EntityIds, which a live in-session reload churns (the SAVE-D6-01 / #1696 / #2380 hazard class), and persisting a queue whose only output marker is itself unsaved would be incoherent. Worst case is one queued scripted activation lost if a save lands in the single frame between fragment dispatch and the next frame's flush"),
        ("PackageRegistry", "populated once from parsed PACK records, only ever read afterward"),
        ("PackageTargetRegistry", "populated once from placed-REFR positions, only ever read afterward"),
        ("QuestAdvanceOnActivate", "write-once static config from decompiled-script data; only read to decide whether to write the already-saved QuestStageState"),
        ("QuestTriggerApproachRegistry", "process-lifetime actor-trigger metadata rebuilt from parsed REFR VMAD and PEX data on every content load"),
        ("QuestAliasInjectedOverlays", "derived QUST alias injection metadata, rebuilt whenever SceneActorBindings is marked dirty"),
        ("QuestAliasRuntimeOverlays", "derived full QUST alias metadata, rebuilt whenever SceneActorBindings is marked dirty"),
        ("QuestDefinitionRegistry", "populated once from parsed QUST records, only ever read afterward"),
        ("QuestStageAdvancedBatch", "one-shot batch drained every frame by event_cleanup_system"),
        ("QuestStageFragments", "populated once at cell load from decoded VMAD/PEX, only ever read afterward"),
        ("PapyrusReferenceScripts", "M47.2 — the reference scripts the Papyrus VM runs on an entity, re-derived from the REFR/base VMAD at every cell attach; the scripts' variables and states live in the saved QuestScriptVariables / QuestScriptObjects under the reference's FormID"),
        ("FragmentTable", "M47.2 — the PF_ package and TERM_ terminal fragments the Papyrus VM runs (PackageFragments, TerminalFragments), populated once from the PACK / TERM VMADs and scripts, only read afterward"),
        ("ActivePackages", "M47.2 — each actor's current package, kept from the AI's transition reports (rebuilt at spawn after a load)"),
        ("PendingTerminalSelections", "M47.2 — terminal menu picks the host reports, drained the same frame by terminal_fragment_system"),
        ("PerkBodyState", "PERK-BODY — what perk_body_system last saw of a perk holder; a reload re-derives it from the saved Perks (a live load removes the surviving player's, SAVE-2, so the saved perks baseline rather than re-run their Quest entries), and the saved SpellList and ActorValues already carry the ability spell and its value changes"),
        ("PendingPerkEntries", "M47.2 — perk entry runs the host reports, drained the same frame by perk_fragment_system"),
        ("PendingPackageEnds", "M47.2 — package completions the AI reports (Travel arrival), drained the same frame by package_fragment_system"),
        ("PendingPackageTransitions", "M47.2 — package transitions the AI reports, drained the same frame by package_fragment_system"),
        ("CollectionAliasKinds", "M47.2 — which collection aliases the quests leave to scripts, derived from the installed QUST alias definitions at every load order install"),
        ("PendingSkillAdvances", "M47.2 — Game.AdvanceSkill calls queued after the quest guards drop, drained by scripted_skill_system the same frame, or the next for a grant a later Late runner raised; a load discards it (#6239)"),
        ("SkillScaling", "M47.2 — each skill AVIF's AVSK tuple, derived from the load order at install"),
        ("UpdateHandlerChecks", "M47.2 — per-script cache of whether the Papyrus VM runs an OnUpdate / OnUpdateGameTime handler, re-checked against the installed scripts on demand; never gameplay state"),
        ("VmFrameBudget", "M47.2 (#5763) — the Papyrus interpreter's per-frame statement allowance, renewed by event_cleanup_system at the end of every frame; a save is taken between frames, so nothing of it is live state"),
        ("ReferenceScriptIndex", "M47.2 (#5763) — FormID → entity for the references carrying PapyrusReferenceScripts, rebuilt from those components on the first lookup after an attach; derived, never gameplay state"),
        ("PendingTrapHits", "M47.2 — ProcessTrapHit requests a script run recorded, landed as HitEvent by pending_trap_hit_flush_system the same Update frame (a Late request waits one frame); transient, and a load discards the outgoing session's (#7229)"),
        ("PendingSoundPlays", "M47.2 — Sound.Play requests a script run recorded, played by scripted_sound_system the same frame or dropped; transient"),
        ("ExplicitOwner", "M47.2 — a placed reference's XOWN form, stamped by the cell loader at every spawn; authored data, re-derived"),
        ("ExplicitEncounterZone", "M47.2 — a placed reference's XEZN form, stamped by the cell loader at every spawn; authored data, re-derived"),
        ("EncounterLevelRules", "M47.2 — encounter zones' level bounds + the fLeveledActorMult* difficulty settings for CalculateEncounterLevel; rebuilt from the load order every boot"),
        ("ConditionForms", "M47.2 — Starfield CNDF condition lists for ConditionForm.IsTrue; rebuilt from the load order every boot"),
        ("BribeRules", "M47.2 — Skyrim's bribe-formula settings and actor values for GetBribeAmount; rebuilt from the load order every boot"),
        ("EvidenceChestDeposit", "the engine's deposit-into-a-placed-reference function both jail paths call, PayFine / GoToJail and Faction.SendPlayerToJail (loaded chest directly, an unloaded one parked); installed at boot (#6573, #7589)"),
        ("JailTable", "the load order's jails (linked interior / exterior PrisonMarker door pairs) for PayFine / GoToJail; rebuilt from the records every boot"),
        ("LevelNotices", "Oblivion level-up: how many pending levels the player was told of; session state, a load re-seeds it from the saved levels (the load drain resets it, #7230)"),
        ("SleepCompletions", "Oblivion level-up: completed sleeps queued for the level system, drained within the frame"),
        ("RestSession", "Oblivion bed and level-up menus: in-progress choices and sleep authorizations reset on live load"),
        ("StanceTimers", "Oblivion skill use: the one-second timers of running, swimming and sneaking; session state, a load restarts them (the load drain resets it, #7230)"),
        ("PendingSkillUse", "Oblivion skill uses the emitters queue, drained by combat::skill_use_system within the frame; empty at a save"),
        ("SkillUseClasses", "the load order's CLAS specialization and major skills, and the player's class (Oblivion); rebuilt from the records every boot"),
        ("GuardClasses", "the load order's CLAS forms flagged Guard (Oblivion), for IsGuard / IsTurnArrest; rebuilt from the records every boot"),
        ("OwnerKinds", "M47.2 — which forms are factions and which actor bases, for GetFactionOwner / GetActorOwner; rebuilt from the records every boot"),
        ("FormLists", "M47.2 — every FLST record's forms for FormList.GetSize / GetAt / HasForm / Find, rebuilt from the records every boot"),
        ("CurrentWeather", "M47.2 — the WTHR FormID the sky system runs, published by the host when it installs a sky, for Weather.GetCurrentWeather; re-derived"),
        ("WeatherClassifications", "M47.2 — each WTHR's Papyrus classification, rebuilt from the records every boot"),
        ("ActorWatch", "M47.2 — what reference scripts last saw of the actors' bleedout, combat targets and the player's location, to deliver OnEnterBleedout / OnCombatStateChanged / OnLocationChange on the change; transient"),
        ("PendingUnloadDeliveries", "M47.2 — OnCellDetach / OnUnload events raised at a cell unload, delivered by the next reference_script_event_system run; transient"),
        ("EditorLocation", "M47.2 — the pose a placed reference spawned at (MoveToMyEditorLocation), stamped by the cell loader at every spawn; authored data, re-derived, never gameplay state"),
        ("QuestAliasScripts", "M47.2 — the scripts quests attach to aliases (authored) and the ones the VM runs (checked when the quest first runs); rebuilt from the QUST records and the script archives every boot"),
        ("DecompiledPexCache", "#5999 — per-script cache of the extracted, parsed, preflighted and decompiled .pex, re-derived from the script archive on demand; never gameplay state"),
        ("VmAliasScriptChecks", "M47.2 — per-script cache of whether the Papyrus VM runs an alias script, re-checked from the script archive on demand; never gameplay state"),
        ("QuestOwnScripts", "the quests' own scripts the Papyrus VM runs (for OnInit), checked a few per frame from the QUST records and the script archives every boot; the once-per-save OnInit gate lives in the saved QuestScriptVariables"),
        ("ExternalEventRegistrations", "LMC-UI-002 slice 5 — F4SE's RegisterForExternalEvent registrations (FO4 MCM's OnMCMSettingChange and kin); F4SE keeps them per session and a load clears them, so scripts register again"),
        ("ExtenderInputKeys", "LMC-SCR-004 — the keys the script extenders' key and control events last saw held, for the frame's presses and releases; transient input state"),
        ("VmModEventInbox", "LMC-SCR-004 — mod events waiting for the Papyrus VM's registrations, drained every frame; transient, a load starts empty"),
        ("HeldKeys", "LMC-SCR-004 — the keys held this frame, for SKSE's Input.IsKeyPressed and kin; transient input state, published every frame"),
        ("HotkeyKeys", "LMC-UI-002 slice 4b — the keys the MCM Helper hotkeys last saw held, for the frame's presses and releases; transient input state"),
        ("McmHelperStore", "LMC-UI-002 slice 4 — MCM Helper's parsed configs, its settings read through the mod roots and the open page; the player's values persist in the profile's own INI files (LMC-SET-004), never the save"),
        ("McmInstallation", "The active profile and plugin slots for MCM, derived from the load order and settings path (#7476)"),
        ("McmHost", "LMC-UI-002 — the session's Mod Configuration Menu: the registered config menus and the open page; every config script registers again in OnGameReload after a load, and its settings are its own saved script variables"),
        ("ScriptSourceIndex", "LMC-SCR-010 / LMC-SCR-004 — the session's script sources (a mod root's loose scripts or a script archive) and their principals, over the script provider; re-derived every boot"),
        ("ExtenderProbes", "LMC-SCR-010 — the SKSE / F4SE version probes' answer per script source, computed from the scripts each source ships on its first probe; re-derived, never gameplay state"),
        ("JsonUtilStore", "LMC Q5 — PapyrusUtil JsonUtil's open files; the files are the state, written to the profile's moddata directory when the game saves and discarded on a load"),
        ("HeldTorchLight", "Hand Equipment Q3 — carried light and burn clock for this equip, rebuilt from the saved hands and authored LIGH data on a live load"),
        ("HandCatalog", "Hand Equipment — the load order's weapons (kind, slot) and shields, rebuilt from the WEAP / ARMO / EQUP records every boot; what a hand holds is the saved EquipmentSlots"),
        ("VmQuestScriptChecks", "per-script cache of whether the Papyrus VM runs a quest's own script, re-checked from the script archive on demand; never gameplay state"),
        ("VmReferenceScriptChecks", "M47.2 — per-script cache of whether the Papyrus VM runs a reference script, re-checked from the script archive on demand; never gameplay state"),
        ("RecurringUpdate", "forward-latent — its only writer is unreachable in production today (no live Dlc2Ttr4aPlayerScript spawn site); re-evaluate the moment a real RegisterForUpdate recognizer lands"),
        // RumbleOnActivate: FIXED — registered (#2382 / SAVE-D1-17), no
        // longer allowlisted here.
        // Spawn-derived at every reload from the RACE SPLO table (#4415);
        // AddRaceSpells/RemoveRaceSpells re-apply it against the live list.
        ("RaceSpells", "the actor's RACE SPLO set, level-resolved and re-stamped at every spawn/reload; the scripted AddRaceSpells/RemoveRaceSpells pair re-derives its effect from it (#4415)"),
        ("SceneActionCompletionBatch", "one-shot batch drained every tick by scene_playback_system"),
        ("SceneActorBindings", "fully computed/cached resource, rebuilt from scratch off static registries whenever marked dirty"),
        ("SceneAliasCandidate", "write-once at REFR-spawn time from static reference/base-record identity, re-derived identically every reload"),
        ("RunningQuestBoundCache", "per-frame memo of running_quest_bound_entities keyed on the SceneActorBindings and QuestStageState change generations (#5293); both halves are either saved or rebuilt after load, so the first uncached call after a load recomputes it correctly"),
        ("RemoteSceneActorStub", "derived marker attached only to synthetic offscreen scene actors; remote aliases and their stubs are reconstructed from static QUST/SCEN identity on reload"),
        ("SceneEventBatch", "one-shot batch drained every tick"),
        ("SceneFragmentInvocationBatch", "one-shot batch drained every tick"),
        ("ScenePackageCompletionBatch", "one-shot batch drained every tick by scene_package_system"),
        ("ScenePackageEventBatch", "one-shot batch drained every tick by scene_package_system"),
        ("ScenePackagePlayback", "documented #1696-style rationale on the type itself (#2294)"),
        ("ScenePlayer", "documented #1696-style rationale on the type itself (#2294)"),
        ("SceneQuestAliasRegistry", "populated once from parsed QUST alias definitions, only ever read afterward"),
        ("SceneRegistry", "populated once per plugin/cell install from static SCEN records, only ever read afterward"),
        ("SceneStartRequest", "one-shot request drained every tick"),
        ("SceneStopRequest", "one-shot request drained every tick"),
        ("LegacyObscriptContentCatalog", "immutable load-order snapshot republished from GlobalFormIdResolver before every legacy-script tick"),
        ("ObScriptObjectTable", "M47.3 — the load order's object scripts by SCPT FormID, with their block lists; rebuilt from the records at every content load"),
        ("NamedSequences", "M47.3 — a placed object's NiControllerSequence names → clip handles, captured from its NIF at spawn; rebuilt when the cell loads"),
        ("ObjectSequenceStore", "M47.3 — per-NIF converted sequence clips registered in the AnimationClipRegistry; a load-time cache"),
        ("AiSuspended", "M47.3 — marks an actor a knockdown or a ForceFlee holds out of the AI; the system that put it there removes it, and neither state is saved"),
        ("ChallengeDefs", "M47.3 — the load order's challenges (CHAL) by form id; rebuilt from the records at every content load"),
        ("ObTrapContacts", "M47.3 — who touched each trap at its last TrapUpdate; contact is re-derived every frame"),
        ("TextArguments", "M47.3 — the strings of the ObScript command being run, handed over for that one call"),
        ("MusicTracks", "M47.3 — the load order's music types (MUSC) by editor ID; rebuilt from the records at every content load"),
        ("PendingMusic", "M47.3 — tracks PlayMusic asked for, drained by the music system the frame they are raised"),
        ("PendingMusicTypes", "Papyrus MusicType requests awaiting the music system, cleared on load with the active stack"),
        ("CellMusicTypes", "Game Music MUS-SCR-004 — OBSE SetCellMusicType overrides last the process session, across in-session loads, as OBSE's own change does: xOBSE writes the cell's in-memory ExtraCellMusicType and marks no form change, so the save omits it; that an in-session load keeps it is inferred, not measured (#6930); GetCellMusicType's answer is republished every place change"),
        ("PendingStreamMusic", "Game Music MUS-SCR-003 — StreamMusic requests, drained by the music system the frame they are raised"),
        ("MusicController", "Game Music Q5 / MUS-SAV-002 — a save keeps no music: Location and Battle re-resolve after a load, a scripted track ends"),
        ("MusicCatalog", "Game Music — the load order's music translated per content load, plus last frame's place, marker and death edge; re-derived after a load"),
        ("PendingTextureSwaps", "M47.3 — SwapTexture requests, drained by the renderer-side stepper the frame they are raised"),
        ("UseWeaponRequest", "M47.3 — a one-frame UseWeapon request the weapon-use system consumes"),
        ("ReloadRequest", "M47.3 — EssentialDeathReload's request to load the last save, consumed the frame it is raised"),
        ("AshPiles", "M47.3 — the two ash-pile activators AttachAshPile places, found in the records at every content load"),
        ("UseWeaponRun", "M47.3 — a UseWeapon volley under way; it lasts seconds and a save keeps the actor standing"),
        ("ScriptAlphaApplied", "M47.3 — the SetActorAlpha values already written to meshes; rebuilt from the saved ledger on the first frame"),
        ("FleeState", "M47.3 — a ForceFlee under way; it lasts seconds and a save keeps the actor standing"),
        ("MenuRegistry", "M48 GUI-EVT-005 — the open menus, republished every frame by the app from the surfaces"),
        ("MenuRequests", "M48 GUI-OPS-005 — the console's pending ui.open / ui.close and its surface-less menus"),
        ("BookMenu", "The pending book read and the open book's UI textures are transient presentation"),
        ("ScaleformHostReports", "M48 GUI-OPS-002 — the open movies' host calls by behaviour class, mirrored each frame for ui.host"),
        ("TrapMotionSamples", "M47.3 — last positions of traps and the actors touching them, to measure relative speed"),
        ("KnockbackForceMax", "M47.3 — fKnockbackForceMax, read from the records at every content load"),
        ("KnockedDown", "M47.3 — an actor down after PushActorAway; the ragdoll it follows is not saved either"),
        ("PendingVideos", "BIK — the movies PlayBink asked for with their flags; drained by the app's movie player (video.rs) the frame they are raised"),
        ("VideoStatus", "BIK-RPT-001 — the movie player's telemetry (the movie playing, how the last request ended); session state, a load starts none"),
        ("VideoControl", "BIK-RPT-003 — the skip request Escape and video.skip raise; consumed by the movie player the frame it is raised"),
        ("ExitGameRequest", "M47.3 — ExitGame's request to end the game, consumed the frame it is raised"),
        ("CellZones", "M47.3 — each cell's encounter zone (XEZN) by cell form id; rebuilt from the records at every content load"),
        ("ChildRaces", "M47.3 — the races flagged Child; rebuilt from the records at every content load"),
        ("PlayableRaces", "#5778 — the races flagged Playable (GetIsPlayableRace); rebuilt from the records at every content load"),
        ("ScriptRequestLog", "M47.3 — the bounded log of menus and videos scripts asked for; presentation"),
        ("ChargenWatch", "M47.3 — whether SetInChargen was on at the last pass; derived from the saved ledger flag"),
        ("GameCalendar", "M47.3 — whole game days run, republished every frame from the saved game clock for GetDayOfWeek"),
        ("EngineQueries", "M47.3 — function pointers (line of sight, should-attack, camera mode, open menu) the binary installs at boot; not serializable and rebuilt every launch"),
        ("PendingSleep", "M47.3 — hours a script told the player to sleep, consumed by the clock within the frame"),
        ("PendingMenus", "M47.3 — menus scripts asked for, drained by the UI the frame they are raised"),
        ("PushActorRequest", "M47.3 — a one-frame PushActorAway request the knockdown system consumes"),
        ("FleeRequest", "M47.3 — a one-frame ForceFlee request the AI consumes"),
        ("ResetInventoryRequest", "M47.3 — a one-frame ResetInventory request the inventory system consumes"),
        ("WeaponAnimTypes", "M47.3 — each weapon base record's animation type (DNAM), rebuilt from the records at every content load"),
        ("RegionAreas", "M47.3 — each region's map-area polygons by worldspace, rebuilt from the records at every content load"),
        ("PlayingScriptedIdle", "M47.3 — marks an actor playing a scripted PlayIdle one-shot; session-local like the IdleResume it follows"),
        ("PlayerCellKind", "M47.3 — interior/exterior (+ worldspace) of the player's cell, republished every frame from the cell-loader contexts"),
        ("ExteriorCell", "M47.3 — worldspace form id stamped on an exterior cell root when the cell loads"),
        ("IdleResume", "M47.3 — the animation an actor returns to when a scripted one-shot PlayIdle ends; session-local like the idle request it follows"),
        ("IdleNames", "M47.3 — IDLE editor IDs to forms for PlayIdle's string argument; rebuilt from the load order every boot"),
        ("EffectScriptTable", "M47.3 — the load order's magic-effect scripts with their block lists; rebuilt from the records at every content load"),
        ("ScriptEffectRun", "M47.3 — the seconds the running effect script has been active, set only while one of its blocks runs"),
        ("PendingMagicHits", "M47.3 — OnMagicEffectHit events raised when an effect lands, drained the same frame"),
        ("HitShaderKicks", "M47.3 — live TriggerHitShader blurs, a one-second screen effect"),
        ("PickIdleRequest", "M47.3 — a one-frame PickIdle request consumed by the idle runtime"),
        ("PendingCellResets", "M47.3 — cells owed an OnReset, drained within a frame or two of the cell loading"),
        ("OnResetEvent", "M47.3 — an object script's OnReset due this frame, consumed by the object-script system"),
        ("ReviveRequest", "M47.3 — a one-frame Resurrect request consumed by the revive system"),
        ("SightQuery", "M47.3 — the engine's sight-test function GetDetected asks; installed at boot"),
        ("SwimQuery", "M47.3 — the engine's walk/swim verdict function IsSwimming asks; installed at boot"),
        ("ItemTypeCodes", "M47.3 — FOSE type codes of the load order's items for RemoveAllTypedItems; rebuilt from the records"),
        ("GameSettings", "M47.3 — numeric game settings by editor ID for GetGS; rebuilt from the records"),
        ("PendingStageChanges", "M47.3 — references whose destruction stage changed, drained into OnDestructionStageChange the same frame"),
        ("PlayingShaders", "M47.3 — magic shaders playing on a reference; their look is presentation and ends with the session"),
        ("ShaderCatalog", "M47.3 — the fill layer of every EFSH and each MGEF's effect shader; rebuilt from the records"),
        ("HeadLook", "M47.3 — a forced head-track target (an entity of this session); presentation"),
        ("PendingGroupSwap", "#4128 — PlayGroup flag 0's held sequence request (\"let the current cycle finish first\"); a script's transient presentation intent — a save taken mid-wait resumes the outgoing sequence"),
        ("ShaderTintRestore", "M47.3 — the emissive of the meshes a magic shader is tinting, kept to put back; session-local"),
        ("PendingScriptedLines", "M47.3 — the voice and conversation requests ObScript Say/SayTo/StartConversation make, drained within a frame; a load discards them (SCR-2026-11-15-02). The lines being said are the saved SpeakingLine column (#6944)"),
        ("GameClockGlobals", "M47.3 — the FormID of the GameHour GLOB, found in the records when the globals are installed; the hour itself is written into the saved Globals every frame"),
        ("ObScriptItemScripts", "M47.3 — each item base record's installed object script, by item FormID; rebuilt from the records at every content load"),
        ("ObScriptInCombat", "M47.3 — marks an actor whose ObScript OnStartCombat has run for its current fight; after a load an actor still in combat is told again"),
        ("ObScriptInstance", "M47.3 — which object script a placed reference runs; stamped from the base record's SCRI on every spawn (the script's locals live in the saved ScriptVariables)"),
        ("LegacyObscriptProgram", "write-once source translation attached from static SCPT/SCTX data on every content load; mutable numeric locals live in the separately saved ScriptVariables component"),
        ("ScriptRegistry", "static editor_id-to-function-pointer map populated only by explicit .register() calls at boot; function pointers aren't meaningfully serializable"),
        ("StartGameQuestRegistry", "populated once from ESM QUST records; its own doc states repeated cell loads are idempotent by design"),
        ("TimerExpired", "one-shot event marker drained every frame by event_cleanup_system"),
        ("TriggerVolume", "occupancy is engineered (fix #1817) to self-correct via a None-sentinel cold-start re-seed with zero observable difference"),
        ("ModelPhantomTrigger", "rebuilt with the trigger volume from the placement's model and script handlers"),
        ("TriggerOccupancyState", "previous-frame actor/volume occupancy scratch for NPC-driven crossings (scripting/trigger.rs) — EntityId-keyed session sets rebuilt from live positions every observed tick; the player-occupancy half that IS save-relevant lives in TriggerVolume itself"),
        ("TwoStateTransitionBatch", "one-shot presentation batch drained every tick; the state it summarizes (TwoStateActivator) is already registered"),
        ("UiMessageCommand", "one-shot command marker drained every frame; its only writer is unreachable in production today (same reason as MG07LabyrinthianDoor)"),
        // ── crates/physics/src/ ──────────────────────────────────────
        ("ActorBoneCollider", "derived label, not state: re-applied to every skeleton bone by keyframe_live_ragdoll_bones on each NPC spawn, which a load re-runs (#2873)"),
        ("ActorColliderOwner", "derived skeleton-bone to placement-root link rebuilt by keyframe_live_ragdoll_bones on every NPC spawn"),
        ("FallbackActorCollider", "derived marker, not state: re-installed with the fallback capsule by keyframe_live_ragdoll_bones on every NPC spawn (#6070)"),
        ("ContactConfig", "boot-time tunable resource, no runtime mutator (no resource_mut call exists outside tests)"),
        ("PhysicsWaterConstants", "boot-time tunable resource, no runtime mutator (no resource_mut call exists outside tests)"),
        ("WaterContactScratch", "transient per-tick buoyancy staging buffers whose capacities are reused; surfaces, currents, targets, and writes are derived from live ECS/physics state, and the #3268 in-current latch and the #5561 rest-depth latch are re-derived by the first scan after a load (worst case one redundant wake, or a float settling at its current depth)"),
        ("PhysicsWorld", "owns live Rapier handle sets, architecturally rebuilt from cell data (CollisionShape/RigidBodyData/Transform) every load, not snapshot-restored"),
        ("Ragdoll", "handle bookkeeping only, no live inserter exists yet (debug console command only) — same posture as Dead (#2293)"),
        ("RapierHandles", "self-healing generational index; its own doc states absence is the signal to re-derive it, and physics_sync_system does so automatically"),
        // ── byroredux/src/ ────────────────────────────────────────────
        // #2536 / SAVE-D1-18 — added alongside the new `SCAN_ROOTS`
        // entry below; classifies every `impl Component`/`impl
        // Resource` under the binary crate not already registered in
        // `build_save_registry` (`ActorCinematicState`,
        // `HorseTetherState`, `ActorControlState`,
        // `Material`, `RumbleOnActivate`, `CurrentCellContext`,
        // `PlayerPose`, `GameTimeRes` all already are). Verified
        // 2026-08-08 against real (non-`#[cfg(test)]`) insertion sites
        // for every entry, same bar as the rest of this list.
        ("ActionBindings", "boot-time input configuration; rebuilt from defaults/settings rather than persisted as gameplay state"),
        ("ActionState", "per-frame held/pressed/released action edges derived entirely from InputState"),
        ("AlphaBlend", "spawn-time classification extracted from NiAlphaProperty flags at import, rederived identically every load"),
        ("AmbientPackageRuntime", "NPC_.PKID candidate state rebuilt at spawn and re-evaluated on the first tick against restored clock/CTDA resources"),
        ("TreeLeafRun", "#7233 — the leaf a running tree package installed, so the tree is walked again only when that leaf's procedure reports done; session state on the actor, re-adopted by the first package pass after a spawn"),
        ("CellLightingRes", "WTHR ambient/directional CPU-side mirror, re-flowed from the plugin's parsed lighting record every cell load"),
        ("InteriorSkyExposureRes", "current CELL Show Sky flag, rederived from parsed CELL DATA on every interior cell load"),
        ("InstalledOutdoorEnvironment", "records the climate, default weather and forced weather the outdoor sky was last installed from (#6309); every environment install rewrites it, and a load re-installs the sky, so a saved copy could only go stale"),
        ("ProvisionalOutdoorEnvironment", "marks the interior-boot canonical outdoor default (#4902); re-installed by the interior cell load when no worldspace sky exists and consumed by the first worldspace weather, never saved"),
        ("CellRootIndex", "inverted CellRoot->owned-entities index, repopulated by cell_loader::stamp_cell_root every cell load (#791)"),
        ("CellLoadPhaseTimings", "last cell load's per-phase wall-clock telemetry (esm parse, precombined spawn, …), overwritten by every load — diagnostics, not gameplay state"),
        ("CloudSimState", "#7574 — cloud and precipitation motion, presentation only: the scroll lanes start at zero, the deck drift at a per-session seed (BYRO_CLOUD_SEED pins it, init_cloud_sim). It is created only when absent, so it survives interior visits and a load within one process keeps the field; a fresh process starts a new one, and a save does not snapshot it because which part of the periodic cloud field is overhead has no gameplay effect (see its own #803 doc)"),
        ("WeatherSurfaceState", "history-dependent exterior rain-film and snow-coverage state; session/worldspace simulation state is rebuilt dry rather than serialized until per-cell exposure persistence exists"),
        ("CombatState", "session-local attack timing and smoke telemetry; canonical Health/Dead/EquippedWeapon state is saved separately"),
        ("AiCombatState", "NPC combat runtime armed by two producers, Effect::StartCombat (MQ101 combat gate) and, since #4414, faction_hostility_system: target is a session-local EntityId, same #4139/#1696 hazard class as ActorCinematicState::vehicle. Ambient combat is re-derived after a load — faction_hostility_system re-creates it within EVALUATION_PERIOD_SECS (0.5 s) when the pair is still in range and in sight — so only a scripted StartCombat against a target that is not otherwise hostile is lost, the same posture CombatState/MeleeState already take for player combat"),
        ("CurrentCellRoot", "tracks the interior placement-root entity, set fresh by load_cell_with_masters and cleared by execute_pending before each cell load"),
        ("GracefulExitRequested", "one-shot process-quit flag polled by the next about_to_wait (engine.quit / window close); a restored value would describe the saving session's shutdown, not gameplay"),
        ("SceneEffectSoftCache", "per-frame memo of the scene's effect-shader-flag classification, keyed on the world's structural generation and recomputed from already-saved Material state after any load"),
        ("ScaleformHudDiag", "hud.debug diagnostics mirror copied out of the Scaleform driver on its diagnostic cadence — operator observability, never gameplay"),
        ("DebugLoadArchiveSet", "debug cell.load console-command bookkeeping (#2078), outside the normal single-launch CLI path"),
        ("DoorTeleport", "XTEL destination data, rederived identically from the plugin's parsed REFR every cell load"),
        ("PlacementContentWithheld", "marker on a placement root spawned disabled (#4820), re-stamped every cell load from the same inputs that withheld the content — the saved ReferenceEnableState ledger and the REFR's authored Initially Disabled flag"),
        ("ScriptsAwaitingLoad", "marker on a reference whose scripts attached while it had no 3D (#7465), re-stamped by the same attach at every cell load; the load event it stands for is owed only to a live enable edge"),
        ("FootstepConfig", "engine-wide footstep sound configuration loaded once at startup from a vanilla BSA"),
        ("ImpactConfig", "engine-wide clutter-impact sound configuration (Wave 4) — same posture as FootstepConfig: the per-material map ships empty until IPDS/IPCT decode lands and is rebuilt at boot, not gameplay save state"),
        ("WaterAudioConfig", "engine-wide water sound configuration loaded from the archive at startup; audio assets are re-resolved, not gameplay save state"),
        ("WaterAudioState", "per-frame ripple-audio cooldown derived from transient SplashEvent/RippleEvent markers"),
        ("WaterDisturbanceScratch", "per-frame scratch buffer for submersion_system's collect-then-publish pattern (#3257) — capacity-only persistence, no gameplay state"),
        ("FootstepEmitter", "per-frame position/stride accumulator mutated by footstep_system every tick — ephemeral audio-cue bookkeeping, not gameplay state"),
        ("FootstepScratch", "per-frame scratch buffer for footstep_system's two-phase collect/drain pattern (#932) — capacity-only persistence, no gameplay state"),
        ("AnimationTarget", "skeleton_root + consumed_idle_serial are both spawn-time-resolved (serial always starts at 0), rederived identically every load"),
        ("IdleClipCatalog", "process-lifetime IDLE FormID -> animation handle mapping, populated once and read-only afterward — same posture as AnimationClipRegistry"),
        ("InjectedKeyPulse", "one-frame debug/smoke input ingress drained by refresh_action_state; never canonical gameplay state"),
        ("InjectedKeyHold", "bounded debug/smoke input ingress drained by refresh_action_state; never canonical gameplay state"),
        ("PlayerMotionTrace", "bounded session-local debug samples of controller input and capsule response"),
        ("InputState", "live keyboard/mouse state for the fly camera, inherently process-session-local"),
        ("InventoryCatalog", "read-only item presentation metadata rebuilt from the resolved plugin index on every content load"),
        ("InteractionCandidateScratch", "per-frame scratch buffer for collect_candidates's take/restore reuse pattern (#3059) — capacity-only persistence, no gameplay state"),
        ("InteractionState", "camera-forward target derived from live transforms and interactable components every frame"),
        ("InteractionTrace", "session-local interaction diagnostics retained across a cell transition for smoke observability, not gameplay state"),
        ("IsDecalMesh", "spawn-time classification per FO4 BGSM decal semantics, rederived identically every load"),
        ("IsFxMesh", "spawn-time classification lifted from a per-frame material-path scan (PERF-D3-NEW-02/#1136), rederived identically every load"),
        ("IsLodTerrain", "spawn-time classification set only by terrain_lod::spawn_lod_block, rederived identically every load"),
        ("ExteriorHazeFloor", "engine-choice haze floor (VLM-SH-010): seeded at boot from the engine default or BYRO_HAZE_FLOOR and mutated only by the fog.haze console command — render configuration re-derived every launch, not gameplay state (LightTuning's posture)"),
        ("ApertureDustFloorApplied", "the last built frame's aperture-dust-floor decision (VLM-INT-008), rewritten by the frame builder every frame and read only by env.health"),
        ("LightTuning", "live-tuning resource mutated only by the light.atten debug console command, for A/B comparison — not gameplay state"),
        ("LoadingModelStage", "transient presentation marker for the Creation-era loading-cover model stage (Skyrim/FO4 LSCR): spawned at cover begin, despawned at cover dismissal, never alive across a save boundary by construction"),
        ("Locked", "XLOC lock data, rederived every cell load (#3098) — and since #4136 rederived from the plugin's authored REFR *as overridden by* `ReferenceLockState`, which IS registered. #3159's Effect::SetLocked/SetLockLevel made this component runtime-mutable and the gap was real for that window; it is closed by persisting the FormID-keyed ledger rather than the component. The ledger is the right home because cell unload despawns the placement root: a saved `Locked` column would have survived a save/load and still lost a scripted unlock across an ordinary in-session cell revisit. Same shape as DoorTeleport/NavmeshTile — genuinely rederived — now that its override source is itself save state"),
        ("CellTransitionInFlight", "per-frame mirror of App::interior_transition (#4138), republished at the head of step_player_save_actions purely so SaveCommand::execute can refuse a save taken mid-transition. Derived state with a one-frame lifetime and no gameplay meaning — a restored value would describe the SAVING session's transition, not the loading one, which is worse than deriving it fresh"),
        ("LoadedCellIndex", "read-only parsed-ESM cell index, Arc-shared scene metadata rebuilt every cell load"),
        ("LoadedPluginSet", "boot-time CLI --esm/--master capture, reused only to re-invoke load_cell_with_masters — not gameplay state"),
        ("MaterialTextureHandles", "bindless GPU texture handle set, rebuilt by the texture-upload path every load — handles aren't stable across process restarts"),
        ("MeleeState", "per-combatant attack cooldown/blocking, split out of CombatState (#3709) — same session-local-timing posture as its former home; canonical Health/Dead/EquippedWeapon state is saved separately"),
        ("MetricsState", "process-diagnostics sampler holding a live sysinfo::System handle, not gameplay state"),
        ("NameIndex", "lazily-rebuilt Name->EntityId cache, invalidated by its own generation counter (#249)"),
        ("NavPath", "cached single-tile NAVM waypoint path (EX-16 item 3 Phase 3 / #2372), rederived on demand from resident NavmeshTile data by navmesh_path::path_from_resident_tiles — same posture as NavmeshTile itself, never lossy gameplay state"),
        ("NavmeshTile", "NAVM geometry residency plumbing (EX-16 item 2 / #2372), rederived identically from the plugin's parsed NavmRecord every cell/tile load — same posture as DoorTeleport/Locked"),
        ("PathGridTile", "Oblivion PGRD walk-graph residency plumbing, the NavmeshTile counterpart (Oblivion authors no NAVM); a clone of the plugin's parsed PathGridRecord, spawned in the cell's stamped window and rederived identically every cell/tile load — same posture as NavmeshTile"),
        ("NifImportRegistry", "process-lifetime parsed-NIF LRU cache, keyed by model path — re-populated on demand, never save-relevant"),
        ("GrownTreeVariants", "the .spt variants a worker thread grew for the cell being applied, replaced by the next cell's and taken by its placements — regrown from the definition and seed on demand, never save-relevant"),
        ("NoSorter", "marker for NiAlphaProperty.flags bit 13 (\"No Sorter\", #3797), rederived identically from NIF material data every load — same posture as TwoSided"),
        ("NormalMapHandle", "bindless GPU texture handle for the water normal-map path, rebuilt by the texture-upload path every load"),
        ("Owned", "theft ownership (owner form id + faction-rank/global gates) rederived from authored ESM ownership at spawn/load — same rederived posture as Locked"),
        ("PendingCellTransitionSlot", "one-shot queued-transition slot, always present but empty except mid-transition"),
        ("PendingDeathReconciliations", "same-frame death handoff queue drained by the late exclusive reconciliation sink; canonical Dead state is saved separately"),
        ("PendingPlayerSaveActions", "one-shot player save/load requests drained after the scheduler's parallel batch joins (#3113)"),
        ("PendingSaveLoadSlot", "one-shot queued-load slot (#1848/SAVE-05), empty except mid-drain — save/load plumbing itself, not save-worthy state"),
        ("PlayerNotifications", "bounded transient save/load and gameplay feedback drained into the HUD/console before the next frame"),
        ("MessageBoxQueue", "script message boxes awaiting the player's answer; presentation of fragments that already ran, like a notification"),
        ("PapyrusMessageAnswers", "the buttons Papyrus `Message.Show()` runs wait on, by ticket (M48 #6667); UI state like MessageBoxQueue — a load forgets the boxes and the loaded run resumes with button 0"),
        ("PendingActivateChoice", "the activation waiting on the activate-choice box (PERK-HOOK-007); presentation of an activation in progress; a load discards it with the box it waits on"),
        ("PapyrusPlayerEntity", "scripting-crate sibling of PlayerEntity (#3710 renamed it off the shared short name), pointing Papyrus's Game pseudo-singleton at the same process-lifetime player body; set from the same call site as PlayerEntity, same process-local-identity posture, not gameplay state"),
        ("PlayerEntity", "points to the process-lifetime player body, which deliberately outlives cell unload; the entity remains valid across live reload and the resource is process-local identity, not gameplay state"),
        ("PlayerInventoryTemplate", "read-only starting loadout rebuilt from the master Player NPC record; live Inventory/EquipmentSlots are saved separately"),
        ("PlayerCharacterTemplate", "read-only CHARAL seed (ActorValues/ActorVitals) rebuilt from the master Player NPC record via derive_npc_actor_values (#4458); live actor values are saved separately"),
        ("PlayerVitals", "native HUD vitals-bar keys (display label + AVIF FormID) resolved from the plugin's AVIF table by install_catalog; pure presentation wiring — the values it reads live in the saved ActorValues column"),
        ("HudControl", "console-facing HUD control (backend choice, visibility, hud.values-pinned bar fractions) inserted at launch and mutated only by hud.* commands — operator presentation state, not gameplay; the pinned fractions overlay values derived from saved ActorValues"),
        ("PlayerMode", "engine-wide FlyCam/Character flag set at scene-setup from CLI flags + scene type, not gameplay state"),
        ("RagdollActive", "marker for live ragdoll simulation, same physics-rebuild posture as PhysicsWorld above — not snapshot-restored"),
        ("RetiredBodyRows", "the bone collision rows a live ragdoll parked for get-up (#6326); a load respawns the actor with fresh rows from its NIF and re-activates the corpse, which parks them again — same posture as RigidBodyData"),
        ("AccumRootBind", "the bind turn an actor skeleton's accumulation root handed its `NonAccum` bone (#7444); re-derived from the skeleton NIF on every spawn"),
        ("PosedAccumRoot", "marks a placed model's accumulation root whose translation is part of its pose (#7741); re-inserted by every node-tree spawn from NIF data"),
        ("SettledAccumRoot", "marks an actor skeleton's accumulation root as resting at identity (#7444); re-inserted by every skeleton spawn"),
        ("AuthoredRagdollPose", "an authored corpse's XRGD pose parked between spawn and death reconciliation (#5015); derived from plugin data on every spawn and consumed by the reconciliation — never carried across a save"),
        ("RagdollTemplate", "per-actor ragdoll blueprint resolved at spawn against the loaded skeleton, rederived identically every load — same posture as PhysicsWorld"),
        ("NpcEquipmentPart", "spawn-derived armor-root ownership and intrinsic race-skin classification; rebuilt with the actor, never serialize process-local entity IDs"),
        ("NpcLootAppearance", "spawn-derived corpse body restoration recipe and temporary mesh staging; rebuilt then reconciled from saved Dead/Inventory/EquipmentSlots"),
        ("NpcAppearanceHidden", "derived visibility for staged body meshes and superseded corpse gear; rebuilt by corpse appearance reconciliation, not animation state"),
        // P3 player body: the assembled root is spawned by the player-body
        // attach inside the process (parented to the player capsule, which
        // outlives cell unload), and both markers below are re-stamped by
        // the same attach/toggle paths on every boot.
        ("PlayerBodyRoot", "marker on the assembled player-body placement root; the root is respawned by player_body::attach_player_body at Character-mode spawn, never serialized"),
        ("PlayerBodyRootEntity", "process-lifetime pointer to the player-body root (same posture as PlayerEntity); set once at attach, not gameplay state"),
        ("HiddenFirstPerson", "derived visibility marker on the player body's meshes from the PlayerCameraView toggle; restamped by set_player_view on every view switch"),
        ("PlayerCameraView", "first/third-person camera-view flag toggled live by the V key / player.view command; presentation-only, not gameplay state"),
        ("AssaultedByPlayer", "transient marker of the fight the player started by assaulting this NPC, so its later hits are not charged again but a kill is murder; a loaded save forgets it (the bounty it produced is the saved ObScriptLedger)"),
        ("PendingDeathItem", "stamped from the actor's record on every spawn and taken by its first death (#7809); the granted item is saved in Inventory, and a restored or reloaded corpse drops the marker"),
        ("PickedUp", "volatile pickup marker; the durable half is the saved PersistentReferenceStates tombstone row, and reference_state::restore re-stamps the marker at load"),
        ("RegionAmbientRes", "resolved REGN Sound-entry FormIDs for the resident cell/tile (EX-16 item 1 / #2372), rederived identically from the cell's XCLR list + the plugin's parsed REGN map every cell load — same posture as CellLightingRes/NavmeshTile"),
        ("SandboxSitClip", "resolved once at cell load from the archive provider, read-only afterward"),
        ("SneakReloadClips", "AIP-UW-006 crouched reload clips, resolved once at cell load from the archive provider, read-only afterward — same posture as SandboxSitClip"),
        ("Door", "M66 in-cell door runtime: the motion clips, record flags and sounds are re-derived from the model and the DOOR record at every spawn, and the open state it animates is the saved TwoStateActivator; `posed`/`remaining` are presentation bookkeeping that the first tick re-establishes; a saved mid-swing `is_animating` restores over `remaining == 0`, so the first tick snaps the pose and clears the flag (#7226)"),
        ("SkyrimWalkClip", "resolved once at cell load from the archive provider, read-only afterward — same posture as SandboxSitClip"),
        ("WalkAnimation", "runtime walk-clip playback state (M42.10): `walk_handle` re-derives from the spawn path lookup, `walking`/`last_pos`/`captured` are per-frame transient — same posture as NavPath"),
        ("WalkStuckTimer", "runtime blocked-leg scratch (M42.10), cleared on package handover and re-accumulated from zero against the same deterministic obstacle — same posture as NavPath"),
        ("WalkSpeed", "authored locomotion speed (M42.11), re-derived at spawn from the walk clip's accumulation-root travel — same posture as WalkAnimation"),
        ("NpcSkeletonBones", "P3 mid-life gear import: the spawn job's bone-name → entity map, retained on the actor so an equip of a never-worn item can import its mesh against the living skeleton — spawn-derived, re-derived identically every load, same posture as AnimationTarget (never serialize process-local entity IDs)"),
        ("HeadPartRoot", "#5095 marker on a head mesh root a spawn loaded (the pre-baked PNAM head-part fallback, or the runtime race head) so player.body can report head_parts=N — spawn-derived, re-derived identically every load, never serialized"),
        ("DialogueFace", "transient binding to the spawned head mesh; any decoded lip curves belong to the active audio segment"),
        ("UnloadedReferenceStub", "#6220: marker the persistent-CELL loader stamps on a logical stub for a reference whose home cell is not loaded; re-stamped with the stub at every worldspace build"),
        ("SpawnIdle", "#6231: the idle clip + desync key an actor was spawned with, replayed when it gets up; spawn-derived, re-recorded at respawn, same posture as ActorBodyClass"),
        ("ActorBodyClass", "P3 mid-life gear import: the gender + race the spawn path resolved gear meshes with, retained so a mid-life equip resolves the same meshes — spawn-derived, same posture as AnimationTarget"),
        ("PendingGearImport", "P3 mid-life gear import: one equipped item's worn-mesh import handoff from the equip-appearance system to the GearImportLoader — runtime scratch drained within frames, same posture as NavPath"),
        ("PendingGearRelease", "#5028 mid-life gear release handoff from equipment_appearance_system to the GearImportLoader — runtime scratch drained within frames, same posture as PendingGearImport; dropped on the player at load beside it, since a pre-load release drained after the reload would despawn gear the restored slots just revealed (#5255)"),
        ("DialogueSurfaceState", "P4 blocker 2: the response surface's open-once-per-selection serial + the app side's opened watermark — runtime plumbing drained every frame, same posture as InjectedKeyPulse"),
        ("NpcDialogueTopic", "P4 blocker 1: the activation-driven dialogue topic selection stamped on an NPC — re-derives from the authored DIAL/INFO records + running quests on the next activation, same posture as InteractionTrace"),
        ("PendingInventoryActions", "P3: the inv.equip command's handoff queue, drained through apply_action each frame — runtime plumbing, same posture as InjectedKeyPulse"),
        ("QuestScriptTable", "built once per load order from ESM QUST script_ref resolution (M47.3) — same posture as PackageRegistry, process-lifetime statics"),
        ("QuestStageResultScripts", "built once per load order from the QUST stage items' embedded result scripts (M47.3) — static records plus a diagnostics run counter; the stages they already ran are the saved QuestStageState"),
        ("ObScriptEffectLog", "bounded diagnostic ring of recent script side effects (M47.3), runtime observability only"),
        ("ObScriptQuestTimers", "per-quest 5 s tick accumulators + execution counters (M47.3) — cadence restarts on load; script locals persist in the saved ObScriptQuestLocals"),
        ("SaveState", "save-slot directory + ring cursor, resumed from disk at startup (SaveState::new) — save/load plumbing itself, not part of the world snapshot"),
        ("SceneImportCache", "process-lifetime parsed-scene cache wrapper around the same ParsedNifCache core as NifImportRegistry"),
        ("SharedToneCache", "bounded DDS mip cache for NPC seam blending; derived from archive assets and rebuilt on demand"),
        ("PackageDayBlocks", "AIP-FLG-001 — when each Once Per Day package was first selected; a load restarts the 24-hour block like the rest of the ambient runtime state (cleared before the load's cell reload, whose spawns note their own, #7252)"),
        ("SeatReservations", "derived sandbox occupancy, pruned on cell-reference load against live Furniture + claimant Seated state — see its own doc"),
        ("SettingsPersistence", "process-local user-config path; preferences are independently persisted in settings.toml, never inside a gameplay save"),
        ("SkyParamsRes", "WTHR sky rendering parameters, rebuilt from the parsed record every exterior cell load"),
        ("SoundArchiveProvider", "engine-wide --sounds-bsa archive handle(s) opened once at startup (EX-16 item 5 / #2372), same posture as FootstepConfig/WaterAudioConfig/ScriptProvider — audio assets are re-resolved, not gameplay save state"),
        ("ScriptProvider", "engine-wide --scripts-bsa archive handle(s) opened once at startup; compiled PEX lookups are re-resolved from the archive every attach, never gameplay save state — same posture as SoundArchiveProvider"),
        ("Spinning", "demo-scene marker component, not present on any real gameplay content"),
        ("StudioSession", "editor-mode state for the `--studio` asset-preview/inspection host (SDK v0.1); ObjectId bindings and undo transforms describe a tooling session over loose NIF/asset content, never gameplay in a player save"),
        ("StudioArchives", "the `--studio` material gallery's per-game archive providers and asset listings, opened on demand for a tooling session — re-openable from the game profiles, never gameplay save state"),
        ("SubtreeCache", "lazily-rebuilt animation subtree cache, invalidated alongside NameIndex (#278)"),
        ("TerrainTileSlot", "index into the renderer's per-frame GpuTerrainTile SSBO, rebuilt by the terrain-spawn path every load (#470)"),
        ("TerrainCellOrigin", "Y-up world XZ of the LAND tile's (row 0, col 0) vertex, recomputed from grid_x/grid_y by the terrain-spawn path every load (#4052) — same posture as its TerrainTileSlot sibling"),
        ("TerrainSquarePlanes", "per-patch-square base planes fitted from the LAND heights by the terrain-spawn path every load (TSD-4.3, §7.3) — same posture as its TerrainCellOrigin sibling"),
        ("TerrainCoverInputs", "per-cell ground-cover density inputs (LTEX affinity weights + resolved water height) recomputed by the terrain-spawn path every load (#4054) — same posture as its TerrainCellOrigin sibling"),
        ("TerrainLayerHeights", "per-lane height-map source paths, re-resolved from the LAND/LTEX/TXST records by the terrain-spawn path every load (#6195) — same posture as its TerrainTileSlot sibling"),
        ("TwoSided", "marker for backface-culling state, rederived identically from NIF material data every load"),
        ("VisibleWhenDistant", "spawn-time classification derived from the streaming-ring/LOD-radius relationship (#1889), rederived identically every load"),
        ("WaterDriftClock", "#7563 — how far the wind has carried the water normal patterns this session: presentation phase only, like CloudSimState's drift; never saved, and which phase the surface pattern is at has no gameplay effect"),
        ("WaterDrawIndexScratch", "per-frame render scratch whose map is cleared and rebuilt from the current sorted draw list; only allocation capacity persists"),
        ("WeatherDataRes", "WTHR NAM0 sky-color table, rebuilt from the parsed record whenever weather is (re)applied"),
        ("WeatherTransitionRes", "one-shot weather-blend accumulator, present only mid-transition and removed on completion"),
        // #3497 — surfaced by discover_scan_roots scanning crates/renderer,
        // crates/debug-ui and crates/save for the first time. None are
        // gameplay state; all predate this guard, which simply never
        // looked at their crates before.
        ("AllocatorResource", "newtype around the renderer's SharedAllocator (GPU device handle), inserted once at renderer init — process/device infrastructure, not gameplay state"),
        ("GpuMemoryBudget", "constant-after-device-selection VRAM capacity snapshot sampled from vkGetPhysicalDeviceMemoryProperties at renderer init; re-sampled identically on every launch"),
        ("DebugUiState", "the egui debug/console overlay's own UI state (console history, panel visibility, input buffers) — operator tooling, never gameplay in a player save"),
        ("SaveRegistry", "the type-erased save/load driver table itself, built once at startup from the curated component/resource type set — save-system infrastructure, not the gameplay state it describes"),
        // #4705 — hidden from this guard below a mid-file `#[cfg(test)]`
        // until the scan stripped test items one by one; each classified
        // against its real producers.
        ("ExposureTuning", "operator colour-pipeline tuning, seeded at boot from --auto-exposure/--tonemap (RendererConfig) and mutated only by the exposure/tonemap console commands — render configuration, not gameplay state (LightTuning's posture)"),
        ("DraugrCombatClips", "decoded Draugr combat clip handles, resolved once at cell load from the archive provider and read-only afterward — same posture as SkyrimWalkClip"),
        ("DraugrCombatAnim", "family marker re-derived at spawn from the resolved race on both spawn paths (#4700); take state is transient playback, and the death latch re-derives from the saved Dead marker on the first observed tick (seen_alive, #4708)"),
        ("NavmeshResidency", "NAVM residency generation counter: never saved, so a cold-boot load starts it at 0 and an in-session load keeps incrementing it (#4823 — the world survives the load) — either way the reload bumps it past every cached NavPath's generation, so each is stale-by-default, the safe direction (its own #3256 doc)"),
        ("GlobalFormIdResolver", "load-order -> portable-identity mapping rebuilt from the active plugin list on every world setup and cell load — derived configuration, not gameplay state"),
        ("CrimeFactionData", "each faction's authored Crime tab (Track Crime, Ignore Crimes flags, CRVA values), derived from the load order by install_crime_faction_data every boot"),
        ("CrimeFactions", "M47.2 — each NPC_ base's authored CRIF crime faction, derived from the load order by install_crime_factions every boot"),
        ("FactionCatalog", "the load order's authored XNAM faction relations, installed beside the GlobalFormIdResolver on every load-order install — derived configuration"),
        ("LoadOrderIdentity", "the GlobalFormIdResolver's slot -> plugin table (#4414), installed beside it from the active plugin list on every world setup and cell load — derived configuration, not gameplay state"),
        ("AmbientEngagement", "marker on an AiCombatState faction_hostility_system started (#4816) — its target and out-of-contact timer; AiCombatState itself is not saved and ambient combat is re-derived within EVALUATION_PERIOD_SECS after a load, so the marker is re-stamped with it"),
        ("CombatDisposition", "an NPC's AIDT aggression/confidence/aggro radius (#4414), re-stamped from its NPC_ record through the Use AI Data template terminal on every spawn — immutable authored data, same posture as WalkSpeed"),
        ("CrimeModel", "the game profile's crime fines (Oblivion's fCrimeGoldSteal theft multiplier) with the load order's GMST override, installed by populate_scene_runtime on every load — derived configuration; the bounty it feeds is the saved ObScriptLedger"),
        ("Awareness", "M65 (SNK-SAVE-002, Q4) — each detector's level and alert state toward the player; not saved, the first detection tick after a load re-derives them"),
        ("StealthRules", "M65 (SNK-DET-002) — the detection formula row and its settings, resolved from the load order by populate_scene_runtime on every load — derived configuration"),
        ("PlayerDetection", "M65 — the worst level toward the player, rewritten by every detection tick from `Awareness` — derived"),
        ("PlayerActionNoise", "M65 (SNK-DET-016) — the last attack's sound, taken by the next detection tick within a frame — transient; a load discards it in discard_outgoing_session_requests"),
        ("StealthPoints", "M65 (SNK-DET-015) — the player's Skyrim stealth points, inserted full by install_stealth_rules on every load and stepped from the detection tick's Awareness; like Awareness and PlayerDetection (SNK-SAVE-002, Q4) they re-derive after a load, starting full"),
        ("StanceLocomotion", "M65 (SNK-STN-008) — the player body's standing and sneak locomotion clip handles, attached with its walk animation at body spawn — rebuilt with the body, and the stance itself (Sneaking) is saved"),
("UiLabels", "M48 GUI-PAGE-005 — the native pages' words from the load order's string game settings, resolved by populate_scene_runtime on every load — derived configuration"),
                ("StealthIndicator", "M65 (SNK-HUD-002) — the detection indicator's table, labels (the load order's sSneak* settings) and Starfield's skill-gate perk, resolved by install_stealth_rules on every load — derived configuration"),
        ("SneakMovement", "M65 (SNK-STN-005) — the sneak stance's speed multipliers, resolved from the load order's fMoveSneakMult / MOVT records by populate_scene_runtime on every load — derived configuration"),
        ("DetectionConfig", "fSneakMaxDistance / fSneakExteriorDistanceMult (#4414), installed from the load order's GMSTs by populate_scene_runtime on every load — derived configuration"),
        ("AuthoredCover", "the worldspace's authored ground-cover records (#4413), translated from its GRAS records by install_ground_cover at every worldspace entry — derived configuration"),
        ("AuthoredCoverTemplate", "marks a hidden authored ground-cover template shape (#4413); templates are spawned per worldspace from GRAS models and reclaimed with the streaming state, never saved"),
        ("SpellCatalog", "canonical spell translations (#4415), rebuilt from the plugin set by populate_scene_runtime on every load — immutable reference data"),
        ("ImageSpaceBase", "the current base image space (#4416), republished from the loaded interior's XCIM at every interior load and from the live weather/worldspace every exterior frame — derived, never saved"),
        ("PlacedItemCount", "REFR XCNT stack size (#4706), rederived identically from the plugin's parsed REFR every cell load — same posture as DoorTeleport; a taken stack persists through the PersistentReferenceStates tombstone"),
        // ── MOT-GAIT/MOT-TRN ─────────────────────────────────────────
        ("LocomotionSet", "resolved at actor spawn from the skeleton's authored clips via resolve_locomotion_set; re-derived identically on reload"),
        ("TransitionConfig", "built at import from HKX transition effects; re-read from game data on reload"),
        ("TransitionState", "per-frame transient crossfade state, NOT_SAVED_BY_DESIGN; re-derived each tick"),
        ("TreeType", "tree type classification for billboard material flags; re-derived from TREE records on every load -- NOT_SAVED_BY_DESIGN"),
    ];

    let manifest = std::path::Path::new(env!("CARGO_MANIFEST_DIR"));
    let scan_roots = discover_scan_roots(manifest);
    let mut files = Vec::new();
    for root in &scan_roots {
        collect_rs_files(root, &mut files);
    }

    let mut found: Vec<(String, String)> = Vec::new();
    for path in &files {
        let src = std::fs::read_to_string(path)
            .unwrap_or_else(|e| panic!("SAVE-D1-12 guard can't read {}: {e}", path.display()));
        // Test modules commonly declare fixture Component/Resource types in
        // production files. They are not live ECS state and must not pollute
        // the persistence ledger. #4705 — stripped item by item, not cut at
        // the first gate: several files gate items mid-file, and everything
        // after the cut used to vanish. Standalone *_tests.rs files are
        // all-test.
        if path
            .file_stem()
            .and_then(|stem| stem.to_str())
            .is_some_and(|stem| stem == "tests" || stem.ends_with("_tests"))
            || path.components().any(|part| part.as_os_str() == "tests")
        {
            continue;
        }
        let production_src = strip_test_gated_items(&src);
        for (i, line) in production_src.lines().enumerate() {
            if let Some(name) = impl_target_type(line) {
                found.push((name.to_string(), format!("{}:{}", path.display(), i + 1)));
            }
        }
    }
    assert!(
        !found.is_empty(),
        "SAVE-D1-12 guard found zero impl Component/Resource lines under \
         {scan_roots:?} — the scan itself is broken (wrong roots, or the \
         `impl Component for X` / `impl Resource for X` line shape changed).",
    );

    let registry = build_save_registry();
    let registered: std::collections::HashSet<&str> = registry
        .component_names()
        .chain(registry.resource_names())
        .collect();
    let allowlisted: std::collections::HashSet<&str> =
        NOT_SAVED_BY_DESIGN.iter().map(|(name, _)| *name).collect();
    // #6295 — a duplicate row collapses silently into the set above, and the
    // reason that "wins" is whichever the set kept. One row per name.
    assert_eq!(
        allowlisted.len(),
        NOT_SAVED_BY_DESIGN.len(),
        "NOT_SAVED_BY_DESIGN has a duplicate name: {:?}",
        NOT_SAVED_BY_DESIGN
            .iter()
            .map(|(name, _)| *name)
            .filter(|name| NOT_SAVED_BY_DESIGN.iter().filter(|(other, _)| other == name).count() > 1)
            .collect::<std::collections::BTreeSet<_>>(),
    );

    // #3710 (ECS-P2-07) — pin that the two same-purpose PlayerEntity-shaped
    // resources (byroredux's own `PlayerEntity`, `Option<EntityId>`, and
    // scripting's `PapyrusPlayerEntity`, plain `EntityId`) each carry
    // their OWN row here now, rather than one ambiguous short name
    // silently covering both. `allowlisted` is a `HashSet`, so a
    // reintroduced short-name collision wouldn't show up as a duplicate
    // key error above — it would just silently classify both types with
    // whichever reason happened to be listed. This assertion is what
    // actually catches that.
    assert!(
        allowlisted.contains("PlayerEntity") && allowlisted.contains("PapyrusPlayerEntity"),
        "PlayerEntity and PapyrusPlayerEntity must each carry their own \
         NOT_SAVED_BY_DESIGN row (#3710) — a shared short name would let \
         one classification decision silently stand in for two distinct \
         types",
    );

    let mut offenders = Vec::new();
    let mut seen = std::collections::HashSet::new();
    for (name, loc) in &found {
        if !seen.insert(name.clone()) {
            continue;
        }
        let saved = registered.contains(name.as_str());
        let allowed = allowlisted.contains(name.as_str());
        if saved && allowed {
            offenders.push(format!(
                "{name} ({loc}): registered in build_save_registry AND in \
                 NOT_SAVED_BY_DESIGN — pick one"
            ));
        } else if !saved && !allowed {
            offenders.push(format!(
                "{name} ({loc}): neither registered in build_save_registry \
                 nor in NOT_SAVED_BY_DESIGN — classify it (see the guard's \
                 doc comment for the categories) before landing this type"
            ));
        }
    }
    assert!(
        offenders.is_empty(),
        "SAVE-D1-12 (#2295/#3166): every production Component/Resource impl under \
         the configured core, scripting, physics, audio, plugin, and binary roots \
         must be registered XOR allowlisted. \
         Offenders: {offenders:#?}",
    );

    // #5255 — the reverse direction: every allowlisted name must still be
    // discovered by the scan. A hand row whose type was renamed, deleted,
    // or whose impl moved out of the scanned roots (or under a `#[cfg(test)]`
    // gate) would otherwise keep "classifying" nothing while staying green —
    // and a renamed type would surface as a fresh offender while its stale
    // row hid the rename.
    let found_names: std::collections::HashSet<&str> =
        found.iter().map(|(name, _)| name.as_str()).collect();
    let stale_rows: Vec<&str> = allowlisted.difference(&found_names).copied().collect();
    assert!(
        stale_rows.is_empty(),
        "SAVE-D1-12 (#5255): NOT_SAVED_BY_DESIGN rows no longer matching any \
         discovered production impl (renamed, deleted, moved out of the \
         scanned roots, or now test-gated): {stale_rows:#?} — update or drop \
         the rows",
    );

    // #5458 — `Seated` is deliberately absent from `MUTABLE_DELTA_COLUMNS`
    // (it carries an `EntityId` and a clip-registry handle), so the only
    // production load path, the live overlay, never replays it; it is
    // registered for the full `restore_world` round trip alone. A reason
    // that leans on "the registered Seated restore" as the live-load
    // mechanism is therefore false, and the existence-only check above
    // kept it green. A row that leans on `Seated`'s registration has to say
    // which load path that registration serves (a row merely reading
    // `Seated` state, like `SeatReservations`' prune, is not such a claim).
    let seated_without_path: Vec<&str> = NOT_SAVED_BY_DESIGN
        .iter()
        .filter(|(_, reason)| {
            reason.contains("registered Seated")
                || (reason.contains("Seated, which is registered")
                    && !reason.contains("restore_world"))
        })
        .map(|(name, _)| *name)
        .collect();
    assert!(
        seated_without_path.is_empty(),
        "SAVE-D1-2026-10-08-01 (#5458): NOT_SAVED_BY_DESIGN rows citing `Seated` \
         must state that its registration is restore_world-only (not the live \
         load path): {seated_without_path:#?}",
    );

    // #6574 (the generic guard the 10-21 / 10-27 / 10-31 audits asked for) — a row that says a load
    // discards or ends its type claims `discard_outgoing_session_requests` does it. #6239, #6508 and
    // #6574 were each a transient whose reason promised a load handled it while the drain never named it;
    // a claim the drain does not back is now a failure here, not a latent stale-state bug.
    let drain_source = include_str!("live_load.rs");
    // Comments stripped (#7230): the drain's comments name the types they reset, so a name surviving only in a
    // comment would otherwise pass for a reset line.
    let drain = {
        let start = drain_source
            .find("pub(super) fn discard_outgoing_session_requests(")
            .expect("the load drain's request sweep must exist");
        let body = &drain_source[start..];
        byroredux_core::source_scan::strip_comments(&body[..body.find("\n}\n").expect("the sweep's closing brace")])
    };
    // Types the drain resets through a call that does not name them, with that call.
    const RESET_THROUGH_A_CALL: &[(&str, &str)] = &[("ActiveCrafting", "crate::crafting::end_crafting(world)")];
    let drain_resets = |name: &str| {
        drain.contains(name) || RESET_THROUGH_A_CALL.iter().any(|(listed, call)| *listed == name && drain.contains(call))
    };
    let unbacked: Vec<&str> = NOT_SAVED_BY_DESIGN
        .iter()
        .filter(|(_, reason)| reason.contains("a load discards") || reason.contains("The load drain ends"))
        .filter(|(name, _)| !drain_resets(name))
        .map(|(name, _)| *name)
        .collect();
    assert!(
        unbacked.is_empty(),
        "NOT_SAVED_BY_DESIGN rows claim a load discards them but \
         discard_outgoing_session_requests never names them: {unbacked:#?}",
    );

    // #7230 — the same promise in its other wordings. The check above matched two phrases only, and missed
    // `ActiveProjectiles` (#7229) and `FallTracker` (#7227), whose cold-start-only reasons an in-process load broke. A
    // row that promises a load resets its type is either reset by the drain or listed here with the mechanism that
    // does it instead.
    //
    // #7253 — the promise is matched by its two shapes, with the verb matched by its root rather than one fixed phrase
    // per spelling (nine exact `a load <verb>` strings missed "a load re-arms", "a load re-observes", "restarts on
    // load" and "reset on live load"): `a load <verb…>`, and `<verb…>` within three words before `on [live] load`.
    const LOAD_RESET_ROOTS: &[&str] = &[
        "start", "restart", "re-seed", "reset", "forget", "end", "drop", "re-derive", "re-install", "re-arm",
        "re-observe", "clear",
    ];
    const RESET_OUTSIDE_THE_DRAIN: &[(&str, &str)] = &[
        ("FallTracker", "place_character_body, which the load's pose restore calls, resets it (#7227)"),
        ("PackageDayBlocks", "live_load::reload_with_fresh_day_blocks clears it before the cell reload, so the reload's spawns keep theirs (#7252)"),
        ("SyntheticHeights", "a content-addressed cache keyed by normal-map path: a kept verdict is the one re-deriving would give"),
        ("LegacyMaskWorker", "a result the load outlived finds no waiting material and binds nothing; the no-mask memo is the session's, not the world's"),
        ("WorkerPool", "a result the load outlived finds no waiting material and binds nothing; the keys it holds are the session's, not the world's"),
        ("MoviePlaying", "the app rewrites it every frame; the phrase means the load itself plays no movie"),
        ("VideoStatus", "the movie player's telemetry; the phrase means the load itself plays no movie"),
        ("ConversationHold", "an NPC component: the load's cell reload respawns both actors without it"),
        ("FindProgress", "an NPC component: the load's cell reload respawns the actor without it"),
        ("Awareness", "a detector NPC's component: the load's cell reload respawns the detector without it"),
        ("InstalledOutdoorEnvironment", "every environment install rewrites it, and the load re-installs the sky"),
        ("ObjectAnimationGraph", "a prop component attached in its start state at spawn: the load's cell reload respawns the prop with a fresh one"),
        ("StealthPoints", "install_stealth_rules re-inserts it full from populate_scene_runtime, which the load's cell reload runs"),
    ];
    let is_reset_verb = |word: &str| LOAD_RESET_ROOTS.iter().any(|root| word.starts_with(root));
    let claims_a_load_reset = |reason: &str| {
        let words: Vec<String> = reason
            .split_whitespace()
            .map(|word| word.trim_matches(|c: char| !c.is_alphanumeric() && c != '-').to_lowercase())
            .collect();
        words.iter().enumerate().any(|(i, word)| {
            word == "load"
                && ((i >= 1 && words[i - 1] == "a" && words.get(i + 1).is_some_and(|next| is_reset_verb(next)))
                    || {
                        // `<verb…> on [live] load`: the verb within three words before the `on`.
                        let on = match (i.checked_sub(1).map(|j| words[j].as_str()), i.checked_sub(2).map(|j| words[j].as_str())) {
                            (Some("on"), _) => Some(i - 1),
                            (Some("live"), Some("on")) => Some(i - 2),
                            _ => None,
                        };
                        on.is_some_and(|on| words[on.saturating_sub(3)..on].iter().any(|word| is_reset_verb(word)))
                    })
        })
    };
    // The matcher itself, on the wordings #7253 found it missing and on ones it must leave alone.
    for reason in ["a load re-arms the scan", "a load re-observes", "its cadence restarts on load", "reset on live load", "a load starts it"] {
        assert!(claims_a_load_reset(reason), "{reason:?} promises a load reset");
    }
    for reason in ["rebuilt from the load order every boot", "a load discards it", "loaded on demand", "the load order's GMSTs"] {
        assert!(!claims_a_load_reset(reason), "{reason:?} promises no load reset");
    }
    let unaccounted: Vec<&str> = NOT_SAVED_BY_DESIGN
        .iter()
        .filter(|(_, reason)| claims_a_load_reset(reason))
        .filter(|(name, _)| !drain_resets(name) && !RESET_OUTSIDE_THE_DRAIN.iter().any(|(listed, _)| listed == name))
        .map(|(name, _)| *name)
        .collect();
    assert!(
        unaccounted.is_empty(),
        "NOT_SAVED_BY_DESIGN rows promise a load resets them, but discard_outgoing_session_requests never names them \
         and RESET_OUTSIDE_THE_DRAIN gives no other mechanism (#7230): {unaccounted:#?}",
    );
    let stale: Vec<&str> = RESET_OUTSIDE_THE_DRAIN
        .iter()
        .filter(|(listed, _)| !NOT_SAVED_BY_DESIGN.iter().any(|(name, reason)| name == listed && claims_a_load_reset(reason)))
        .map(|(listed, _)| *listed)
        .collect();
    assert!(stale.is_empty(), "RESET_OUTSIDE_THE_DRAIN lists rows that no longer promise a load reset: {stale:#?}");
}

/// #6085 — the eviction row (`cell_loader::reference_state`) is the third
/// per-placement store beside the save registry and `MUTABLE_DELTA_COLUMNS`,
/// and it drifted twice (GAME-SD-01/02, then SAVE-SD-03): a component added
/// to the live overlay was silently not parked, so it reverted on every cell
/// exit. This pins the partition: every `MUTABLE_DELTA_COLUMNS` entry is
/// either parked in a named `ReferenceState` / `ScriptState` field, carried
/// by the stream snapshot, or on an explicit not-parked list with its
/// reason — so adding a delta column fails here until someone decides.
/// Conversely every parked field must be accounted for by a column.
#[test]
fn every_delta_column_is_parked_or_explicitly_not() {
    /// (delta column, the parked field that carries it).
    const PARKED: &[(&str, &str)] = &[
        ("Inventory", "ReferenceState.inventory"),
        ("EquipmentSlots", "ReferenceState.equipment"),
        ("EquippedWeapon", "ReferenceState.weapon"),
        ("ActorValues", "ReferenceState.actor_values"),
        ("SpellList", "ReferenceState.spells"),
        ("Perks", "ReferenceState.perks"),
        ("ActorControlState", "ReferenceState.control"),
        ("Bleedout", "ReferenceState.bleedout"),
        ("ScriptPackage", "ReferenceState.script_package"),
        ("Dead", "ReferenceState.dead"),
        ("DismemberRecord", "ReferenceState.dismember"),
        ("ActiveMagicEffects", "ReferenceState.magic_effects"),
        ("WeaponDrawn", "ReferenceState.weapon_drawn"),
        ("IgnoreCrime", "ReferenceState.ignore_crime"),
        ("TwoStateActivator", "ScriptState.two_state"),
        ("ScriptVariables", "ScriptState.variables"),
        ("ScriptTimer", "ScriptState.timer"),
        ("RumbleOnActivate", "ScriptState.rumble"),
    ];
    /// (delta column, the `ActorStreamSnapshot` field that carries it). The save load reads each for the
    /// hysteresis ring's references (`park_unresolved_actor_progress`, #7857).
    const STREAM_SNAPSHOT: &[(&str, &str)] = &[
        ("Transform", "position"),
        ("TravelState", "travel_destination"),
        ("Traveled", "traveled"),
        // The terminal marker of a finished escort: without it the escort
        // package re-runs after eviction and fires its PF_ fragments twice.
        ("Escorted", "escorted"),
        // A greeting no package owns (a script's `StartConversation`, the alarm, the rush; #7695).
        ("ForceGreetDirective", "scripted_greet"),
    ];
    /// Parked fields that no delta column maps to.
    const FIELDS_WITHOUT_A_COLUMN: &[&str] = &[
        // Spawn-time derived from `Dead` + `Transform`.
        "ReferenceState.corpse_pose",
        // The pickup tombstone; the live marker is `PickedUp`, not a column.
        "ReferenceState.picked_up",
        // #7824 — how [`restore`] reads the row (laid over the authored state or replacing it); the live
        // marker is `PlacementContentWithheld`, which is re-stamped every cell load.
        "ReferenceState.additions_only",
    ];
    /// Columns deliberately not parked, each with its reason. A row may not
    /// read `UNAUDITED` (#6294): park the column or write the real reason.
    const NOT_PARKED: &[(&str, &str)] = &[
        (
            "WanderState",
            "re-roll on respawn is the intended behaviour (stream-boundary-state-continuity.md)",
        ),
        (
            "LightSource",
            "mutated only by light-controller playback (systems/animation.rs), which is re-derived on respawn",
        ),
        (
            "LightFlicker",
            "mutated only by light_anim flicker playback, which is re-derived on respawn",
        ),
        (
            "CharacterLevel",
            "player progression (combat::grant_experience); the player outlives cell reloads and is never evicted",
        ),
        (
            "LevelUpPoints",
            "player progression; the player outlives cell reloads and is never evicted",
        ),
        (
            "ReadiedSpell",
            "player-scoped (player_cast, spell.ready and the cycle keys); the player outlives cell reloads and is never evicted",
        ),
        (
            "EquippedAmmo",
            "player-scoped (the bow's arrow choice, `inv.equip` on an arrow); the player outlives cell reloads and is never evicted",
        ),
        (
            "SkillUseLevel",
            "player progression (oblivion_skill_use, a skill rank-up); the player outlives cell reloads and is never evicted",
        ),
        (
            "FactionReputation",
            "player-scoped (obscript_effects::adjust_standing, the SDK AddFame/AddInfamy); the player outlives cell reloads and is never evicted",
        ),
        (
            "CharacterIdentity",
            "written only on the player, by the character-creation screens (chargen.rs); the player outlives cell reloads and is never evicted",
        ),
        (
            "TimedRestorations",
            "the only production insert is on the player (inventory/); the player is never evicted",
        ),
        (
            "ActorVitals",
            "stamped on the player once by attach_to_player (never evicted) and on an NPC at spawn from the current index, so a respawned NPC already carries the current key",
        ),
        (
            "GuardState",
            "AI runtime that re-rolls on respawn, as WanderState does",
        ),
        (
            "PatrolState",
            "AI runtime that re-rolls on respawn, as WanderState does",
        ),
        ("CharacterController", "the player outlives cell reloads; never evicted"),
        (
            "Sneaking",
            "M65 — only the player carries the stance (stance::set_sneaking); the player outlives cell reloads and is never evicted",
        ),
        (
            "SpeakingLine",
            "#6944 — a line lasts seconds; a speaker whose cell unloads stops talking, and its line ends with the cell, as conversation does",
        ),
    ];

    let unaudited: Vec<&str> = NOT_PARKED
        .iter()
        .filter(|(_, reason)| reason.trim().eq_ignore_ascii_case("UNAUDITED"))
        .map(|(column, _)| *column)
        .collect();
    assert!(
        unaudited.is_empty(),
        "#6294: `UNAUDITED` is not a reason; park these columns or say why they are not: {unaudited:?}",
    );

    let covered: std::collections::BTreeSet<&str> = PARKED
        .iter()
        .map(|(column, _)| *column)
        .chain(STREAM_SNAPSHOT.iter().map(|(column, _)| *column))
        .chain(NOT_PARKED.iter().map(|(column, _)| *column))
        .collect();
    let expected: std::collections::BTreeSet<&str> =
        MUTABLE_DELTA_COLUMNS.iter().copied().collect();
    assert_eq!(
        covered.len(),
        PARKED.len() + STREAM_SNAPSHOT.len() + NOT_PARKED.len(),
        "a delta column is listed under more than one disposition",
    );
    let undecided: Vec<_> = expected.difference(&covered).collect();
    let stale: Vec<_> = covered.difference(&expected).collect();
    assert!(
        undecided.is_empty() && stale.is_empty(),
        "#6085: MUTABLE_DELTA_COLUMNS and the eviction-row partition disagree. \
         Delta columns with no decision (park them in `ReferenceState`/`ScriptState`, \
         or list them as not parked with a reason): {undecided:?}; \
         partition rows for columns no longer in the list: {stale:?}",
    );
    assert!(
        NOT_PARKED.iter().all(|(_, reason)| !reason.is_empty()),
        "a not-parked column needs a reason"
    );

    // The named parked fields exist, and no parked field is unaccounted for.
    let struct_fields = |source: &str, name: &str| -> Vec<String> {
        let start = source
            .find(&format!("\nstruct {name} {{"))
            .unwrap_or_else(|| panic!("struct {name} moved out of reference_state.rs"));
        let body = &source[start..];
        let body = &body[..body.find("\n}\n").expect("struct body ends")];
        body.lines()
            .filter(|line| line.starts_with("    ") && !line.starts_with("     "))
            .filter(|line| !line.trim_start().starts_with("//"))
            .filter_map(|line| line.trim().split_once(':').map(|(field, _)| field.to_string()))
            .collect()
    };
    let reference_state = include_str!("../cell_loader/reference_state.rs");
    let mut actual: Vec<String> = Vec::new();
    for name in ["ReferenceState", "ScriptState"] {
        actual.extend(
            struct_fields(reference_state, name)
                .into_iter()
                .map(|field| format!("{name}.{field}")),
        );
    }
    for (column, field) in PARKED {
        assert!(actual.iter().any(|a| a == field), "{column} -> {field}: no such parked field");
    }
    let accounted: std::collections::BTreeSet<&str> = PARKED
        .iter()
        .map(|(_, field)| *field)
        .chain(FIELDS_WITHOUT_A_COLUMN.iter().copied())
        .collect();
    let orphan_fields: Vec<_> = actual
        .iter()
        .filter(|field| !accounted.contains(field.as_str()))
        .collect();
    assert!(
        orphan_fields.is_empty(),
        "#6085: parked fields with no delta column or listed reason: {orphan_fields:?}",
    );
    let snapshot_src = include_str!("../cell_loader/stream_snapshot.rs");
    // #7857 — the load side: a reference the reload did not stream back gets the row built from its saved columns.
    let ring_park = snapshot_src
        .split("pub(crate) fn park_unresolved_actor_progress(")
        .nth(1)
        .and_then(|body| body.split("\n}\n").next())
        .expect("the save load's ring park");
    for (column, field) in STREAM_SNAPSHOT {
        assert!(
            snapshot_src.contains(&format!("pub(crate) {field}:")),
            "{column} -> ActorStreamSnapshot.{field}: no such field",
        );
        assert!(
            ring_park.contains(&format!("\"{column}\"")),
            "{column}: the save load's ring park does not read it, so a ring actor's {field} is lost (#7857)",
        );
    }
}

/// #6296 — the schema fingerprint hashes the registered column names in
/// registration order, but the snapshot itself is a name-keyed map: a pure
/// reorder (which #5802's registration-row moves risk with every slice)
/// changes the fingerprint and makes every existing save fail with
/// `SchemaMismatch`, with no data change to explain it. Pinning the value
/// makes that reorder fail here instead of on a player's next load.
///
/// A deliberate column add / remove / rename moves it too: refresh the value
/// in the same change and say why. A move with no column change is an order
/// regression — put the row back where it was.
#[test]
fn the_schema_fingerprint_is_pinned() {
    // Words of power — `KnownWords` joined the registry as a new resource (which words of power the
    // player has obtained), registered after `SkillProgress`.
    // #6759 — `FactionReputation` joined the registry as a new replacing component column (the player's
    // per-REPU fame/infamy), registered after `CharacterLevel`.
    // VATS-LIMB-009 - `DismemberRecord` joined the registry as a new additive component column (the body
    // locations an actor has lost and where its killing blow landed), registered after `FactionReputation`.
    // New Vegas new game — `CharacterIdentity` joined the registry as a new replacing component column (the
    // name, sex and race chosen in character creation), registered after `DismemberRecord`.
    // XCT-LOC-003 (#6852) — `ActorRelocations` joined the registry as a new resource (the space and pose of
    // each actor that has moved out of its home cell), registered after `CreatedReferences`.
    // M65 (SNK-SAVE-001, #6910) — `Sneaking` joined the registry as a new replacing component column (the
    // player's sneak stance), registered after `Dead`.
    // #6944 — `SpeakingLine` joined the registry as a new replacing component column (the line an ObScript
    // `Say` / `SayTo` made an actor say), registered after `ActiveMagicEffects`.
    // OAI-SAVE v133 replaces codecs in place; names and row order are unchanged,
    // so the row-order fingerprint remains the same despite the new wire shapes.
    // M48 GUI-EVT-001 (#6668) — `MenuEventRegistrations` joined the registry as a new resource column
    // (`RegisterForMenuOpenCloseEvent`), registered after `HitRegistrations`.
    // #7050 (OSL-SAVE-001) — `SkillUseLevel` joined the registry as a new replacing component column (the
    // player's Oblivion skill-use level tallies), registered after `CharacterLevel`.
    // BOW-AMM-002 (#7055) — `EquippedAmmo` joined the registry as a new component column (the player's equipped arrow
    // type), registered right after `EquippedWeapon`.
    // PSC-RDY-004 (#7079) — `ReadiedSpell` joined the registry as a new replacing component column (the player's
    // readied spell), registered after `SpellList`.
    // #7228 — `EquippedAmmo` became a replacing column (a saved absence clears the live arrow choice); same name and
    // position, new policy.
    // LMC-ID-007 / LMC-SAV-001 (#6670) — `SessionProfile` joined the registry as a new resource codec column (the
    // profile the save was made with), registered after `CurrentExteriorContext`.
    // LMC Q5 — `StorageUtilValues` (PapyrusUtil StorageUtil's form-keyed values) and `JcHeap` (JContainers' objects)
    // joined the registry as new resource columns, registered after `AliasOverrides`.
    // LMC-SCR-004 — `InputEventRegistrations` (SKSE's and F4SE's key, control and menu registrations) joined the
    // registry as a new resource column, registered after `MenuEventRegistrations`.
    // LMC-SCR-004 — `ModEventRegistrations` (SKSE's mod-event registrations) joined after `InputEventRegistrations`.
    // LMC-SCR-004 — `VmModEventBuilders` (the `ModEvent` handle builders) joined after `ModEventRegistrations`.
    // #7695 — `ForceGreetDirective` (a script's, the alarm's or the rush's greeting) joined the registry as a new
    // component codec column, registered after `CharacterIdentity`.
    // #7811 — `LeveledActorPicks` (the actor each placed leveled-actor reference generated) joined the registry as
    // a new resource column, registered after `PersistentReferenceStates`.
    // #7857 — `StreamStateSnapshots` (evicted actors' package progress) joined the registry as a new resource
    // column, registered after `LeveledActorPicks`.
    const BASELINE_SCHEMA_FINGERPRINT: u64 = 0xa024_72ca_19ab_39d1;
    let actual = build_save_registry().schema_fingerprint();
    assert_eq!(
        actual, BASELINE_SCHEMA_FINGERPRINT,
        "the save schema fingerprint moved (actual={actual:#018x}). If a column was added, \
         removed or renamed, refresh BASELINE_SCHEMA_FINGERPRINT with the reason; if not, a \
         registration row changed position (#5802) and every existing save would be rejected \
         with SchemaMismatch — restore the order"
    );
}
