//! The settings the engine always registers.
//!
//! Lives in `core` rather than in the debug-UI crate that used to own it, so
//! the launcher can build the identical registry without linking
//! `egui-ash-renderer` — and therefore Vulkan. That is the whole mechanism
//! behind "one model, two skins" (`docs/engine/launcher.md` §4): the launcher
//! and the in-game menu render the same [`SettingEntry`] values and submit the
//! same [`SettingChange`](super::SettingChange) back, differing only in widgets.
//!
//! Nothing here may reference a renderer, window, or UI type. The values are
//! plain data; the ID constants are the stable contract between whoever
//! registers a setting and whoever applies it.

use super::{SettingChoice, SettingEntry, SettingsError, SettingsRegistry};

/// Stable registry key for the overlay's own scale control. Other engine
/// modules can register settings beside it without depending on this crate.
pub const OVERLAY_SCALE_SETTING_ID: &str = "interface.overlay_scale";

/// Stable keys for the player-facing HUD and camera settings.
pub const SHOW_CROSSHAIR_SETTING_ID: &str = "interface.show_crosshair";
pub const SHOW_PROMPTS_SETTING_ID: &str = "interface.show_prompts";
pub const SHOW_VITALS_SETTING_ID: &str = "interface.show_vitals";
pub const SHOW_OBJECTIVES_SETTING_ID: &str = "interface.show_objectives";
pub const FOV_SETTING_ID: &str = "gameplay.field_of_view";
/// Game Music MUS-MIX-001 — the background music level (0..1), scaling music
/// and nothing else. Registered at the authored level (1.0); the engine seeds
/// the game's own `fDefaultMusicVolume` as the default before stored values
/// load ([`SettingsRegistry::set_default`], Q4).
pub const MUSIC_VOLUME_SETTING_ID: &str = "audio.music_volume";

/// Stable registry key for the temporal reconstruction path. The value is the
/// same spec string the `r.upscaler` console command and the `--upscaler` /
/// `--fsr-quality` CLI pair accept, so all three routes share one grammar and
/// the binary parses it in exactly one place.
pub const UPSCALER_SETTING_ID: &str = "render.upscaler";
/// #6196 — width of the height-based terrain layer blend's transition band,
/// in normalised height units. 0 disables height blending.
pub const TERRAIN_HEIGHT_BLEND_BAND_SETTING_ID: &str = "render.terrain_height_blend_band";
/// Default band: the transition depth of the height-blend formulation this
/// implements (Mishkinis, "Advanced Terrain Texture Splatting", 2013, whose
/// listing uses `depth = 0.2`). A starting point to tune by eye, not a
/// measured property of any game's data.
pub const TERRAIN_HEIGHT_BLEND_BAND_DEFAULT: f32 = 0.2;
/// #6197 — relief amplitude of the near-camera terrain parallax, in metres
/// (the renderer works in world units; the host converts once, where the
/// setting is broadcast). 0 disables the effect.
pub const TERRAIN_PARALLAX_DEPTH_SETTING_ID: &str = "render.terrain_parallax_depth_m";
/// A few centimetres of relief: stones standing proud of the dirt between
/// them without reading as geometry. A starting point to tune by eye — the
/// source height maps are normalised per texture, so no game's data fixes it.
pub const TERRAIN_PARALLAX_DEPTH_DEFAULT_M: f32 = 0.08;
/// #6197 — camera distance, in metres, where terrain parallax has faded to
/// plain shading (it starts fading at half of it). 0 disables the effect.
pub const TERRAIN_PARALLAX_RANGE_SETTING_ID: &str = "render.terrain_parallax_range_m";
pub const TERRAIN_PARALLAX_RANGE_DEFAULT_M: f32 = 20.0;
/// Prototype — relief amplitude, in metres, of the parallax generated for
/// static meshes that author no height map (walls, rock faces, large objects):
/// the mesh's normal map, integrated (`byroredux-terrain-height`), when it
/// tiles. Read at mesh spawn, so it applies to cells loaded after the change.
/// 0 (the default) leaves every static mesh exactly as authored.
pub const STATIC_PARALLAX_DEPTH_SETTING_ID: &str = "render.static_parallax_depth_m";
pub const STATIC_PARALLAX_DEPTH_DEFAULT_M: f32 = 0.0;

