//! The Vanilla Skyrim acceptance row (crafting-support PRD §7.2) over the installed masters: the recipes the
//! live gates do not walk, with their authored costs, results and rewards.
//!
//!   cargo test --release -p byroredux --bin byroredux vanilla_skyrim_crafting -- --ignored

use super::*;
use crate::cell_loader::load_order::parse_record_indexes_in_load_order;
use byroredux_core::character::components::Perks;
use byroredux_core::ecs::components::ActorValues;
use byroredux_core::ecs::resources::ItemInstancePool;
use byroredux_plugin::esm::test_paths::{require_or_skip, skyrim_se_data_dir};
use byroredux_scripting::PendingSkillAdvances;

// `Skyrim.esm` recipes.
const STEEL_ARMOR: u32 = 0x000D_D975;
const BEEF_STEW: u32 = 0x000F_4313;
const IRON_INGOT_RECIPE: u32 = 0x000A_30C3;
const LEATHER_STRIPS: u32 = 0x000F_7F43;
const SHARPEN_STEEL_SWORD: u32 = 0x000F_46AE;
const SHARPEN_BLADE_OF_WOE: u32 = 0x0010_8C88;

/// The Steel Smithing perk the steel armor recipe asks for.
const STEEL_SMITHING: u32 = 0x000C_B40D;
/// The Arcane Blacksmith perk an improvement of an enchanted item asks for.
const ARCANE_BLACKSMITH: u32 = 0x0005_218E;
const STEEL_ARMOR_ITEM: u32 = 0x0001_3952;
const STEEL_SWORD_ITEM: u32 = 0x0001_3989;
const BLADE_OF_WOE_ITEM: u32 = 0x0009_64C9;
const STEEL_INGOT_ITEM: u32 = 0x0005_ACE5;

struct Vanilla {
    world: World,
    player: EntityId,
    index: EsmIndex,
}

impl Vanilla {
    /// A bench for `recipe`: a placement of the lowest-numbered furniture the load order gives its keyword.
    fn bench_for(&mut self, recipe: u32) -> (EntityId, WorkbenchData) {
        let keyword = self.index.recipes[&recipe].workbench_form;
        let base = self
            .index
            .workbenches
            .keys()
            .copied()
            .filter(|base| self.index.placed_object_keywords.get(base).is_some_and(|words| words.contains(&keyword)))
            .min()
            .expect("a station carries the keyword");
        (place(&mut self.world, base), self.index.workbenches[&base])
    }

    /// Hold the authored ingredients, craft once, and answer what the inventory and the XP queue gained: the
    /// ingredients must all be gone.
    fn make(&mut self, recipe: u32, bench: EntityId) -> (u32, u32, Vec<f32>) {
        let cobj = self.index.recipes[&recipe].clone();
        *self.world.get_mut::<Inventory>(self.player).unwrap() = Inventory::new();
        for &(item, count) in &cobj.components {
            give(&mut self.world, self.player, item, count);
        }
        self.world.resource_mut::<PendingSkillAdvances>().0.clear();
        craft(&self.world, recipe, bench).unwrap_or_else(|reason| panic!("{}: {reason}", cobj.editor_id));
        let inventory = self.world.get::<Inventory>(self.player).unwrap();
        for &(item, _) in &cobj.components {
            assert_eq!(inventory.count_of(item), 0, "{}: ingredient {item:08X}", cobj.editor_id);
        }
        let queued = self.world.resource::<PendingSkillAdvances>().0.iter().map(|(_, xp)| *xp).collect();
        (cobj.created_form, inventory.count_of(cobj.created_form), queued)
    }

    fn listed(&self, recipe: u32, bench: EntityId) -> bool {
        recipes_at(&self.world, bench).iter().any(|view| view.form_id == recipe)
    }
}

fn load() -> Option<Vanilla> {
    let data = skyrim_se_data_dir();
    let masters = ["Skyrim.esm", "Update.esm"].map(|name| data.join(name));
    if !masters.iter().all(|path| path.is_file()) {
        require_or_skip("Skyrim.esm and Update.esm");
        return None;
    }
    let paths: Vec<&str> = masters.iter().map(|path| path.to_str().unwrap()).collect();
    let (index, _) = parse_record_indexes_in_load_order(&paths).unwrap();
    let (mut world, player) = crafting_world(&index);
    byroredux_scripting::install_actor_value_names(&mut world, &index);
    crate::inventory::install_catalog(&mut world, &index);
    world.insert_resource(byroredux_scripting::ScriptGame(index.game));
    world.insert_resource(PendingSkillAdvances::default());
    world.insert_resource(ItemInstancePool::new());
    let smithing = world.resource::<byroredux_scripting::ActorValueNames>().resolve("Smithing").unwrap();
    world.insert(player, ActorValues::from_pairs([(smithing, 45.0)]));
    world.insert(player, Perks::default());
    Some(Vanilla { world, player, index })
}

