//! Papyrus `MusicType` requests. The host resolves the form and updates the music stack.

use byroredux_core::ecs::Resource;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MusicTypeRequest {
    Add(u32),
    Remove(u32),
}

/// The ordered calls awaiting the music system. Drained each frame and cleared on save load.
#[derive(Debug, Default)]
pub struct PendingMusicTypes(pub Vec<MusicTypeRequest>);

impl Resource for PendingMusicTypes {}
