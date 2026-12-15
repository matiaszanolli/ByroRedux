//! Tree type classification for TREE-RND-003.
//! Used by the billboard system to set appropriate material flags:
//! - Bark: opaque (no alpha test)
//! - Foliage: alpha-tested and two-sided
//! - Unknown: default to foliage (conservative)

// Classification of a tree billboard for TREE-RND-003 material flagging.
pub enum TreeType {
    /// Tree bark — billboard should be opaque (no alpha test).
    Bark,
    /// Tree foliage — billboard should be alpha-tested and two-sided.
    Foliage,
    /// Unknown classification — default to foliage (conservative).
    Unknown,
}

use crate::ecs::storage::Component;
use crate::ecs::sparse_set::SparseSetStorage;

impl Component for TreeType {
    type Storage = SparseSetStorage<Self>;

    const TRACK_CHANGES: bool = false;
}

impl TreeType {
    /// Whether this tree type should have alpha testing enabled.
    pub fn has_alpha_test(self) -> bool {
        matches!(self, Self::Foliage | Self::Unknown)
    }

    /// Whether this tree type should have two-sided lighting.
    pub fn two_sided(self) -> bool {
        matches!(self, Self::Foliage | Self::Unknown)
    }

    /// Whether this tree type should be opaque (no alpha test).
    pub fn is_opaque(self) -> bool {
        matches!(self, Self::Bark)
    }
}

/// Default tree type when none is specified: conservative foliage.
pub const fn default_tree_type() -> TreeType {
    TreeType::Unknown
}
