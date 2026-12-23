//! Virtual Legacy Index — LMC-ID-005
//!
//! Provides game-compatible load-order indices for script compatibility calls
//! (GetModByName, GetModIndex, GetNthModName, GetFormFromFile) when the
//! active plugin count exceeds the classic 8-bit ABI limits.
//!
//! The original engines use an 8-bit load-order slot for regular plugins
//! (0x00..=0xFB = 254 slots, 0xFC = alias owners, 0xFD = Starfield medium,
//! 0xFE = light/ESL with 12-bit sub-index). Starfield medium masters use
//! 0xFD with an 8-bit sub-index and 16-bit object ID.
//!
//! This module maps the unbounded ContentCatalog to the game's index space,
//! returning documented sentinels for overflow plugins instead of rejecting
//! the whole catalog.

use crate::content::{ContentCatalog, PluginKind};
use crate::compatibility::PAPYRUS_GAME_MISSING_LIGHT_MOD_INDEX;
use crate::identity::FormRef;

/// Sentinel returned for a regular plugin beyond the 254-slot limit.
/// Matches the game's behavior where 0xFF = 255 means "missing/not found".
pub const VIRTUAL_LEGACY_REGULAR_OVERFLOW_SENTINEL: i32 = 0xFF;

/// Sentinel returned for a light plugin beyond the 4096-slot limit.
pub const VIRTUAL_LEGACY_LIGHT_OVERFLOW_SENTINEL: i32 = 0xFFFF;

/// Sentinel returned for a medium plugin beyond the 256-slot limit (Starfield).
pub const VIRTUAL_LEGACY_MEDIUM_OVERFLOW_SENTINEL: i32 = 0xFFFF;

/// Maximum regular plugins representable in the game's 8-bit slot space (0x00..=0xFD).
pub const MAX_GAME_REGULAR_PLUGINS: usize = 254; // 0x00..=0xFD

/// Maximum light plugins representable in the game's 12-bit sub-index space (0x000..=0xFFF).
pub const MAX_GAME_LIGHT_PLUGINS: usize = 4096; // 0x000..=0xFFF

/// Maximum medium plugins representable in Starfield's 8-bit sub-index space (0x00..=0xFF).
pub const MAX_GAME_MEDIUM_PLUGINS: usize = 256; // 0x00..=0xFF

/// The offset added to light plugin indices in Papyrus `Game.GetModByName`/`GetModName`.
/// Regular indices are 0..=253, light indices are 0x100 + light_index (256..=4351).
pub const PAPYRUS_GAME_LIGHT_MOD_OFFSET: i32 = 0x100;

/// The game's missing-mod sentinel for ObScript (classic 8-bit ABI).
pub const LEGACY_OBSCRIPT_MISSING_MOD_INDEX: i32 = 255;

/// Global load-order slot kind, compatible with [`byroredux_plugin::esm::reader::GlobalSlot`].
/// Used by the virtual legacy index to determine game-compatible indices.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum GlobalSlot {
    /// Full-byte load-order index (`0x00`–`0xFD` for 254 regular slots).
    Regular(u8),
    /// `0xFE` light-master space; the `u16` is the 12-bit sub-index.
    Light(u16),
    /// `0xFD` medium-master space (Starfield); the `u16` is the 8-bit sub-index.
    Medium(u16),
}

