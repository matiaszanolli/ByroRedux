//! The NIFAL sidecar merge boundary (#3857, split from
//! `asset_provider/material.rs`).
//!
//! `merge_external_material` is the ONE place a BGSM/BGEM/CDB sidecar may
//! touch a `&mut ImportedMaterial`, and #2412 closed asking that the
//! invariant not be weakened by a split. It is preserved literally: this
//! module has exactly one public entry point, and the per-kind arms below
//! are private siblings that only it calls.
//!
//! The arm modules are siblings under `merge/`:
//!   - [`cdb`] — Starfield Component Database merge arm
//!   - [`bgsm`] — FO4 BGSM shader-material arm
//!   - [`bgem`] — FO4 BGEM effect-material arm
//!
//! All three are `pub(super)` siblings reachable only from this hub; the
//! only `pub(crate)` surface is `merge_external_material` (and `MergeOutcome`),
//! re-exported by the parent `material/mod.rs`.

pub(super) mod cdb;
pub(super) mod bgsm;
pub(super) mod bgem;

use super::*;
use super::cdb::apply_cdb_pbr_fallback;
use byroredux_nif::import::{ImportedMaterial, ImportedTextureSource, MaterialTextureSet};

/// What [`merge_external_material`] actually did, for the caller and for
/// diagnostics.
///
/// #2709 (SF-D9-03) — replaces a bare `bool` whose doc claimed it "flips
/// to `true` on any merged field". That was false for the Starfield `.mat`
/// arm, which returns success having set only `is_pbr` and forwarded no
/// texture, scalar, or alpha state at all. The two cases are visually
/// identical downstream (a mesh with engine defaults), so collapsing them
/// into one `true` left no signal anywhere distinguishing "this cell's
/// materials resolved" from "this cell's materials resolved to nothing" —
/// precisely the state the dominant Starfield population is in, and the
/// reason a total material blackout produces no actionable diagnostic.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum MergeOutcome {
    /// No `material_path`, an unresolvable pool symbol, a path in no
    /// loaded archive, a parse failure, or an unrecognised extension.
    /// Nothing was written; the mesh keeps its NIF-derived material.
    Unresolved,
    /// The sidecar was recognised, but the merge forwarded no authored
    /// field — only routing flags. This comes from the Starfield routes: a
    /// Component Database lookup miss, where the CDB-presence gate still
    /// flips `is_pbr` so the mesh takes the Disney lobe, or a database or
    /// loose `.mat` hit that authors nothing the translation takes
    /// (#1289 / #3398). Not only `.mat` names get here: a `.bgsm`/`.bgem`
    /// that resolves to no sidecar falls back to the same database route
    /// (#3230). A caller counting "materials that actually supplied data"
    /// must NOT count this.
    PresenceOnly,
    /// At least one authored field (texture slot, scalar, alpha/blend
    /// state, or shader flag) was forwarded onto the `ImportedMaterial`.
    Merged,
}

// Test-only: every production reader compares the variant directly
// (`trace_merge_outcome`, #4289), so these predicates exist for the merge
// regression tests alone.
#[cfg(test)]
impl MergeOutcome {
    /// True when the sidecar resolved at all, whether or not it supplied
    /// any authored field. This is the old `bool` return's meaning —
    /// use it only where "did the path resolve" is genuinely the
    /// question, not as a proxy for "did the mesh get material data".
    pub(crate) fn resolved(self) -> bool {
        !matches!(self, MergeOutcome::Unresolved)
    }

    /// True only when authored data actually landed on the material.
    pub(crate) fn merged(self) -> bool {
        matches!(self, MergeOutcome::Merged)
    }
}

/// #4289 (SF-2026-09-11-D9-04) — every production call site of
/// [`merge_external_material`] discarded its `#[must_use]` `MergeOutcome`
/// with a bare `let _ =`, so the `PresenceOnly` variant #2709 introduced
/// (load-bearing for the D8-02 glass-promotion overload this same outcome
/// is entangled with) had no consumer anywhere. Logged from inside
/// `merge_external_material` itself, at its `PresenceOnly`-producing
/// return points, rather than requiring each of the four call sites to
/// stop discarding the return value — that would have meant editing four
/// files just to reach the one signal, and (per the `single_boundary_tests`
/// invariant just above) this file may export only the one merge entry
/// point, so a second `pub(crate)` helper isn't an option here anyway.
///
/// `trace!`, not `debug!`: this is an expected outcome (see
/// [`MergeOutcome::PresenceOnly`]) that can repeat across many Starfield
/// materials, so anything louder would fill a debug-level log without
/// surfacing an anomaly. `Unresolved`/`Merged` are not logged here —
/// they're either already diagnosed elsewhere (an unresolved path logs
/// its own warning) or the expected common case (an authored merge) with
/// nothing new to report.
fn trace_merge_outcome(path: &str, outcome: MergeOutcome) {
    if outcome == MergeOutcome::PresenceOnly {
        log::trace!(
            "material merge for '{path}' resolved presence-only — the sidecar was \
             confirmed present but forwarded no authored field (#2709)"
        );
    }
}

