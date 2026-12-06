//! The item a Fallout 4 modification is being judged for — what `ModdedItemHasKeyword` (CTDA function 749, xEdit
//! `wbDefinitionsFO4.pas`) reads.
//!
//! A modification recipe's conditions name keywords of the *item being modded*, for example the size keywords an
//! armor's size modification adds (`co_condition_IsSize…`): the keywords the base record carries, plus those its
//! installed modifications add, minus those they remove. The item is not an entity, so the keyword set it has
//! with its installed modifications is lent to the evaluator for the length of one evaluation, the way
//! [`crate::tempering`] lends the item being improved.

use byroredux_core::ecs::resource::Resource;
use byroredux_core::ecs::world::World;

/// The keywords of the item being modded. `NOT_SAVED_BY_DESIGN`: set for one evaluation.
#[derive(Debug, Default, Clone)]
pub struct ModdedItem {
    pub keywords: Vec<u32>,
}

impl Resource for ModdedItem {}

/// Install the evaluation context.
pub fn install(world: &mut World) {
    world.init_resource::<ModdedItem>();
}

/// Whether the item being modded carries `keyword` (`ModdedItemHasKeyword`); false with no item set.
pub fn modded_item_has_keyword(world: &World, keyword: u32) -> bool {
    keyword != 0 && world.try_resource::<ModdedItem>().is_some_and(|item| item.keywords.contains(&keyword))
}

/// Run `f` with `keywords` as the item being modded, then clear it.
pub fn with_modded_item<R>(world: &World, keywords: &[u32], f: impl FnOnce() -> R) -> R {
    if let Some(mut item) = world.try_resource_mut::<ModdedItem>() {
        item.keywords = keywords.to_vec();
    }
    let result = f();
    if let Some(mut item) = world.try_resource_mut::<ModdedItem>() {
        item.keywords.clear();
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_item_being_modded_is_lent_for_one_evaluation() {
        let mut world = World::new();
        install(&mut world);
        assert!(!modded_item_has_keyword(&world, 7), "no item set");
        with_modded_item(&world, &[7, 9], || {
            assert!(modded_item_has_keyword(&world, 7));
            assert!(!modded_item_has_keyword(&world, 8));
            assert!(!modded_item_has_keyword(&world, 0), "a NULL keyword is never carried");
        });
        assert!(!modded_item_has_keyword(&world, 7), "the mark is cleared");
    }
}