/// A virtual legacy index mapping plugins to their game-compatible load-order indices.
///
/// Unlike the raw `ContentCatalog` which uses 0..N positional indices, this index
/// assigns each plugin the index the original game would give it:
/// - Regular plugins: 0..=253 (first 254 in load order), overflow gets 0xFF
/// - Light plugins: 0..=4095 (by 12-bit sub-index), overflow gets 0xFFFF
/// - Medium plugins (Starfield): 0..=255 (by 8-bit sub-index), overflow gets 0xFFFF
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct VirtualLegacyIndex {
    /// Plugin name (case-folded basename) → virtual index info.
    regular: ahash::AHashMap<String, VirtualPluginInfo>,
    light: ahash::AHashMap<String, VirtualPluginInfo>,
    medium: ahash::AHashMap<String, VirtualPluginInfo>,
    /// Reverse lookup: virtual index → plugin name (for GetNthModName).
    regular_by_index: Vec<String>,
    light_by_index: Vec<String>,
    medium_by_index: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct VirtualPluginInfo {
    /// The plugin's virtual index in the game's index space.
    virtual_index: i32,
    /// Whether this plugin overflowed the game's limit (uses sentinel).
    is_overflow: bool,
    /// The plugin's source identity (xxHash64 of plugin file).
    source: [u8; 16],
}

impl VirtualLegacyIndex {
    /// Build the virtual legacy index from a content catalog and load order slots.
    ///
    /// `load_order_slots` is the parallel slot array from `LoadOrder::slots()`,
    /// where `Some(slot)` means the plugin has a global slot, `None` means overflow.
    pub fn new(catalog: &ContentCatalog, load_order_slots: &[Option<GlobalSlot>]) -> Self {
        let mut regular = ahash::AHashMap::new();
        let mut light = ahash::AHashMap::new();
        let mut medium = ahash::AHashMap::new();
        let mut regular_by_index = Vec::new();
        let mut light_by_index = Vec::new();
        let mut medium_by_index = Vec::new();

        // Track how many of each kind we've assigned game-compatible indices to.
        let mut regular_count = 0usize;
        let mut light_count = 0usize;
        let mut medium_count = 0usize;

        // Iterate in load order (catalog order matches load order).
        for (catalog_pos, plugin) in catalog.iter().enumerate() {
            let name_key = plugin_key(plugin.name());
            let slot = load_order_slots.get(catalog_pos).copied().flatten();

            match plugin.kind() {
                PluginKind::Regular => {
                    let (virtual_index, is_overflow) = if regular_count < MAX_GAME_REGULAR_PLUGINS {
                        (regular_count as i32, false)
                    } else {
                        (VIRTUAL_LEGACY_REGULAR_OVERFLOW_SENTINEL, true)
                    };

                    let info = VirtualPluginInfo {
                        virtual_index,
                        is_overflow,
                        source: plugin.source(),
                    };

                    regular.insert(name_key.clone(), info);

                    // Track reverse lookup by virtual index (only non-overflow).
                    if !is_overflow {
                        if regular_by_index.len() <= virtual_index as usize {
                            regular_by_index.resize(virtual_index as usize + 1, String::new());
                        }
                        regular_by_index[virtual_index as usize] = plugin.name().to_owned();
                    }

                    regular_count += 1;
                }
                PluginKind::Light => {
                    // Light plugins use their 12-bit sub-index from the slot.
                    let (virtual_index, is_overflow) = if let Some(GlobalSlot::Light(sub)) = slot {
                        if light_count < MAX_GAME_LIGHT_PLUGINS && (sub as usize) < MAX_GAME_LIGHT_PLUGINS {
                            (sub as i32, false)
                        } else {
                            (VIRTUAL_LEGACY_LIGHT_OVERFLOW_SENTINEL, true)
                        }
                    } else {
                        // Should not happen for light plugins, but handle gracefully.
                        if light_count < MAX_GAME_LIGHT_PLUGINS {
                            let idx = light_count as i32;
                            light_count += 1;
                            (idx, false)
                        } else {
                            (VIRTUAL_LEGACY_LIGHT_OVERFLOW_SENTINEL, true)
                        }
                    };

                    let info = VirtualPluginInfo {
                        virtual_index,
                        is_overflow,
                        source: plugin.source(),
                    };

                    light.insert(name_key.clone(), info);

                    if !is_overflow {
                        if light_by_index.len() <= virtual_index as usize {
                            light_by_index.resize(virtual_index as usize + 1, String::new());
                        }
                        light_by_index[virtual_index as usize] = plugin.name().to_owned();
                    }

                    light_count += 1;
                }
                PluginKind::Medium => {
                    // Medium plugins (Starfield) use their 8-bit sub-index from the slot.
                    let (virtual_index, is_overflow) = if let Some(GlobalSlot::Medium(sub)) = slot {
                        if medium_count < MAX_GAME_MEDIUM_PLUGINS && (sub as usize) < MAX_GAME_MEDIUM_PLUGINS {
                            (sub as i32, false)
                        } else {
                            (VIRTUAL_LEGACY_MEDIUM_OVERFLOW_SENTINEL, true)
                        }
                    } else {
                        if medium_count < MAX_GAME_MEDIUM_PLUGINS {
                            let idx = medium_count as i32;
                            medium_count += 1;
                            (idx, false)
                        } else {
                            (VIRTUAL_LEGACY_MEDIUM_OVERFLOW_SENTINEL, true)
                        }
                    };

                    let info = VirtualPluginInfo {
                        virtual_index,
                        is_overflow,
                        source: plugin.source(),
                    };

                    medium.insert(name_key.clone(), info);

                    if !is_overflow {
                        if medium_by_index.len() <= virtual_index as usize {
                            medium_by_index.resize(virtual_index as usize + 1, String::new());
                        }
                        medium_by_index[virtual_index as usize] = plugin.name().to_owned();
                    }

                    medium_count += 1;
                }
            }
        }

        Self {
            regular,
            light,
            medium,
            regular_by_index,
            light_by_index,
            medium_by_index,
        }
    }

    /// Get the virtual index for a plugin by name (case-insensitive).
    ///
    /// Returns the game-compatible index, or the overflow sentinel if the plugin
    /// exceeds the game's limit for its kind. Returns `None` if plugin not found.
    pub fn get_virtual_index(&self, plugin_name: &str) -> Option<i32> {
        let key = plugin_key(plugin_name);
        if let Some(info) = self.regular.get(&key) {
            return Some(info.virtual_index);
        }
        if let Some(info) = self.light.get(&key) {
            return Some(info.virtual_index);
        }
        if let Some(info) = self.medium.get(&key) {
            return Some(info.virtual_index);
        }
        None
    }

    /// Get the virtual index and kind for a plugin by name.
    pub fn get_virtual_index_and_kind(&self, plugin_name: &str) -> Option<(PluginKind, i32)> {
        let key = plugin_key(plugin_name);
        if let Some(info) = self.regular.get(&key) {
            return Some((PluginKind::Regular, info.virtual_index));
        }
        if let Some(info) = self.light.get(&key) {
            return Some((PluginKind::Light, info.virtual_index));
        }
        if let Some(info) = self.medium.get(&key) {
            return Some((PluginKind::Medium, info.virtual_index));
        }
        None
    }

    /// Get the plugin name at a virtual index (for GetNthModName).
    ///
    /// Regular indices 0..=253, light indices 0..=4095 (or 0x100+ for Papyrus).
    pub fn get_plugin_at_virtual_index(&self, kind: PluginKind, virtual_index: i32) -> Option<&str> {
        match kind {
            PluginKind::Regular => {
                if virtual_index < 0 || virtual_index as usize >= self.regular_by_index.len() {
                    return None;
                }
                let name = &self.regular_by_index[virtual_index as usize];
                if name.is_empty() { None } else { Some(name) }
            }
            PluginKind::Light => {
                if virtual_index < 0 || virtual_index as usize >= self.light_by_index.len() {
                    return None;
                }
                let name = &self.light_by_index[virtual_index as usize];
                if name.is_empty() { None } else { Some(name) }
            }
            PluginKind::Medium => {
                if virtual_index < 0 || virtual_index as usize >= self.medium_by_index.len() {
                    return None;
                }
                let name = &self.medium_by_index[virtual_index as usize];
                if name.is_empty() { None } else { Some(name) }
            }
        }
    }

    /// Count of regular plugins with game-compatible indices (≤ 254).
    pub fn regular_count(&self) -> usize {
        self.regular_by_index.len()
    }

    /// Count of light plugins with game-compatible indices (≤ 4096).
    pub fn light_count(&self) -> usize {
        self.light_by_index.len()
    }

    /// Count of medium plugins with game-compatible indices (≤ 256).
    pub fn medium_count(&self) -> usize {
        self.medium_by_index.len()
    }

    /// Check if a plugin is loaded (for IsModLoaded).
    pub fn is_plugin_loaded(&self, plugin_name: &str) -> bool {
        let key = plugin_key(plugin_name);
        self.regular.contains_key(&key)
            || self.light.contains_key(&key)
            || self.medium.contains_key(&key)
    }

    /// Qualify a form ID using the virtual legacy index.
    ///
    /// For SKSE's `Game.GetFormFromFile`: the form ID's top byte is ignored,
    /// and the plugin name determines the source identity.
    pub fn qualify_form(&self, plugin_name: &str, local: u32) -> Option<FormRef> {
        let key = plugin_key(plugin_name);
        let info = self.regular.get(&key)
            .or_else(|| self.light.get(&key))
            .or_else(|| self.medium.get(&key))?;
        if local == 0 {
            return None;
        }
        // Validate local ID fits the plugin's slot kind.
        // Note: We can't easily determine the slot kind from VirtualPluginInfo alone
        // without the slot. For now, trust the ContentCatalog's validation.
        Some(FormRef::new(info.source, local))
    }

    /// Get the source identity for a plugin.
    pub fn get_source(&self, plugin_name: &str) -> Option<[u8; 16]> {
        let key = plugin_key(plugin_name);
        self.regular.get(&key)
            .or_else(|| self.light.get(&key))
            .or_else(|| self.medium.get(&key))
            .map(|info| info.source)
    }

    /// Get dependency count for a plugin at virtual index.
    pub fn get_dependency_count_at(&self, catalog: &ContentCatalog, kind: PluginKind, virtual_index: i32) -> i32 {
        if let Some((_, plugin)) = self
            .get_plugin_at_virtual_index(kind, virtual_index)
            .and_then(|name| catalog.find(name))
        {
            return plugin.dependencies().len() as i32;
        }
        0
    }
}

/// Case-folded plugin key for lookup (matches `plugin_key` from byroredux_core).
fn plugin_key(name: &str) -> String {
    name.rsplit(['/', '\\'])
        .next()
        .unwrap_or(name)
        .to_ascii_lowercase()
}

/// Typed load-order operation for the virtual legacy index.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum VirtualLegacyObscriptCall {
    IsModLoaded { plugin: String },
    GetModIndex { plugin: String },
    GetNumLoadedMods,
    GetNumLoadedPlugins,
    GetNthModName { index: i32 },
}