/// #5284 — the CDB resolve tail, once. Four sites used to hand-copy this
/// block (`.mat` gate, unknown-kind fallthrough, BGSM miss, BGEM miss), and
/// the BGSM/BGEM copies returned without `trace_merge_outcome` — so a CDB
/// resolution on a sidecar miss was invisible to the merge telemetry the
/// other two sites emit. The tail now lives here and every site routes
/// through it; the next CDB-arm change (blend forwarding, provenance
/// recording) lands once.
///
/// `source` is `Some(Mat)` only for the `.mat` arm, whose fill is a `.mat`
/// source and records its texture provenance (#3906); the sidecar-miss
/// arms resolve nothing to record and pass `None`.
pub(super) fn resolve_through_cdb(
    material: &mut ImportedMaterial,
    provider: &mut MaterialProvider,
    pool: &mut byroredux_core::string::StringPool,
    path: &str,
    touched: &mut bool,
    texture_exists: &dyn Fn(&str) -> bool,
    source: Option<ImportedTextureSource>,
) -> MergeOutcome {
    if let Some(cdb_mat) = provider.lookup_cdb_material(path) {
        let textures_before_cdb = material.textures;
        cdb::apply_cdb_material(material, &cdb_mat, pool, touched, texture_exists);
        if source.is_some() {
            record_external_texture_sources(
                material,
                &textures_before_cdb,
                ImportedTextureSource::Mat,
            );
        }
        let outcome = if *touched {
            MergeOutcome::Merged
        } else {
            MergeOutcome::PresenceOnly
        };
        trace_merge_outcome(path, outcome);
        return outcome;
    }
    let outcome = apply_cdb_pbr_fallback(material, path);
    trace_merge_outcome(path, outcome);
    outcome
}

/// Mark only the texture roles an external material actually filled. Inline
/// NIF values win the merge and retain `NifTextureSet`; this before/after
/// comparison records that precedence instead of guessing from the final
/// material path in `mat.dump`.
///
/// #3903 — this was the fifth hand-written role walk in the codebase and the
/// only one left unguarded: it listed all 22 canonical roles by name, so a
/// 23rd compiled clean and silently dropped out of provenance reporting. Its
/// three siblings were given `map_ref`/`roles()`/`values()` cross-check tests
/// by #3349, #3734 and #2697.
///
/// Rather than add a fourth such test, the hand-list is gone: both passes go
/// through [`MaterialTextureSet::zip_map_ref`], which builds the result as a
/// struct literal and therefore touches every field *by construction*. A new
/// role is now a compile error in `zip_map_ref` itself — one place, enforced
/// by the type system rather than by a test that has to be remembered. The
/// `decals` array rides along through `zip_map_ref`'s `from_fn`, which is
/// where the old loop's separate index walk lived.
fn record_external_texture_sources(
    material: &mut ImportedMaterial,
    before: &MaterialTextureSet<Option<byroredux_core::string::FixedString>>,
    source: ImportedTextureSource,
) {
    // A role counts as externally sourced only if the merge is what put its
    // CURRENT path there: different path before vs after. That covers both a
    // fill (empty before, populated after) and #4636's dead-path repair
    // (populated before with a dead NIF path, populated after with the
    // sidecar chain's) — a repaired slot now reports the sidecar that
    // actually supplied the resolvable texture. An untouched NIF slot keeps
    // its existing `NifTextureSet` provenance.
    let newly_filled = before.zip_map_ref(&material.textures, |was, now| {
        was != now
    });
    material.texture_sources =
        newly_filled.zip_map_ref(&material.texture_sources, |filled, existing| {
            if *filled {
                source
            } else {
                *existing
            }
        });
}