/// Distance softening of the near terrain toward the look of the distant LOD
/// ring: 0 = off, 1 = soften from about a third of the ring out (fully
/// softened at 0.65 of the ring edge, ramping from half of that). The host maps
/// it to the camera distance at which the near terrain is fully softened.
pub const TERRAIN_LOD_SOFTEN_SETTING_ID: &str = "render.terrain_lod_soften";
/// A starting point to tune by eye: the baked LOD diffuse is a fixed, much
/// lower resolution than the tiled splat layers, so the join reads as a step
/// in detail unless the near terrain's detail gives way first.
pub const TERRAIN_LOD_SOFTEN_DEFAULT: f32 = 0.5;
/// TSD-4 (docs/engine/terrain-displacement.md) — relief amplitude, in metres,
/// of the displaced terrain patches drawn on the squares nearest the camera.
/// The patch geometry carries this much of the relief; the parallax march
/// covers only the rest of `render.terrain_parallax_depth_m` (§3.6). 0 turns
/// the patches off.
pub const TERRAIN_PATCH_AMPLITUDE_SETTING_ID: &str = "render.terrain_patch_amplitude_m";
/// §9's review decision: 3 cm, the starting point the stage was measured at.
pub const TERRAIN_PATCH_AMPLITUDE_DEFAULT_M: f32 = 0.03;
/// TSD-4 — camera distance, in metres, where the patch relief has faded to the
/// base surface (it starts fading at half of it). 0 turns the patches off.
pub const TERRAIN_PATCH_RANGE_SETTING_ID: &str = "render.terrain_patch_range_m";
/// §9's review decision: 6 m, the starting point the stage was measured at.
pub const TERRAIN_PATCH_RANGE_DEFAULT_M: f32 = 6.0;
/// The slider's top. The renderer reserves 24 patch slots of 3.66 m squares,
/// and a square is kept until 1 m past the range: at 7 m the squares within
/// reach number about 20 on flat ground, so the pool still covers the whole
/// fade. Past that the farthest squares inside the range go without a patch.
pub const TERRAIN_PATCH_RANGE_MAX_M: f32 = 7.0;
/// TSD-4.3 (§7.3) — the screen-space lattice-level threshold, in render px²:
/// a patch draws its fine lattice while one fine-lattice triangle at the
/// square's nearest point projects to at least this area, and drops to the
/// coarse one below half of it. Lower is finer and costlier; 0 makes every
/// patch fine.
pub const TERRAIN_PATCH_A_FINE_SETTING_ID: &str = "render.terrain_patch_fine_threshold_px2";
/// The §8.5 sweep's pick: at 480 render lines 128 px² selects the squares
/// 4.1's 2 m distance rule did, and at 675–696 lines (the sweep's "960" runs,
/// clamped by the monitor, §8.9) 32–64 px² added fine squares for up to 0.9 ms
/// with nothing measured in return.
pub const TERRAIN_PATCH_A_FINE_DEFAULT_PX2: f32 = 128.0;
/// M39 — texture streaming (docs/prd/texture-streaming.md TXS-RES-008), a
/// [`TextureStreamingMode`] choice. The shipped presets leave it at the
/// default (decision Q5).
pub const TEXTURE_STREAMING_SETTING_ID: &str = "render.texture_streaming";

/// Which first uploads stream: install the floor levels, then promote by
/// need. [`Off`](Self::Off) is the full-chain upload, the same-binary control
/// of every streaming A/B.
///
/// The type's own default is `Off` (a registry streams nothing until its host
/// says so); the setting's default is [`TEXTURE_STREAMING_DEFAULT`].
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub enum TextureStreamingMode {
    #[default]
    Off,
    /// Only textures read from a BA2 DX10 record, whose floor read costs
    /// only the floor (decision Q6; BSA and loose follow at Phase 4).
    Auto,
    On,
}

impl TextureStreamingMode {
    pub const fn choice(self) -> &'static str {
        match self {
            Self::Off => "off",
            Self::Auto => "auto",
            Self::On => "on",
        }
    }

    pub fn from_choice(value: &str) -> Option<Self> {
        [Self::Off, Self::Auto, Self::On]
            .into_iter()
            .find(|mode| mode.choice() == value)
    }

    /// Whether anything may stream.
    pub fn enabled(self) -> bool {
        self != Self::Off
    }

    /// Whether a first upload streams, given the host's word on whether its
    /// bytes came from a BA2 DX10 record.
    pub fn streams(self, dx10_record: bool) -> bool {
        match self {
            Self::Off => false,
            Self::Auto => dx10_record,
            Self::On => true,
        }
    }
}