/// Result of a virtual legacy load-order query.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum VirtualLegacyObscriptResult {
    Bool(bool),
    Integer(i32),
    String(String),
}

/// Execute an OBSE/xNVSE load-order query against the virtual legacy index.
///
/// This NEVER rejects the whole catalog. Overflow plugins return documented
/// sentinels instead of causing a PluginBudgetExceeded error.
///
/// `_catalog` is not read: every answer comes from `index`, which already snapshotted the catalog.
/// The parameter stays so the callers, which hold both, keep one call shape.
pub fn adapt_virtual_legacy_obscript_load_order(
    index: &VirtualLegacyIndex,
    _catalog: &ContentCatalog,
    call: VirtualLegacyObscriptCall,
) -> VirtualLegacyObscriptResult {
    match call {
        VirtualLegacyObscriptCall::IsModLoaded { plugin } => {
            VirtualLegacyObscriptResult::Bool(index.is_plugin_loaded(&plugin))
        }
        VirtualLegacyObscriptCall::GetModIndex { plugin } => {
            let virtual_index = index.get_virtual_index(&plugin)
                .unwrap_or(LEGACY_OBSCRIPT_MISSING_MOD_INDEX);
            VirtualLegacyObscriptResult::Integer(virtual_index)
        }
        VirtualLegacyObscriptCall::GetNumLoadedMods
        | VirtualLegacyObscriptCall::GetNumLoadedPlugins => {
            // Total regular + light + medium plugins (capped at game limits for the classic ABI).
            let total = index.regular_count().saturating_add(index.light_count()).saturating_add(index.medium_count());
            VirtualLegacyObscriptResult::Integer(total as i32)
        }
        VirtualLegacyObscriptCall::GetNthModName { index: idx } => {
            // Classic ABI: indices 0..=254 are regular, 255 = missing.
            // Beyond that, empty string (game behavior).
            let name = if idx >= 0 && (idx as usize) < index.regular_by_index.len() {
                index.regular_by_index[idx as usize].clone()
            } else {
                String::new()
            };
            VirtualLegacyObscriptResult::String(name)
        }
    }
}

