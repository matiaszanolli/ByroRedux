//! The pool's limits as universal settings (WKP-RES-005, WKP-OBS-003): one registry entry each,
//! read once at boot, before anything is submitted. A thread count or class cap of 0 keeps the
//! engine's rule, and no value takes the pool past half the available parallelism (WKP-POOL-002).

use super::{engine_class_caps, PoolConfig, WorkerPool};
use byroredux_core::ecs::World;
use byroredux_core::settings::{SettingEntry, SettingValue, SettingsError, SettingsRegistry};
use std::time::Duration;

pub(crate) const THREADS_SETTING_ID: &str = "workers.threads";
/// In [`super::Class`] order, as are the budgets.
pub(crate) const CLASS_CAP_SETTING_IDS: [&str; 3] =
    ["workers.visible_cap", "workers.streaming_cap", "workers.background_cap"];
pub(crate) const CLASS_BUDGET_SETTING_IDS: [&str; 3] =
    ["workers.visible_budget_mib", "workers.streaming_budget_mib", "workers.background_budget_mib"];
pub(crate) const WAIT_WARN_SETTING_ID: &str = "workers.wait_warn_ms";

/// The byte budgets' slider range, in MiB: an engine choice, wide enough to halve or double the
/// largest default. A job larger than its class's budget still runs, alone.
const BUDGET_RANGE_MIB: (f32, f32) = (16.0, 1024.0);

/// Register the eight entries. Their defaults are [`PoolConfig::engine`]'s.
pub(crate) fn register_settings(registry: &mut SettingsRegistry) -> Result<(), SettingsError> {
    let defaults = PoolConfig::engine();
    let most = defaults.workers as f32;
    let mut add = |id: &str, label: &str, description: &str, default: f32, (min, max): (f32, f32), step: f32, unit: &str| {
        registry.register(SettingEntry {
            restart_required: true,
            ..SettingEntry::slider(id, "Performance", label, description, default, min, max, step, unit)
        })
    };

    add(
        THREADS_SETTING_ID,
        "Background worker threads",
        "Threads that load and prepare content in the background. 0 uses half the processor's threads, which is also the most.",
        0.0,
        (0.0, most),
        1.0,
        "",
    )?;
    for (id, label) in CLASS_CAP_SETTING_IDS.into_iter().zip([
        "Workers for visible work",
        "Workers for streaming work",
        "Workers for background work",
    ]) {
        add(id, label, "The most workers this class of work may use at once. 0 uses the engine's rule.", 0.0, (0.0, most), 1.0, "")?;
    }
    for ((id, label), bytes) in CLASS_BUDGET_SETTING_IDS
        .into_iter()
        .zip(["Memory for visible work", "Memory for streaming work", "Memory for background work"])
        .zip(defaults.class_budgets)
    {
        add(
            id,
            label,
            "Memory the running jobs of this class may hold together. A single larger job still runs, alone.",
            (bytes >> 20) as f32,
            BUDGET_RANGE_MIB,
            16.0,
            " MiB",
        )?;
    }
    add(
        WAIT_WARN_SETTING_ID,
        "Long-wait warning",
        "Log the first job of each kind that waited longer than this for a worker.",
        defaults.wait_warn.as_millis() as f32,
        (10.0, 10_000.0),
        10.0,
        " ms",
    )
}

impl PoolConfig {
    /// The engine's configuration with `registry`'s values over it.
    pub(crate) fn from_settings(registry: &SettingsRegistry) -> Self {
        let number = |id: &str| match registry.get(id).map(|entry| &entry.value) {
            Some(SettingValue::Number(value)) => Some(value.round().max(0.0) as u64),
            _ => None,
        };
        let mut cfg = Self::engine();
        if let Some(threads @ 1..) = number(THREADS_SETTING_ID) {
            cfg.workers = (threads as usize).min(cfg.workers);
            cfg.class_caps = engine_class_caps(cfg.workers);
        }
        for class in 0..3 {
            if let Some(cap @ 1..) = number(CLASS_CAP_SETTING_IDS[class]) {
                cfg.class_caps[class] = (cap as usize).min(cfg.workers);
            }
            if let Some(mib) = number(CLASS_BUDGET_SETTING_IDS[class]) {
                cfg.class_budgets[class] = mib << 20;
            }
        }
        if let Some(ms) = number(WAIT_WARN_SETTING_ID) {
            cfg.wait_warn = Duration::from_millis(ms);
        }
        cfg
    }
}

