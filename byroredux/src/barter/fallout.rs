use byroredux_plugin::equip::ResolvedNpc;
use byroredux_plugin::esm::records::actor::LeveledPick;
use byroredux_plugin::esm::records::{EsmIndex, ItemKind, ItemRecord, NpcRecord};

pub(super) fn services(index: &EsmIndex, actor: u32, pick: Option<LeveledPick>) -> Option<u32> {
    const AUTO_CALC_SERVICE: u32 = 1 << 23;
    let base = index
        .npcs
        .get(&actor)
        .or_else(|| index.creatures.get(&actor))?;
    let base = NpcRecord { leveled_pick: pick, ..base.clone() };
    let npc = ResolvedNpc::resolve(&base, index);
    if npc.ai_data.acbs_flags & AUTO_CALC_SERVICE != 0
        && let Some(services) = index
            .classes
            // Class rides "Use Stats" with SPECIAL and level, as every other class reader takes it (#7868).
            .get(&npc.stats.class_form_id)
            .and_then(|class| class.fallout_services)
    {
        return Some(services);
    }
    npc.ai_data.fallout_services
}

pub(super) fn sells(services: Option<u32>, item: &ItemRecord) -> bool {
    const WEAPONS: u32 = 1 << 0;
    const ARMOR: u32 = 1 << 1;
    const ALCOHOL: u32 = 1 << 2;
    const BOOKS: u32 = 1 << 3;
    const FOOD: u32 = 1 << 4;
    const CHEMS: u32 = 1 << 5;
    const STIMPAKS: u32 = 1 << 6;
    const MISCELLANEOUS: u32 = 1 << 10;

    let category = match item.kind {
        ItemKind::Weapon { .. } | ItemKind::Ammo { .. } | ItemKind::Mod { .. } => WEAPONS,
        ItemKind::Armor { .. } => ARMOR,
        ItemKind::Book { .. } => BOOKS,
        ItemKind::Aid { medicine, food, .. } => match item.common.fallout_equip_type {
            Some(10) => CHEMS,
            Some(11) => STIMPAKS,
            Some(12) => FOOD,
            Some(13) => ALCOHOL,
            _ if medicine => STIMPAKS,
            _ if food => FOOD,
            _ => CHEMS,
        },
        ItemKind::Key => return false,
        _ => MISCELLANEOUS,
    };
    !item.common.non_playable && services.is_none_or(|services| services & category != 0)
}

#[derive(Debug, Clone, Copy)]
pub(super) struct ConditionValue {
    pub base: f32,
    pub multiplier: f32,
    pub exponent: f32,
}

impl ConditionValue {
    pub(super) fn apply(self, value: u32, condition: Option<f32>) -> u32 {
        let Some(condition) = condition.filter(|value| (0.0..=1.0).contains(value)) else {
            return value;
        };
        // The GECK value formula uses condition in tens of percent.
        let factor = self.base
            + (1.0 - self.base) * self.multiplier * (condition * 10.0).powf(self.exponent);
        (value as f32 * factor).round() as u32
    }
}
