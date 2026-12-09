//! Texture, sound, mesh and skin diagnostic commands.
//!
//! `tex.missing`, `snd.failed`, `tex.loaded`, `tex.dump`, `mesh.info`, `mesh.cache`,
//! `skin.coverage`, `skin.list`, `skin.dump`.

use super::shared::*;
use crate::components::{MaterialTextureDebugInfo, MaterialTextureHandles, MaterialTextureSource};
use crate::memory_report::dead_textures::{role_is_sampled, RoleGates};
use std::collections::HashSet;

pub(crate) struct TexMissingCommand;
impl ConsoleCommand for TexMissingCommand {
    fn name(&self) -> &str {
        "tex.missing"
    }
    fn description(&self) -> &str {
        "List entities with a fallback texture in ANY material slot (base_color, \
         normal, specular, environment, glow, ...) and their expected paths; \
         ones in roles the shader does not sample for their material are listed \
         apart and not counted (use `tex.missing entities` to sample entity IDs \
         per bucket)"
    }
    fn execute(&self, world: &World, args: &str) -> CommandOutput {
        let want_entities = args.trim().eq_ignore_ascii_case("entities");
        // Taken and released before the queries below, which stay held together.
        let water: HashSet<EntityId> = world
            .query::<byroredux_core::ecs::components::WaterPlane>()
            .map_or_else(HashSet::new, |q| q.iter().map(|(entity, _)| entity).collect());
        let emissive_animated = crate::memory_report::dead_textures::emissive_animated_entities(world);
        let tex_q = world.query::<TextureHandle>();
        let mat_q = world.query::<Material>();
        let (Some(tex_q), Some(mat_q)) = (tex_q, mat_q) else {
            return CommandOutput::line("No TextureHandle or Material components found");
        };

        // Bucket aggregator: "path [slot=role]" → (count, first-N entity IDs).
        // `unsampled` holds the unresolved textures of roles the shader never
        // samples for that entity's material (`memory_report::dead_textures`):
        // listed, but kept out of the missing count, since nothing would draw
        // them had they loaded.
        let mut missing: HashMap<String, (u32, Vec<EntityId>)> = HashMap::new();
        let mut unsampled: HashMap<String, (u32, Vec<EntityId>)> = HashMap::new();
        const ENTITY_SAMPLE_LIMIT: usize = 5;
        let bucket = |into: &mut HashMap<String, (u32, Vec<EntityId>)>, key: String, entity: EntityId| {
            let slot = into.entry(key).or_insert((0, Vec::new()));
            slot.0 += 1;
            if slot.1.len() < ENTITY_SAMPLE_LIMIT {
                slot.1.push(entity);
            }
        };

        for (entity, tex) in tex_q.iter() {
            if tex.0 != 0 {
                continue;
            }
            let mat = mat_q.get(entity);
            let path = mat
                .and_then(|m| m.texture_path.as_deref())
                .or_else(|| mat.and_then(|m| m.material_path.as_deref()));
            // #3558 (RT-12) — bucket by the same canonical key
            // `TextureRegistry` already uses for its real cache, not the
            // raw authored `Material::texture_path` string. Two entities
            // authoring `textures\foo\bar.dds` and `foo/bar.dds` for the
            // same texel are the SAME texture and must count as one
            // bucket, or the "N unique missing textures" total inflates
            // on spelling variance alone.
            let display_path = path
                .map(byroredux_renderer::texture_registry::normalize_path)
                .unwrap_or_else(|| "<no path, no material>".to_string());
            bucket(&mut missing, format!("{display_path}  [slot=base_color]"), entity);
        }

        // #3349 — the loop above sees only `TextureHandle`, the single
        // base-color handle. The documented FNV triage ("chrome / posterized
        // surfaces → run `tex.missing` first") dead-ended whenever the normal,
        // specular, environment or glow slot was the one that fell back: this
        // command reported 0 and the operator had no scene-wide signal, with
        // `mat.dump` (per-entity) the only alternative.
        //
        // Walk the full 26-role `MaterialTextureHandles` set. `MaterialTextureSource`
        // supplies the provenance needed to tell "fell back" from "absent by
        // design": a role the source never authored is `Absent` and is skipped,
        // so an emissive-less wall does not read as a missing glow map.
        if let (Some(handles_q), Some(debug_q)) = (
            world.query::<MaterialTextureHandles>(),
            world.query::<MaterialTextureDebugInfo>(),
        ) {
            for (entity, handles) in handles_q.iter() {
                let Some(debug) = debug_q.get(entity) else {
                    continue;
                };
                let gates = RoleGates::of(
                    mat_q.get(entity),
                    water.contains(&entity),
                    emissive_animated.contains(&entity),
                );
                for ((role, handle), (_, source)) in
                    handles.textures.roles().zip(debug.sources.roles())
                {
                    // base_color is already bucketed above via TextureHandle.
                    if role == "base_color" || *handle != 0 {
                        continue;
                    }
                    if matches!(*source, MaterialTextureSource::Absent) {
                        continue;
                    }
                    let path = debug
                        .paths
                        .roles()
                        .find(|(name, _)| *name == role)
                        .and_then(|(_, p)| p.as_deref());
                    // #3558 (RT-12) — same canonical-key bucketing as the
                    // base_color loop above.
                    let display_path = path
                        .map(byroredux_renderer::texture_registry::normalize_path)
                        .unwrap_or_else(|| "<authored, path not retained>".to_string());
                    let into = if role_is_sampled(role, gates) {
                        &mut missing
                    } else {
                        &mut unsampled
                    };
                    bucket(
                        into,
                        format!("{display_path}  [slot={role}, src={}]", source.label()),
                        entity,
                    );
                }
            }
        }

        // The headline keeps its two forms (`No missing textures` / `N unique
        // missing textures:`): the smoke gates read the count from it.
        let mut lines = if missing.is_empty() {
            vec!["No missing textures — all entities have resolved textures".to_string()]
        } else {
            let mut lines = vec![format!("{} unique missing textures:", missing.len())];
            push_texture_buckets(&mut lines, missing, want_entities);
            lines
        };
        if !unsampled.is_empty() {
            lines.push(format!(
                "{} more unresolved, in roles the shader does not sample for their material (not counted):",
                unsampled.len()
            ));
            push_texture_buckets(&mut lines, unsampled, want_entities);
        }
        CommandOutput::lines(lines)
    }
}

/// The `tex.missing` listing of `buckets`, most-hit first, capped at 50.
fn push_texture_buckets(
    lines: &mut Vec<String>,
    buckets: HashMap<String, (u32, Vec<EntityId>)>,
    want_entities: bool,
) {
    let mut sorted: Vec<_> = buckets.into_iter().collect();
    sorted.sort_by(|a, b| b.1 .0.cmp(&a.1 .0).then_with(|| a.0.cmp(&b.0)));
    for (path, (count, samples)) in sorted.iter().take(50) {
        if want_entities {
            let sample_str = samples
                .iter()
                .map(|e| e.to_string())
                .collect::<Vec<_>>()
                .join(", ");
            lines.push(format!("  {:4}x  {}  [ids: {}]", count, path, sample_str));
        } else {
            lines.push(format!("  {:4}x  {}", count, path));
        }
    }
    if sorted.len() > 50 {
        lines.push(format!("  ... and {} more", sorted.len() - 50));
    }
}

pub(crate) struct SndFailedCommand;
impl ConsoleCommand for SndFailedCommand {
    fn name(&self) -> &str {
        "snd.failed"
    }
    fn description(&self) -> &str {
        "List sounds that failed to decode this session, at load or while streaming, with their paths and reasons"
    }
    fn execute(&self, world: &World, _args: &str) -> CommandOutput {
        let Some(failures) = world.try_resource::<byroredux_audio::SoundFailures>() else {
            return CommandOutput::line("SoundFailures resource not present");
        };
        let entries = failures.entries();
        if entries.is_empty() {
            return CommandOutput::line("No sound failed to decode");
        }

        let mut lines = vec![format!("Sounds that failed to decode ({})", entries.len())];
        lines.extend(
            entries
                .into_iter()
                .map(|(path, reason)| format!("  {path}: {reason}")),
        );
        CommandOutput::lines(lines)
    }
}

#[cfg(test)]
use crate::xwma_fixture;

#[cfg(test)]
mod snd_failed_tests {
    use super::*;
    use byroredux_audio::{
        Frame, SoundFailures, VoiceSoundCache,
        fuz::MAX_PCM_BYTES,
    };

