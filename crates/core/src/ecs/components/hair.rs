//! The hair class of a canonical material (M57, `docs/prd/hair-shading.md`).
//!
//! Set once, by the translate step, from what the game's data says
//! (HAIR-CLS-001). The class is its own field beside every other material
//! property: nothing derives it from the subsurface class, and nothing derives
//! the subsurface class from it (HAIR-CLS-010).

/// The core threshold of a hair draw whose content authors none: 217 / 255
/// (0.85), chosen on the Phase 2 close-ups. At 90 / 255, the median of the
/// authored references, a soft-edged card's whole gradient above a third
/// coverage turned solid (`docs/engine/hair-shading.md` § Core threshold).
pub const HAIR_ENGINE_CORE_THRESHOLD: f32 = 217.0 / 255.0;

/// The coverage at which a hair card turns solid, and where the value came
/// from (HAIR-EDGE-003).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct HairCoreThreshold {
    pub value: f32,
    /// `true` for the content's own alpha-test reference.
    pub authored: bool,
}

impl HairCoreThreshold {
    /// The `mat.dump` line.
    pub fn dump_line(self) -> String {
        let source = if self.authored {
            "authored"
        } else {
            "engine constant"
        };
        format!("hair_core_threshold: {:.4} ({source})", self.value)
    }
}

/// Which authored signal says "this is hair": a row of PRD §3.1, or the debug
/// console.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[cfg_attr(feature = "inspect", derive(serde::Serialize, serde::Deserialize))]
pub enum HairSignal {
    /// S1: a Skyrim or Fallout 4 `BSLightingShaderProperty` of type Hair Tint.
    HairTintShader,
    /// S6: the Fallout 3 / New Vegas lit shader's `Hair` flag.
    FalloutHairFlag,
    /// `mat.set <entity> hair 1`, for A/B captures. Content never carries it
    /// (HAIR-OBS-004).
    Console,
}

impl HairSignal {
    /// Signal source and §3.1 row, as `mat.dump` prints them.
    pub fn label(self) -> &'static str {
        match self {
            Self::HairTintShader => "shader, S1",
            Self::FalloutHairFlag => "shader, S6",
            Self::Console => "none, mat.set",
        }
    }
}

/// Why a material that carries a signal is not hair.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[cfg_attr(feature = "inspect", derive(serde::Serialize, serde::Deserialize))]
pub enum HairWithheld {
    /// The material file the mesh names has its hair flag off (HAIR-CLS-011).
    MaterialFileHairOff,
    /// A Skyrim Hair Tint shape textured from an `armor` folder (HAIR-CLS-016).
    ArmorTexture,
}

impl HairWithheld {
    pub fn label(self) -> &'static str {
        match self {
            Self::MaterialFileHairOff => "material file bHair off, HAIR-CLS-011",
            Self::ArmorTexture => "armor texture folder, HAIR-CLS-016",
        }
    }
}

/// The classification outcome of one material (PRD §3.3). `fibre-fallback` is
/// not here: it is decided per fragment, from the strand tangent.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
#[cfg_attr(feature = "inspect", derive(serde::Serialize, serde::Deserialize))]
pub enum HairClass {
    #[default]
    Surface,
    /// Hair, from this signal.
    Fibre(HairSignal),
    /// The signal is present and a stated rule overrules it. Shaded as surface.
    Withheld(HairSignal, HairWithheld),
}

impl HairClass {
    pub fn is_fibre(self) -> bool {
        matches!(self, Self::Fibre(_))
    }

    /// The `mat.dump` line, in the `<field>: <value> (<signal>)` shape.
    pub fn dump_line(self) -> String {
        match self {
            Self::Surface => "hair_class: surface (none)".to_string(),
            Self::Fibre(signal) => format!("hair_class: fibre ({})", signal.label()),
            Self::Withheld(signal, why) => format!(
                "hair_class: surface ({} withheld: {})",
                signal.label(),
                why.label()
            ),
        }
    }
}