/// [`fill`] for a material-map role, labelling what it fills. Labelled here,
/// not only by the `.mat` arm's provenance pass: the sidecar-miss routes reach
/// this too, and `mat.dump` reads the label to tell a database Map from an
/// Override (SMM-OBS-001).
pub(super) fn fill_database_map(
    path: Option<String>,
    role: &mut Option<byroredux_core::string::FixedString>,
    source: &mut ImportedTextureSource,
    touched: &mut bool,
    pool: &mut byroredux_core::string::StringPool,
    texture_exists: &dyn Fn(&str) -> bool,
) {
    let Some(path) = path else {
        return;
    };
    let before = *role;
    fill(role, &path, touched, pool, texture_exists);
    if *role != before {
        *source = ImportedTextureSource::Mat;
    }
}

/// #3857 — hoisted out of `merge_external_material` when the two arms
// were extracted; all three call it.
// `fill` populates an `Option<FixedString>` slot only when it's
// None and the incoming value is non-empty. Routes through the
// engine's `StringPool` so the BGSM/BGEM-resolved paths share the
// same intern table as the NIF-side paths (#609 / D6-NEW-01).
//
// #4636 — a non-empty slot is no longer an unconditional veto. When the
// NIF-authored path and the sidecar chain's value disagree AND the
// texture-existence probe positively shows the NIF path resolves to
// nothing in any loaded archive while the chain's does resolve, the
// chain's path takes the slot: the NIF-first rule keeps precedence only
// for paths that actually load. This closes the dead-path sub-case
// (three FO4 first-person body meshes bind
// `textures\actors\character\basehumanfemale\femalebody_msn.dds`,
// absent from all 52 vanilla BA2s, while their BGSM names a
// `FemaleBody_n.DDS` that IS present — the shape got no normal map at
// all) without taking a side on which source FO4's runtime honours when
// both resolve. The probe needs *positive* evidence on both sides, so a
// caller with no texture archives (empty probe, always false) changes
// nothing.
fn fill(
    slot: &mut Option<byroredux_core::string::FixedString>,
    value: &str,
    touched: &mut bool,
    pool: &mut byroredux_core::string::StringPool,
    texture_exists: &dyn Fn(&str) -> bool,
) {
    if slot.is_none() && !value.is_empty() {
        *slot = Some(pool.intern(value));
        *touched = true;
    } else if let Some(current) = slot.as_ref() {
        let nif_path = pool.resolve(*current).unwrap_or_default();
        if !nif_path.is_empty()
            && !value.is_empty()
            && !nif_path.eq_ignore_ascii_case(value)
            && !texture_exists(nif_path)
            && texture_exists(value)
        {
            log::debug!(
                "material merge: NIF texture '{nif_path}' resolves in no loaded \
                 archive; using the sidecar chain's '{value}' instead (#4636)"
            );
            *slot = Some(pool.intern(value));
            *touched = true;
        }
    }
}