    #[test]
    fn snd_failed_lists_paths_and_reasons() {
        let mut world = World::new();
        let failures = SoundFailures::default();
        let registry = crate::commands::build_command_registry();
        world.insert_resource(failures.clone());
        assert_eq!(
            registry.execute(&world, "snd.failed").lines,
            ["No sound failed to decode"]
        );

        let radio_path = r"sound\fx\mus\radio\long.xwm";
        let over_limit = (MAX_PCM_BYTES / size_of::<Frame>() + 1) as u32;
        let bytes = xwma_fixture::stream(&xwma_fixture::format(1), over_limit);
        assert!(failures.decode(radio_path, bytes).is_none());
        assert!(
            failures
                .decode("sound/fx/broken.xwm", b"RIFF\x04\0\0\0XWMA".to_vec())
                .is_none()
        );
        let mut voices = VoiceSoundCache::with_budget_and_failures(
            VoiceSoundCache::DEFAULT_BUDGET_BYTES,
            failures.clone(),
        );
        assert!(
            voices
                .get_or_load_dialogue("sound/voice/broken.fuz", || Some((b"FUZE".to_vec(), None)))
                .is_none()
        );

        assert_eq!(
            registry.execute(&world, "snd.failed").lines,
            [
                "Sounds that failed to decode (3)".to_owned(),
                "  sound/fx/broken.xwm: invalid xWMA RIFF (missing fmt chunk)".to_owned(),
                format!(
                    "  {radio_path}: xWMA exceeds the static PCM limit ({MAX_PCM_BYTES} bytes)"
                ),
                "  sound/voice/broken.fuz: invalid FUZE container or missing RIFF/XWMA".to_owned(),
            ]
        );
    }
}

pub(crate) struct TexLoadedCommand;
impl ConsoleCommand for TexLoadedCommand {
    fn name(&self) -> &str {
        "tex.loaded"
    }
    fn description(&self) -> &str {
        "Show count and sample of successfully loaded textures"
    }
    fn execute(&self, world: &World, _args: &str) -> CommandOutput {
        let tex_q = world.query::<TextureHandle>();
        let mat_q = world.query::<Material>();
        let (Some(tex_q), Some(mat_q)) = (tex_q, mat_q) else {
            return CommandOutput::line("No TextureHandle or Material components found");
        };

        let mut loaded: HashMap<String, u32> = HashMap::new();
        let mut fallback_count = 0u32;
        for (entity, tex) in tex_q.iter() {
            if tex.0 == 0 {
                fallback_count += 1;
                continue;
            }
            // #3558 (RT-12) — same canonical-key bucketing as
            // `TexMissingCommand`; a texture authored under two spellings
            // must not inflate "N unique loaded textures".
            let key = mat_q
                .get(entity)
                .and_then(|m| m.texture_path.as_deref())
                .map(byroredux_renderer::texture_registry::normalize_path)
                .unwrap_or_else(|| "<no path>".to_string());
            *loaded.entry(key).or_insert(0) += 1;
        }

        let mut lines = vec![format!(
            "{} unique loaded textures, {} entities using fallback",
            loaded.len(),
            fallback_count
        )];
        let mut sorted: Vec<_> = loaded.into_iter().collect();
        sorted.sort_by_key(|e| std::cmp::Reverse(e.1));
        for (path, count) in sorted.iter().take(30) {
            lines.push(format!("  {:4}x  {}", count, path));
        }
        CommandOutput::lines(lines)
    }
}

#[cfg(test)]
mod tex_loaded_tests {
    use super::*;
    use byroredux_core::ecs::World;

    /// #3558 (RT-12) — sibling of
    /// `tex_missing_tests::spelling_variants_of_the_same_texture_collapse_to_one_bucket`:
    /// `tex.loaded`'s own `HashMap<String, u32>` aggregator had the
    /// identical un-normalized-key shape.
    #[test]
    fn spelling_variants_of_the_same_texture_collapse_to_one_bucket() {
        let mut world = World::new();

        let e1 = world.spawn();
        world.insert(e1, TextureHandle(7));
        world.insert(
            e1,
            Material {
                texture_path: Some(r"Textures\Landscape\dirt02.DDS".to_string()),
                ..Default::default()
            },
        );

        let e2 = world.spawn();
        world.insert(e2, TextureHandle(7));
        world.insert(
            e2,
            Material {
                texture_path: Some("landscape/dirt02.dds".to_string()),
                ..Default::default()
            },
        );

        let out = TexLoadedCommand.execute(&world, "").lines.join("\n");
        assert!(
            out.starts_with("1 unique loaded textures, 0 entities using fallback"),
            "two spellings of one texture must report as ONE unique loaded \
             texture, not two; got:\n{out}"
        );
        assert!(
            out.contains("2x  textures/landscape/dirt02.dds"),
            "the collapsed bucket must carry both entities' count; got:\n{out}"
        );
    }
}

/// M39 — texture residency (docs/prd/texture-streaming.md TXS-TEL-001):
/// counts and bytes per state and per **whole** class, resident / peak /
/// retiring / floor bytes, queued changes; with a bindless handle argument,
/// that texture's resident range and wanted mip. Landed promotions,
/// demotions and churn with the hysteresis window, and the last cell load's
/// floor-ready time; the budget, its derivation, evictions and declines.
pub(crate) struct TexResidencyCommand;
impl ConsoleCommand for TexResidencyCommand {
    fn name(&self) -> &str {
        "tex.residency"
    }
    fn description(&self) -> &str {
        "Texture streaming residency: states, bytes, queued promotions (tex.residency [handle|path])"
    }
    fn execute(&self, world: &World, args: &str) -> CommandOutput {
        let Some(t) = world.try_resource::<byroredux_core::ecs::TextureResidencyTelemetry>() else {
            return CommandOutput::line("TextureResidencyTelemetry resource not present");
        };
        let mib = |bytes: u64| bytes as f64 / (1024.0 * 1024.0);
        let arg = args.trim();
        if !arg.is_empty() {
            // A bindless handle number, or an archive path (`textures\\a.dds`).
            let handle = match arg.trim_start_matches('#').parse::<usize>() {
                Ok(handle) => handle,
                Err(_) => {
                    let key = arg.to_ascii_lowercase().replace('/', "\\");
                    match t
                        .paths
                        .iter()
                        .position(|p| p.as_deref().is_some_and(|p| p == key))
                    {
                        Some(handle) => handle,
                        None => {
                            return CommandOutput::error(format!(
                                "tex.residency: '{arg}' is not a bindless handle number or the path of a streamed texture"
                            ))
                        }
                    }
                }
            };
            return match t.per_handle.get(handle) {
                Some(Some([first, floor, mips, wanted, case])) => {
                    let state = if *first == 0 {
                        "full"
                    } else if first == floor {
                        "floor"
                    } else {
                        "partial"
                    };
                    let wanted = match (*wanted, *case) {
                        (u32::MAX, _) => "not yet computed".to_string(),
                        (level, 0) => format!("level {level} (drawn)"),
                        (level, 1) => format!("level {level} (TLAS only)"),
                        (level, _) => format!("level {level} (neither drawn nor in the TLAS)"),
                    };
                    let last_wanted = t.last_wanted_frames.get(handle).copied().unwrap_or(0);
                    CommandOutput::line(format!(
                        "handle {handle}{}: {state}, resident levels [{first}, {mips}) of {mips}, floor from level {floor}, wanted {wanted}, last wanted {} frames ago",
                        t.paths
                            .get(handle)
                            .and_then(|p| p.as_deref())
                            .map_or(String::new(), |p| format!(" ({p})")),
                        t.frame.saturating_sub(last_wanted),
                    ))
                }
                Some(None) => CommandOutput::line(format!(
                    "handle {handle}: not streamable (whole, reserved, or released)"
                )),
                None => CommandOutput::error(format!(
                    "tex.residency: handle {handle} is past the {} slots sampled",
                    t.per_handle.len()
                )),
            };
        }
        let row = |name: &str, (count, bytes): (u64, u64)| {
            format!("  {name:<20} {count:>7}  {:>9.1} MiB", mib(bytes))
        };
        CommandOutput::lines(vec![
            format!("streaming: {}", t.streaming.choice()),
            format!(
                "deficits {}, promotion requests waiting {}",
                t.deficits, t.promotion_requests,
            ),
            format!(
                "landed: {} promotions, {} demotions, churn {} (hysteresis {} frames)",
                t.promotions, t.demotions, t.churn, t.hysteresis_frames,
            ),
            format!(
                "floor reads: {} tail-only, {} whole-file (BSA, loose)",
                t.floors_from_tail, t.floors_from_whole_file,
            ),
            format!(
                "BA2 DX10: {} records resolved, {} read whole for the floor",
                t.dx10_records_resolved, t.floors_dx10_whole_file,
            ),
            format!(
                "last cell load: textures ready in {:.2} ms ({} loads timed)",
                t.floor_ready_ms, t.cell_loads_timed,
            ),
            if t.budget_bytes == 0 {
                "budget: none derived yet".to_string()
            } else {
                format!(
                    "budget {:.1} MiB ({}; capacity {:.1} MiB, non-texture reserve {:.1} MiB), \
                     evictions {}, declines {}, promotion upload cap {:.1} MiB/frame",
                    mib(t.budget_bytes),
                    t.budget_source,
                    mib(t.budget_capacity_bytes),
                    mib(t.budget_reserve_bytes),
                    t.evictions,
                    t.declines,
                    mib(t.promotion_cap_bytes),
                )
            },
            format!(
                "above floors and whole: {:.1} MiB (session peak {:.1}) — the part the budget evicts",
                mib(t.above_floor_bytes),
                mib(t.peak_above_floor_bytes),
            ),
            format!(
                "resident {:.1} MiB (peak {:.1}), retiring {:.1} MiB, floors {:.1} MiB, queued changes {}, reserved {}",
                mib(t.resident_bytes),
                mib(t.peak_resident_bytes),
                mib(t.retiring_bytes),
                mib(t.floor_bytes),
                t.queued_changes,
                t.reserved,
            ),
            row("floor", t.floor),
            row("partial", t.partial),
            row("full", t.full),
            row("whole: cubemap", t.whole_cube),
            row("whole: single level", t.whole_single_level),
            row("whole: chain", t.whole_chain),
        ])
    }
}