/// Decision Q6: Phase 2's exit passed, so BA2 DX10 sources stream by default.
pub const TEXTURE_STREAMING_DEFAULT: TextureStreamingMode = TextureStreamingMode::Auto;
/// M39 — the texture pool budget override, in MiB (TXS-BUD-005). 0, the
/// default, uses the budget derived from the live device-local budget
/// (decision Q4); any other value is the budget, which is how the minimum
/// card is emulated on a larger one and how benches pin it. The shipped
/// presets leave it at the default (decision Q5).
pub const TEXTURE_BUDGET_MIB_SETTING_ID: &str = "render.texture_budget_mib";
/// Anisotropic filtering of the material samplers. They are built with the
/// Vulkan context, so a change applies at the next launch.
pub const TEXTURE_ANISOTROPIC_LEVEL_SETTING_ID: &str = "render.anisotropic_level";
/// 16×, what the material samplers have used since #136.
pub const TEXTURE_ANISOTROPIC_LEVEL_DEFAULT: u8 = 16;
/// The selectable levels; 1 turns anisotropic filtering off.
pub const TEXTURE_ANISOTROPIC_LEVELS: [u8; 5] = [1, 2, 4, 8, 16];
/// TREE Phase 2 piece 5 — draw `.spt` trees as generated geometry (trunk,
/// branches and leaf cards) instead of the billboard placeholder
/// (docs/prd/speedtree-geometry.md TREE-GEN-027). Off by default: the Phase 2
/// preview is for review, and a Partial variant draws the placeholder with it
/// off. Read when a cell's trees are spawned, so a change applies to the next
/// load.
pub const TREE_GEOMETRY_PREVIEW_SETTING_ID: &str = "render.tree_geometry_preview";