/// Execute SKSE's `Game.GetModByName` against the virtual legacy index.
///
/// Returns the game-compatible index: 0..=253 for regular, 0x100+ for light.
/// A name the index does not hold returns 0xFF (255 = missing) whatever its
/// extension, as `adapt_papyrus_game_get_mod_by_name` does.
/// Overflow regular plugins also return 0xFF.
/// Overflow light plugins return 0xFFFF (missing light).
pub fn adapt_papyrus_game_get_mod_by_name_virtual(
    index: &VirtualLegacyIndex,
    plugin: &str,
) -> i32 {
    let Some((kind, virtual_index)) = index.get_virtual_index_and_kind(plugin) else {
        return LEGACY_OBSCRIPT_MISSING_MOD_INDEX;
    };
    match kind {
        PluginKind::Regular => {
            if virtual_index == VIRTUAL_LEGACY_REGULAR_OVERFLOW_SENTINEL {
                LEGACY_OBSCRIPT_MISSING_MOD_INDEX
            } else {
                virtual_index
            }
        }
        PluginKind::Light => {
            if virtual_index == VIRTUAL_LEGACY_LIGHT_OVERFLOW_SENTINEL {
                PAPYRUS_GAME_MISSING_LIGHT_MOD_INDEX
            } else {
                PAPYRUS_GAME_LIGHT_MOD_OFFSET.saturating_add(virtual_index)
            }
        }
        PluginKind::Medium => {
            // Starfield medium: SKSE's GetModByName predates them and has no offset scheme.
            // Return the raw virtual index (0..=255) or sentinel.
            if virtual_index == VIRTUAL_LEGACY_MEDIUM_OVERFLOW_SENTINEL {
                LEGACY_OBSCRIPT_MISSING_MOD_INDEX
            } else {
                virtual_index
            }
        }
    }
}