pub(crate) struct TexDumpCommand;
impl ConsoleCommand for TexDumpCommand {
    fn name(&self) -> &str {
        "tex.dump"
    }
    fn description(&self) -> &str {
        "Extract one texture from an on-disk archive, decode it, and write \
         a PNG for offline inspection: \
         tex.dump <bsa-path> <texture-path> [out.png]. Menu art \
         (Menus\\...) resolves through the textures\\Menus / Menus80 / \
         Menus50 resolution sets like the menu renderer; `.tex` font \
         atlases decode too."
    }
    fn execute(&self, _world: &World, args: &str) -> CommandOutput {
        let parts = split_quoted_args(args);
        let (Some(archive_path), Some(texture_path)) = (parts.first(), parts.get(1)) else {
            return CommandOutput::error(
                "usage: tex.dump <bsa-path> <texture-path> [out.png] \
                 (quote paths containing spaces)",
            );
        };
        // #5147 — `create_new` refuses to overwrite, but the old default
        // name was not unique: a second bare `tex.dump` failed with
        // "File exists" until the user cleaned texture-dumps/. The default
        // now takes the first free suffix; an explicitly named output keeps
        // the fail-rather-than-clobber contract.
        let out_path = parts
            .get(2)
            .cloned()
            .unwrap_or_else(unique_default_dump_name);

        if !configured_debug_archive(archive_path) {
            return CommandOutput::error(
                "tex.dump: archive must be one of the archives configured at engine startup",
            );
        }
        let Some(out_path) = safe_tex_dump_path(&out_path) else {
            return CommandOutput::error(
                "tex.dump: output must be a filename inside texture-dumps/",
            );
        };

        let archive = match crate::asset_provider::Archive::open(archive_path) {
            Ok(archive) => archive,
            Err(e) => return CommandOutput::error(format!("tex.dump: open '{archive_path}': {e}")),
        };

        let candidates = tex_dump_candidate_keys(texture_path);
        let (hit, bytes) = match candidates
            .iter()
            .find_map(|key| archive.extract_or_warn(key).map(|b| (key.clone(), b)))
        {
            Some(hit) => hit,
            None => {
                return CommandOutput::error(format!(
                    "tex.dump: '{}' not found in '{}' (tried {} keys)",
                    texture_path,
                    archive_path,
                    candidates.len()
                ))
            }
        };

        let is_font_tex = hit.ends_with(".tex");
        let tex = match decode_tex_dump_bytes(&hit, &bytes) {
            Ok(tex) => tex,
            Err(e) => {
                return CommandOutput::error(format!(
                    "tex.dump: '{hit}' ({} bytes): {e}",
                    bytes.len()
                ))
            }
        };

        let mut png = Vec::new();
        let encoder =
            byroredux_renderer::image::codecs::png::PngEncoder::new(std::io::Cursor::new(&mut png));
        if let Err(e) = byroredux_renderer::image::ImageEncoder::write_image(
            encoder,
            &tex.pixels,
            tex.width,
            tex.height,
            byroredux_renderer::image::ExtendedColorType::Rgba8,
        ) {
            return CommandOutput::error(format!("tex.dump: PNG encode: {e}"));
        }
        let mut output = match std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&out_path)
        {
            Ok(file) => file,
            Err(e) => {
                return CommandOutput::error(format!("tex.dump: write '{}': {e}", out_path.display()))
            }
        };
        if let Err(e) = std::io::Write::write_all(&mut output, &png) {
            let _ = std::fs::remove_file(&out_path);
            return CommandOutput::error(format!("tex.dump: write '{}': {e}", out_path.display()));
        }
        CommandOutput::line(format!(
            "tex.dump: {}x{} ({}) -> {} [{}]",
            tex.width,
            tex.height,
            if is_font_tex { "font atlas" } else { "dds" },
            out_path.display(),
            hit
        ))
    }
}

fn configured_debug_archive(path: &str) -> bool {
    let requested = std::path::Path::new(path).canonicalize().ok();
    let args = crate::cli_args::effective_args();
    args.windows(2).any(|pair| {
        crate::cli_args::ARCHIVE_FLAGS.contains(&pair[0].as_str())
            && std::path::Path::new(&pair[1]).canonicalize().ok() == requested
            && requested.is_some()
    })
}

/// #5147 — `tex_dump.png`, `tex_dump_2.png`, … — the first name not
/// already present under `texture-dumps/`. `create_new` still guards the
/// final race; this only keeps the default from colliding with itself.
fn unique_default_dump_name() -> String {
    unique_default_dump_name_in(std::path::Path::new("texture-dumps"))
}

fn unique_default_dump_name_in(root: &std::path::Path) -> String {
    for n in 1u32.. {
        let name = if n == 1 {
            "tex_dump.png".to_string()
        } else {
            format!("tex_dump_{n}.png")
        };
        if !root.join(&name).exists() {
            return name;
        }
    }
    unreachable!("u32 suffix space exhausted")
}

/// A `tex.dump` output under `texture-dumps/`, through the one confined-writer rule (#7182).
fn safe_tex_dump_path(name: &str) -> Option<std::path::PathBuf> {
    byroredux_core::atomic_file::confined_output_path("texture-dumps", name).ok()
}

/// Whitespace split honoring double-quoted segments — archive paths like
/// `Oblivion - Misc.bsa` contain spaces.
fn split_quoted_args(args: &str) -> Vec<String> {
    let mut parts = Vec::new();
    let mut current = String::new();
    let mut in_quotes = false;
    for ch in args.chars() {
        match ch {
            '"' => in_quotes = !in_quotes,
            c if c.is_whitespace() && !in_quotes => {
                if !current.is_empty() {
                    parts.push(std::mem::take(&mut current));
                }
            }
            c => current.push(c),
        }
    }
    if !current.is_empty() {
        parts.push(current);
    }
    parts
}

/// Archive lookup keys for one `tex.dump` texture path, in probe order.
/// Pure function extracted from `TexDumpCommand::execute` so the menu-art
/// candidate resolution — the exact order `extract` is tried in — is
/// unit-testable without an on-disk archive (the `bsa`/`ba2` crates are
/// readers only, so this repo has no synthetic archive fixture; the same
/// constraint the asset-provider tests document).
///
/// The path as given (trimmed, `/` → `\`, lowercased — the BSA keys are
/// authored in mixed case and the menu renderer lowercases its candidates)
/// always probes first; menu art (`Menus\…` / `Menus80\…` / `Menus50\…`)
/// then probes the three resolution-set rewrites `textures\{set}\{rest}`
/// in the menu renderer's own order, so `tex.dump Menus\icons\foo.dds`
/// finds `textures\menus\icons\foo.dds` exactly like the live HUD does.
fn tex_dump_candidate_keys(texture_path: &str) -> Vec<String> {
    let lowered = texture_path.trim().replace('/', "\\").to_lowercase();
    let mut candidates = vec![lowered.clone()];
    if let Some(rest) = lowered
        .strip_prefix("menus\\")
        .or_else(|| lowered.strip_prefix("menus80\\"))
        .or_else(|| lowered.strip_prefix("menus50\\"))
    {
        for set in ["menus", "menus80", "menus50"] {
            candidates.push(format!("textures\\{set}\\{rest}"));
        }
    }
    candidates
}

/// Decode one extracted archive blob — the `.tex`-vs-DDS dispatch half of
/// `TexDumpCommand` (the decode itself is the bounded menuxml decoder:
/// 8192² cap, truncation-checked). Extracted for the same reason as
/// [`tex_dump_candidate_keys`]: the failure an operator sees for garbage
/// or unsupported bytes is part of the command surface.
fn decode_tex_dump_bytes(key: &str, bytes: &[u8]) -> Result<byroredux_menuxml::tex::Rgba8, String> {
    if key.ends_with(".tex") {
        byroredux_menuxml::tex::Rgba8::parse_font_tex(bytes)
            .map_err(|e| format!("font .tex decode: {e}"))
    } else {
        byroredux_menuxml::tex::Rgba8::decode_dds(bytes)
            .ok_or_else(|| "DDS decode (BC1/BC2/BC3 + uncompressed only)".to_string())
    }
}