/// Rebuild the boot pool to the stored settings. Boot calls this once the settings have loaded and
/// before it registers the engine's pool; nothing has been submitted by then.
pub(crate) fn apply_settings(world: &mut World) {
    let wanted = world.try_resource::<SettingsRegistry>().map(|registry| PoolConfig::from_settings(&registry));
    if let Some(cfg) = wanted
        && world.try_resource::<WorkerPool>().is_none_or(|pool| *pool.config() != cfg)
    {
        world.insert_resource(WorkerPool::new(cfg));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn registry() -> SettingsRegistry {
        let mut registry = SettingsRegistry::default();
        register_settings(&mut registry).unwrap();
        registry
    }

    fn with(id: &str, value: f32) -> PoolConfig {
        let mut registry = registry();
        registry.set(id, SettingValue::Number(value)).unwrap();
        PoolConfig::from_settings(&registry)
    }

    #[test]
    fn untouched_settings_build_the_engines_pool() {
        assert_eq!(PoolConfig::from_settings(&registry()), PoolConfig::engine());
        assert_eq!(registry().entries().len(), 8);
        assert!(registry().entries().all(|entry| entry.restart_required));
    }

    /// Each setting moves its own field and no other.
    #[test]
    fn each_setting_changes_its_own_limit() {
        let engine = PoolConfig::engine();
        let one = with(THREADS_SETTING_ID, 1.0);
        assert_eq!((one.workers, one.class_caps), (1, [1; 3]));
        assert_eq!((one.class_budgets, one.wait_warn), (engine.class_budgets, engine.wait_warn));

        for class in 0..3 {
            let mut caps = engine.class_caps;
            caps[class] = 1;
            assert_eq!(with(CLASS_CAP_SETTING_IDS[class], 1.0), PoolConfig { class_caps: caps, ..engine.clone() });

            let mut budgets = engine.class_budgets;
            budgets[class] = 64 << 20;
            assert_eq!(
                with(CLASS_BUDGET_SETTING_IDS[class], 64.0),
                PoolConfig { class_budgets: budgets, ..engine.clone() }
            );
        }

        assert_eq!(
            with(WAIT_WARN_SETTING_ID, 250.0),
            PoolConfig { wait_warn: Duration::from_millis(250), ..engine }
        );
    }

    /// A cap above a lowered thread count is held to it, and the registry refuses a count past
    /// WKP-POOL-002's half.
    #[test]
    fn no_value_passes_the_worker_count() {
        let mut registry = registry();
        let most = PoolConfig::engine().workers as f32;
        registry.set(THREADS_SETTING_ID, SettingValue::Number(1.0)).unwrap();
        registry.set(CLASS_CAP_SETTING_IDS[1], SettingValue::Number(most)).unwrap();
        assert_eq!(PoolConfig::from_settings(&registry).class_caps[1], 1);
        assert!(registry.set(THREADS_SETTING_ID, SettingValue::Number(most + 1.0)).is_err());
    }

    #[test]
    fn boot_rebuilds_the_pool_to_the_stored_values() {
        let mut world = World::new();
        world.insert_resource(WorkerPool::default());
        let mut stored = registry();
        stored.set(THREADS_SETTING_ID, SettingValue::Number(1.0)).unwrap();
        world.insert_resource(stored);
        apply_settings(&mut world);
        assert_eq!(world.resource::<WorkerPool>().workers(), 1);
    }
}