/// Execute Papyrus `Game.GetModName` against the virtual legacy index.
///
/// Regular indices 0..=253, light indices 0x100..=0x10FF (256..=4351).
/// Returns empty string for out of range or overflow.
pub fn adapt_papyrus_game_get_mod_name_virtual(
    index: &VirtualLegacyIndex,
    idx: i64,
) -> String {
    if idx < 0 || idx > i64::from(i32::MAX) {
        return String::new();
    }
    let idx = idx as i32;
    if idx > LEGACY_OBSCRIPT_MISSING_MOD_INDEX {
        // Light plugin index (0x100 + light_index)
        let light_idx = idx - PAPYRUS_GAME_LIGHT_MOD_OFFSET;
        index.get_plugin_at_virtual_index(PluginKind::Light, light_idx)
            .map_or(String::new(), |s| s.to_owned())
    } else {
        // Regular plugin index
        index.get_plugin_at_virtual_index(PluginKind::Regular, idx)
            .map_or(String::new(), |s| s.to_owned())
    }
}

/// Execute Papyrus `Game.GetFormFromFile` against the virtual legacy index.
pub fn adapt_papyrus_game_get_form_from_file_virtual(
    index: &VirtualLegacyIndex,
    form_id: i64,
    plugin: &str,
) -> Option<FormRef> {
    let local = u32::try_from(form_id).ok()?;
    index.qualify_form(plugin, local)
}

/// Get mod count (regular plugins only, for `Game.GetModCount`).
pub fn adapt_papyrus_game_get_mod_count_virtual(index: &VirtualLegacyIndex) -> i32 {
    index.regular_count() as i32
}

/// Check if plugin is installed (for `Game.IsPluginInstalled`).
pub fn adapt_papyrus_game_is_plugin_installed_virtual(index: &VirtualLegacyIndex, plugin: &str) -> bool {
    index.is_plugin_loaded(plugin)
}