/// A perk-gated forge recipe, a cooked item, a smelted ingot, cut leather, an improvement of one of two copies
/// and the free Blade of Woe improvement: each costs and yields what its record authors, and only the forge and
/// the grindstone credit Smithing (CRFT-DATA-009, CRFT-DATA-010, CRFT-GATE-005).
#[test]
#[ignore = "needs Skyrim SE game data on disk"]
fn vanilla_skyrim_crafting_matches_its_records() {
    let Some(mut game) = load() else { return };
    let value = |game: &Vanilla, item: u32| game.index.items[&item].common.value;

    let (forge, data) = game.bench_for(STEEL_ARMOR);
    assert_eq!(data.uses_skill, SKILL_SMITHING);
    assert!(!game.listed(STEEL_ARMOR, forge), "hidden without Steel Smithing");
    game.world.get_mut::<Perks>(game.player).unwrap().set_rank(STEEL_SMITHING, 1);
    assert!(game.listed(STEEL_ARMOR, forge));
    let (made, count, xp) = game.make(STEEL_ARMOR, forge);
    assert_eq!((made, count), (STEEL_ARMOR_ITEM, 1));
    assert_eq!(xp, vec![smithing_xp(value(&game, STEEL_ARMOR_ITEM))]);

    // A cooking pot, a smelter and a tanning rack author no skill.
    for (recipe, yields) in [(BEEF_STEW, 1), (IRON_INGOT_RECIPE, 1), (LEATHER_STRIPS, 4)] {
        let (bench, data) = game.bench_for(recipe);
        assert_eq!(data.uses_skill, SKILL_NONE, "{recipe:08X}");
        let (_, count, xp) = game.make(recipe, bench);
        assert_eq!((count, xp), (yields, vec![]), "{recipe:08X}");
    }

    // Two copies of one sword, one already Fine: the plain one is improved, to what 45 Smithing reaches.
    let (grindstone, _) = game.bench_for(SHARPEN_STEEL_SWORD);
    *game.world.get_mut::<Inventory>(game.player).unwrap() = Inventory::new();
    let fine = game.world.resource_mut::<ItemInstancePool>().allocate(byroredux_core::ecs::resources::ItemInstance { quality: 1, ..Default::default() });
    game.world.get_mut::<Inventory>(game.player).unwrap().push(ItemStack { base_form_id: STEEL_SWORD_ITEM, count: 1, instance: Some(fine) });
    give(&mut game.world, game.player, STEEL_SWORD_ITEM, 1);
    give(&mut game.world, game.player, STEEL_INGOT_ITEM, 1);
    game.world.resource_mut::<PendingSkillAdvances>().0.clear();
    craft(&game.world, SHARPEN_STEEL_SWORD, grindstone).unwrap();
    let rows = game.world.get::<Inventory>(game.player).unwrap().items.clone();
    let qualities: Vec<u8> = rows.iter().filter(|row| row.base_form_id == STEEL_SWORD_ITEM).map(|row| crate::smithing::stack_quality(&game.world, row)).collect();
    assert_eq!(qualities, vec![1, 2]);
    assert_eq!(game.world.get::<Inventory>(game.player).unwrap().count_of(STEEL_INGOT_ITEM), 0);
    let queued = game.world.resource::<PendingSkillAdvances>().0.clone();
    assert_eq!(queued, vec![("Smithing".to_owned(), crate::smithing::improvement_xp(value(&game, STEEL_SWORD_ITEM), 0, 2))]);

    assert!(game.index.recipes[&SHARPEN_BLADE_OF_WOE].components.is_empty());
    let (grindstone, _) = game.bench_for(SHARPEN_BLADE_OF_WOE);
    *game.world.get_mut::<Inventory>(game.player).unwrap() = Inventory::new();
    give(&mut game.world, game.player, BLADE_OF_WOE_ITEM, 1);
    assert!(!game.listed(SHARPEN_BLADE_OF_WOE, grindstone), "the blade is enchanted: hidden without Arcane Blacksmith");
    game.world.get_mut::<Perks>(game.player).unwrap().set_rank(ARCANE_BLACKSMITH, 1);
    assert!(game.listed(SHARPEN_BLADE_OF_WOE, grindstone), "listed at no cost");
    craft(&game.world, SHARPEN_BLADE_OF_WOE, grindstone).unwrap();
    let rows = game.world.get::<Inventory>(game.player).unwrap().items.clone();
    assert_eq!(rows.iter().map(|row| (row.base_form_id, row.count, crate::smithing::stack_quality(&game.world, row))).collect::<Vec<_>>(), vec![(BLADE_OF_WOE_ITEM, 1, 2)]);
}