/// Merge a BGSM, BGEM, or Starfield `.mat` sidecar into the
/// source-normalized NIF material payload.
///
/// **Texture precedence (#4636).** NIF-authored slots win over the
/// resolved material chain — but that is an engine choice, not a sourced
/// runtime fact. The doc this replaced asserted it "matche[d] Bethesda's
/// runtime behaviour" with no citation; the citable community evidence
/// points the other way for a BGSM-named `BSLightingShaderProperty` —
/// FO4 modding practice is unanimous that editing the NIF's
/// `BSShaderTextureSet` alone does not retexture a mesh whose BGSM names
/// the same role (retextures go through the BGSM or a material swap;
/// fallout.wiki's Material Swap guide, Nexus conversion threads), i.e.
/// the runtime reads the material file's texture when both exist. No
/// in-repo primary source (CK export, disassembly, nifly) settles it, so
/// the rule stays NIF-first here and the disagreement is handled by
/// evidence instead of by claim:
///
/// - Both paths agree on 55 923 of the 56 560 FO4 shapes that carry both
///   a NIF normal slot and a leaf-BGSM `normal_texture`; 637 (1.1%) name
///   different files — kept NIF-first, matching today's behaviour.
/// - When the NIF path provably resolves to nothing in any loaded
///   texture archive while the chain's path does resolve, the chain's
///   path takes the slot regardless ([`fill`]'s dead-path repair). The
///   hard sub-case: `clothes\vaulttecsalesman\fcoat1stperson{,postwar}
///   .nif` and `armor\raiderunderarmor\raiderunderarmorf1stperson.nif`
///   bind NIF-slot `femalebody_msn.dds` (absent from all 52 vanilla FO4
///   BA2s) while their `basehumanfemaleskin.bgsm` names
///   `FemaleBody_n.DDS` (present) — the NIF-first rule kept the dead
///   path and the shape rendered with no normal map at all.
///
/// For BGSM the template chain is walked child-first (first non-empty
/// value for a given field wins); BGEM has no inheritance (the format
/// carries no `root_material_path`) so the single parsed file is read.
///
/// This boundary deliberately accepts [`ImportedMaterial`] rather than an
/// [`byroredux_nif::import::ImportedMesh`]: external formats can patch material
/// semantics, but cannot mutate geometry, transforms, skinning, or scene
/// ownership.
///
/// See [`MergeOutcome`] for what the return value distinguishes and why
/// it is not a `bool` (#2709 / SF-D9-03).
#[must_use = "a PresenceOnly merge resolved the sidecar but forwarded no authored \
              field — discarding the outcome erases the only signal distinguishing \
              it from a fully-populated merge (#2709)"]
pub(crate) fn merge_external_material(
    material: &mut ImportedMaterial,
    provider: &mut MaterialProvider,
    pool: &mut byroredux_core::string::StringPool,
    texture_exists: &dyn Fn(&str) -> bool,
) -> MergeOutcome {
    let textures_before = material.textures;
    let Some(path_sym) = material.material_path else {
        return MergeOutcome::Unresolved;
    };
    // `StringPool::resolve` returns the canonical lowercased form, so
    // we own the string for the BGSM dispatch + suffix matching here
    // without an extra `to_ascii_lowercase` allocation. See #609.
    let path: String = match pool.resolve(path_sym) {
        Some(s) => s.to_string(),
        None => return MergeOutcome::Unresolved,
    };

    // `touched` flips to `true` on any merged AUTHORED field — it is what
    // separates `MergeOutcome::Merged` from `PresenceOnly` at the returns
    // below, so it must NOT be set by a routing-only flag flip. Allowed
    // unused assignment: the BGSM / BGEM success branches set it
    // unconditionally alongside `material.from_bgsm = true`, so the
    // `false` initializer is overwritten before any read there — but the
    // initializer is load-bearing for the failure / unknown-kind path.
    #[allow(unused_assignments)]
    let mut touched = false;

    // #1289 / SF-D3-NEW-01 — Starfield `.mat` arm. Starfield material
    // paths captured by the NIF stopcond (`crates/nif/src/blocks/
    // shader.rs::is_material_path`) end in `.mat`. The actual material
    // data lives in the binary Component Database at
    // `materials\materialsbeta.cdb` inside `Starfield - Materials.ba2`,
    // discovered once at provider init by `discover_starfield_cdbs`, which
    // header-probes each payload through `probe_starfield_cdb`.
    //
    // The fallback flips `material.is_pbr = true` so
    // `pack_imported_material_flags` packs `MAT_FLAG_PBR_BSDF` and
    // `triangle.frag` routes Starfield content through the Disney BSDF
    // path instead of the legacy Lambert + simple-GGX path (the audit
    // FAIL closure). A CDB hit then overlays the authored fields the
    // lookup supplies (`apply_cdb_material`).
    //
    // The CDB-presence check prevents accidental PBR routing for modded
    // sidecars against non-Starfield archives. Starfield's shipped NIFs use
    // `.bgsm`/`.bgem`-named references even though no such files exist in its
    // archives (#3053), so those names are in scope for it too — but as a
    // *fallback* reached on a resolve miss, not as a gate that pre-empts the
    // resolvers (#3230). Only `.mat` short-circuits.
    let starfield_named_material =
        path.ends_with(".mat") || path.ends_with(".bgsm") || path.ends_with(".bgem");
    let starfield_cdb_gate = starfield_named_material && provider.has_starfield_cdb();

    // `.mat` short-circuits: vanilla Starfield ships no `.mat`/`.bgsm`/
    // `.bgem` sidecars, but an installed Creation/mod archive can — 20 JSON
    // `.mat` exports across four Creation archives (2026-10-09). A loose
    // file decodes through `loose_mat` (#4277/#5396); everything else
    // resolves through the CDB below. See
    // [`apply_cdb_pbr_fallback`] for the full rationale and for why the
    // `.bgsm`/`.bgem` names do NOT short-circuit here any more (#3230).
    //
    // `from_bgsm` is deliberately left unset by that helper — the flag
    // gates BGSM spec-glossiness translation (an FO4 format convention).
    // Starfield authors metalness/roughness as slots and replacements, which
    // a CDB hit decides (`super::pbr`). Before that: NIF import (`bs_geometry.rs` / `bs_tri_shape.rs` /
    // `import::material::classify_legacy_pbr`) already ran the keyword
    // classifier on `metalness_override` / `roughness_override` before
    // this function was called.
    //
    // #2707 (SF-D8-01) fixed what those overrides actually are for the
    // DOMINANT Starfield case (a `material_reference` stub — 97.9% of
    // sampled meshes): pre-fix, `classify_legacy_pbr` ran on an
    // all-defaults `MaterialInfo` (the walker returns before writing any
    // field for a stub) and unconditionally stamped its terminal
    // `Some(0.0)/Some(0.85)` fallback anyway, permanently disabling
    // `Material::resolve_pbr`'s NaN-sentinel backstop. Post-fix, a stub
    // with no classifier signal at all leaves both overrides `None`, so
    // the NaN sentinel DOES reach `resolve_pbr` — which re-runs the same
    // classifier against whatever real texture / normal-map / env-map-scale
    // data has been merged in BY THEN (this function's own BGSM/BGEM/`.mat`
    // resolution included), rather than the empty snapshot the importer
    // saw. Non-stub Starfield meshes (inline shader data present) still
    // arrive with real `Some(...)` overrides, unchanged.
    //
    // A CDB hit decides roughness and metalness from the database's slots and
    // replacements (#7422), with the neutral where it authors nothing (#5197).
    // `MaterialParamFloat` stays untranslated: its index meanings are not
    // verified. A lookup MISS still falls through to the sentinel/classifier
    // fallback instead of keeping a fabricated constant.
    //
    // #2709 (SF-D9-03) established this arm as `PresenceOnly` — one routing
    // flag, no authored field, "`Merged` once a CDB lookup actually supplies
    // data". Phase 2 (#3398) now does: a CDB hit forwards the canonical-fit
    // textures, the flat-colour replacement (#5190), alpha-test and authored
    // glass (#5196), so the arm below returns `Merged` whenever the lookup
    // touched anything. `PresenceOnly` survives only as the lookup-MISS
    // fallback shape.
    if starfield_cdb_gate && path.ends_with(".mat") {
        // #4277 — Stage A, the deliverable #762 closed without building: a
        // loose `.mat` FILE in the archives is the authored source the CDB
        // compiles from, so a file that decodes wins over the compiled
        // lookup. Vanilla ships none; four Creation archives carry 20 —
        // this is the mod path. #5396 — a file that does not decode no
        // longer pre-empts the CDB: it falls through to the lookup below.
        if let Some(bytes) = provider.extract_from_archives(&path)
            && let Some(outcome) = {
                let parent = super::loose_mat::database_parent(provider, &bytes);
                cdb::apply_loose_mat(
                    material,
                    &bytes,
                    parent.as_ref(),
                    pool,
                    &mut touched,
                    texture_exists,
                )
            }
        {
            trace_merge_outcome(&path, outcome);
            return outcome;
        }
        // #3398 Phase 2 — resolve through the CDB material index next;
        // the Phase-1 PBR-routing flip is now the lookup-MISS fallback.
        // #5284 — the shared tail; this arm records its fill as a `.mat`
        // texture source (#3906).
        let outcome = resolve_through_cdb(
            material,
            provider,
            pool,
            &path,
            &mut touched,
            texture_exists,
            Some(ImportedTextureSource::Mat),
        );
        return outcome;
    }

    // #3230 — for `.bgsm`/`.bgem` names the CDB flip is a *fallback*, not a
    // gate. `starfield_cdb_gate` is non-`.mat` by construction past the
    // early return above, so this is exactly "a Starfield session named a
    // sidecar we should try to parse first". Consumed at each resolve-miss
    // site below.
    let cdb_pbr_fallback = starfield_cdb_gate;

    // Determine dispatch kind from magic (authoritative) with extension as
    // fallback. Warn once per path when they disagree — e.g. a mod shipping a
    // `.bgsm`-named file that carries BGEM magic (wrong-extension footgun).
    use byroredux_bgsm::MaterialKind;
    let ext_kind = if path.ends_with(".bgsm") {
        Some(MaterialKind::Bgsm)
    } else if path.ends_with(".bgem") {
        Some(MaterialKind::Bgem)
    } else {
        None
    };
    let magic_kind = provider.peek_magic(&path);
    if let (Some(ext), Some(magic)) = (ext_kind, magic_kind)
        && ext != magic
    {
        log::warn!(
            "material '{}': extension implies {:?} but file magic implies {:?}; \
             dispatching on magic to avoid wrong override semantics",
            path,
            ext,
            magic
        );
    }
    // Magic wins when present; extension is the fallback for files not (yet)
    // in any loaded archive (caller already got None from peek_magic).
    let dispatch_kind = magic_kind.or(ext_kind);

    if dispatch_kind == Some(MaterialKind::Bgsm) {
        if let Some(outcome) = bgsm::merge_bgsm_arm(
            material,
            provider,
            pool,
            &path,
            cdb_pbr_fallback,
            &mut touched,
            texture_exists,
        ) {
            return outcome;
        }
    } else if dispatch_kind == Some(MaterialKind::Bgem) {
        if let Some(outcome) = bgem::merge_bgem_arm(
            material,
            provider,
            pool,
            &path,
            cdb_pbr_fallback,
            &mut touched,
            texture_exists,
        ) {
            return outcome;
        }
    } else {
        // Unknown extension — most likely a Starfield .mat JSON path that
        // SF-D3-01's suffix gate now correctly routes here. A loose `.mat`
        // decodes through `loose_mat` (#4277) and a CDB hit resolves it, so
        // only an extension no resolver handles reaches this arm. Log once
        // per path so the absence of material data is visible without
        // spamming every frame.
        //
        // A `.mat` path only falls through to this generic arm when the
        // CDB-presence gate above (`has_starfield_cdb`) found no CDB
        // loaded — that's a real degradation (e.g. a future patch bumps
        // CDB fileVersion past the #1569 pins, or `--materials-ba2` was
        // omitted) already logged once, far earlier, in
        // `probe_starfield_cdb`. SF3-02 / #1831 — name that cause
        // explicitly instead of the generic "unsupported format" message,
        // so an operator sees one clear degradation line rather than
        // per-mesh spam disconnected from the upstream CDB failure.
        if crate::asset_provider::report_once("unresolved-material", &path) {
            log::warn!(
                "{}",
                unresolved_material_warning(&path, provider.has_starfield_cdb())
            );
        }
        // #3230 SIBLING — not reachable for a `.bgsm`/`.bgem` path today
        // (`ext_kind` is always `Some` for those, so `dispatch_kind` is too,
        // and both its variants are handled above). It becomes reachable the
        // moment `peek_magic` learns a third `MaterialKind`, and the answer
        // for a Starfield session would be the same as the two arms above,
        // so wire it now rather than leave a hole for that change to fall in.
        if cdb_pbr_fallback {
            return resolve_through_cdb(
                material,
                provider,
                pool,
                &path,
                &mut touched,
                texture_exists,
                None,
            );
        }
        return MergeOutcome::Unresolved;
    }

    // Both the BGSM and BGEM arms above set `touched` unconditionally
    // alongside `material.from_bgsm = true`, so reaching here with
    // `touched == false` is not currently possible — the `PresenceOnly`
    // arm is deliberate rather than defensive, and stays correct if a
    // future arm resolves without forwarding anything.
    let source = match dispatch_kind {
        Some(MaterialKind::Bgsm) => ImportedTextureSource::Bgsm,
        Some(MaterialKind::Bgem) => ImportedTextureSource::Bgem,
        // #3906 — unreachable: the block above returns for every dispatch_kind
        // that is neither BGSM nor BGEM, `None` included. This used to invent
        // an `ImportedTextureSource::Mat` here, which was the only "producer"
        // of that arm anywhere and produced nothing — see the enum's own doc.
        // Returning what the earlier arm returns for the same condition keeps
        // behaviour identical without fabricating a provenance no texture has.
        None => return MergeOutcome::Unresolved,
    };
    record_external_texture_sources(material, &textures_before, source);

    let outcome = if touched {
        MergeOutcome::Merged
    } else {
        MergeOutcome::PresenceOnly
    };
    trace_merge_outcome(&path, outcome);
    outcome
}