/// Get light mod count (for `Game.GetLightModCount`).
pub fn adapt_papyrus_game_get_light_mod_count_virtual(index: &VirtualLegacyIndex) -> i32 {
    index.light_count() as i32
}

/// Get light mod by name (for `Game.GetLightModByName`).
pub fn adapt_papyrus_game_get_light_mod_by_name_virtual(
    index: &VirtualLegacyIndex,
    plugin: &str,
) -> i32 {
    let key = plugin_key(plugin);
    if let Some(info) = index.light.get(&key) {
        if info.is_overflow {
            return PAPYRUS_GAME_MISSING_LIGHT_MOD_INDEX;
        }
        return info.virtual_index;
    }
    PAPYRUS_GAME_MISSING_LIGHT_MOD_INDEX
}

/// Get light mod name (for `Game.GetLightModName`).
pub fn adapt_papyrus_game_get_light_mod_name_virtual(
    index: &VirtualLegacyIndex,
    idx: i64,
) -> String {
    let Ok(idx) = i32::try_from(idx) else { return String::new(); };
    index.get_plugin_at_virtual_index(PluginKind::Light, idx)
        .map_or(String::new(), |s| s.to_owned())
}

/// Get light mod dependency count (for `Game.GetLightModDependencyCount`).
pub fn adapt_papyrus_game_get_light_mod_dependency_count_virtual(
    index: &VirtualLegacyIndex,
    catalog: &ContentCatalog,
    idx: i64,
) -> i32 {
    let Ok(idx) = i32::try_from(idx) else { return 0; };
    index.get_dependency_count_at(catalog, PluginKind::Light, idx)
}

