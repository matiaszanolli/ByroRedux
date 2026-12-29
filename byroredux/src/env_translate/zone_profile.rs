//! EXAL zone profiles (PRD cloud-styles §5.4): a zone profile gives the
//! fair-weather cloud state of a place — coverage, type, anvil — and
//! weather signals move it. Profiles live in one table at the translate
//! boundary, keyed by (game, worldspace editor ID), with child-worldspace
//! inheritance following the WNAM chain already walked by
//! [`resolve_worldspace_climate`].
//!
//! The renderer never sees a zone, game or record identity: only the final
//! cloud state (coverage, type, anvil) reaches `SkyWeatherParams` and then
//! `cloud_state`. Zone profiling is purely a translate-boundary concern
//! (CLD-ZONE-005).

use std::collections::HashMap;

use byroredux_plugin::esm::reader::GameKind;

/// Source of a zone profile row: either engine art direction or cited from
/// game data.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ProfileSource {
    /// Engine-authored, no game-data citation.
    ArtDirection,
    /// Cited from game data (the named record / cell / climate).
    Cited(&'static str),
}

/// One zone's fair-weather cloud profile: the base state that weather
/// signals move (PRD §3.2).
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct CloudZoneProfile {
    /// Base cloud coverage in [0, 1] — the fraction of sky columns holding
    /// cloud before weather signals adjust it.
    pub(crate) coverage: f32,
    /// Base cloud type in [0, 1]: 0 stratus, 0.5 stratocumulus, 1 cumulus.
    pub(crate) cloud_type: f32,
    /// Base anvil in [0, 1]: 0 none, 1 full cumulonimbus anvil.
    pub(crate) anvil: f32,
    /// Where this row came from — art direction or a cited source.
    pub(crate) source: ProfileSource,
}

impl Default for CloudZoneProfile {
    fn default() -> Self {
        Self {
            coverage: 0.35,
            cloud_type: 1.0, // cumulus: the no-record default
            anvil: 0.0,
            source: ProfileSource::ArtDirection,
        }
    }
}

/// Look up a zone profile for `(game, worldspace_key)`, chasing the WNAM
/// parent chain when the worldspace has no own row — exactly as
/// [`super::climate::resolve_worldspace_climate`] resolves climate.
///
/// Returns `None` when no row exists anywhere in the chain; the caller
/// falls back to the default profile (CLD-ZONE-003).
pub(crate) fn resolve_zone_profile(
    game: GameKind,
    worldspace_key: &str,
    worldspaces: &HashMap<String, byroredux_plugin::esm::cell::WorldspaceRecord>,
    table: &[(GameKind, &'static str, CloudZoneProfile)],
) -> Option<CloudZoneProfile> {
    // Walk the WNAM chain: own row first, then each parent's row.
    let mut key = worldspace_key.to_ascii_lowercase();
    let mut visited = std::collections::HashSet::new();
    loop {
        if !visited.insert(key.clone()) {
            break; // cycle guard
        }
        // Linear scan of the table for this (game, key) pair.
        if let Some(profile) = table.iter().find(|(g, k, _)| *g == game && *k == key) {
            return Some(profile.2);
        }
        // Hop to the parent worldspace, if any. parent_worldspace is a FormID;
        // find the worldspace record with that FormID to get its key.
        let parent_form_id = worldspaces.get(&key).and_then(|w| w.parent_worldspace);
        let parent_key = parent_form_id.and_then(|fid| {
            worldspaces.iter().find(|(_, w)| w.form_id == fid).map(|(k, _)| k.as_str())
        });
        match parent_key {
            Some(parent_key) => key = parent_key.to_ascii_lowercase(),
            None => break,
        }
    }
    None
}

/// The canonical zone profile table: every row is engine art direction or
/// cites its source. Edited here; the smoke test reads the same table
/// (CLD-ZONE-004).
pub(crate) const ZONE_PROFILES: &[(GameKind, &'static str, CloudZoneProfile)] = &[
    // Wave 1 — Fallout: New Vegas
    (
        GameKind::Fallout3NV,
        "wastelandnv",
        CloudZoneProfile {
            coverage: 0.15,
            cloud_type: 1.0, // cumulus: fair desert skies
            anvil: 0.0,
            source: ProfileSource::Cited("WastelandNV / NVDefaultClimate"),
        },
    ),
    // Wave 1 — Skyrim
    (
        GameKind::Skyrim,
        "tamriel",
        CloudZoneProfile {
            coverage: 0.40,
            cloud_type: 0.5, // stratocumulus: overcast northern skies
            anvil: 0.0,
            source: ProfileSource::Cited("Tamriel / SkyrimClimate"),
        },
    ),
    // Wave 2 — Fallout 3
    (
        GameKind::Fallout3NV,
        "wasteland",
        CloudZoneProfile {
            coverage: 0.20,
            cloud_type: 1.0, // cumulus: Capital Wasteland
            anvil: 0.0,
            source: ProfileSource::Cited("Wasteland / WastelandClimate"),
        },
    ),
    // Wave 2 — Oblivion
    (
        GameKind::Oblivion,
        "tamriel",
        CloudZoneProfile {
            coverage: 0.30,
            cloud_type: 0.5, // stratocumulus: Cyrodiil
            anvil: 0.0,
            source: ProfileSource::Cited("Tamriel (Oblivion)"),
        },
    ),
    // Wave 2 — Fallout 4
    (
        GameKind::Fallout4,
        "commonwealth",
        CloudZoneProfile {
            coverage: 0.25,
            cloud_type: 1.0, // cumulus: Commonwealth
            anvil: 0.0,
            source: ProfileSource::Cited("Commonwealth / DefaultClimate"),
        },
    ),
];