#[cfg(test)]
mod tex_dump_tests {
    use super::*;
    use byroredux_core::ecs::World;

    #[test]
    fn output_path_is_confined_to_the_dump_directory() {
        assert!(safe_tex_dump_path("../outside.png").is_none());
        assert!(safe_tex_dump_path("/tmp/outside.png").is_none());
        assert!(safe_tex_dump_path("nested/out.png").is_none());
    }

    // ── arg split (ae572745f) ──────────────────────────────────────
    //
    // Archive paths like `Oblivion - Misc.bsa` contain spaces, so the
    // whole point of the quoted split is that a quoted segment stays
    // ONE argument.

    #[test]
    fn quoted_paths_with_spaces_stay_one_argument() {
        assert_eq!(
            split_quoted_args(r#""Oblivion - Misc.bsa" menus\icons\foo.dds"#),
            vec![
                "Oblivion - Misc.bsa".to_string(),
                r"menus\icons\foo.dds".to_string()
            ]
        );
    }

    #[test]
    fn all_three_arguments_may_be_quoted_or_plain() {
        assert_eq!(
            split_quoted_args(
                r#""Skyrim - Textures.bsa" "textures\clutter\pot.dds" "C:\tmp\my dump.png""#
            )
            .len(),
            3,
            "quoted archive, texture and output paths must each split out whole"
        );
        assert_eq!(
            split_quoted_args("foo.bsa bar.dds out.png"),
            vec!["foo.bsa", "bar.dds", "out.png"],
            "the plain whitespace split still works when nothing is quoted"
        );
    }

    #[test]
    fn empty_args_and_unterminated_quote_degrade_without_panicking() {
        assert!(split_quoted_args("").is_empty());
        assert!(split_quoted_args("   ").is_empty());
        assert_eq!(
            split_quoted_args(r#""unterminated.bsa"#),
            vec!["unterminated.bsa"],
            "an unterminated quote keeps its content as one tolerant segment"
        );
    }

    // ── candidate resolution order ─────────────────────────────────

    /// The order `extract` probes in IS the command's resolution
    /// semantics: the literal (normalized) path first, then the menu
    /// renderer's three resolution sets in its own menus → menus80 →
    /// menus50 order.
    #[test]
    fn menu_art_probes_the_resolution_sets_after_the_literal_path() {
        assert_eq!(
            tex_dump_candidate_keys(r"Menus\Icons\Foo.DDS"),
            vec![
                r"menus\icons\foo.dds",
                r"textures\menus\icons\foo.dds",
                r"textures\menus80\icons\foo.dds",
                r"textures\menus50\icons\foo.dds",
            ]
        );
    }

    #[test]
    fn menus80_and_menus50_prefixes_fan_out_to_all_three_sets() {
        for prefix in ["menus80", "menus50"] {
            let keys = tex_dump_candidate_keys(&format!(r"{prefix}\test\bar.dds"));
            assert_eq!(keys.len(), 4, "{prefix} menu art must fan out");
            assert_eq!(keys[0], format!(r"{prefix}\test\bar.dds"));
            assert_eq!(keys[1], r"textures\menus\test\bar.dds");
            assert_eq!(keys[2], r"textures\menus80\test\bar.dds");
            assert_eq!(keys[3], r"textures\menus50\test\bar.dds");
        }
    }

    #[test]
    fn non_menu_paths_and_near_miss_prefixes_probe_only_the_literal_key() {
        assert_eq!(
            tex_dump_candidate_keys(r"Textures\Landscape\Dirt.DDS"),
            vec![r"textures\landscape\dirt.dds"],
            "non-menu art gets exactly one probe — its normalized self"
        );
        assert_eq!(
            tex_dump_candidate_keys("menus/icons/foo.dds")[0],
            r"menus\icons\foo.dds",
            "forward slashes normalise to the archive's backslash convention"
        );
        assert_eq!(
            tex_dump_candidate_keys(r"menus folders\x.dds").len(),
            1,
            "a 'menus' prefix that is not the whole path segment is not menu art"
        );
    }

    // ── decode dispatch (failure path + one success pin) ───────────

    /// Minimal 4×4 DXT1 fixture — the smallest blob the menuxml decoder
    /// accepts (128-byte header + one 8-byte BC1 block): magic, height at
    /// header offset 8, width at 12, `DDPF_FOURCC` + "DXT1", then a black
    /// block. Hand-rolled because the repo has no synthetic archive
    /// fixture and the command's archive half is otherwise untestable.
    fn minimal_dxt1_dds() -> Vec<u8> {
        let mut d = vec![0u8; 128];
        d[0..4].copy_from_slice(b"DDS ");
        d[12..16].copy_from_slice(&4u32.to_le_bytes()); // height
        d[16..20].copy_from_slice(&4u32.to_le_bytes()); // width
        d[80..84].copy_from_slice(&0x4u32.to_le_bytes()); // DDPF_FOURCC
        d[84..88].copy_from_slice(b"DXT1");
        d.extend_from_slice(&[0u8; 8]); // one black BC1 block
        d
    }

    #[test]
    fn garbage_bytes_fail_decode_with_the_operator_message() {
        let err = decode_tex_dump_bytes(r"menus\icons\junk.dds", &[0xFFu8; 64])
            .expect_err("garbage must not decode as DDS");
        assert!(err.contains("DDS decode"), "got: {err}");

        let tex_err = decode_tex_dump_bytes(r"menus\fonts\junk.tex", b"not a tex atlas")
            .expect_err("garbage must not decode as a font atlas");
        assert!(tex_err.contains("font .tex decode"), "got: {tex_err}");

        let mut truncated = minimal_dxt1_dds();
        truncated.truncate(130);
        assert!(
            decode_tex_dump_bytes("menus\\icons\\cut.dds", &truncated).is_err(),
            "a payload-truncated DDS must fail, not panic"
        );
    }

    #[test]
    fn minimal_dds_decodes_through_the_same_dispatch() {
        // Success pin: proves the failure test above is about blob
        // content, not about the dispatch being wired shut.
        let tex = decode_tex_dump_bytes(r"menus\icons\ok.dds", &minimal_dxt1_dds())
            .expect("the minimal fixture must decode");
        assert_eq!((tex.width, tex.height), (4, 4));
        assert_eq!(tex.pixels.len(), 4 * 4 * 4);
        assert_eq!(&tex.pixels[0..4], &[0, 0, 0, 255], "black opaque block");
    }

    // ── command-surface failure paths through `execute` ────────────

    #[test]
    fn missing_arguments_report_usage() {
        let world = World::new();
        let out = TexDumpCommand.execute(&world, "");
        assert!(
            out.lines[0].starts_with("Error: usage: tex.dump"),
            "{:?}",
            out.lines
        );
        let out = TexDumpCommand.execute(&world, "only-archive.bsa");
        assert!(
            out.lines[0].contains("usage: tex.dump"),
            "one argument is also insufficient: {:?}",
            out.lines
        );
    }

    #[test]
    fn unconfigured_archive_is_rejected_before_opening() {
        let world = World::new();
        let out = TexDumpCommand.execute(
            &world,
            "tex-dump-tests-definitely-missing-8a6f.bsa menus\\icons\\foo.dds",
        );
        let line = out.lines.join("\n");
        assert!(
            line.contains("archive must be one of the archives configured at engine startup"),
            "unconfigured paths must be rejected before archive IO: {line}"
        );
    }
}

pub(crate) struct MeshInfoCommand;
impl ConsoleCommand for MeshInfoCommand {
    fn name(&self) -> &str {
        "mesh.info"
    }
    fn description(&self) -> &str {
        "Show mesh/texture/material/transform/parent/FormID for an entity: mesh.info [entity_id|.] (default: the prid selection)"
    }
    fn execute(&self, world: &World, args: &str) -> CommandOutput {
        // A bare `mesh.info` reads the `prid` selection, as step 3 of the
        // geometry-defect triage workflow runs it.
        let token = match args.trim() {
            "" => ".",
            tok => tok,
        };
        let id = match resolve_console_entity(world, token) {
            Ok(v) => v,
            Err(e) => return CommandOutput::line(format!("Usage: mesh.info [entity_id|.] — {e}")),
        };
        let name = resolve_entity_name(world, id);
        let mut lines = vec![match &name {
            Some(n) => format!("Entity {} ({}):", id, n),
            None => format!("Entity {}:", id),
        }];

        // Local Transform: translation / Euler-from-quat (degrees) / scale.
        // Euler is for human reading only — the canonical rotation is the
        // quat. `quat_yup_to_euler_zup` is the exact inverse of the shipping
        // REFR conversion, so on a placement root this prints the Z-up
        // `DATA` triple FNVEdit / the CK show for that REFR (#6322). A glam
        // `to_euler` on the Y-up quat would report angles about the engine's
        // axes instead: a pure heading `rz` read back as `ry = -rz`.
        if let Some(t) = world.get::<Transform>(id) {
            let (rx, ry, rz) = byroredux_core::math::coord::quat_yup_to_euler_zup(t.rotation);
            lines.push(format!(
                "  Transform.local:   pos ({:>+8.2},{:>+8.2},{:>+8.2})",
                t.translation.x, t.translation.y, t.translation.z
            ));
            lines.push(format!(
                "                     rot (deg, REFR DATA convention) rx={:>+7.2}  ry={:>+7.2}  rz={:>+7.2}",
                rx.to_degrees(),
                ry.to_degrees(),
                rz.to_degrees()
            ));
            lines.push(format!(
                "                     scale {:.3}  (uniform)",
                t.scale
            ));
        } else {
            lines.push("  Transform.local:   (none)".to_string());
        }
        if let Some(gt) = world.get::<GlobalTransform>(id) {
            lines.push(format!(
                "  Transform.global:  pos ({:>+8.2},{:>+8.2},{:>+8.2})",
                gt.translation.x, gt.translation.y, gt.translation.z
            ));
        } else {
            lines.push("  Transform.global:  (none)".to_string());
        }

        // Parent chain walk → first FormIdComponent up the tree. The
        // FormID is attached only at the REFR placement_root by
        // spawn.rs:183 (#1212), so a mesh-sub-entity must walk up
        // through its BSFadeNode / NiNode parents to find it.
        let mut chain: Vec<EntityId> = vec![id];
        let mut current = id;
        let mut found_form: Option<byroredux_core::form_id::FormId> = None;
        if let Some(fid) = world.get::<FormIdComponent>(current) {
            found_form = Some(fid.0);
        }
        // Cap the walk to guard against a hypothetical cyclic parent
        // (would indicate a deeper invariant bug we'd want to surface).
        for _ in 0..32 {
            let Some(parent) = world.get::<Parent>(current).map(|p| p.0) else {
                break;
            };
            chain.push(parent);
            if found_form.is_none()
                && let Some(fid) = world.get::<FormIdComponent>(parent) {
                    found_form = Some(fid.0);
                }
            current = parent;
        }
        if chain.len() > 1 {
            let chain_str = chain
                .iter()
                .map(|e| e.to_string())
                .collect::<Vec<_>>()
                .join(" -> ");
            lines.push(format!("  Parent chain:      {}", chain_str));
        } else {
            lines.push("  Parent chain:      (root, no Parent component)".to_string());
        }
        match found_form {
            Some(fid) => {
                // Resolve runtime FormId → plugin-local FormIdPair via
                // the FormIdPool resource. The `LocalFormId(u32)` is the
                // 24-bit FNVEdit / xEdit handle the user can paste into
                // those tools. PluginId is content-addressed (UUID v5
                // of the filename), so we surface it as a 32-bit prefix
                // for at-a-glance disambiguation between masters.
                if let Some(pool) = world.try_resource::<byroredux_core::form_id::FormIdPool>() {
                    if let Some(pair) = pool.resolve(fid) {
                        let plugin_prefix = (pair.plugin.0 >> 96) as u32;
                        lines.push(format!(
                            "  REFR FormID:       0x{:06X}  (plugin uuid hi32 = 0x{:08X})",
                            pair.local.0 & 0x00FF_FFFF,
                            plugin_prefix
                        ));
                    } else {
                        lines.push("  REFR FormID:       <unresolved in FormIdPool>".to_string());
                    }
                } else {
                    lines.push("  REFR FormID:       <FormIdPool resource missing>".to_string());
                }
            }
            None => lines.push("  REFR FormID:       (none found in parent chain)".to_string()),
        }

        if let Some(mh) = world.get::<MeshHandle>(id) {
            lines.push(format!("  MeshHandle:        {}", mh.0));
        } else {
            lines.push("  MeshHandle:        (none)".to_string());
        }
        if let Some(th) = world.get::<TextureHandle>(id) {
            lines.push(format!(
                "  TextureHandle:     {}{}",
                th.0,
                if th.0 == 0 { " (FALLBACK)" } else { "" }
            ));
        } else {
            lines.push("  TextureHandle:     (none)".to_string());
        }
        if let Some(mat) = world.get::<Material>(id) {
            lines.push(format!(
                "  texture_path:      {}",
                mat.texture_path.as_deref().unwrap_or("(none)")
            ));
            lines.push(format!(
                "  material_path:     {}",
                mat.material_path.as_deref().unwrap_or("(none)")
            ));
            lines.push(format!(
                "  normal_map:        {}",
                mat.normal_map.as_deref().unwrap_or("(none)")
            ));
            lines.push(format!(
                "  glow_map:          {}",
                mat.glow_map.as_deref().unwrap_or("(none)")
            ));
            lines.push(format!(
                "  detail/gloss/dark: {}/{}/{}",
                if mat.detail_map.is_some() { "set" } else { "-" },
                if mat.gloss_map.is_some() { "set" } else { "-" },
                if mat.dark_map.is_some() { "set" } else { "-" },
            ));
            let lut_handle = world
                .get::<MaterialTextureHandles>(id)
                .map(|handles| handles.textures.greyscale_lut.to_string())
                .unwrap_or_else(|| "(none)".to_string());
            lines.push(format!(
                "  greyscale LUT:     {} (handle {})",
                mat.greyscale_texture.as_deref().unwrap_or("(none)"),
                lut_handle,
            ));
            // Material kind / shader-type enum (0 = Default lit, 1 = Envmap,
            // 2 = Glow, … 20 vanilla; 100+ synthesized for GLASS / FX).
            // Critical for diagnosing "what shader path did this take?" —
            // an entity with material_kind=0 + no texture is a different
            // bug class from an entity with material_kind=20 + no texture.
            lines.push(format!("  material_kind:     {}", mat.material_kind));
            // PBR convergence ground-truth (canonical-material pass).
            // `metalness` / `roughness` are now resolved canonical
            // scalars (BGSM-authored or keyword-classified, fully
            // resolved once at `translate_material` — no render-time
            // fallback). Showing them alongside the legacy `glossiness`
            // input lets the per-game material-divergence sweep read the
            // convention each game produces, with the materials BA2
            // loaded (so FO4/Skyrim BGSM values appear).
            lines.push(format!(
                "  pbr metal/rough/gloss: {:.2} / {:.2} / {:.0}",
                mat.metalness, mat.roughness, mat.glossiness,
            ));
            lines.push(format!(
                "  alpha (val/test):  {:.2} / test={} (thr={:.2}, func={})",
                mat.alpha, mat.alpha_test, mat.alpha_threshold, mat.alpha_test_func
            ));
            lines.push(format!(
                "  emissive (mult/color): {:.2} / [{:.2},{:.2},{:.2}]",
                mat.emissive_mult,
                mat.emissive_color[0],
                mat.emissive_color[1],
                mat.emissive_color[2],
            ));
            // Effect-shader flags + env_map_scale + vertex_color_mode all
            // tell us what *kind* of material this is even if no texture
            // path resolved. A non-zero effect_shader_flags or non-default
            // vertex_color_mode strongly hints at which importer path
            // populated the (empty-path) Material.
            lines.push(format!(
                "  effect_flags / env / vcm: 0x{:08X} / {:.2} / {}",
                mat.effect_shader_flags, mat.env_map_scale, mat.vertex_color_mode
            ));
        } else {
            lines.push("  Material:          (none)".to_string());
        }
        if let Some(emitter) = world.get::<ParticleEmitter>(id) {
            lines.push(format!(
                "  ParticleEmitter:   texture={} live={}/{} blend={}/{}",
                emitter.texture_path.as_deref().unwrap_or("(none)"),
                emitter.particles.len(),
                emitter.max_particles,
                emitter.src_blend,
                emitter.dst_blend,
            ));
            lines.push(format!(
                "                     color [{:.2},{:.2},{:.2},{:.2}] -> [{:.2},{:.2},{:.2},{:.2}], size {:.2} -> {:.2}",
                emitter.start_color[0],
                emitter.start_color[1],
                emitter.start_color[2],
                emitter.start_color[3],
                emitter.end_color[0],
                emitter.end_color[1],
                emitter.end_color[2],
                emitter.end_color[3],
                emitter.start_size,
                emitter.end_size,
            ));
        }
        // Marker components — these tell us what category of render path
        // the entity routes through. A bare "no Material" entity that
        // *also* carries AlphaBlend or TwoSided proves an importer arm
        // populated some of the shape but not the texture/material.
        let mut markers: Vec<String> = Vec::new();
        if let Some(ab) = world.get::<AlphaBlend>(id) {
            markers.push(format!(
                "AlphaBlend(src={}, dst={})",
                ab.src_blend, ab.dst_blend
            ));
        }
        if world.get::<TwoSided>(id).is_some() {
            markers.push("TwoSided".to_string());
        }
        if world.get::<IsFxMesh>(id).is_some() {
            markers.push("IsFxMesh".to_string());
        }
        if let Some(rl) = world.get::<RenderLayer>(id) {
            markers.push(format!("RenderLayer({:?})", *rl));
        }
        if let Some(sf) = world.get::<SceneFlags>(id) {
            markers.push(format!("SceneFlags(0x{:08X})", sf.0));
        }
        if let Some(dt) = world.get::<DoorTeleport>(id) {
            markers.push(format!("DoorTeleport(→0x{:08X})", dt.destination_form_id));
        }
        if markers.is_empty() {
            lines.push("  Markers:           (none)".to_string());
        } else {
            lines.push(format!("  Markers:           {}", markers.join(", ")));
        }
        // Aux-component detection. Entities that have a Transform but no
        // MeshHandle look like "orphans" in the basic dump above — but
        // many of them are load-bearing collision shapes, light sources,
        // or particle emitters spawned by the cell loader. Surface their
        // presence explicitly so they stop looking like ghosts.
        let mut aux: Vec<&'static str> = Vec::new();
        if world.get::<CollisionShape>(id).is_some() {
            aux.push("CollisionShape");
        }
        if world.get::<RigidBodyData>(id).is_some() {
            aux.push("RigidBodyData");
        }
        if world.get::<LightSource>(id).is_some() {
            aux.push("LightSource");
        }
        if world.get::<ParticleEmitter>(id).is_some() {
            aux.push("ParticleEmitter");
        }
        if world.get::<SkinnedMesh>(id).is_some() {
            aux.push("SkinnedMesh");
        }
        if aux.is_empty() {
            lines.push("  Aux components:    (none)".to_string());
        } else {
            lines.push(format!("  Aux components:    {}", aux.join(", ")));
        }
        CommandOutput::lines(lines)
    }
}
/// `mesh.cache` — inspect the process-lifetime NIF import cache.
/// Reports cache size, parsed/failed counts, and lifetime hit rate.
/// `mesh.cache failed` enumerates every cached path whose parse
/// returned `None` — the source of "N failed" in the stats line.
/// See [`crate::cell_loader::NifImportRegistry`] / #381.
pub(crate) struct MeshCacheCommand;
impl ConsoleCommand for MeshCacheCommand {
    fn name(&self) -> &str {
        "mesh.cache"
    }
    fn description(&self) -> &str {
        "Show NIF import cache stats. `mesh.cache failed` lists every failed-parse path."
    }
    fn execute(&self, world: &World, args: &str) -> CommandOutput {
        let Some(reg) = world.try_resource::<crate::cell_loader::NifImportRegistry>() else {
            return CommandOutput::line("NifImportRegistry resource not present");
        };
        if args.trim().eq_ignore_ascii_case("failed") {
            // Enumerate every cache entry whose value is `None` (negative
            // cache — parse returned None). The cache HashMap iteration
            // order is unspecified; sort the result so successive runs
            // produce comparable output.
            let mut failed: Vec<&str> = reg
                .core
                .cache
                .iter()
                .filter(|(_, v)| v.is_none())
                .map(|(k, _)| k.as_str())
                .collect();
            failed.sort_unstable();
            if failed.is_empty() {
                return CommandOutput::line("No failed NIF parses in cache.");
            }
            let mut lines = vec![format!("{} failed-parse paths:", failed.len())];
            for path in &failed {
                lines.push(format!("  {}", path));
            }
            return CommandOutput::lines(lines);
        }
        let cap_str = if reg.max_entries() == 0 {
            "unlimited (set BYRO_NIF_CACHE_MAX=N to enable LRU)".to_string()
        } else {
            format!("{} (LRU eviction)", reg.max_entries())
        };
        CommandOutput::lines(vec![
            "NIF import cache:".to_string(),
            format!(
                "  entries:       {} ({} parsed, {} failed)",
                reg.len(),
                reg.core.parsed_count(),
                reg.core.failed_count(),
            ),
            format!("  capacity:      {}", cap_str),
            format!("  lifetime hits: {}", reg.core.hits()),
            format!("  lifetime miss: {}", reg.core.misses()),
            format!("  evictions:     {}", reg.evictions),
            format!("  hit rate:      {:.1}%", reg.hit_rate_pct()),
            "  (use `mesh.cache failed` to list failed-parse paths)".to_string(),
        ])
    }
}
/// `skin.coverage` — print last frame's skinned-mesh BLAS coverage
/// snapshot.
///
/// Closes the "skinned BLAS coverage" observability gap: until this
/// command, there was no way to confirm whether *every* visible
/// skinned entity got a pre-skin + BLAS refit this frame. The
/// green-bar is `refits_succeeded + dispatches_skipped ==
/// dispatches_total && slots_failed == 0` (printed as `coverage: full` /
/// `coverage: PARTIAL`); an entity skipped as unchanged (#1195) needs no
/// refit, so it counts as covered (#7711).
///
/// Read after spawning a multi-NPC cell (FNV `GSDocMitchellHouse`,
/// SSE `WhiterunBanneredMare`, FO4 `MedTekResearch01`) to verify the
/// equip-pipeline NPCs reach the RT path. A drop in `refits_succeeded` plus
/// `dispatches_skipped` relative to `dispatches_total` flags a regression somewhere between
/// the visible-entity stream (`build_render_data`) and the per-frame
/// refit (`draw_frame`).
pub(crate) struct SkinCoverageCommand;
impl ConsoleCommand for SkinCoverageCommand {
    fn name(&self) -> &str {
        "skin.coverage"
    }
    fn description(&self) -> &str {
        "Show last-frame skinned BLAS coverage (dispatches / first-sight / refit)"
    }
    fn execute(&self, world: &World, _args: &str) -> CommandOutput {
        let Some(cov) = world.try_resource::<SkinCoverageStats>() else {
            return CommandOutput::line("SkinCoverageStats resource not present");
        };
        let mut lines = vec!["Skinned BLAS coverage (last frame):".to_string()];
        lines.push(format!(
            "  dispatches_total       = {}  (visible skinned entities)",
            cov.dispatches_total,
        ));
        lines.push(format!(
            "  dispatches_skipped     = {}  (#1194 — bone palette unchanged; \
             dispatch elided. PERF-DIM7-01 is the first consumer)",
            cov.dispatches_skipped,
        ));
        lines.push(format!(
            "  slots_active           = {} / {}  (pool {:.0}% full)",
            cov.slots_active,
            cov.slot_pool_capacity,
            if cov.slot_pool_capacity == 0 {
                0.0
            } else {
                100.0 * cov.slots_active as f64 / cov.slot_pool_capacity as f64
            },
        ));
        lines.push(format!(
            "  slots_failed           = {}  (suppressed until LRU eviction)",
            cov.slots_failed,
        ));
        lines.extend(crate::cell_loader::skinned_placement::coverage_lines(world));
        lines.push(format!(
            "  bind_inverse_upload_failures = {}  (#4049 — cumulative, no reset; \
             the #3569 requeue retries every frame until it succeeds, so the log \
             for this is one-shot)",
            cov.bind_inverse_upload_failures,
        ));
        lines.push(format!(
            "  morph_slots            = {}  (per-entity weight buffers)",
            cov.morph_slots,
        ));
        lines.push(format!(
            "  morph_bytes            = {}  (shared deltas + entity weights)",
            cov.morph_bytes,
        ));
        lines.push(format!(
            "  first_sight_attempted  = {}",
            cov.first_sight_attempted,
        ));
        lines.push(format!(
            "  first_sight_succeeded  = {}",
            cov.first_sight_succeeded,
        ));
        lines.push(format!(
            "  refits_attempted       = {}",
            cov.refits_attempted,
        ));
        lines.push(format!(
            "  refits_succeeded       = {}",
            cov.refits_succeeded,
        ));
        // #7150 — the work the two GPU brackets below measured, so each can
        // be read as a rate. Same frame as the counters; the brackets are
        // fence-lagged, so take rates from a steady scene, not one frame.
        lines.push(format!(
            "  dispatch_vertices      = {}  (skinned this frame)",
            cov.dispatch_vertices,
        ));
        lines.push(format!(
            "  refit_triangles        = {}  (BLAS-refit this frame)",
            cov.refit_triangles,
        ));
        // #2803 — CPU-side cost of driving the whole skinned chain
        // (dispatch + first-sight builds + refits + eviction). Same
        // frame as the counters above, unlike the fence-lagged GPU
        // timers below; a large value here with small GPU brackets
        // means the host recording, not the device, is the cost.
        lines.push(format!(
            "  cpu_skin_chain_ms      = {:.3}  (host: dispatch + builds + refits + eviction)",
            cov.cpu_skin_chain_ms,
        ));
        // #1194 — per-pass GPU timer. #2821: `n/a` where the bracket did
        // not fire this snapshot (skinned chain skipped, TAA disabled, first
        // pipelined cycle not yet complete, or the driver lacks
        // `timestampComputeAndGraphics`); a printed number is a bracket that
        // genuinely ran and measured that time.
        let ms = |value: f32, active: bool| format_gpu_bracket_ms(value, active, 3);
        lines.push(format!(
            "  gpu_skin_dispatch_ms   = {}",
            ms(cov.gpu_skin_dispatch_ms, cov.gpu_skin_dispatch_active),
        ));
        lines.push(format!(
            "  gpu_skin_palette_ms    = {}",
            ms(cov.gpu_skin_palette_ms, cov.gpu_skin_palette_active),
        ));
        lines.push(format!(
            "  gpu_skin_blas_refit_ms = {}",
            ms(cov.gpu_skin_blas_refit_ms, cov.gpu_skin_blas_refit_active),
        ));
        lines.push(format!(
            "  gpu_taa_ms             = {}",
            ms(cov.gpu_taa_ms, cov.gpu_taa_active),
        ));
        lines.push(format!(
            "  gpu_upscale_ms         = {}",
            ms(cov.gpu_upscale_ms, cov.gpu_upscale_active),
        ));
        if cov.dispatches_total == 0 {
            lines.push("  coverage: n/a (no skinned entities this frame)".to_string());
        } else if cov.fully_covered() {
            lines.push("  coverage: full".to_string());
        } else {
            lines.push(format!(
                "  coverage: PARTIAL — {} of {} visible skinned entities missed this frame",
                cov.missed(),
                cov.dispatches_total,
            ));
        }
        if !cov.failed_entity_ids.is_empty() {
            let sample: Vec<String> = cov
                .failed_entity_ids
                .iter()
                .map(|id| id.to_string())
                .collect();
            lines.push(format!(
                "  failed_entity_ids (sample): [{}]",
                sample.join(", "),
            ));
        }
        CommandOutput::lines(lines)
    }
}
/// `skin.list` — enumerate every entity carrying [`SkinnedMesh`].
///
/// Companion to [`SkinDumpCommand`] (#841): operators run `skin.list`
/// to find the entity_id of the actor whose body is misrendering, then
/// `skin.dump <id>` to inspect its palette.
pub(crate) struct SkinListCommand;
impl ConsoleCommand for SkinListCommand {
    fn name(&self) -> &str {
        "skin.list"
    }
    fn description(&self) -> &str {
        "List all SkinnedMesh entities (id, bone_count, skeleton_root, name)"
    }
    fn execute(&self, world: &World, _args: &str) -> CommandOutput {
        let Some(skin_q) = world.query::<SkinnedMesh>() else {
            return CommandOutput::line("No SkinnedMesh components found");
        };
        // Name before StringPool — matches `resolve_entity_name`'s order
        // for this pair (#313).
        let name_q = world.query::<Name>();
        let pool = world.try_resource::<StringPool>();
        let mut lines = vec![format!("{} skinned mesh entities:", skin_q.len())];
        lines.push(format!(
            "  {:>8}  {:>5}  {:>13}  name",
            "entity", "bones", "skeleton_root"
        ));
        let mut rows: Vec<(u32, usize, Option<u32>, String)> = Vec::new();
        for (entity, skin) in skin_q.iter() {
            let name = name_q
                .as_ref()
                .and_then(|q| q.get(entity))
                .and_then(|n| pool.as_ref().and_then(|p| p.resolve(n.0)))
                .map(|s| s.to_string())
                .unwrap_or_else(|| "(no Name)".to_string());
            rows.push((entity, skin.bones.len(), skin.skeleton_root, name));
        }
        rows.sort_by_key(|r| r.0);
        for (entity, bone_count, root, name) in rows {
            let root_str = match root {
                Some(r) => format!("{}", r),
                None => "(none)".to_string(),
            };
            lines.push(format!(
                "  {:>8}  {:>5}  {:>13}  {}",
                entity, bone_count, root_str, name
            ));
        }
        CommandOutput::lines(lines)
    }
}
/// `skin.dump <entity_id>` — dump per-bone palette state for one
/// skinned mesh entity. Phase 1b.x diagnostic for the body-spike
/// artifact (#841): for each bone slot, prints its resolved entity,
/// `Name`, current `GlobalTransform`, baked `bind_inverse`, and the
/// composed palette matrix `world × bind_inverse`. Decomposition
/// (translation + rotation as quat + scale) is the readable form;
/// full 16-float matrices follow on continuation lines so a
/// hand-computation against `skinning_e2e`'s working baseline can
/// pinpoint the diverging slot.
///
/// Pairs with the [`SKIN_DROPOUT_DUMPED`] Once-gated warn at
/// `render.rs:348` — that path emits a one-shot `(slot, was_None)`
/// summary; this command emits the full palette on demand.
///
/// Lock pattern: read-only on `SkinnedMesh` + `GlobalTransform` +
/// `Name` (matches `animation_system`'s declared accesses), so safe
/// to invoke from the debug-server CLI mid-frame.
///
/// `[`SKIN_DROPOUT_DUMPED`]: crate::render::SKIN_DROPOUT_DUMPED
pub(crate) struct SkinDumpCommand;
impl ConsoleCommand for SkinDumpCommand {
    fn name(&self) -> &str {
        "skin.dump"
    }
    fn description(&self) -> &str {
        "Dump per-bone palette for one entity: skin.dump <entity_id> (#841)"
    }
    fn execute(&self, world: &World, args: &str) -> CommandOutput {
        let entity: u32 = match args.trim().parse() {
            Ok(v) => v,
            Err(_) => return CommandOutput::line("Usage: skin.dump <entity_id>"),
        };
        // #3648 — snapshot and DROP the `SkinnedMesh` guard before calling
        // `format_skin_dump`. Binding the `ComponentRef` through `let ...
        // else` kept the read guard live for the whole function, and the
        // formatter acquires `GlobalTransform` (plus `Name` and
        // `StringPool`) per bone underneath it — `SkinnedMesh ->
        // GlobalTransform`, the inverse of `docs/engine/ecs.md`'s canonical
        // order, and the exact inversion #2388 fixed in the debug-server
        // sibling `eval_inspect_skinned_mesh` while missing this one.
        // `make_world_bound_propagation_system` records the forward edge
        // every frame, so with `BYRO_LOCK_ORDER_CHECK=1` the two together
        // closed a cycle and aborted whichever landed second.
        let Some(skin): Option<SkinnedMesh> =
            world.get::<SkinnedMesh>(entity).map(|skin| skin.clone())
        else {
            return CommandOutput::line(format!("Entity {} has no SkinnedMesh component", entity));
        };
        let lines = format_skin_dump(world, entity, &skin);
        CommandOutput::lines(lines)
    }
}

#[cfg(test)]
mod tex_missing_tests {
    use super::*;
    use crate::components::{
        MaterialTextureDebugInfo, MaterialTextureHandles, MaterialTextureSource,
    };
    use byroredux_core::ecs::World;
    use byroredux_nif::import::MaterialTextureSet;

    fn handles(set: MaterialTextureSet<u32>) -> MaterialTextureHandles {
        MaterialTextureHandles {
            textures: set,
            normal_has_alpha: false,
            // #4423 — synthetic paths bind no tint texture; see the field doc.
            tint_has_alpha: false,
            parallax_height_scale: 0.04,
            parallax_max_passes: 4.0,
        }
    }

    /// #3349 — a fallback in a NON-base-color slot must be reported.
    ///
    /// Pre-fix `tex.missing` iterated `TextureHandle` only (the single
    /// base-color handle), so an entity whose base color resolved but whose
    /// normal map fell back reported "No missing textures" — dead-ending the
    /// documented "chrome / posterized → run tex.missing first" FNV triage.
    #[test]
    fn reports_fallback_in_non_base_color_slot() {
        let mut world = World::new();
        let e = world.spawn();
        // Base color resolved (handle 5); normal fell back (handle 0).
        world.insert(e, TextureHandle(5));
        world.insert(e, Material::default());
        let set = MaterialTextureSet::<u32> {
            base_color: 5,
            ..Default::default()
        };
        world.insert(e, handles(set));
        let paths = MaterialTextureSet::<Option<String>> {
            normal: Some("textures/wall_n.dds".to_string()),
            ..Default::default()
        };
        let sources = MaterialTextureSet::<MaterialTextureSource> {
            base_color: MaterialTextureSource::NifTextureSet,
            normal: MaterialTextureSource::NifTextureSet,
            ..Default::default()
        };
        world.insert(
            e,
            MaterialTextureDebugInfo {
                paths,
                sources,
                clamp_mode: 0,
                opacity_held: None,
                pbr_sources: [None; 2],
            },
        );

        let out = TexMissingCommand.execute(&world, "").lines.join("\n");
        assert!(
            out.contains("textures/wall_n.dds") && out.contains("slot=normal"),
            "a fallen-back normal map must be reported scene-wide; got:\n{out}"
        );
    }

    /// A role the source never authored is `Absent`, not a fallback — an
    /// emissive-less wall must not read as a missing glow map. This is what
    /// makes the widened walk usable rather than 26x noisier.
    #[test]
    fn absent_by_design_roles_are_not_reported() {
        let mut world = World::new();
        let e = world.spawn();
        world.insert(e, TextureHandle(5));
        world.insert(e, Material::default());
        let set = MaterialTextureSet::<u32> {
            base_color: 5,
            ..Default::default()
        };
        world.insert(e, handles(set));
        // Every non-base role is handle 0 AND Absent — nothing fell back.
        let sources = MaterialTextureSet::<MaterialTextureSource> {
            base_color: MaterialTextureSource::NifTextureSet,
            ..Default::default()
        };
        world.insert(
            e,
            MaterialTextureDebugInfo {
                paths: MaterialTextureSet::<Option<String>>::default(),
                sources,
                clamp_mode: 0,
                opacity_held: None,
                pbr_sources: [None; 2],
            },
        );

        let out = TexMissingCommand.execute(&world, "").lines.join("\n");
        assert!(
            out.contains("No missing textures"),
            "roles absent by design must not be reported as missing; got:\n{out}"
        );
    }

    /// SMM-OBS-002 — an opacity texture that did not load is named by its
    /// role (it shades as Absent, SMM-SRC-011).
    #[test]
    fn a_missing_opacity_texture_is_reported_under_its_role() {
        let mut world = World::new();
        let e = world.spawn();
        world.insert(e, TextureHandle(5));
        world.insert(e, Material::default());
        world.insert(
            e,
            handles(MaterialTextureSet::<u32> {
                base_color: 5,
                ..Default::default()
            }),
        );
        world.insert(
            e,
            MaterialTextureDebugInfo {
                paths: MaterialTextureSet::<Option<String>> {
                    opacity: Some("textures/leaf_opacity.dds".to_string()),
                    ..Default::default()
                },
                sources: MaterialTextureSet::<MaterialTextureSource> {
                    opacity: MaterialTextureSource::Mat,
                    ..Default::default()
                },
                clamp_mode: 0,
                opacity_held: None,
                pbr_sources: [None; 2],
            },
        );

        let out = TexMissingCommand.execute(&world, "").lines.join("\n");
        assert!(
            out.contains("textures/leaf_opacity.dds  [slot=opacity, src=mat]"),
            "{out}"
        );
    }

    /// The pre-existing base-color behaviour is unchanged, and its bucket is
    /// now labelled with its slot.
    #[test]
    fn base_color_fallback_still_reported() {
        let mut world = World::new();
        let e = world.spawn();
        world.insert(e, TextureHandle(0));
        world.insert(
            e,
            Material {
                texture_path: Some("textures/floor.dds".to_string()),
                ..Default::default()
            },
        );

        let out = TexMissingCommand.execute(&world, "").lines.join("\n");
        assert!(
            out.contains("textures/floor.dds") && out.contains("slot=base_color"),
            "base-color fallback must still be reported; got:\n{out}"
        );
    }

    /// One entity whose base colour resolved and whose environment cube
    /// `env_path` did not, with the material's `env_map_scale` and
    /// `greyscale_lut` (palette flags clear) also unresolved.
    fn spawn_with_unresolved_cube(world: &mut World, env_path: &str, env_map_scale: f32) {
        let e = world.spawn();
        world.insert(e, TextureHandle(5));
        world.insert(e, Material { env_map_scale, ..Material::default() });
        world.insert(e, handles(MaterialTextureSet::<u32> { base_color: 5, ..Default::default() }));
        world.insert(
            e,
            MaterialTextureDebugInfo {
                paths: MaterialTextureSet::<Option<String>> {
                    environment: Some(env_path.to_string()),
                    greyscale_lut: Some("textures/shared/cubemaps/lut.dds".to_string()),
                    ..Default::default()
                },
                sources: MaterialTextureSet::<MaterialTextureSource> {
                    base_color: MaterialTextureSource::NifTextureSet,
                    environment: MaterialTextureSource::NifTextureSet,
                    greyscale_lut: MaterialTextureSource::NifTextureSet,
                    ..Default::default()
                },
                clamp_mode: 0,
                opacity_held: None,
                pbr_sources: [None; 2],
            },
        );
    }

    /// FO4's `residentialtrim01.bgsm` names a cube under `textures\cubemaps\`
    /// that no archive holds, with `environment_mapping` off. The shader
    /// weights that cube to zero, so it is listed apart and not counted: the
    /// smoke gates read the count, and it should only hold textures that draw.
    #[test]
    fn unresolved_textures_in_unsampled_roles_are_listed_apart_and_not_counted() {
        let mut world = World::new();
        spawn_with_unresolved_cube(&mut world, "textures/cubemaps/off_e.dds", 0.0);
        spawn_with_unresolved_cube(&mut world, "textures/cubemaps/on_e.dds", 0.5);

        let out = TexMissingCommand.execute(&world, "").lines;
        let split = out
            .iter()
            .position(|line| line.contains("roles the shader does not sample"))
            .unwrap_or_else(|| panic!("no unsampled section; got:\n{}", out.join("\n")));
        let (counted, apart) = (out[..split].join("\n"), out[split..].join("\n"));
        assert!(counted.starts_with("1 unique missing textures:"), "got:\n{counted}");
        assert!(counted.contains("on_e.dds  [slot=environment"), "got:\n{counted}");
        // Both greyscale lookups (no palette flag) and the zero-scale cube.
        assert!(apart.starts_with("2 more unresolved"), "got:\n{apart}");
        assert!(apart.contains("off_e.dds  [slot=environment"), "got:\n{apart}");
        assert!(apart.contains("lut.dds  [slot=greyscale_lut"), "got:\n{apart}");
        assert!(!apart.contains("on_e.dds"), "got:\n{apart}");
    }

    /// With only unsampled roles unresolved, the headline still reads "No
    /// missing textures" — the form the smoke gates take as a count of 0.
    #[test]
    fn only_unsampled_roles_unresolved_still_reads_no_missing_textures() {
        let mut world = World::new();
        spawn_with_unresolved_cube(&mut world, "textures/cubemaps/off_e.dds", 0.0);

        let out = TexMissingCommand.execute(&world, "").lines;
        assert!(out[0].starts_with("No missing textures"), "got:\n{}", out.join("\n"));
        assert!(out[1].starts_with("2 more unresolved"), "got:\n{}", out.join("\n"));
    }

    /// #3558 (RT-12) — two entities authoring the same texture under
    /// different spellings (backslash + `textures\` prefix vs.
    /// forward-slash + no prefix, matching the issue's own
    /// `wallconsole01_sm_d_n.dds` evidence) must collapse into ONE
    /// bucket, not inflate "N unique missing textures" by spelling
    /// variance alone.
    #[test]
    fn spelling_variants_of_the_same_texture_collapse_to_one_bucket() {
        let mut world = World::new();

        let e1 = world.spawn();
        world.insert(e1, TextureHandle(0));
        world.insert(
            e1,
            Material {
                texture_path: Some(
                    r"textures\setdressing\wallconsoles\wallconsole01_sm_d_n.dds".to_string(),
                ),
                ..Default::default()
            },
        );

        let e2 = world.spawn();
        world.insert(e2, TextureHandle(0));
        world.insert(
            e2,
            Material {
                texture_path: Some("setdressing/wallconsoles/wallconsole01_sm_d_n.dds".to_string()),
                ..Default::default()
            },
        );

        let out = TexMissingCommand.execute(&world, "").lines.join("\n");
        assert!(
            out.starts_with("1 unique missing textures:"),
            "two spellings of one texture must report as ONE unique missing \
             texture, not two; got:\n{out}"
        );
        assert!(
            out.contains("2x  textures/setdressing/wallconsoles/wallconsole01_sm_d_n.dds"),
            "the collapsed bucket must carry both entities' count; got:\n{out}"
        );
    }
}

#[cfg(test)]
mod tex_dump_default_name_tests {
    use super::unique_default_dump_name_in;

    /// #5147 — the default output name used to be the constant
    /// `tex_dump.png`, so with `create_new` a second bare `tex.dump` always
    /// failed with "File exists" until the user cleaned `texture-dumps/`.
    /// The default now walks to the first free suffix.
    #[test]
    fn repeated_bare_tex_dumps_take_free_suffixes() {
        let root = std::env::temp_dir().join(format!("byro-texdump-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&root).unwrap();
        assert_eq!(unique_default_dump_name_in(&root), "tex_dump.png");
        std::fs::write(root.join("tex_dump.png"), b"").unwrap();
        assert_eq!(unique_default_dump_name_in(&root), "tex_dump_2.png");
        std::fs::write(root.join("tex_dump_2.png"), b"").unwrap();
        assert_eq!(unique_default_dump_name_in(&root), "tex_dump_3.png");
        let _ = std::fs::remove_dir_all(&root);
    }
}