/// Get nth light mod dependency (for `Game.GetNthLightModDependency`).
pub fn adapt_papyrus_game_get_nth_light_mod_dependency_virtual(
    index: &VirtualLegacyIndex,
    catalog: &ContentCatalog,
    mod_index: i64,
    dependency_index: i64,
) -> i32 {
    let Ok(mod_idx) = i32::try_from(mod_index) else { return 0; };
    let Some(name) = index.get_plugin_at_virtual_index(PluginKind::Light, mod_idx) else { return 0; };
    let Some((_, plugin)) = catalog.find(name) else { return 0; };
    let Ok(dep_idx) = usize::try_from(dependency_index) else { return 0; };
    let Some(dep_ordinal) = plugin.dependencies().get(dep_idx).copied() else { return 0; };
    let Some(dep_plugin) = catalog.plugin(dep_ordinal) else { return 0; };
    if dep_plugin.kind() != PluginKind::Regular { return 0; }
    // Count regular plugins before this dependency in catalog order.
    let count = catalog
        .iter()
        .take(dep_ordinal as usize)
        .filter(|p| p.kind() == PluginKind::Regular)
        .count();
    count as i32
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::content::{ContentCatalog, PluginInfo, PluginKind};

    fn make_catalog(regular: usize, light: usize, medium: usize) -> ContentCatalog {
        let mut plugins = Vec::new();
        let mut deps = Vec::new();
        let mut records = Vec::new();

        // Regular plugins
        for i in 0..regular {
            plugins.push(PluginInfo::new(
                format!("Regular{}.esp", i),
                (i as u128).to_be_bytes(),
                PluginKind::Regular,
            ).unwrap());
            deps.push(Vec::new());
            records.push(Vec::new());
        }
        // Light plugins
        for i in 0..light {
            plugins.push(PluginInfo::new(
                format!("Light{}.esl", i),
                (0x1000 + i as u128).to_be_bytes(),
                PluginKind::Light,
            ).unwrap());
            deps.push(Vec::new());
            records.push(Vec::new());
        }
        // Medium plugins
        for i in 0..medium {
            plugins.push(PluginInfo::new(
                format!("Medium{}.esm", i),
                (0x2000 + i as u128).to_be_bytes(),
                PluginKind::Medium,
            ).unwrap());
            deps.push(Vec::new());
            records.push(Vec::new());
        }

        ContentCatalog::new_with_metadata(plugins, deps, records).unwrap()
    }

    fn make_slots(regular: usize, light: usize, medium: usize) -> Vec<Option<GlobalSlot>> {
        let mut slots = Vec::new();
        for i in 0..regular {
            slots.push(Some(GlobalSlot::Regular(i as u8)));
        }
        for i in 0..light {
            slots.push(Some(GlobalSlot::Light(i as u16)));
        }
        for i in 0..medium {
            slots.push(Some(GlobalSlot::Medium(i as u16)));
        }
        slots
    }

    #[test]
    fn virtual_index_maps_first_254_regular_plugins() {
        let catalog = make_catalog(254, 0, 0);
        let slots = make_slots(254, 0, 0);
        let index = VirtualLegacyIndex::new(&catalog, &slots);

        assert_eq!(index.regular_count(), 254);
        assert_eq!(index.get_virtual_index("Regular0.esp"), Some(0));
        assert_eq!(index.get_virtual_index("Regular253.esp"), Some(253));
        assert_eq!(index.get_plugin_at_virtual_index(PluginKind::Regular, 0), Some("Regular0.esp"));
        assert_eq!(index.get_plugin_at_virtual_index(PluginKind::Regular, 253), Some("Regular253.esp"));
    }

    #[test]
    fn virtual_index_returns_overflow_sentinel_for_255th_regular() {
        let catalog = make_catalog(255, 0, 0);
        let slots = make_slots(255, 0, 0);
        let index = VirtualLegacyIndex::new(&catalog, &slots);

        assert_eq!(index.regular_count(), 254); // Only first 254 get game indices
        assert_eq!(index.get_virtual_index("Regular0.esp"), Some(0));
        assert_eq!(index.get_virtual_index("Regular253.esp"), Some(253));
        assert_eq!(index.get_virtual_index("Regular254.esp"), Some(VIRTUAL_LEGACY_REGULAR_OVERFLOW_SENTINEL));
        assert_eq!(index.get_plugin_at_virtual_index(PluginKind::Regular, 254), None);
    }

    #[test]
    fn virtual_index_maps_light_plugins_by_sub_index() {
        let catalog = make_catalog(0, 10, 0);
        let slots = make_slots(0, 10, 0);
        let index = VirtualLegacyIndex::new(&catalog, &slots);

        assert_eq!(index.light_count(), 10);
        assert_eq!(index.get_virtual_index("Light0.esl"), Some(0));
        assert_eq!(index.get_virtual_index("Light5.esl"), Some(5));
        assert_eq!(index.get_virtual_index("Light9.esl"), Some(9));
    }

    #[test]
    fn virtual_index_papyrus_get_mod_by_name_regular() {
        let catalog = make_catalog(254, 0, 0);
        let slots = make_slots(254, 0, 0);
        let index = VirtualLegacyIndex::new(&catalog, &slots);

        assert_eq!(adapt_papyrus_game_get_mod_by_name_virtual(&index, "Regular0.esp"), 0);
        assert_eq!(adapt_papyrus_game_get_mod_by_name_virtual(&index, "Regular253.esp"), 253);
        assert_eq!(adapt_papyrus_game_get_mod_by_name_virtual(&index, "Missing.esp"), 255);
    }

    #[test]
    fn virtual_index_papyrus_get_mod_by_name_light() {
        let catalog = make_catalog(0, 10, 0);
        let slots = make_slots(0, 10, 0);
        let index = VirtualLegacyIndex::new(&catalog, &slots);

        assert_eq!(adapt_papyrus_game_get_mod_by_name_virtual(&index, "Light0.esl"), 0x100);
        assert_eq!(adapt_papyrus_game_get_mod_by_name_virtual(&index, "Light5.esl"), 0x105);
        assert_eq!(adapt_papyrus_game_get_mod_by_name_virtual(&index, "Missing.esl"), 255);
    }

    #[test]
    fn virtual_index_papyrus_get_mod_name() {
        let catalog = make_catalog(5, 3, 0);
        let slots = make_slots(5, 3, 0);
        let index = VirtualLegacyIndex::new(&catalog, &slots);

        assert_eq!(adapt_papyrus_game_get_mod_name_virtual(&index, 0), "Regular0.esp");
        assert_eq!(adapt_papyrus_game_get_mod_name_virtual(&index, 4), "Regular4.esp");
        assert_eq!(adapt_papyrus_game_get_mod_name_virtual(&index, 5), ""); // out of range

        // Light index: 0x100 + light_index
        assert_eq!(adapt_papyrus_game_get_mod_name_virtual(&index, 0x100), "Light0.esl");
        assert_eq!(adapt_papyrus_game_get_mod_name_virtual(&index, 0x102), "Light2.esl");
        assert_eq!(adapt_papyrus_game_get_mod_name_virtual(&index, 0x103), ""); // out of range
    }

    #[test]
    fn virtual_index_is_mod_loaded() {
        let catalog = make_catalog(3, 2, 1);
        let slots = make_slots(3, 2, 1);
        let index = VirtualLegacyIndex::new(&catalog, &slots);

        assert!(index.is_plugin_loaded("Regular0.esp"));
        assert!(index.is_plugin_loaded("Light1.esl"));
        assert!(index.is_plugin_loaded("Medium0.esm"));
        assert!(!index.is_plugin_loaded("Missing.esp"));
    }

    #[test]
    fn virtual_index_qualify_form() {
        let catalog = make_catalog(2, 0, 0);
        let slots = make_slots(2, 0, 0);
        let index = VirtualLegacyIndex::new(&catalog, &slots);

        let form = index.qualify_form("Regular0.esp", 0x1234).unwrap();
        assert_eq!(form.local(), 0x1234);
        assert_eq!(form.source(), (0u128).to_be_bytes());

        assert!(index.qualify_form("Missing.esp", 0x1234).is_none());
        assert!(index.qualify_form("Regular0.esp", 0).is_none());
    }

    #[test]
    fn virtual_legacy_obscript_get_mod_index() {
        let catalog = make_catalog(3, 0, 0);
        let slots = make_slots(3, 0, 0);
        let index = VirtualLegacyIndex::new(&catalog, &slots);

        let result = adapt_virtual_legacy_obscript_load_order(
            &index, &catalog,
            VirtualLegacyObscriptCall::GetModIndex { plugin: "Regular1.esp".into() }
        );
        assert_eq!(result, VirtualLegacyObscriptResult::Integer(1));

        let result = adapt_virtual_legacy_obscript_load_order(
            &index, &catalog,
            VirtualLegacyObscriptCall::GetModIndex { plugin: "Missing.esp".into() }
        );
        assert_eq!(result, VirtualLegacyObscriptResult::Integer(255));
    }

    #[test]
    fn virtual_legacy_obscript_get_nth_mod_name() {
        let catalog = make_catalog(3, 0, 0);
        let slots = make_slots(3, 0, 0);
        let index = VirtualLegacyIndex::new(&catalog, &slots);

        let result = adapt_virtual_legacy_obscript_load_order(
            &index, &catalog,
            VirtualLegacyObscriptCall::GetNthModName { index: 0 }
        );
        assert_eq!(result, VirtualLegacyObscriptResult::String("Regular0.esp".into()));

        let result = adapt_virtual_legacy_obscript_load_order(
            &index, &catalog,
            VirtualLegacyObscriptCall::GetNthModName { index: 2 }
        );
        assert_eq!(result, VirtualLegacyObscriptResult::String("Regular2.esp".into()));

        let result = adapt_virtual_legacy_obscript_load_order(
            &index, &catalog,
            VirtualLegacyObscriptCall::GetNthModName { index: 5 }
        );
        assert_eq!(result, VirtualLegacyObscriptResult::String("".into()));
    }

    #[test]
    fn virtual_legacy_obscript_get_num_loaded_mods() {
        let catalog = make_catalog(5, 10, 3);
        let slots = make_slots(5, 10, 3);
        let index = VirtualLegacyIndex::new(&catalog, &slots);

        let result = adapt_virtual_legacy_obscript_load_order(
            &index, &catalog,
            VirtualLegacyObscriptCall::GetNumLoadedMods
        );
        assert_eq!(result, VirtualLegacyObscriptResult::Integer(18)); // 5 + 10 + 3
    }
}