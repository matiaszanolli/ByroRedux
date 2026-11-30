//! Menus scripts open (M47.2): the requests a fragment raises for the
//! engine's native pages to present.
//!
//! `Actor.ShowBarterMenu()` opens the barter menu with the actor's vendor
//! faction; the binary owns the menu (prices, the merchant container, the
//! page). The request is presentation, raised and consumed within a frame.

use byroredux_core::ecs::storage::EntityId;
use byroredux_core::ecs::{Resource, World};

/// The vendor a script asked the player to barter with this frame.
/// `NOT_SAVED_BY_DESIGN`: consumed the frame it is raised.
#[derive(Debug, Default)]
pub struct PendingBarterMenu(pub Option<BarterRequest>);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BarterRequest {
    pub vendor: EntityId,
    /// Fallout's optional ShowBarterMenu price adjustment in percent.
    pub discount: i32,
}

impl Resource for PendingBarterMenu {}

/// Ask the engine to open the barter menu with `vendor`.
pub fn request_barter(world: &World, vendor: EntityId) {
    request_barter_with_discount(world, vendor, 0);
}

pub fn request_barter_with_discount(world: &World, vendor: EntityId, discount: i32) {
    match world.try_resource_mut::<PendingBarterMenu>() {
        Some(mut pending) => pending.0 = Some(BarterRequest { vendor, discount }),
        None => log::debug!("ShowBarterMenu skipped: no barter menu installed"),
    }
}

/// Take this frame's barter request.
pub fn take_barter_request(world: &World) -> Option<BarterRequest> {
    world
        .try_resource_mut::<PendingBarterMenu>()
        .and_then(|mut pending| pending.0.take())
}

pub fn register(world: &mut World) {
    world.init_resource::<PendingBarterMenu>();
}