/// Register settings owned by the overlay itself. The binary calls this while
/// assembling the universal [`SettingsRegistry`]; renderer, audio, input, and
/// gameplay modules can add their own entries through the same API over time.
pub fn register_builtin_settings(registry: &mut SettingsRegistry) -> Result<(), SettingsError> {
    registry.register(SettingEntry::slider(
        FOV_SETTING_ID,
        "Gameplay",
        "Field of view",
        "Vertical camera field of view. Applies immediately without rebuilding the renderer.",
        // Match `Camera::default()` so merely loading the settings registry
        // does not change the established view or benchmark framing.
        45.0,
        45.0,
        110.0,
        1.0,
        "°",
    ))?;
    registry.register(SettingEntry::slider(
        OVERLAY_SCALE_SETTING_ID,
        "Interface",
        "UI scale",
        "Scale the HUD, pause menu, settings, and developer overlay.",
        1.0,
        0.75,
        2.0,
        0.05,
        "×",
    ))?;
    registry.register(SettingEntry::slider(
        MUSIC_VOLUME_SETTING_ID,
        "Audio",
        "Music volume",
        "Background music level. Defaults to the game's own music volume; scales music only.",
        1.0,
        0.0,
        1.0,
        0.05,
        "",
    ))?;

    let mut anisotropy = SettingEntry::choice(
        TEXTURE_ANISOTROPIC_LEVEL_SETTING_ID,
        "Rendering",
        "Anisotropic filtering",
        "Keeps textures sharp on surfaces seen at a shallow angle. Higher levels \
         read more texture memory; the graphics device may cap the level.",
        TEXTURE_ANISOTROPIC_LEVEL_DEFAULT.to_string(),
        TEXTURE_ANISOTROPIC_LEVELS
            .iter()
            .map(|&level| {
                let label = if level == 1 { "Off".to_owned() } else { format!("{level}×") };
                SettingChoice::new(level.to_string(), label)
            })
            .collect(),
    );
    anisotropy.restart_required = true;
    registry.register(anisotropy)?;

    registry.register(SettingEntry::toggle(
        SHOW_CROSSHAIR_SETTING_ID,
        "Interface",
        "Show crosshair",
        "Keep a small reticle at screen center while controlling the world.",
        true,
    ))?;
    registry.register(SettingEntry::toggle(
        SHOW_PROMPTS_SETTING_ID,
        "Interface",
        "Show interaction prompts",
        "Show the active key and action when an object can be used.",
        true,
    ))?;
    registry.register(SettingEntry::toggle(
        SHOW_VITALS_SETTING_ID,
        "Interface",
        "Show vitals bars",
        "Show the player's health and resource bars during gameplay.",
        true,
    ))?;
    registry.register(SettingEntry::toggle(
        SHOW_OBJECTIVES_SETTING_ID,
        "Interface",
        "Show objective text",
        "Show active quest objectives while gameplay owns input.",
        true,
    ))?;
    registry.register(SettingEntry::choice(
        UPSCALER_SETTING_ID,
        "Rendering",
        "Upscaler",
        "Temporal reconstruction path. FSR renders the scene below output \
         resolution and reconstructs it; TAA renders at native resolution. \
         Switching rebuilds every render-resolution target and resets \
         temporal history.",
        // Must match `UpscalerMode::default()` and the CLI's no-flag default;
        // `App::new` overwrites this from the parsed config at startup anyway,
        // but a divergent literal here would show the wrong entry for the one
        // frame before that happens.
        "fsr3/quality",
        vec![
            SettingChoice::new("taa", "TAA (native resolution)"),
            SettingChoice::new("fsr3/native-aa", "FSR 3.1 — Native AA"),
            SettingChoice::new("fsr3/quality", "FSR 3.1 — Quality"),
            SettingChoice::new("fsr3/balanced", "FSR 3.1 — Balanced"),
            SettingChoice::new("fsr3/performance", "FSR 3.1 — Performance"),
        ],
    ))?;
    registry.register(SettingEntry::slider(
        TERRAIN_HEIGHT_BLEND_BAND_SETTING_ID,
        "Rendering",
        "Terrain height-blend band",
        "Where two terrain layers overlap, the one standing higher wins inside \
         this transition band (normalised height). Smaller is sharper; 0 turns \
         height blending off and restores the plain weight blend.",
        TERRAIN_HEIGHT_BLEND_BAND_DEFAULT,
        0.0,
        1.0,
        0.01,
        "",
    ))?;
    registry.register(SettingEntry::slider(
        TERRAIN_PARALLAX_DEPTH_SETTING_ID,
        "Rendering",
        "Terrain parallax depth",
        "Relief amplitude of the near-camera terrain parallax, in metres: how \
         far the lowest parts of the ground sink below the highest. The \
         surface is only shifted per pixel, not displaced, so ray-traced \
         shadows and reflections keep the flat ground. 0 turns it off.",
        TERRAIN_PARALLAX_DEPTH_DEFAULT_M,
        0.0,
        0.3,
        0.005,
        " m",
    ))?;
    registry.register(SettingEntry::slider(
        STATIC_PARALLAX_DEPTH_SETTING_ID,
        "Rendering",
        "Static mesh parallax depth (prototype)",
        "Relief amplitude, in metres, of parallax generated from the normal \
         map of walls, rock faces and other static meshes that ship no height \
         map. Only tiling normal maps qualify. The surface is shifted per \
         pixel, not displaced: silhouettes, shadows and reflections keep the \
         flat mesh. Applies to cells loaded after the change. 0 turns it off.",
        STATIC_PARALLAX_DEPTH_DEFAULT_M,
        0.0,
        0.3,
        0.005,
        " m",
    ))?;
    registry.register(SettingEntry::slider(
        TERRAIN_PARALLAX_RANGE_SETTING_ID,
        "Rendering",
        "Terrain parallax range",
        "Camera distance at which terrain parallax has faded to plain \
         shading; it starts fading at half this distance. Shorter is \
         cheaper. 0 turns it off.",
        TERRAIN_PARALLAX_RANGE_DEFAULT_M,
        0.0,
        60.0,
        1.0,
        " m",
    ))?;
    registry.register(SettingEntry::slider(
        TERRAIN_LOD_SOFTEN_SETTING_ID,
        "Rendering",
        "Terrain distance softening",
        "Softens the detail of full-detail terrain as it approaches the \
         distant LOD ring, so the join reads as distance rather than a step \
         in sharpness. Higher starts earlier; 0 turns it off.",
        TERRAIN_LOD_SOFTEN_DEFAULT,
        0.0,
        1.0,
        0.05,
        "",
    ))?;
    registry.register(SettingEntry::slider(
        TERRAIN_PATCH_AMPLITUDE_SETTING_ID,
        "Rendering",
        "Terrain displacement",
        "Relief, in metres, that the ground nearest the camera gains as real \
         geometry: stones and ruts stand up, cast ray-traced shadows and show \
         in reflections. Terrain parallax covers only the rest of its depth. \
         Collision keeps the flat ground. 0 turns it off.",
        TERRAIN_PATCH_AMPLITUDE_DEFAULT_M,
        0.0,
        0.1,
        0.005,
        " m",
    ))?;
    registry.register(SettingEntry::slider(
        TERRAIN_PATCH_RANGE_SETTING_ID,
        "Rendering",
        "Terrain displacement range",
        "Camera distance at which terrain displacement has faded back to the \
         flat ground; it starts fading at half this distance. Shorter is \
         cheaper. 0 turns it off.",
        TERRAIN_PATCH_RANGE_DEFAULT_M,
        0.0,
        TERRAIN_PATCH_RANGE_MAX_M,
        0.5,
        " m",
    ))?;
    registry.register(SettingEntry::slider(
        TERRAIN_PATCH_A_FINE_SETTING_ID,
        "Rendering",
        "Terrain displacement detail threshold",
        "How large, in rendered pixels, one triangle of the finer displacement \
         mesh must appear before a patch of ground uses it instead of the \
         coarser one. Lower draws more ground at the finer level, which costs \
         more at high render resolutions. 0 always uses the finer level.",
        TERRAIN_PATCH_A_FINE_DEFAULT_PX2,
        0.0,
        512.0,
        16.0,
        " px²",
    ))?;
    registry.register(SettingEntry::choice(
        TEXTURE_STREAMING_SETTING_ID,
        "Rendering",
        "Texture streaming",
        "Upload each texture's low-resolution mip levels first and add the \
         finer ones as the view needs them. Auto does this for textures in \
         BA2 texture archives (Fallout 4, Starfield); On does it for every \
         texture; Off uploads every level at once. A change applies to \
         textures loaded afterwards.",
        TEXTURE_STREAMING_DEFAULT.choice(),
        vec![
            SettingChoice::new(TextureStreamingMode::Auto.choice(), "Auto"),
            SettingChoice::new(TextureStreamingMode::On.choice(), "On"),
            SettingChoice::new(TextureStreamingMode::Off.choice(), "Off"),
        ],
    ))?;
    registry.register(SettingEntry::slider(
        TEXTURE_BUDGET_MIB_SETTING_ID,
        "Rendering",
        "Texture memory budget",
        "Video memory the streamed textures may hold above their lowest \
         levels; the finest levels of the textures seen longest ago are \
         dropped first when it is exceeded. 0 derives it from the video \
         memory the driver reports free. Needs texture streaming on.",
        0.0,
        0.0,
        32768.0,
        64.0,
        " MiB",
    ))?;
    registry.register(SettingEntry::toggle(
        TREE_GEOMETRY_PREVIEW_SETTING_ID,
        "Rendering",
        "Generated tree geometry (preview)",
        "Draw Oblivion, Fallout 3 and New Vegas SpeedTree trees as generated \
         trunks, branches and leaf cards instead of the flat billboard. A \
         work in progress: trees that cannot be generated keep the billboard. \
         Applies to the next cell load.",
        false,
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::settings::SettingValue;

    /// M39 decision Q6 — texture streaming registers as Auto / On / Off with
    /// Auto the default, and every option names a mode.
    #[test]
    fn texture_streaming_defaults_to_auto() {
        let mut registry = SettingsRegistry::default();
        register_builtin_settings(&mut registry).unwrap();
        let entry = registry.get(TEXTURE_STREAMING_SETTING_ID).unwrap();
        assert_eq!(entry.value, SettingValue::Choice("auto".into()));
        for mode in [TextureStreamingMode::Auto, TextureStreamingMode::On, TextureStreamingMode::Off] {
            assert_eq!(TextureStreamingMode::from_choice(mode.choice()), Some(mode));
            registry
                .set(TEXTURE_STREAMING_SETTING_ID, SettingValue::Choice(mode.choice().into()))
                .unwrap();
        }
    }

    /// The sampler is built with the Vulkan context, so the entry says a change
    /// waits for the next launch, and it offers only levels a sampler takes.
    #[test]
    fn anisotropy_offers_the_sampler_levels_and_defaults_to_16() {
        let mut registry = SettingsRegistry::default();
        register_builtin_settings(&mut registry).unwrap();
        let entry = registry.get(TEXTURE_ANISOTROPIC_LEVEL_SETTING_ID).unwrap();
        assert_eq!(entry.value, SettingValue::Choice("16".into()));
        assert!(entry.restart_required);
        for level in TEXTURE_ANISOTROPIC_LEVELS {
            registry
                .set(TEXTURE_ANISOTROPIC_LEVEL_SETTING_ID, SettingValue::Choice(level.to_string()))
                .unwrap();
        }
        assert!(registry
            .set(TEXTURE_ANISOTROPIC_LEVEL_SETTING_ID, SettingValue::Choice("3".into()))
            .is_err());
    }
}
