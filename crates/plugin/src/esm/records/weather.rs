//! WTHR (Weather) record parser.
//!
//! Weather records define sky appearance, fog distances, wind, sun parameters,
//! and cloud layers. Each worldspace references a default weather; the game
//! interpolates between weathers based on time of day and climate.
//!
//! FNV / FO3 / Oblivion layout (NAM0 = 240 or 160 bytes):
//!   10 color groups × 6 (or 4) time-of-day slots × 4 bytes (RGB u8 +
//!   one unused byte, xEdit `wbByteColors`).
//!   Groups, per xEdit `wbWeatherColors`:
//!     0 sky_upper, 1 fog, 2 †, 3 ambient, 4 sunlight, 5 sun,
//!     6 stars, 7 sky_lower, 8 horizon, 9 ‡.
//!   † group 2: Oblivion `Clouds-Lower`; FO3 / FNV `Unused`.
//!   ‡ group 9: Oblivion `Clouds-Upper`; FO3 `Clouds (Unused)`; FNV
//!     `Effect Lighting`.
//!   Slots: sunrise, day, sunset, night, high_noon, midnight.
//!
//! Oblivion authors no `PNAM`, so its cloud tints are those two NAM0
//! groups (#6258) — copied onto cloud layers 0 (lower, `CNAM`) and 1
//! (upper, `DNAM`).
//!
//! Pre-fix the constants below were `sky_upper, fog, ambient, sunlight,
//! sun, stars, sky_lower, horizon, clouds_lower, clouds_upper` —
//! collapsing the index-2 "Unused" slot and renumbering every group
//! after it by one. The downstream `scene.rs` / `weather_system`
//! consumers therefore read junk from the real Unused slot for the
//! cell ambient term, the real Ambient slot for the directional
//! sunlight term, and the real Sky-Lower slot for the sky horizon
//! ring. The real Horizon slot (8) was never read at all because the
//! invented `clouds_lower` / `clouds_upper` slots had no consumer. See
//! issue #729 / EXT-RENDER-1. (Oblivion's real cloud groups are 2 and 9,
//! above — not 8 and 9.)

use super::common::{read_zstring, remap_fid};
use crate::esm::reader::{FormIdRemap, GameKind, SubRecord};
use crate::esm::sub_reader::SubReader;

/// Number of color groups in NAM0.
pub const SKY_COLOR_GROUPS: usize = 10;
/// Number of time-of-day slots per color group (FNV).
pub const SKY_TIME_SLOTS: usize = 6;

/// Color group indices into `sky_colors`, per xEdit `wbWeatherColors`.
/// Groups 2 and 9 change meaning by game (see the module doc), so they
/// are named by index.
pub const SKY_UPPER: usize = 0;
pub const SKY_FOG: usize = 1;
/// Group 2: Oblivion `Clouds-Lower` (read into `cloud_layer_colors[0]`,
/// #6258); FO3 / FNV `Unused` — authored data occasionally appears there
/// in vanilla weathers (e.g. NVWastelandClear) but the engine ignores it.
/// See #729.
pub const SKY_GROUP_2: usize = 2;
pub const SKY_AMBIENT: usize = 3;
pub const SKY_SUNLIGHT: usize = 4;
pub const SKY_SUN: usize = 5;
pub const SKY_STARS: usize = 6;
pub const SKY_LOWER: usize = 7;
pub const SKY_HORIZON: usize = 8;
/// Group 9: Oblivion `Clouds-Upper` (read into `cloud_layer_colors[1]`,
/// #6258); FO3 `Clouds (Unused)`; FNV and later `Effect Lighting`.
pub const SKY_GROUP_9: usize = 9;

/// Time-of-day slot indices.
pub const TOD_SUNRISE: usize = 0;
pub const TOD_DAY: usize = 1;
pub const TOD_SUNSET: usize = 2;
pub const TOD_NIGHT: usize = 3;
pub const TOD_HIGH_NOON: usize = 4;
pub const TOD_MIDNIGHT: usize = 5;

/// #5363 — the WTHR named exactly `DefaultWeather`, when the load order
/// ships one (Starfield always does; it is the game's canonical default
/// weather, a full NAM0 palette). The stand-in consumers reach for when a
/// climate's own weather table references only records the engine cannot
/// decode yet (Starfield's WTHS). Deterministic: an EDID is a unique key,
/// so at most one record matches.
pub fn default_weather_by_edid(
    weathers: &std::collections::HashMap<u32, WeatherRecord>,
) -> Option<&WeatherRecord> {
    weathers
        .values()
        .find(|wthr| wthr.editor_id == "DefaultWeather")
}

/// RGBA color from NAM0 sub-record (u8 per channel).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct SkyColor {
    pub r: u8,
    pub g: u8,
    pub b: u8,
    pub a: u8,
}

impl SkyColor {
    /// Convert to f32 RGB in raw monitor-space (no gamma correction).
    ///
    /// Per commit `0e8efc6`: Gamebryo / Bethesda ESM colors (LIGH, XCLL, NIF
    /// material, WTHR NAM0) are authored as raw monitor-space floats. The
    /// engine feeds them directly into the ACES tone mapper — applying an
    /// sRGB→linear decode darkens every warm hue (e.g. 0.78 → 0.58).
    pub fn to_rgb_f32(&self) -> [f32; 3] {
        [
            self.r as f32 / 255.0,
            self.g as f32 / 255.0,
            self.b as f32 / 255.0,
        ]
    }
}

/// Weather classification flags.
pub const WTHR_PLEASANT: u8 = 0x01;
pub const WTHR_CLOUDY: u8 = 0x02;
pub const WTHR_RAINY: u8 = 0x04;
pub const WTHR_SNOW: u8 = 0x08;
/// Skyrim weather has an aurora even when the ordinary weather flags are clear.
pub const WTHR_AURORA_ALWAYS_VISIBLE: u8 = 0x10;
/// Skyrim weather makes the aurora follow the sun's day/night position.
pub const WTHR_AURORA_FOLLOWS_SUN: u8 = 0x20;

/// Oblivion WTHR HNAM sub-record — 14 f32 HDR + lighting tuning
/// parameters (56 bytes total). Names + offsets per UESP `Oblivion_Mod:WTHR`.
///
/// These are NOT fog distances, despite the pre-#537 parser's
/// interpretation: the first 4 f32 are `eye_adapt_speed`, `blur_radius`,
/// `blur_passes`, `emissive_mult` — reading them as `[fog_day_near,
/// fog_day_far, fog_night_near, fog_night_far]` saturated every
/// Oblivion exterior to solid fog within a few units of the camera.
/// Fog distances come from FNAM (16 bytes) on Oblivion; HNAM feeds
/// the eye-adaptation / bloom / scene-dimmer side.
///
/// Oblivion-only: every Oblivion.esm WTHR carries it (37 / 37), while
/// FalloutNV.esm (0 / 63) and Fallout3.esm (0 / 27) author none — their
/// fog comes from FNAM + cloud textures from DNAM/CNAM/ANAM/BNAM. See
/// audit M33-05 and #5351.
///
/// **Consumers.** Two fields are read: `sunlight_dimmer` scales the
/// exterior sun (`df59c6362`; `env_translate/sky_weather.rs` →
/// `WeatherDataRes::sunlight_dimmer` → `systems/weather.rs`) and
/// `grass_dimmer` scales ground cover (#4057). The eye-adapt, bloom,
/// luminance-ramp, emissive and tree fields are parsed but not consumed
/// (TD5-010): they wait on an eye-adaptation / bloom pipeline that has no
/// ROADMAP row yet.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct OblivionHdrLighting {
    /// Rate the scene luminance meter tracks toward the target (0–65536).
    pub eye_adapt_speed: f32,
    /// Bloom blur kernel radius in pixels (0–7).
    pub blur_radius: f32,
    /// Bloom blur iteration count (0–63).
    pub blur_passes: f32,
    /// Emissive pass multiplier — scales self-illum contributions.
    pub emissive_mult: f32,
    /// Target luminance the eye-adapt loop drives toward.
    pub target_lum: f32,
    /// Upper clamp on the scene luminance reading (prevents runaway
    /// adaptation when a bright light enters the view frustum).
    pub upper_lum_clamp: f32,
    /// Bright-pass scale — boosts highlights before the blur kernel.
    pub bright_scale: f32,
    /// Bright-pass clamp on the scaled output.
    pub bright_clamp: f32,
    /// Fallback luminance ramp value when no luminance texture is
    /// available (first-frame / LOD transitions).
    pub lum_ramp_no_tex: f32,
    /// Luminance ramp minimum (eye-adapt floor).
    pub lum_ramp_min: f32,
    /// Luminance ramp maximum (eye-adapt ceiling).
    pub lum_ramp_max: f32,
    /// Directional-sunlight colour multiplier for this weather.
    pub sunlight_dimmer: f32,
    /// Grass colour multiplier (Oblivion-specific — applied at
    /// grass-generator stage before the scene lighting pass).
    pub grass_dimmer: f32,
    /// Tree colour multiplier — same role as `grass_dimmer` for
    /// foliage meshes.
    pub tree_dimmer: f32,
}

impl OblivionHdrLighting {
    /// Wire size of the full 14-field HNAM payload (Oblivion only).
    /// 14 × f32 = 56 bytes. Used to gate the full decode path. See TD4-010.
    pub const WIRE_SIZE: usize = 56;
    /// Wire size of the legacy 4-field fog sub-record that predates `#537`.
    /// 4 × f32 = 16 bytes. Retained for synthetic test fixtures only;
    /// real game masters always ship the 56-byte form.
    pub const WIRE_SIZE_LEGACY: usize = 16;
}

/// Skyrim+ directional-ambient lighting cube — one 32-byte entry per
/// TOD slot from the DALC sub-record (4 entries: sunrise / day / sunset
/// / night). Each entry is a 6-axis ambient probe + a "specular" colour +
/// a final f32 fresnel-power tail.
///
/// Wire layout per UESP / xEdit `DALC` struct:
/// ```text
///   bytes  0..4   = +X ambient (R G B 0)   (east / right)
///   bytes  4..8   = -X ambient (R G B 0)   (west / left)
///   bytes  8..12  = +Y ambient (R G B 0)   (north / forward)
///   bytes 12..16  = -Y ambient (R G B 0)   (south / back)
///   bytes 16..20  = +Z ambient (R G B 0)   (up)
///   bytes 20..24  = -Z ambient (R G B 0)   (down / ground)
///   bytes 24..28  = specular colour (R G B 0)
///   bytes 28..32  = fresnel power (f32) — typically 1.0
/// ```
///
/// Engine consumption: the 6 ambient axes drive a Skyrim-style 6-axis
/// directional ambient cube (sky / ground / cardinal-direction fill)
/// for diffuse shading in lieu of the single flat ambient value used
/// on FNV/FO3. The renderer consumer is follow-up work — this struct
/// captures the authored bytes so a Skyrim cell render can sample
/// real per-TOD ambient cubes instead of the procedural single-colour
/// fallback. See #539 / M33-04..07 follow-up.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct SkyrimAmbientCube {
    /// `+X` ambient (engine east / right).
    pub pos_x: SkyColor,
    /// `-X` ambient (engine west / left).
    pub neg_x: SkyColor,
    /// `+Y` ambient (engine north / forward — Y-up engine).
    pub pos_y: SkyColor,
    /// `-Y` ambient (engine south / back).
    pub neg_y: SkyColor,
    /// `+Z` ambient (engine up — sky-fill colour).
    pub pos_z: SkyColor,
    /// `-Z` ambient (engine down — ground-fill colour).
    pub neg_z: SkyColor,
    /// DALC specular colour — feeds the Skyrim-specific specular tint
    /// on metallic / wet materials. Renderer consumer is follow-up
    /// work alongside the 6-axis ambient consumer.
    pub specular: SkyColor,
    /// DALC fresnel power tail. Vanilla Skyrim ships `1.0` here;
    /// captured verbatim so a future renderer-side consumer can
    /// drive the fresnel exponent from authored data instead of a
    /// hardcoded constant.
    pub fresnel_power: f32,
}

/// FO4 72-byte WTHR FNAM height-fog extension.
///
/// The first eight FNAM floats remain the shared day/night distance, power,
/// and maximum-opacity fields on [`WeatherRecord`]. FO4 form versions 119 and
/// 120 append these ten values. They are retained verbatim so the procedural
/// medium can adopt the authored height profile without reparsing records or
/// guessing field offsets later.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct WeatherHeightFog {
    pub day_near_height_mid: f32,
    pub day_near_height_range: f32,
    pub night_near_height_mid: f32,
    pub night_near_height_range: f32,
    pub day_high_density_scale: f32,
    pub night_high_density_scale: f32,
    pub day_far_height_mid: f32,
    pub day_far_height_range: f32,
    pub night_far_height_mid: f32,
    pub night_far_height_range: f32,
}

/// Parsed WTHR record.
#[derive(Debug, Clone)]
pub struct WeatherRecord {
    pub form_id: u32,
    pub editor_id: String,
    /// 10 color groups × 6 time-of-day slots. Indexed by SKY_* and TOD_* constants.
    pub sky_colors: [[SkyColor; SKY_TIME_SLOTS]; SKY_COLOR_GROUPS],
    /// Fog day near distance (game units).
    pub fog_day_near: f32,
    /// Fog day far distance (game units).
    pub fog_day_far: f32,
    /// Fog night near distance (game units).
    pub fog_night_near: f32,
    /// Fog night far distance (game units).
    pub fog_night_far: f32,
    /// Whether the four fog distances above were DECODED from a sub-record
    /// (FNAM, or the legacy 16-byte HNAM fixture shape) rather than left at
    /// the decoder's engine-unit defaults (`0` / `10000`). The Starfield
    /// unit lift (`spatial_units::normalize`) multiplies only authored
    /// distances: lifting the default would turn "no fog authored" into a
    /// 700 000-unit far plane (#5301).
    pub fog_distances_authored: bool,
    /// FO3/FNV/Skyrim/FO4 FNAM daytime fog-curve power. Defaults to 1 on
    /// Oblivion, whose 16-byte FNAM has no power fields.
    pub fog_day_power: f32,
    /// FO3/FNV/Skyrim/FO4 FNAM nighttime fog-curve power. Defaults to 1 on
    /// Oblivion.
    pub fog_night_power: f32,
    /// Skyrim/FO4 FNAM maximum daytime fog opacity. Defaults to 1.
    pub fog_day_max: f32,
    /// Skyrim/FO4 FNAM maximum nighttime fog opacity. Defaults to 1.
    pub fog_night_max: f32,
    /// FO4 form-version 119/120 height-fog extension from 72-byte FNAM.
    /// `None` for earlier 16/24/32-byte layouts.
    pub fog_height: Option<WeatherHeightFog>,
    /// Wind speed (0–255 scaled).
    pub wind_speed: u8,
    /// Sun glare intensity (0–255 scaled).
    pub sun_glare: u8,
    /// Sun damage factor (0–255).
    pub sun_damage: u8,
    /// Weather classification flags (WTHR_PLEASANT | WTHR_CLOUDY | ...).
    pub classification: u8,
    /// Cloud-layer motion in authored X/Y components. Legacy ONAM provides
    /// one scalar per layer; Skyrim RNAM/QNAM provide the two components.
    /// Values remain bytes here because the games use the byte range as a
    /// normalized authoring control, not world units per second.
    pub cloud_layer_velocities: [[u8; 2]; 4],
    /// Whether ONAM/RNAM/QNAM (or Oblivion's `DATA[1..3)`, #6041)
    /// actually supplied a value for each layer
    /// (#3985) — a deliberately authored `0` is a legal value
    /// indistinguishable from the field's own `[0, 0]` default without
    /// this. Mirrors [`Self::wind_direction_authored`]'s existing
    /// presence-vs-value split for the same class of problem.
    pub cloud_layer_velocities_authored: [bool; 4],
    /// Legacy/Skyrim cloud colour tint, four TOD samples per rendered layer.
    pub cloud_layer_colors: [[SkyColor; 4]; 4],
    /// Skyrim JNAM cloud alpha multipliers, four TOD samples per layer.
    pub cloud_layer_alphas: [[f32; 4]; 4],
    /// Creation-era only: the authored layer (0..32) each of the four cloud
    /// slots was taken from (see `select_creation_cloud_layers`); `None` for
    /// an empty slot and for every FO3/FNV/Oblivion slot, which IS its layer.
    pub cloud_layer_sources: [Option<u8>; 4],
    /// WTHR DATA transition delta (0..255).
    pub transition_delta: u8,
    /// Precipitation fade-in/fade-out controls from DATA.
    pub precipitation_fade: [u8; 2],
    /// Thunder fade-in/fade-out controls from DATA.
    pub thunder_fade: [u8; 2],
    /// Thunder/lightning frequency byte from DATA, raw. The scale is
    /// inverted: 255 is the slider's "low" end and 15 its "high" end
    /// (UESP `Skyrim Mod:Mod File Format/WTHR`; xEdit gives FO4 a default of
    /// 255). Decoded once, in `env_translate::sky_weather`.
    pub thunder_frequency: u8,
    /// Whether SNAM lists at least one sound of type Thunder
    /// ([`WTHR_SOUND_TYPE_THUNDER`]). Starfield's WSLD sound list has no type
    /// field, so it stays `false` there.
    pub thunder_sound_authored: bool,
    /// Authored lightning flash colour from DATA.
    pub lightning_color: [u8; 3],
    /// Skyrim visual-effect window from DATA.
    pub visual_effect_window: [u8; 2],
    /// Skyrim / Fallout 4 wind direction and directional spread from DATA, as
    /// stored: xEdit scales the byte over 0..360° and the range over 0..180°.
    pub wind_direction: u8,
    pub wind_direction_range: u8,
    /// Whether the record actually carried the directional-wind tail.
    /// This must remain separate from `wind_direction`: zero is a valid north
    /// direction, while legacy records use zero as an absent/default value.
    pub wind_direction_authored: bool,
    /// Skyrim's seven extra NAM0 colour groups (groups 10..16): cloud LOD,
    /// fog far, sky statics, water multiplier, sun glare and moon glare.
    pub skyrim_extra_colors: [[SkyColor; 4]; 7],
    /// Skyrim NAM2/NAM3 glare tables (sun and moon, respectively).
    pub skyrim_sun_glare: [SkyColor; 4],
    pub skyrim_moon_glare: [SkyColor; 4],
    /// Skyrim precipitation/visual-effect form references, when authored.
    pub skyrim_precipitation_effect: Option<u32>,
    pub skyrim_visual_effect: Option<u32>,
    /// #4416 — Skyrim/FO4 `IMSP`: the IMGS image space per time of day,
    /// Sunrise / Day / Sunset / Night (xEdit `wbWeatherImageSpaces`; FO4's
    /// four later Early/Late Sunrise/Sunset slots are not read — the
    /// weather TOD model has no such keys). `None` = NULL / unauthored.
    /// FO3/FNV weathers carry IMADs per slot instead, and no IMGS — see
    /// [`Self::image_space_modifiers`].
    pub image_spaces: [Option<u32>; 4],
    /// `HNAM` "Volumetric Lighting" (VLM-HF-010): the `VOLI` per time of day, Sunrise / Day / Sunset /
    /// Night on Skyrim SE (4 slots), and FO76's 8-slot list (`wbDefinitionsFO76.pas:17917`) with the four
    /// Early / Late slots (FO4 authors `WGDR` instead). `None` = NULL slot; the vec is empty when the
    /// weather authors none (every pre-SE game, `Skyrim.esm` itself). Decoded for the census, consumed by
    /// nothing (§10 Q8).
    pub volumetric_lighting: Vec<Option<u32>>,
    /// FO4 `WGDR` "God Rays" (VLM-HF-011): the `GDRY` per time of day, Sunrise / Day / Sunset /
    /// Night, then Early Sunrise / Late Sunrise / Early Sunset / Late Sunset. `None` = NULL slot;
    /// empty when the weather authors none. Decoded for the census, consumed by nothing (§10 Q8).
    pub god_rays: Vec<Option<u32>>,
    /// FO3/FNV `\x00IAD`..`\x05IAD`: the IMAD ("Image Space Adapter") per
    /// time of day, in the NAM0 slot order — Sunrise, Day, Sunset, Night,
    /// then FNV's High Noon and Midnight (xEdit `wbDefinitions{FO3,FNV}.pas`,
    /// WTHR; FO3 authors only the first four). This is where those games
    /// keep a weather's colour grade — as cinematic mult/add + tint curves
    /// composed onto the worldspace's base IMGS. Load-order remapped;
    /// `None` = NULL / unauthored. Always all-`None` on other games.
    pub image_space_modifiers: [Option<u32>; SKY_TIME_SLOTS],
    /// Cloud texture paths, layer 0 lowest. FNV/FO3 ship 4 layers
    /// (DNAM/CNAM/ANAM/BNAM = layers 0–3 in schema-emission order);
    /// Oblivion ships 2 (CNAM = lower = 0, DNAM = upper = 1, #6041).
    /// Paths are `textures\`-root-relative
    /// zstrings — see #468 for the normaliser in `TextureProvider`.
    pub cloud_textures: [Option<String>; 4],
    /// Creation-era (Skyrim, FO4, FO76) cloud paths from `00TX`..`O0TX`. The
    /// first four are also mirrored in `cloud_textures` for the legacy
    /// renderer path; this full table keeps the authored 32-layer weather
    /// record lossless for the Creation cloud renderer. Starfield authors no
    /// `xTX` (its clouds live on `WTHS`).
    pub skyrim_cloud_textures: [Option<String>; 32],
    /// Oblivion-only HDR / eye-adapt / sunlight-dimmer tuning from the
    /// 56-byte HNAM sub-record. `None` for FNV / FO3 / Skyrim+ weather
    /// records, and for Oblivion records that ship a malformed HNAM.
    /// See audit M33-05 / #537.
    pub oblivion_hdr: Option<OblivionHdrLighting>,
    /// Skyrim-only 6-axis directional ambient cubes, one per TOD slot
    /// (sunrise / day / sunset / night). Populated from the four DALC
    /// sub-records on Skyrim WTHR records; `None` on FNV / FO3 /
    /// Oblivion / FO4+ records (different ambient model).
    /// Renderer consumer is follow-up work — captured here so a Skyrim
    /// cell render can later drive 6-axis ambient fill instead of the
    /// procedural single-colour fallback. See #539 / M33-04..07.
    pub skyrim_ambient_cube: Option<[SkyrimAmbientCube; 4]>,
}

impl Default for WeatherRecord {
    fn default() -> Self {
        Self {
            form_id: 0,
            editor_id: String::new(),
            sky_colors: [[SkyColor::default(); SKY_TIME_SLOTS]; SKY_COLOR_GROUPS],
            fog_day_near: 0.0,
            fog_day_far: 10000.0,
            fog_night_near: 0.0,
            fog_night_far: 10000.0,
            fog_distances_authored: false,
            fog_day_power: 1.0,
            fog_night_power: 1.0,
            fog_day_max: 1.0,
            fog_night_max: 1.0,
            fog_height: None,
            wind_speed: 0,
            sun_glare: 0,
            sun_damage: 0,
            classification: 0,
            cloud_layer_velocities: [[0; 2]; 4],
            cloud_layer_velocities_authored: [false; 4],
            cloud_layer_colors: [[SkyColor {
                r: 255,
                g: 255,
                b: 255,
                a: 255,
            }; 4]; 4],
            cloud_layer_alphas: [[1.0; 4]; 4],
            cloud_layer_sources: [None; 4],
            transition_delta: 0,
            precipitation_fade: [0; 2],
            thunder_fade: [0; 2],
            thunder_frequency: 0,
            thunder_sound_authored: false,
            lightning_color: [0; 3],
            visual_effect_window: [0; 2],
            wind_direction: 0,
            wind_direction_range: 0,
            wind_direction_authored: false,
            skyrim_extra_colors: [[SkyColor::default(); 4]; 7],
            skyrim_sun_glare: [SkyColor::default(); 4],
            skyrim_moon_glare: [SkyColor::default(); 4],
            skyrim_precipitation_effect: None,
            skyrim_visual_effect: None,
            image_spaces: [None; 4],
            volumetric_lighting: Vec::new(),
            god_rays: Vec::new(),
            image_space_modifiers: [None; SKY_TIME_SLOTS],
            cloud_textures: [None, None, None, None],
            skyrim_cloud_textures: [const { None }; 32],
            oblivion_hdr: None,
            skyrim_ambient_cube: None,
        }
    }
}

/// The RGBA colour at `offset` in a NAM0 body. Callers bound the read by the table shape.
fn sky_color_at(data: &[u8], offset: usize) -> SkyColor {
    SkyColor {
        r: data[offset],
        g: data[offset + 1],
        b: data[offset + 2],
        a: data[offset + 3],
    }
}

/// Fill a group's HIGH_NOON / MIDNIGHT from its DAY / NIGHT slots. Every game but the
/// 6-slot FO3/FNV table authors only sunrise / day / sunset / night, and the shared
/// `[group][6]` table has to stay dense for `weather_system` (#533).
fn synthesize_noon_midnight(group: &mut [SkyColor; SKY_TIME_SLOTS]) {
    group[TOD_HIGH_NOON] = group[TOD_DAY];
    group[TOD_MIDNIGHT] = group[TOD_NIGHT];
}

/// The four-float head every FNAM shares: day / night near and far fog distances. The
/// reader is left positioned at the first float after it. Missing floats keep the
/// engine's 0 / 10000 defaults.
fn read_fog_head(record: &mut WeatherRecord, r: &mut SubReader) {
    record.fog_distances_authored = true;
    record.fog_day_near = r.f32().unwrap_or(0.0);
    record.fog_day_far = r.f32().unwrap_or(10000.0);
    record.fog_night_near = r.f32().unwrap_or(0.0);
    record.fog_night_far = r.f32().unwrap_or(10000.0);
}

/// The day / night fog power pair that follows the head in FO3/FNV and later FNAMs.
fn read_fog_power(record: &mut WeatherRecord, r: &mut SubReader) {
    record.fog_day_power = r.f32().unwrap_or(1.0);
    record.fog_night_power = r.f32().unwrap_or(1.0);
}

/// Parse a WTHR record from its sub-records.
///
/// Game-specific schema dispatch:
/// - **Oblivion / FO3 / FNV** — Gamebryo/FO3-era layout, decoded here.
///   10-group × 6-TOD NAM0 (160 or 240 bytes on disk;
///   synthesise HIGH_NOON / MIDNIGHT when the on-disk record only
///   ships 4 slots — see #533).
/// - **Skyrim / FO4 / FO76 / Starfield** — the Creation-era layout, one
///   decoder for all four ([`parse_wthr_creation`], #6223): the 32-layer
///   `00TX`..`O0TX` cloud list, IMSP, JNAM/RNAM/QNAM/PNAM/NAM1 cloud controls
///   and the FNAM fog extension, with the per-version NAM0 / FNAM shapes
///   chosen by [`nam0_layout`] and the FNAM gates.
pub fn parse_wthr(
    form_id: u32,
    subs: &[SubRecord],
    game: GameKind,
    remap: &Option<FormIdRemap>,
) -> WeatherRecord {
    if matches!(
        game,
        GameKind::Skyrim | GameKind::Fallout4 | GameKind::Fallout76 | GameKind::Starfield
    ) {
        return parse_wthr_creation(form_id, subs, game, remap);
    }

    let mut record = WeatherRecord {
        form_id,
        ..WeatherRecord::default()
    };

    for sub in subs {
        match &sub.sub_type {
            b"EDID" => record.editor_id = read_zstring(&sub.data),
            // FO3/FNV per-TOD IMADs (`\x00IAD`..`\x05IAD`). The code byte is
            // the slot index; FO4's IMSP-era records never carry them.
            [slot @ 0..=5, b'I', b'A', b'D']
                if matches!(game, GameKind::Fallout3NV) && sub.data.len() >= 4 =>
            {
                let raw = u32::from_le_bytes(sub.data[0..4].try_into().unwrap());
                record.image_space_modifiers[*slot as usize] =
                    (raw != 0).then(|| remap_fid(raw, remap));
            }

            // NAM0: sky colors. Two on-disk strides exist:
            //   - 240 B = 10 groups × 6 TOD slots × 4 B (FNV default + later games):
            //     SUNRISE, DAY, SUNSET, NIGHT, HIGH_NOON, MIDNIGHT.
            //   - 160 B = 10 groups × 4 TOD slots × 4 B (Oblivion, FO3, some older /
            //     DLC FNV records): SUNRISE, DAY, SUNSET, NIGHT only. HIGH_NOON and
            //     MIDNIGHT are synthesised from DAY and NIGHT respectively so the
            //     `[[SkyColor; 6]; 10]` struct layout remains authoritative for
            //     downstream consumers (`weather_system` 7-key interpolator,
            //     `build_tod_keys`). See #533 / audit M33-01.
            b"NAM0" if sub.data.len() >= SKY_COLOR_GROUPS * 4 * 4 => {
                read_fo3_stride_nam0(&mut record, &sub.data);
                // #6258 — Oblivion's cloud tints live in NAM0 (it authors
                // no PNAM): `Clouds-Lower` → layer 0 (`CNAM`, #6041),
                // `Clouds-Upper` → layer 1 (`DNAM`). The fourth byte is
                // xEdit's `wbUnused`, not opacity, so alpha stays opaque.
                if matches!(game, GameKind::Oblivion) {
                    for (layer, group) in [(0, SKY_GROUP_2), (1, SKY_GROUP_9)] {
                        for slot in 0..4 {
                            record.cloud_layer_colors[layer][slot] = SkyColor {
                                a: 255,
                                ..record.sky_colors[group][slot]
                            };
                        }
                    }
                }
            }

            // FNAM: fog distances. Four f32 at offsets 0/4/8/12:
            // `[day_near, day_far, night_near, night_far]`. 16 B in Oblivion,
            // 24 B in FNV/FO3 (the trailing 8 B are day/night power — xEdit
            // `wbWeatherFogDistance`, `wbGameMode > gmTES4R`; every vanilla
            // FO3/FNV WTHR ships the 24-byte form, #6042). The Creation-era
            // 32- and 72-byte forms are `read_creation_fnam`'s.
            //
            // Pre-fix the FNAM arm had an empty body with a comment
            // ("fallback when HNAM is absent"). But FNV and FO3 do not
            // ship HNAM — they ship only FNAM. The result was that every
            // FNV + FO3 weather defaulted to `fog_day_far = 10000.0`
            // independent of weather type. See audit M33-04 / #536.
            b"FNAM" if sub.data.len() >= 16 => {
                let mut r = SubReader::new(&sub.data);
                read_fog_head(&mut record, &mut r);
                if matches!(game, GameKind::Fallout3NV) && sub.data.len() >= FO3NV_FNAM_SIZE {
                    read_fog_power(&mut record, &mut r);
                }
            }

            // HNAM — Oblivion-only HDR / eye-adapt / sunlight-dimmer
            // tuning. 56 bytes = 14 × f32. See #537 / audit M33-05 and
            // the `OblivionHdrLighting` doc comment for the field
            // order. Fog for Oblivion comes from FNAM (handled above),
            // NEVER from HNAM. FNV + FO3 do not ship HNAM.
            //
            // Pre-#537 the parser read the first 16 bytes as fog
            // distances (`[fog_day_near, fog_day_far, fog_night_near,
            // fog_night_far]`), picking up the HDR params
            // `[eye_adapt_speed, blur_radius, blur_passes,
            // emissive_mult]` instead — which produced
            // `fog_day_far ≈ 4.0` on every Oblivion exterior and
            // saturated the scene to solid fog within a few units of
            // the camera.
            //
            // The 16-byte legacy fixture path is retained behind a
            // narrower gate (`== 16`) so synthetic tests that use a
            // 16-byte HNAM as a fog source keep compiling; real
            // Oblivion masters ship only the 56-byte form.
            b"HNAM" if sub.data.len() == OblivionHdrLighting::WIRE_SIZE => {
                // MILESTONE: M-LIGHT v2 (HDR sky / cloud relighting) — see #1057.
                // Decoded today (all 14 f32 fields populated) but `weather_system`
                // in `byroredux/src/systems/weather.rs` only reads the SDR
                // colors. Wire the HDR fields when the renderer side ships
                // HDR sky/cloud relighting.
                let mut r = SubReader::new(&sub.data);
                record.oblivion_hdr = Some(OblivionHdrLighting {
                    eye_adapt_speed: r.f32_or_default(),
                    blur_radius: r.f32_or_default(),
                    blur_passes: r.f32_or_default(),
                    emissive_mult: r.f32_or_default(),
                    target_lum: r.f32_or_default(),
                    upper_lum_clamp: r.f32_or_default(),
                    bright_scale: r.f32_or_default(),
                    bright_clamp: r.f32_or_default(),
                    lum_ramp_no_tex: r.f32_or_default(),
                    lum_ramp_min: r.f32_or_default(),
                    lum_ramp_max: r.f32_or_default(),
                    sunlight_dimmer: r.f32_or_default(),
                    grass_dimmer: r.f32_or_default(),
                    tree_dimmer: r.f32_or_default(),
                });
            }
            b"HNAM" if sub.data.len() == OblivionHdrLighting::WIRE_SIZE_LEGACY => {
                // Legacy fixture path — synthetic tests pre-#537 built
                // 16-byte HNAMs and used them as fog sources. Preserved
                // so the M33-05 regression test (which asserts a real
                // 56-byte HNAM does NOT clobber FNAM fog) keeps its
                // counterpart. No vanilla master ships this shape.
                read_fog_head(&mut record, &mut SubReader::new(&sub.data));
            }

            // DATA: general weather data (15 bytes, shared by Oblivion,
            // FO3, FNV). Skyrim extends it to 19 bytes. Decode the exact
            // common prefix and the Skyrim tail rather than throwing away
            // precipitation timing, thunder, lightning colour, or wind
            // direction. See `parse_weather_data` for the byte contract.
            b"DATA" if sub.data.len() >= 15 => {
                parse_weather_data(&mut record, &sub.data);
                // #6041 — Oblivion authors its two cloud speeds here
                // (lower, upper); FO3/FNV leave these bytes unused and
                // carry the speeds in ONAM instead.
                if matches!(game, GameKind::Oblivion) {
                    for layer in 0..2 {
                        let speed = sub.data[WTHR_OBLIVION_CLOUD_SPEED_OFFSET + layer];
                        record.cloud_layer_velocities[layer] = [speed, 0];
                        record.cloud_layer_velocities_authored[layer] = true;
                    }
                }
            }

            // Legacy WTHR cloud motion and tint tables. ONAM is the authored
            // scalar speed for the four classic cloud layers; PNAM contains
            // one RGBA colour per TOD slot per layer, sunrise/day/sunset/night
            // first (#6037: 4, 6 or 8 slots — see `cloud_color_slots`).
            b"ONAM" if sub.data.len() >= 4 => {
                for layer in 0..4 {
                    record.cloud_layer_velocities[layer] = [sub.data[layer], 0];
                    record.cloud_layer_velocities_authored[layer] = true;
                }
            }
            b"PNAM" if sub.data.len() >= 64 => {
                let slots = cloud_color_slots(game, sub.data.len());
                parse_cloud_colors(&mut record.cloud_layer_colors, &sub.data, slots);
            }

            // Cloud texture paths. Per-game sub-record FourCCs — verified
            // by byte-level scan of FalloutNV.esm, Fallout3.esm,
            // Oblivion.esm (docs/audits/AUDIT_M33_2026-04-21.md §M33-02):
            //   FNV / FO3 (4 layers, schema-emission order):
            //     DNAM = layer 0 (base)  CNAM = layer 1
            //     ANAM = layer 2         BNAM = layer 3 (top)
            //   Oblivion (2 layers, #6041 — xEdit TES4 / UESP name CNAM
            //   "Lower" and DNAM "Upper"; layer 0 is the lowest deck):
            //     CNAM = layer 0         DNAM = layer 1
            // The pre-fix parser matched `00TX/10TX/20TX/30TX` which
            // doesn't appear in any shipped master (M33-02) and read
            // DNAM as `[u8; 4]` cloud speeds (M33-03, #535) — DNAM was
            // claimed both ways and ended up neither.
            //
            // Bodies are `textures\`-root-relative zstrings; #468's
            // `TextureProvider` normaliser prepends the prefix.
            b"DNAM" if matches!(game, GameKind::Oblivion) => {
                record.cloud_textures[1] = Some(read_zstring(&sub.data))
            }
            b"CNAM" if matches!(game, GameKind::Oblivion) => {
                record.cloud_textures[0] = Some(read_zstring(&sub.data))
            }
            b"DNAM" => record.cloud_textures[0] = Some(read_zstring(&sub.data)),
            b"CNAM" => record.cloud_textures[1] = Some(read_zstring(&sub.data)),
            b"ANAM" => record.cloud_textures[2] = Some(read_zstring(&sub.data)),
            b"BNAM" => record.cloud_textures[3] = Some(read_zstring(&sub.data)),
            b"SNAM" => read_weather_sound(&mut record, &sub.data),
            _ => {}
        }
    }
    record
}

/// A FO3-stride NAM0 body: 10 groups, 6 TOD slots when the payload carries
/// them (240 B) and 4 otherwise (160 B — Oblivion, FO3, older FNV DLC),
/// HIGH_NOON / MIDNIGHT synthesised for the 4-slot form (#533 / M33-01).
fn read_fo3_stride_nam0(record: &mut WeatherRecord, data: &[u8]) {
    let on_disk_slots = if data.len() >= SKY_COLOR_GROUPS * SKY_TIME_SLOTS * 4 {
        SKY_TIME_SLOTS
    } else {
        4
    };
    let mut offset = 0;
    for group in &mut record.sky_colors {
        for colour in group.iter_mut().take(on_disk_slots) {
            *colour = sky_color_at(data, offset);
            offset += 4;
        }
        if on_disk_slots < SKY_TIME_SLOTS {
            synthesize_noon_midnight(group);
        }
    }
}

/// `IMSP` — the first four IMGS FormIDs (Sunrise, Day, Sunset, Night),
/// load-order remapped; a NULL slot is `None`. See
/// [`WeatherRecord::image_spaces`].
fn parse_image_spaces(data: &[u8], remap: &Option<FormIdRemap>) -> [Option<u32>; 4] {
    std::array::from_fn(|slot| {
        let raw = u32::from_le_bytes(data[slot * 4..slot * 4 + 4].try_into().unwrap());
        (raw != 0).then(|| remap_fid(raw, remap))
    })
}

/// Shortest `HNAM` / `WGDR` body that carries the four time-of-day slots every game authors.
const WTHR_TOD_FORM_LIST_MIN_LEN: usize = 16;

/// A per-time-of-day list of FormIDs (`HNAM` volumetric lighting, `WGDR` god rays): one 4-byte
/// reference per slot, load-order remapped, a NULL slot `None`. A body that is not whole words is malformed and
/// decodes to no slots (#6782).
fn parse_tod_form_list(data: &[u8], remap: &Option<FormIdRemap>) -> Vec<Option<u32>> {
    crate::esm::sub_reader::SubReader::new(data)
        .u32_array()
        .unwrap_or_default()
        .into_iter()
        .map(|raw| (raw != 0).then(|| remap_fid(raw, remap)))
        .collect()
}

/// Return the exact Creation-era NAM0 `(group_count, tod_slot_count)` for
/// canonical FO4/FO76 payload sizes. xEdit gates the extra four TOD samples at
/// form version 111 and the final two fog-high groups at form version 119.
fn creation_nam0_shape(size: usize) -> Option<(usize, usize)> {
    match size {
        272 => Some((17, 4)),
        304 => Some((19, 4)),
        544 => Some((17, 8)),
        608 => Some((19, 8)),
        _ => None,
    }
}

/// Number of NAM0 colour groups on a Skyrim WTHR record's on-disk
/// layout. Reading more reveals the extras (Sky Glare / Cloud LOD /
/// Effects Lighting / Moon Glare) that the engine doesn't yet
/// consume; the first 9 groups align byte-for-byte with the existing
/// `SKY_UPPER..SKY_HORIZON` constants used by `weather_system` so we
/// slot them straight into the shared `[10][6]` array.
///
/// That is the newest (form version 37+) layout. xEdit appends the trailing
/// groups by form version — `Cloud LOD Diffuse` / `Cloud LOD Ambient` /
/// `Fog Far` from 31, `Sky Statics` from 35, `Water Multiplier` / `Sun
/// Glare` / `Moon Glare` from 37 — so an older record carries a prefix of
/// the same table: Skyrim.esm ships 11 FX weathers at 14 groups (224 B,
/// version 35) and `TESTCloudyRain` at 13 (208 B, version 31) (#6038).
const SKYRIM_NAM0_GROUPS: usize = 17;

/// NAM0 group count for a Skyrim payload size: the four form-version
/// prefixes of [`SKYRIM_NAM0_GROUPS`] (10 before 31, 13 from 31, 14 from 35,
/// 17 from 37). Any other size is not a Skyrim layout — a 240-byte FNV-stride
/// table must not be read as 15 groups.
fn skyrim_nam0_groups(size: usize) -> Option<usize> {
    let groups = size / (SKYRIM_NAM0_TOD_SLOTS * 4);
    match groups {
        _ if size >= SKYRIM_NAM0_GROUPS * SKYRIM_NAM0_TOD_SLOTS * 4 => Some(SKYRIM_NAM0_GROUPS),
        10 | 13 | 14 if size.is_multiple_of(SKYRIM_NAM0_TOD_SLOTS * 4) => Some(groups),
        _ => None,
    }
}

/// Number of TOD slots Skyrim ships on disk per NAM0 group — sunrise /
/// day / sunset / night. The engine's existing TOD model carries 6
/// slots (HIGH_NOON / MIDNIGHT synthesised from DAY / NIGHT — same
/// pattern Oblivion uses, see #533).
const SKYRIM_NAM0_TOD_SLOTS: usize = 4;

/// Skyrim WTHR DALC sub-record size (32 bytes). Per UESP: 6 RGB+pad
/// ambient axes + 1 RGB+pad specular colour + 1 f32 fresnel power.
const SKYRIM_DALC_SIZE: usize = 32;

/// The 6-axis-only DALC (24 bytes) of pre-version-35 Skyrim weathers:
/// `TESTCloudyRain` (version 31) ships four of them (#6038). Specular and
/// fresnel are absent and keep their defaults.
const SKYRIM_DALC_AXES_SIZE: usize = 24;

/// Skyrim WTHR `NAM2` / `NAM3` sun and moon glare tables: one RGBA colour per
/// time-of-day slot (`parse_glare_table`).
const SKYRIM_GLARE_TABLE_LEN: usize = SKYRIM_NAM0_TOD_SLOTS * 4;

/// Skyrim WTHR FNAM sub-record size (32 bytes = 8 × f32). Layout per
/// UESP / xEdit:
/// `[day_near, day_far, night_near, night_far, day_power, night_power,
///   day_max, night_max]`.
const SKYRIM_FNAM_SIZE: usize = 32;

/// FO3/FNV WTHR FNAM sub-record size (24 bytes = 6 × f32): the four
/// distances plus day/night power, no max (#6042).
const FO3NV_FNAM_SIZE: usize = 24;

/// FO4 WTHR FNAM sub-record size (72 bytes = 18 × f32).
const FO4_FNAM_SIZE: usize = 72;

/// Skyrim WTHR DATA sub-record size (19 bytes). Holds wind speed,
/// transition timings, sun glare / damage, precipitation / thunder
/// fade, classification, lightning colour, visual-effect timing, and
/// directional wind. All fields are retained for the weather simulation.
const SKYRIM_DATA_SIZE: usize = 19;

/// Byte offsets into the shared WTHR `DATA` payload (Oblivion/FO3/FNV ship
/// 15 bytes; Skyrim extends it to [`SKYRIM_DATA_SIZE`]). One named offset
/// per field instead of the bare literal scattered through both the guard
/// and the index in [`parse_weather_data`]'s ladder — this record has
/// already had one layout correction (see that function's doc comment),
/// which is exactly the kind of change that used to require touching ten
/// independent, ungreppable sites (#3883 / TD7-2026-09-05-05).
///
/// **Bytes `[1..3)` are game-dependent and not read here** (#4015,
/// #6041). Byte 0 is `wind_speed` (`data.first()`, below) and byte 3 is
/// [`WTHR_TRANSITION_DELTA_OFFSET`]. On FO3/FNV xEdit marks bytes 1–2
/// `wbUnused(2)`; per-layer cloud motion there comes from `ONAM`. On
/// Oblivion they are Cloud Speed (Lower) / (Upper)
/// (`wbDefinitionsTES4.pas` WTHR `DATA`), decoded by `parse_wthr`'s
/// Oblivion-gated `DATA` arm into `cloud_layer_velocities[0..2]` at
/// [`WTHR_OBLIVION_CLOUD_SPEED_OFFSET`]. Skyrim's motion comes from
/// `RNAM`/`QNAM`.
const WTHR_OBLIVION_CLOUD_SPEED_OFFSET: usize = 1;
const WTHR_TRANSITION_DELTA_OFFSET: usize = 3;
const WTHR_SUN_GLARE_OFFSET: usize = 4;
const WTHR_SUN_DAMAGE_OFFSET: usize = 5;
/// 2 bytes: `[6..8)`.
const WTHR_PRECIPITATION_FADE_OFFSET: usize = 6;
/// 2 bytes: `[8..10)`.
const WTHR_THUNDER_FADE_OFFSET: usize = 8;
const WTHR_THUNDER_FREQUENCY_OFFSET: usize = 10;
const WTHR_CLASSIFICATION_OFFSET: usize = 11;
/// 3 bytes: `[12..15)`.
const WTHR_LIGHTNING_COLOR_OFFSET: usize = 12;
/// 2 bytes: `[15..17)`.
const WTHR_VISUAL_EFFECT_WINDOW_OFFSET: usize = 15;
const WTHR_WIND_DIRECTION_OFFSET: usize = 17;
const WTHR_WIND_DIRECTION_RANGE_OFFSET: usize = 18;

/// SNAM sound type for thunder: xEdit's `wbWeatherSounds` (shared by
/// Oblivion, FO3, FNV, Skyrim, FO4 and FO76) is `[FormID sound, u32 type]`
/// with types Default 0 / Precipitation 1 / Wind 2 / Thunder 3.
pub const WTHR_SOUND_TYPE_THUNDER: u32 = 3;
/// Byte offset of the type inside an SNAM entry.
const WTHR_SOUND_TYPE_OFFSET: usize = 4;

/// Note one SNAM sound entry. Only the thunder type is kept: it is the
/// signal `env_translate::sky_weather` uses to tell a weather that has
/// lightning from one that only carries a frequency byte.
fn read_weather_sound(record: &mut WeatherRecord, data: &[u8]) {
    if data.len() < WTHR_SOUND_TYPE_OFFSET + 4 {
        return;
    }
    let mut r = SubReader::new(data);
    r.skip_to_or_eof(WTHR_SOUND_TYPE_OFFSET);
    if r.u32_or_default() == WTHR_SOUND_TYPE_THUNDER {
        record.thunder_sound_authored = true;
    }
}

/// Decode the shared WTHR DATA payload. The byte layout is the same for the
/// legacy records and Skyrim's 19-byte extension; shorter legacy records are
/// decoded defensively. In particular, byte 10 is thunder/lightning
/// frequency and byte 11 is the classification bitmask (not byte 14).
fn parse_weather_data(record: &mut WeatherRecord, data: &[u8]) {
    if let Some(&value) = data.first() {
        record.wind_speed = value;
    }
    if data.len() > WTHR_TRANSITION_DELTA_OFFSET {
        record.transition_delta = data[WTHR_TRANSITION_DELTA_OFFSET];
    }
    if data.len() > WTHR_SUN_GLARE_OFFSET {
        record.sun_glare = data[WTHR_SUN_GLARE_OFFSET];
    }
    if data.len() > WTHR_SUN_DAMAGE_OFFSET {
        record.sun_damage = data[WTHR_SUN_DAMAGE_OFFSET];
    }
    if data.len() > WTHR_PRECIPITATION_FADE_OFFSET + 1 {
        record.precipitation_fade = [
            data[WTHR_PRECIPITATION_FADE_OFFSET],
            data[WTHR_PRECIPITATION_FADE_OFFSET + 1],
        ];
    }
    if data.len() > WTHR_THUNDER_FADE_OFFSET + 1 {
        record.thunder_fade = [
            data[WTHR_THUNDER_FADE_OFFSET],
            data[WTHR_THUNDER_FADE_OFFSET + 1],
        ];
    }
    if data.len() > WTHR_THUNDER_FREQUENCY_OFFSET {
        record.thunder_frequency = data[WTHR_THUNDER_FREQUENCY_OFFSET];
    }
    if data.len() > WTHR_CLASSIFICATION_OFFSET {
        record.classification = data[WTHR_CLASSIFICATION_OFFSET];
    }
    if data.len() > WTHR_LIGHTNING_COLOR_OFFSET + 2 {
        record.lightning_color = [
            data[WTHR_LIGHTNING_COLOR_OFFSET],
            data[WTHR_LIGHTNING_COLOR_OFFSET + 1],
            data[WTHR_LIGHTNING_COLOR_OFFSET + 2],
        ];
    }
    if data.len() > WTHR_VISUAL_EFFECT_WINDOW_OFFSET + 1 {
        record.visual_effect_window = [
            data[WTHR_VISUAL_EFFECT_WINDOW_OFFSET],
            data[WTHR_VISUAL_EFFECT_WINDOW_OFFSET + 1],
        ];
    }
    if data.len() >= SKYRIM_DATA_SIZE {
        record.wind_direction = data[WTHR_WIND_DIRECTION_OFFSET];
        record.wind_direction_range = data[WTHR_WIND_DIRECTION_RANGE_OFFSET];
    }
}

/// TOD slots per layer in a WTHR `PNAM`, from xEdit's `wbWeatherTimeOfDay`
/// (#6037). Every layout leads with sunrise/day/sunset/night:
/// - FO3/FNV: 6 (adding high noon / midnight), except the 64-byte four-layer
///   form (`wbWeatherTimeOfDayDecider`) — FalloutNV.esm ships 55 of 63 WTHRs
///   at 96 B and 8 at 64 B; Fallout3.esm ships all 27 at 64 B.
/// - FO4/FO76/Starfield: 8 at form version 111+, i.e. the 1,024-byte
///   32-layer form; the four older vanilla FO4 records carry 512 B (4 slots).
/// - Skyrim: 4.
fn cloud_color_slots(game: GameKind, len: usize) -> usize {
    match game {
        GameKind::Fallout3NV if len >= 4 * 6 * 4 => 6,
        GameKind::Fallout4 | GameKind::Fallout76 | GameKind::Starfield if len >= 32 * 8 * 4 => 8,
        _ => 4,
    }
}

/// Read each layer's sunrise/day/sunset/night colours from PNAM, which stores
/// `slots_per_layer` TOD colours per layer (see [`cloud_color_slots`]), into
/// as many layers as `dst` holds: FO3/FNV's four directly, the Creation-era
/// 32 into [`CreationCloudLayers`]. The extra FNV high-noon / midnight and FO4
/// early/late slots are skipped, not decoded.
fn parse_cloud_colors(dst: &mut [[SkyColor; 4]], data: &[u8], slots_per_layer: usize) {
    for (layer, colors) in dst.iter_mut().enumerate() {
        for (slot, color) in colors.iter_mut().enumerate() {
            let offset = (layer * slots_per_layer + slot) * 4;
            if offset + 4 > data.len() {
                return;
            }
            *color = SkyColor {
                r: data[offset],
                g: data[offset + 1],
                b: data[offset + 2],
                a: data[offset + 3],
            };
        }
    }
}

/// Read each layer's sunrise/day/sunset/night alphas from JNAM: one f32 per
/// TOD slot, four slots per layer on Skyrim (512 B) and eight on FO4/FO76 at
/// the 1,024-byte form, like PNAM's colours (#6037).
fn parse_cloud_alphas(dst: &mut [[f32; 4]], data: &[u8]) {
    let slots_per_layer = if data.len() >= 32 * 8 * 4 { 8 } else { 4 };
    for (layer, alphas) in dst.iter_mut().enumerate() {
        for (slot, alpha) in alphas.iter_mut().enumerate() {
            let offset = (layer * slots_per_layer + slot) * 4;
            if offset + 4 > data.len() {
                return;
            }
            let mut bytes = [0u8; 4];
            bytes.copy_from_slice(&data[offset..offset + 4]);
            *alpha = f32::from_le_bytes(bytes);
        }
    }
}

/// Number of cloud layers a Creation-era (Skyrim, FO4, FO76) WTHR authors:
/// `00TX`..`O0TX`, and one PNAM/JNAM entry and one RNAM/QNAM byte per layer.
const CREATION_CLOUD_LAYERS: usize = 32;

/// A Creation-era WTHR's per-layer cloud data for all
/// [`CREATION_CLOUD_LAYERS`], before [`select_creation_cloud_layers`] picks
/// the four the renderer draws.
struct CreationCloudLayers {
    colors: [[SkyColor; 4]; CREATION_CLOUD_LAYERS],
    alphas: [[f32; 4]; CREATION_CLOUD_LAYERS],
    velocities: [[u8; 2]; CREATION_CLOUD_LAYERS],
    velocities_authored: [bool; CREATION_CLOUD_LAYERS],
    /// `NAM1` — xEdit's "Disabled Cloud Layers": bit `n` set disables layer
    /// `n`. Zero when the record has none (every layer enabled).
    disabled: u32,
}

impl Default for CreationCloudLayers {
    fn default() -> Self {
        let defaults = WeatherRecord::default();
        Self {
            colors: [defaults.cloud_layer_colors[0]; CREATION_CLOUD_LAYERS],
            alphas: [defaults.cloud_layer_alphas[0]; CREATION_CLOUD_LAYERS],
            velocities: [[0; 2]; CREATION_CLOUD_LAYERS],
            velocities_authored: [false; CREATION_CLOUD_LAYERS],
            disabled: 0,
        }
    }
}

impl CreationCloudLayers {
    /// RNAM (`component == 1`, Y) or QNAM (`0`, X): one byte per layer.
    fn read_velocity_component(&mut self, data: &[u8], component: usize) {
        for (layer, value) in data.iter().copied().take(CREATION_CLOUD_LAYERS).enumerate() {
            self.velocities[layer][component] = value;
            self.velocities_authored[layer] = true;
        }
    }
}

/// Fill the four compatibility cloud slots (`cloud_textures`, colours,
/// alphas, velocities) from the first four layers that are textured and not
/// disabled by `NAM1`, in authored order.
///
/// The slots used to be layers 0–3 verbatim. Skyrim's weathers disable those
/// whenever they hold legacy references — `SkyrimCloudy` names
/// `OblivionCloudCloudyUpper01.dds` and `WastelandCloudHorizon01.dds` there,
/// which Skyrim SE does not ship, with `NAM1 = 0xEF9EF0FF` disabling layers
/// 0–7 — and author the live decks at 8–11, 16, 21, 22 and 28, so no Skyrim
/// sky drew any authored cloud. All 71 FO4 weathers author `NAM1` as well.
/// A plane holds four layers; the lowest enabled ones are the main decks,
/// and the rest of the 32-layer table stays in `skyrim_cloud_textures`.
fn select_creation_cloud_layers(record: &mut WeatherRecord, layers: &CreationCloudLayers) {
    let mut slot = 0;
    for layer in 0..CREATION_CLOUD_LAYERS {
        if slot == record.cloud_textures.len() {
            break;
        }
        if layers.disabled & (1 << layer) != 0 {
            continue;
        }
        let Some(path) = record.skyrim_cloud_textures[layer].clone() else {
            continue;
        };
        record.cloud_textures[slot] = Some(path);
        record.cloud_layer_colors[slot] = layers.colors[layer];
        record.cloud_layer_alphas[slot] = layers.alphas[layer];
        record.cloud_layer_velocities[slot] = layers.velocities[layer];
        record.cloud_layer_velocities_authored[slot] = layers.velocities_authored[layer];
        record.cloud_layer_sources[slot] = Some(layer as u8);
        slot += 1;
    }
}

/// Skyrim names its 32 cloud textures `00TX`..`O0TX`: the leading byte is
/// the contiguous ASCII run `'0'..='O'`, so the layer is `byte - b'0'`.
/// That puts `':'..='@'` at layers 10–16 and `'A'` at 17, not 10 (#6040,
/// xEdit `wbWeatherCloudTextures`: `_30_0TX`..`_40_0TX`, `A0TX`..`O0TX`).
fn skyrim_cloud_layer_index(sub_type: &[u8; 4]) -> Option<usize> {
    if sub_type[1] != b'0' || sub_type[2] != b'T' || sub_type[3] != b'X' {
        return None;
    }
    match sub_type[0] {
        b'0'..=b'O' => Some((sub_type[0] - b'0') as usize),
        _ => None,
    }
}

/// Store one Creation-era `xTX` cloud path in the 32-layer table;
/// [`select_creation_cloud_layers`] picks the drawn four from it. The caller
/// has checked that `sub_type` is a cloud-layer FourCC.
fn set_creation_cloud_texture(record: &mut WeatherRecord, sub_type: &[u8; 4], data: &[u8]) {
    let layer = skyrim_cloud_layer_index(sub_type).expect("caller checked the FourCC");
    record.skyrim_cloud_textures[layer] = Some(read_zstring(data));
}

fn parse_glare_table(dst: &mut [SkyColor; 4], data: &[u8]) {
    for (slot, entry) in dst.iter_mut().enumerate() {
        let offset = slot * 4;
        if offset + 4 > data.len() {
            return;
        }
        *entry = SkyColor {
            r: data[offset],
            g: data[offset + 1],
            b: data[offset + 2],
            a: data[offset + 3],
        };
    }
}

/// How a Creation-era WTHR's `NAM0` lays out the shared sky table, by game and
/// payload size (#6223).
#[derive(Debug, Clone, Copy, PartialEq)]
enum Nam0Layout {
    /// Skyrim: `groups` groups × 4 TOD slots, the first ten into the shared table
    /// and the rest into the Skyrim side table (form-version prefixes, #6038).
    Skyrim { groups: usize },
    /// FO4 / FO76: `groups` groups × `slots` TOD slots; the first ten groups' first
    /// four slots feed the shared table, the rest is not retained.
    Creation { groups: usize, slots: usize },
    /// The FO3-shaped 10 × 6 (or 10 × 4) read. Starfield's 608-byte NAM0 lands here
    /// because no xEdit SF1 definition of its group/slot layout is on hand to route
    /// it to [`Nam0Layout::Creation`] — an open question, not a decision; the read is
    /// kept exactly as it was before the decoders were unified.
    Fo3Stride,
}

/// The NAM0 shape table: `None` when the payload is not a layout the game uses.
fn nam0_layout(game: GameKind, size: usize) -> Option<Nam0Layout> {
    let fo3_stride = || (size >= SKY_COLOR_GROUPS * 4 * 4).then_some(Nam0Layout::Fo3Stride);
    match game {
        GameKind::Skyrim => skyrim_nam0_groups(size).map(|groups| Nam0Layout::Skyrim { groups }),
        GameKind::Fallout4 | GameKind::Fallout76 => creation_nam0_shape(size)
            .map(|(groups, slots)| Nam0Layout::Creation { groups, slots })
            .or_else(fo3_stride),
        _ => fo3_stride(),
    }
}

/// Decode a Creation-era NAM0 into the shared sky table by its [`nam0_layout`].
fn read_creation_nam0(record: &mut WeatherRecord, data: &[u8], game: GameKind) {
    match nam0_layout(game, data.len()) {
        None => {}
        Some(Nam0Layout::Fo3Stride) => read_fo3_stride_nam0(record, data),
        Some(Nam0Layout::Creation { groups, slots }) => {
            for (group, colours) in record.sky_colors.iter_mut().enumerate().take(groups) {
                for (slot, colour) in colours.iter_mut().enumerate().take(4) {
                    let offset = (group * slots + slot) * 4;
                    *colour = sky_color_at(data, offset);
                }
                synthesize_noon_midnight(colours);
            }
        }
        Some(Nam0Layout::Skyrim { groups }) => {
            let mut offset = 0;
            for group in 0..groups {
                for slot in 0..SKYRIM_NAM0_TOD_SLOTS {
                    // Skyrim ships sunrise / day / sunset / night in the same
                    // TOD-index order as `TOD_SUNRISE`..`TOD_NIGHT`.
                    let color = sky_color_at(data, offset);
                    if group < SKY_COLOR_GROUPS {
                        record.sky_colors[group][slot] = color;
                    } else if (10..17).contains(&group) {
                        record.skyrim_extra_colors[group - 10][slot] = color;
                    }
                    offset += 4;
                }
                // HIGH_NOON / MIDNIGHT for the first ten groups, so the shared
                // `[group][6]` table is dense for `weather_system`.
                if group < SKY_COLOR_GROUPS {
                    synthesize_noon_midnight(&mut record.sky_colors[group]);
                }
            }
        }
    }
}

/// Decode a Creation-era FNAM. Four fog distances, then day/night power and max from
/// 32 bytes (Skyrim's whole record), then — FO4, FO76 and Starfield — the ten
/// height-fog values at 72 bytes (form versions 119 and 120). #5001: xEdit SF1
/// (`wbDefinitionsSF1.pas:18870`) gives Starfield the same `wbWeatherFogDistance`
/// struct as FO4, and every vanilla `Starfield.esm` WTHR ships the 72-byte form.
/// Skyrim reads nothing from a record shorter than 32 bytes.
fn read_creation_fnam(record: &mut WeatherRecord, data: &[u8], game: GameKind) {
    let skyrim = matches!(game, GameKind::Skyrim);
    if data.len() < if skyrim { SKYRIM_FNAM_SIZE } else { 16 } {
        return;
    }
    let mut r = SubReader::new(data);
    read_fog_head(record, &mut r);
    if data.len() >= SKYRIM_FNAM_SIZE {
        read_fog_power(record, &mut r);
        record.fog_day_max = r.f32().unwrap_or(1.0);
        record.fog_night_max = r.f32().unwrap_or(1.0);
    }
    if !skyrim && data.len() >= FO4_FNAM_SIZE {
        record.fog_height = Some(WeatherHeightFog {
            day_near_height_mid: r.f32().unwrap_or(0.0),
            day_near_height_range: r.f32().unwrap_or(10000.0),
            night_near_height_mid: r.f32().unwrap_or(0.0),
            night_near_height_range: r.f32().unwrap_or(10000.0),
            day_high_density_scale: r.f32().unwrap_or(1.0),
            night_high_density_scale: r.f32().unwrap_or(1.0),
            day_far_height_mid: r.f32().unwrap_or(0.0),
            day_far_height_range: r.f32().unwrap_or(10000.0),
            night_far_height_mid: r.f32().unwrap_or(0.0),
            night_far_height_range: r.f32().unwrap_or(10000.0),
        });
    }
}

/// Parse a Creation-era WTHR record: Skyrim, FO4, FO76 and Starfield. Called by
/// [`parse_wthr`] for those games (#6223); the FO3-era games are its own branch.
///
/// Every game here shares the 32-layer cloud list, IMSP, JNAM/RNAM/QNAM/PNAM/NAM1
/// cloud controls, and the FNAM/NAM0 decoders above. What only Skyrim reads — its
/// 272-byte NAM0 side table, 19-byte DATA with the directional-wind flag, DALC
/// ambient cube, NAM2/NAM3 glare tables, MNAM and NNAM effect references — is gated
/// on `game`: FO4, FO76 and Starfield author those sub-records too, but nothing
/// consumes them for those games yet, and decoding them is a renderer-visible change.
///
/// Skyrim in detail: the 17-group × 4-TOD NAM0 (272 B), 32-byte FNAM (8 floats),
/// 19-byte DATA, and the 4× DALC sub-record set that ships the 6-axis directional
/// ambient cube.
///
/// **NAM0 mapping**: the first 9 of Skyrim's 17 groups align with the
/// FO3-era group constants (`SKY_UPPER` .. `SKY_HORIZON`) — sky upper,
/// fog near, unknown, ambient, sunlight, sun, stars, sky lower,
/// horizon. Groups 9..17 carry Skyrim-exclusive data (Effects
/// Lighting, Cloud LOD Diffuse / Ambient, Fog Far, Sky Statics, Water
/// Multiplier, Sun Glare, Moon Glare) — captured into the 10-group
/// shared array's slot 9 for "Effects Lighting" but the remaining 7
/// groups are discarded for v1 because the renderer / weather_system
/// has no consumer for them yet. Follow-up work covers the Sky Glare
/// and Cloud LOD wiring when the renderer's M-glare / cloud-cover work
/// surfaces. See M33-04..07.
///
/// **TOD synth**: Skyrim ships 4 TOD slots per group (sunrise / day /
/// sunset / night); HIGH_NOON and MIDNIGHT are synthesised from DAY
/// and NIGHT respectively so the shared `[group][6]` table stays
/// authoritative for `weather_system`. Mirrors the Oblivion / FO3
/// short-NAM0 fallback in [`parse_wthr`].
///
/// **Ambient cube**: the 4× DALC sub-records populate
/// [`WeatherRecord::skyrim_ambient_cube`] (one entry per TOD slot)
/// so a future renderer-side 6-axis ambient consumer has authored
/// per-direction values to drive diffuse shading instead of falling
/// back to a single procedural ambient. See [`SkyrimAmbientCube`].
fn parse_wthr_creation(
    form_id: u32,
    subs: &[SubRecord],
    game: GameKind,
    remap: &Option<FormIdRemap>,
) -> WeatherRecord {
    let skyrim = matches!(game, GameKind::Skyrim);
    let mut record = WeatherRecord {
        form_id,
        ..WeatherRecord::default()
    };

    // DALC entries arrive in TOD order (sunrise, day, sunset, night).
    // Accumulate into a temporary array so out-of-order or partial
    // records don't corrupt earlier slots.
    let mut dalc_buf: [Option<SkyrimAmbientCube>; 4] = [None; 4];
    let mut creation_layers = CreationCloudLayers::default();
    let mut dalc_idx: usize = 0;

    for sub in subs {
        match &sub.sub_type {
            b"EDID" => record.editor_id = read_zstring(&sub.data),

            // NAM0 — by `nam0_layout`. Skyrim: up to 17 groups × 4 TOD slots × 4
            // bytes RGBA = 272 B. The first 9 groups align with the FO3-era constants
            // and slot straight into the shared `[10][6]` array, group 9 is the
            // Effects Lighting table, and groups 10..16 are retained in the
            // Skyrim-only side table so cloud LOD, fog far, sky statics, water
            // multiplier, sun glare, and moon glare are not lost. Older form
            // versions author a prefix of the table (#6038, see
            // `SKYRIM_NAM0_GROUPS`); the groups they lack stay default.
            b"NAM0" => read_creation_nam0(&mut record, &sub.data, game),

            // FNAM — see `read_creation_fnam`. Skyrim: 32 bytes = 8 × f32, the four
            // fog distances (compatible with the FO3-era 4-distance model) then
            // day/night fog power + max.
            b"FNAM" => read_creation_fnam(&mut record, &sub.data, game),

            // DATA — 19 bytes. Decode the exact shared prefix plus the
            // visual-effect and directional-wind tail. The classification
            // flag is byte 11; byte 14 is the blue lightning channel.
            // FO4 / FO76 / Starfield ship 19..21 bytes. FO4 authors the wind
            // direction at Skyrim's offset (#7808); FO76 and Starfield keep
            // the fallback heading.
            b"DATA" if sub.data.len() >= if skyrim { SKYRIM_DATA_SIZE } else { 15 } => {
                parse_weather_data(&mut record, &sub.data);
                record.wind_direction_authored =
                    matches!(game, GameKind::Skyrim | GameKind::Fallout4)
                        && sub.data.len() >= SKYRIM_DATA_SIZE;
            }

            // SNAM — one typed sound per entry (`wbWeatherSounds`). Starfield
            // lists its sounds as WSLD instead, with no type.
            b"SNAM" => read_weather_sound(&mut record, &sub.data),

            // Skyrim authored cloud controls, one entry per authored layer.
            // RNAM is the Y component and QNAM is the X component; JNAM
            // carries four f32 alpha values for each layer; PNAM carries
            // four RGBA TOD tints per layer; NAM1 disables layers. The four
            // drawn slots are chosen once the record is read
            // (`select_creation_cloud_layers`).
            b"RNAM" => creation_layers.read_velocity_component(&sub.data, 1),
            b"QNAM" => creation_layers.read_velocity_component(&sub.data, 0),
            b"PNAM" if sub.data.len() >= 64 => parse_cloud_colors(
                &mut creation_layers.colors,
                &sub.data,
                cloud_color_slots(game, sub.data.len()),
            ),
            b"JNAM" if sub.data.len() >= 64 => {
                parse_cloud_alphas(&mut creation_layers.alphas, &sub.data)
            }
            b"NAM1" if sub.data.len() >= 4 => {
                creation_layers.disabled = u32::from_le_bytes(sub.data[0..4].try_into().unwrap());
            }
            b"NAM2" if skyrim && sub.data.len() >= SKYRIM_GLARE_TABLE_LEN => {
                parse_glare_table(&mut record.skyrim_sun_glare, &sub.data)
            }
            b"NAM3" if skyrim && sub.data.len() >= SKYRIM_GLARE_TABLE_LEN => {
                parse_glare_table(&mut record.skyrim_moon_glare, &sub.data)
            }
            // #4069 — MNAM is a SPGD (precipitation shader-particle
            // geometry) cross-reference, so it takes the load-order remap.
            b"MNAM" if skyrim => {
                if let Ok(form) = SubReader::new(&sub.data).u32() {
                    record.skyrim_precipitation_effect = Some(remap_fid(form, remap));
                }
            }
            b"IMSP" if sub.data.len() >= 16 => {
                record.image_spaces = parse_image_spaces(&sub.data, remap);
            }
            // VLM-HF-010 / -011 — the per-time-of-day god-ray references: Skyrim SE `HNAM` names
            // `VOLI`, FO4 `WGDR` names `GDRY` (xEdit `wbWeatherVolumetricLighting` /
            // `wbWeatherGodRays`). Four slots at least; FO4 carries eight.
            b"HNAM" if game != GameKind::Starfield && sub.data.len() >= WTHR_TOD_FORM_LIST_MIN_LEN => {
                record.volumetric_lighting = parse_tod_form_list(&sub.data, remap);
            }
            b"WGDR" if game != GameKind::Starfield && sub.data.len() >= WTHR_TOD_FORM_LIST_MIN_LEN => {
                record.god_rays = parse_tod_form_list(&sub.data, remap);
            }
            // #4069 — NNAM is an RFCT (visual effect) cross-reference.
            b"NNAM" if skyrim => {
                if let Ok(form) = SubReader::new(&sub.data).u32() {
                    record.skyrim_visual_effect = Some(remap_fid(form, remap));
                }
            }
            sub_type if skyrim_cloud_layer_index(sub_type).is_some() => {
                set_creation_cloud_texture(&mut record, sub_type, &sub.data);
            }

            // DALC — 32 bytes per entry (24, axes only, on the version-31
            // `TESTCloudyRain`, #6038), 4 entries (one per TOD slot).
            // Captured into `skyrim_ambient_cube`. Out-of-order or
            // extra entries clamp at 4 — Bethesda content always ships
            // exactly 4 in sunrise/day/sunset/night order per UESP.
            b"DALC"
                if skyrim && sub.data.len() >= SKYRIM_DALC_AXES_SIZE && dalc_idx < dalc_buf.len() =>
            {
                let cube = parse_skyrim_dalc(&sub.data);
                dalc_buf[dalc_idx] = Some(cube);
                dalc_idx += 1;
            }

            // Remaining Creation-only fields (LNAM, IMSP and TNAM)
            // are retained by their owning records or are model references;
            // the procedural sky consumes the portable weather controls
            // above and uses the first four cloud layers on all games.
            _ => {}
        }
    }

    // Promote the 4 DALC slots into the WeatherRecord when at least
    // one was authored. All-None stays as `None` so the consumer can
    // tell apart "no DALC authored" from "DALC authored with zero
    // values everywhere" (the latter is valid for some Skyrim
    // weathers).
    if dalc_buf.iter().any(|d| d.is_some()) {
        // Fill missing slots with the most recent one (Bethesda
        // content always ships all 4, but defensive against truncated
        // mod records).
        let mut last = SkyrimAmbientCube::default();
        let mut filled: [SkyrimAmbientCube; 4] = [SkyrimAmbientCube::default(); 4];
        for (i, slot) in dalc_buf.iter().enumerate() {
            if let Some(s) = slot {
                last = *s;
            }
            filled[i] = last;
        }
        record.skyrim_ambient_cube = Some(filled);
    }

    select_creation_cloud_layers(&mut record, &creation_layers);
    record
}

/// Parse one 32-byte DALC sub-record body into a [`SkyrimAmbientCube`].
/// Layout per UESP — 6 RGB+pad axes, 1 RGB+pad specular, 1 f32 fresnel.
fn parse_skyrim_dalc(data: &[u8]) -> SkyrimAmbientCube {
    debug_assert!(data.len() >= SKYRIM_DALC_AXES_SIZE);
    let full = data.len() >= SKYRIM_DALC_SIZE;
    let read_color = |off: usize| SkyColor {
        r: data[off],
        g: data[off + 1],
        b: data[off + 2],
        a: data[off + 3],
    };
    SkyrimAmbientCube {
        pos_x: read_color(0),
        neg_x: read_color(4),
        pos_y: read_color(8),
        neg_y: read_color(12),
        pos_z: read_color(16),
        neg_z: read_color(20),
        specular: if full {
            read_color(24)
        } else {
            SkyColor::default()
        },
        fresnel_power: {
            let mut r = SubReader::new(data);
            r.skip_or_eof(28);
            r.f32().unwrap_or(1.0)
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::esm::reader::GameKind;
    use crate::esm::records::test_support::sub;

    /// FO3/FNV `\x00IAD`..`\x05IAD` — the per-TOD weather IMADs land in
    /// their slot (the code byte is the slot); NULL reads `None`; other games
    /// never decode them.
    #[test]
    fn fo3_fnv_weather_imad_slots_follow_the_code_byte() {
        let fid = |v: u32| v.to_le_bytes().to_vec();
        let subs = [
            sub(&[0x00, b'I', b'A', b'D'], fid(0x0001_0001)),
            sub(&[0x01, b'I', b'A', b'D'], fid(0x0001_0002)),
            sub(&[0x03, b'I', b'A', b'D'], fid(0)),
            sub(&[0x04, b'I', b'A', b'D'], fid(0x0001_0005)),
        ];
        let w = parse_wthr(1, &subs, GameKind::Fallout3NV, &None);
        assert_eq!(
            w.image_space_modifiers,
            [Some(0x0001_0001), Some(0x0001_0002), None, None, Some(0x0001_0005), None]
        );
        let fo4 = parse_wthr(1, &subs, GameKind::Fallout4, &None);
        assert_eq!(fo4.image_space_modifiers, [None; SKY_TIME_SLOTS]);
    }

    /// #7808 — Fallout 4 authors its wind direction at Skyrim's offset; a DATA
    /// too short to carry it, and FO76, keep the fallback heading.
    #[test]
    fn parse_wthr_reads_the_fallout4_wind_direction() {
        let mut data = vec![0u8; SKYRIM_DATA_SIZE];
        data[WTHR_WIND_DIRECTION_OFFSET] = 191;
        let wind = |data: &[u8], game| {
            let w = parse_wthr(1, &[sub(b"DATA", data)], game, &None);
            (w.wind_direction, w.wind_direction_authored)
        };
        assert_eq!(wind(&data, GameKind::Fallout4), (191, true));
        assert_eq!(wind(&data[..15], GameKind::Fallout4), (0, false));
        assert!(!wind(&data, GameKind::Fallout76).1);
    }

    #[test]
    fn parse_wthr_basic() {
        let mut nam0_data = vec![0u8; 240];
        // Set sky_upper/day slot (group 0, slot 1) to (100, 150, 200, 255).
        let offset = TOD_DAY * 4;
        nam0_data[offset] = 100;
        nam0_data[offset + 1] = 150;
        nam0_data[offset + 2] = 200;
        nam0_data[offset + 3] = 255;

        // Set horizon/day (group 8 per #729, slot 1).
        let offset = (SKY_HORIZON * SKY_TIME_SLOTS + TOD_DAY) * 4;
        nam0_data[offset] = 180;
        nam0_data[offset + 1] = 170;
        nam0_data[offset + 2] = 140;
        nam0_data[offset + 3] = 255;

        let mut hnam_data = vec![0u8; 16];
        hnam_data[0..4].copy_from_slice(&500.0_f32.to_le_bytes());
        hnam_data[4..8].copy_from_slice(&15000.0_f32.to_le_bytes());
        hnam_data[8..12].copy_from_slice(&200.0_f32.to_le_bytes());
        hnam_data[12..16].copy_from_slice(&8000.0_f32.to_le_bytes());

        let mut data_bytes = vec![0u8; 15];
        data_bytes[0] = 30; // wind speed
        data_bytes[4] = 128; // sun glare
        data_bytes[5] = 10; // sun damage
                            // Classification sits at byte 11. See #538 / audit M33-06 —
                            // pre-fix the parser read byte 13 (padding).
        data_bytes[11] = WTHR_PLEASANT;

        let subs = vec![
            sub(b"EDID", b"TestWeather\0"),
            sub(b"NAM0", nam0_data),
            sub(b"HNAM", hnam_data),
            sub(b"DATA", data_bytes),
            // Cloud layers in schema-emission order (DNAM/CNAM/ANAM/BNAM).
            // See #534 / audit M33-02 for the FourCC-to-layer mapping.
            sub(b"DNAM", b"sky\\clouds_00_base.dds\0"),
            sub(b"CNAM", b"sky\\clouds_01.dds\0"),
            sub(b"ANAM", b"sky\\clouds_02.dds\0"),
            sub(b"BNAM", b"sky\\clouds_03_top.dds\0"),
        ];

        let w = parse_wthr(0x1234, &subs, GameKind::Fallout3NV, &None);
        assert_eq!(w.form_id, 0x1234);
        assert_eq!(w.editor_id, "TestWeather");

        // Sky upper / day
        let upper_day = w.sky_colors[SKY_UPPER][TOD_DAY];
        assert_eq!((upper_day.r, upper_day.g, upper_day.b), (100, 150, 200));

        // Horizon / day
        let horiz_day = w.sky_colors[SKY_HORIZON][TOD_DAY];
        assert_eq!((horiz_day.r, horiz_day.g, horiz_day.b), (180, 170, 140));

        // Fog
        assert!((w.fog_day_near - 500.0).abs() < 0.01);
        assert!((w.fog_day_far - 15000.0).abs() < 0.01);
        assert!((w.fog_night_near - 200.0).abs() < 0.01);
        assert!((w.fog_night_far - 8000.0).abs() < 0.01);

        // General data
        assert_eq!(w.wind_speed, 30);
        assert_eq!(w.sun_glare, 128);
        assert_eq!(w.classification, WTHR_PLEASANT);

        // Cloud layer paths — DNAM/CNAM/ANAM/BNAM = 0/1/2/3 (#534).
        assert_eq!(
            w.cloud_textures[0].as_deref(),
            Some("sky\\clouds_00_base.dds"),
        );
        assert_eq!(w.cloud_textures[1].as_deref(), Some("sky\\clouds_01.dds"));
        assert_eq!(w.cloud_textures[2].as_deref(), Some("sky\\clouds_02.dds"));
        assert_eq!(
            w.cloud_textures[3].as_deref(),
            Some("sky\\clouds_03_top.dds"),
        );
    }

    /// Regression for #534 / audit M33-02: the pre-fix parser matched
    /// `00TX/10TX/20TX/30TX` which never appear in any shipped master.
    /// Guard: those FourCCs should NOT be recognised — a WTHR that only
    /// contains them produces zero cloud layers.
    #[test]
    fn parse_wthr_00tx_fourccs_are_inert() {
        let subs = vec![
            sub(b"EDID", b"StaleFourCCs\0"),
            sub(b"00TX", b"sky\\stale.dds\0"),
            sub(b"10TX", b"sky\\stale.dds\0"),
        ];
        let w = parse_wthr(0xFADE, &subs, GameKind::Fallout3NV, &None);
        assert!(w.cloud_textures.iter().all(|c| c.is_none()));
    }

    /// #6039 — FO4/FO76/Starfield author Skyrim's `xTX` cloud list; the
    /// generic arm left all four layers `None` on every Creation-era weather.
    #[test]
    fn creation_xtx_cloud_textures_fill_the_cloud_layers() {
        let subs = vec![
            sub(b"00TX", b"Sky\\Clouds01.dds\0"),
            sub(b"10TX", b"Sky\\Clouds02.dds\0"),
            sub(b"30TX", b"Sky\\Clouds04.dds\0"),
            sub(b"A0TX", b"Sky\\Clouds18.dds\0"),
        ];
        for game in [GameKind::Fallout4, GameKind::Fallout76, GameKind::Starfield] {
            let w = parse_wthr(0xC10D, &subs, game, &None);
            // No NAM1, so every textured layer is enabled: the four slots
            // are layers 0, 1, 3 and 17 in authored order.
            assert_eq!(w.cloud_textures[0].as_deref(), Some("Sky\\Clouds01.dds"), "{game:?}");
            assert_eq!(w.cloud_textures[1].as_deref(), Some("Sky\\Clouds02.dds"), "{game:?}");
            assert_eq!(w.cloud_textures[2].as_deref(), Some("Sky\\Clouds04.dds"), "{game:?}");
            assert_eq!(w.cloud_textures[3].as_deref(), Some("Sky\\Clouds18.dds"), "{game:?}");
            assert_eq!(w.cloud_layer_sources, [Some(0), Some(1), Some(3), Some(17)], "{game:?}");
            // `'A'` is layer 17 (#6040).
            assert_eq!(
                w.skyrim_cloud_textures[17].as_deref(),
                Some("Sky\\Clouds18.dds"),
                "{game:?}"
            );
        }
    }

    /// FO4's 1,024-byte JNAM holds 8 alpha slots per layer. `CommonwealthClear`
    /// authors layer 2 (`CloudsLower04_d`, the big streaked deck) at alpha 0 —
    /// the author hides it — and layer 3 with a varying ramp. Read at the old
    /// 4-slot stride, layer 2 inherited layer 1's 0.75 and the hidden deck
    /// painted vivid sunset streaks the weather does not author.
    #[test]
    fn fo4_jnam_alphas_use_the_eight_slot_stride() {
        let mut jnam = vec![0u8; 1024];
        let mut put = |layer: usize, slot: usize, v: f32| {
            let at = (layer * 8 + slot) * 4;
            jnam[at..at + 4].copy_from_slice(&v.to_le_bytes());
        };
        for slot in 0..8 {
            put(0, slot, 0.75);
            put(1, slot, 0.75);
            put(2, slot, 0.0);
        }
        for (slot, v) in [0.5, 0.7, 0.5, 0.3].into_iter().enumerate() {
            put(3, slot, v);
        }
        let mut subs = vec![sub(b"JNAM", jnam)];
        for layer in 0..4u8 {
            subs.push(sub(&[b'0' + layer, b'0', b'T', b'X'], b"sky\\c.dds\0"));
        }
        let w = parse_wthr(0x2B52A, &subs, GameKind::Fallout4, &None);
        assert_eq!(w.cloud_layer_alphas[1], [0.75; 4]);
        assert_eq!(w.cloud_layer_alphas[2], [0.0; 4], "an authored-hidden layer stays hidden");
        assert_eq!(w.cloud_layer_alphas[3], [0.5, 0.7, 0.5, 0.3]);
    }

    /// SKYAL — `SkyrimCloudy`'s real layer set: `NAM1 = 0xEF9EF0FF` disables
    /// layers 0–7, which name `OblivionCloudCloudyUpper01.dds` and
    /// `WastelandCloudHorizon01.dds` (not shipped with Skyrim SE), and enables
    /// the live decks at 8–11, 16, 21, 22 and 28. Taking layers 0–3 verbatim
    /// drew no authored cloud on any Skyrim sky; the slots must be the first
    /// four ENABLED, textured layers, carrying their own PNAM colours.
    #[test]
    fn creation_cloud_slots_skip_layers_disabled_by_nam1() {
        let mut subs = vec![sub(b"NAM1", 0xEF9E_F0FFu32.to_le_bytes())];
        for (fourcc, path) in [
            (b"00TX", "Sky\\OblivionCloudCloudyUpper01.dds\0"),
            (b"10TX", "Sky\\WastelandCloudHorizon01.dds\0"),
            (b"30TX", "Sky\\SkyrimClouds04.dds\0"),
            (b"80TX", "Sky\\SkyrimCloudsLower01.dds\0"),
            (b"90TX", "Sky\\SkyrimCloudsLower01.dds\0"),
            (b":0TX", "Sky\\SkyrimCloudsLower01.dds\0"),
            (b";0TX", "Sky\\SkyrimCloudsLower01.dds\0"),
            (b"@0TX", "Sky\\SkyrimCloudsHorizon01.dds\0"),
            (b"L0TX", "Sky\\SkyrimCloudsFill.dds\0"),
        ] {
            subs.push(sub(fourcc, path.as_bytes()));
        }
        // PNAM: each layer's colours encode its own index in red.
        let pnam: Vec<u8> = (0..32 * 4).flat_map(|i| [(i / 4) as u8, 0, 0, 255]).collect();
        subs.push(sub(b"PNAM", pnam));
        for game in [GameKind::Skyrim, GameKind::Fallout4] {
            let w = parse_wthr(0x12F89, &subs, game, &None);
            assert_eq!(
                w.cloud_layer_sources,
                [Some(8), Some(9), Some(10), Some(11)],
                "{game:?}"
            );
            for slot in 0..4 {
                assert_eq!(
                    w.cloud_textures[slot].as_deref(),
                    Some("Sky\\SkyrimCloudsLower01.dds"),
                    "{game:?} slot {slot}"
                );
                assert_eq!(w.cloud_layer_colors[slot][TOD_DAY].r, 8 + slot as u8, "{game:?}");
            }
            // The disabled legacy references stay in the full table only.
            assert_eq!(
                w.skyrim_cloud_textures[0].as_deref(),
                Some("Sky\\OblivionCloudCloudyUpper01.dds")
            );
        }
    }

    /// Regression for #538 + #543 / audit M33-06: classification sits
    /// at DATA byte 11, not byte 13. Byte-confirmed against 4 flag
    /// values on Oblivion (Clear/Cloudy/Rain/Snow) and 3 on FNV
    /// (0x00/0x01/0x02). Pre-fix the parser read byte 13 — a padding
    /// byte that read back as 0x00 or 0xFF on nearly every weather,
    /// making the `classification` field effectively unusable for any
    /// future downstream consumer.
    #[test]
    fn parse_wthr_classification_is_byte_11() {
        // Build DATA with unique sentinels at every byte so an offset
        // slip shows up as a wrong value rather than a lucky zero.
        let mut data_bytes = vec![0u8; 15];
        for (i, slot) in data_bytes.iter_mut().enumerate() {
            *slot = 0xA0 + i as u8;
        }
        // Override the fields the parser reads + place the RAINY flag
        // at byte 11.
        data_bytes[0] = 50; // wind
        data_bytes[4] = 200; // glare
        data_bytes[5] = 30; // damage
        data_bytes[11] = WTHR_RAINY;
        // Bytes 10 and 13 hold decoy values that would have misparsed
        // pre-fix. 0xD3 at byte 13 is the slot the old code read.
        let old_byte_13_noise = data_bytes[13];
        assert_ne!(old_byte_13_noise, WTHR_RAINY);

        let subs = vec![
            sub(b"EDID", b"RainyOffsetCheck\0"),
            sub(b"DATA", data_bytes),
        ];
        let w = parse_wthr(0x600, &subs, GameKind::Fallout3NV, &None);
        assert_eq!(w.wind_speed, 50);
        assert_eq!(w.sun_glare, 200);
        assert_eq!(w.sun_damage, 30);
        assert_eq!(w.classification, WTHR_RAINY);
    }

    /// Regression for #536 / audit M33-04: FNAM must carry fog.
    /// Pre-fix the arm body was empty ("fallback when HNAM is absent"),
    /// but FNV + FO3 ship only FNAM (no HNAM), so every FNV + FO3
    /// weather defaulted to `fog_day_far = 10000.0`. This test uses
    /// the 24-byte FNV stride (16 B of 4 fog f32 + 8 trailing unknown
    /// bytes) to pin the fog fields.
    #[test]
    fn parse_wthr_fnam_fog_24byte_stride() {
        let mut fnam_data = vec![0u8; 24];
        fnam_data[0..4].copy_from_slice(&(-500.0_f32).to_le_bytes());
        fnam_data[4..8].copy_from_slice(&85_000.0_f32.to_le_bytes());
        fnam_data[8..12].copy_from_slice(&(-1000.0_f32).to_le_bytes());
        fnam_data[12..16].copy_from_slice(&40_000.0_f32.to_le_bytes());
        // Trailing 8 B are ignored by the parser — fill with sentinels.
        fnam_data[16..24].copy_from_slice(&[0xFE; 8]);
        let subs = vec![
            sub(b"EDID", b"FNVFogCheck\0"),
            sub(b"FNAM", fnam_data),
        ];
        let w = parse_wthr(0xF09, &subs, GameKind::Fallout3NV, &None);
        assert!((w.fog_day_near + 500.0).abs() < 0.01);
        assert!((w.fog_day_far - 85_000.0).abs() < 0.01);
        assert!((w.fog_night_near + 1000.0).abs() < 0.01);
        assert!((w.fog_night_far - 40_000.0).abs() < 0.01);
    }

    /// Oblivion FNAM is 16 B — same 4-f32 fog layout, just without
    /// the FNV/FO3 trailing 8 B.
    #[test]
    fn parse_wthr_fnam_fog_16byte_stride() {
        let mut fnam_data = vec![0u8; 16];
        fnam_data[0..4].copy_from_slice(&(-500.0_f32).to_le_bytes());
        fnam_data[4..8].copy_from_slice(&16_000.0_f32.to_le_bytes());
        fnam_data[8..12].copy_from_slice(&(-600.0_f32).to_le_bytes());
        fnam_data[12..16].copy_from_slice(&6_000.0_f32.to_le_bytes());
        let subs = vec![
            sub(b"EDID", b"OBLFogCheck\0"),
            sub(b"FNAM", fnam_data),
        ];
        let w = parse_wthr(0x0B1, &subs, GameKind::Fallout3NV, &None);
        assert!((w.fog_day_near + 500.0).abs() < 0.01);
        assert!((w.fog_day_far - 16_000.0).abs() < 0.01);
        assert!((w.fog_night_near + 600.0).abs() < 0.01);
        assert!((w.fog_night_far - 6_000.0).abs() < 0.01);
    }

    #[test]
    fn parse_fo4_nam0_uses_creation_group_stride() {
        // Form-version 119+ FO4 NAM0: 19 groups × 8 TOD slots × RGBA.
        // Give every group/slot a distinct marker. A stale 6-slot stride
        // reads group 0's late TOD colors as group 1, which this catches.
        let mut nam0 = vec![0u8; 19 * 8 * 4];
        for group in 0..19 {
            for slot in 0..8 {
                let offset = (group * 8 + slot) * 4;
                nam0[offset] = group as u8 + 1;
                nam0[offset + 1] = slot as u8 + 1;
                nam0[offset + 2] = 0xA5;
                nam0[offset + 3] = 0xFF;
            }
        }

        let w = parse_wthr(0xF04, &[sub(b"NAM0", nam0)], GameKind::Fallout4, &None);
        assert_eq!(w.sky_colors[SKY_FOG][TOD_SUNRISE].r, 2);
        assert_eq!(w.sky_colors[SKY_FOG][TOD_SUNRISE].g, 1);
        assert_eq!(w.sky_colors[SKY_HORIZON][TOD_NIGHT].r, 9);
        assert_eq!(w.sky_colors[SKY_HORIZON][TOD_NIGHT].g, 4);
        assert_eq!(
            w.sky_colors[SKY_FOG][TOD_HIGH_NOON],
            w.sky_colors[SKY_FOG][TOD_DAY]
        );
        assert_eq!(
            w.sky_colors[SKY_FOG][TOD_MIDNIGHT],
            w.sky_colors[SKY_FOG][TOD_NIGHT]
        );
    }

    #[test]
    fn parse_fo4_fnam_retains_all_eighteen_floats() {
        let values = [
            600.0f32, 12_000.0, 700.0, 9_000.0, 0.45, 0.25, 0.8, 0.6, 64.0, 10_000.0, 96.0,
            8_000.0, 1.2, 0.9, 128.0, 20_000.0, 256.0, 16_000.0,
        ];
        let mut fnam = Vec::with_capacity(FO4_FNAM_SIZE);
        for value in values {
            fnam.extend_from_slice(&value.to_le_bytes());
        }

        let w = parse_wthr(0xF04, &[sub(b"FNAM", fnam)], GameKind::Fallout4, &None);
        assert_eq!(w.fog_day_near, 600.0);
        assert_eq!(w.fog_day_far, 12_000.0);
        assert_eq!(w.fog_night_near, 700.0);
        assert_eq!(w.fog_night_far, 9_000.0);
        assert_eq!(w.fog_day_power, 0.45);
        assert_eq!(w.fog_night_power, 0.25);
        assert_eq!(w.fog_day_max, 0.8);
        assert_eq!(w.fog_night_max, 0.6);

        let height = w
            .fog_height
            .expect("72-byte FO4 FNAM must retain its height extension");
        assert_eq!(height.day_near_height_mid, 64.0);
        assert_eq!(height.day_near_height_range, 10_000.0);
        assert_eq!(height.night_near_height_mid, 96.0);
        assert_eq!(height.night_near_height_range, 8_000.0);
        assert_eq!(height.day_high_density_scale, 1.2);
        assert_eq!(height.night_high_density_scale, 0.9);
        assert_eq!(height.day_far_height_mid, 128.0);
        assert_eq!(height.day_far_height_range, 20_000.0);
        assert_eq!(height.night_far_height_mid, 256.0);
        assert_eq!(height.night_far_height_range, 16_000.0);
    }

    /// #5001 (SF-2026-09-29-D4-02) — Starfield's 72-byte FNAM uses the
    /// same `wbWeatherFogDistance` struct as FO4 (xEdit SF1
    /// `wbDefinitionsSF1.pas:18870`), verified against every vanilla
    /// `Starfield.esm` WTHR. This is `DefaultWeather` (0x15E)'s exact
    /// on-disk tail: powers 0.4, max 0.9, near height 10/120, density
    /// 0.05, far height 10/220 day and 10/900 night. Pre-fix these
    /// stayed at the 1.0 defaults, so `FogMedium::from_legacy_ramp`
    /// replaced the authored 0.9 opacity ceiling and
    /// `with_authored_height_range` the 120 m near-height band with
    /// defaults (and SpaceWeather's authored `max = 0` became 1.0).
    #[test]
    fn starfield_72_byte_fnam_decodes_the_shared_height_fog_tail() {
        let values = [
            10.0f32, 3_000.0, 10.0, 3_000.0, // distances
            0.4, 0.4, // day/night power
            0.9, 0.9, // day/night max
            10.0, 120.0, // day near height mid/range
            10.0, 120.0, // night near height mid/range
            0.05, 0.05, // day/night high density scale
            10.0, 220.0, // day far height mid/range
            10.0, 900.0, // night far height mid/range
        ];
        let mut fnam = Vec::with_capacity(FO4_FNAM_SIZE);
        for value in values {
            fnam.extend_from_slice(&value.to_le_bytes());
        }

        let w = parse_wthr(0x15E, &[sub(b"FNAM", fnam)], GameKind::Starfield, &None);
        assert_eq!(w.fog_day_near, 10.0);
        assert_eq!(w.fog_day_far, 3_000.0);
        assert_eq!(w.fog_day_power, 0.4);
        assert_eq!(w.fog_night_power, 0.4);
        assert_eq!(w.fog_day_max, 0.9);
        assert_eq!(w.fog_night_max, 0.9);
        let height = w
            .fog_height
            .expect("72-byte Starfield FNAM must decode its height extension");
        assert_eq!(height.day_near_height_mid, 10.0);
        assert_eq!(height.day_near_height_range, 120.0);
        assert_eq!(height.night_near_height_mid, 10.0);
        assert_eq!(height.night_near_height_range, 120.0);
        assert_eq!(height.day_high_density_scale, 0.05);
        assert_eq!(height.night_high_density_scale, 0.05);
        assert_eq!(height.day_far_height_mid, 10.0);
        assert_eq!(height.day_far_height_range, 220.0);
        assert_eq!(height.night_far_height_mid, 10.0);
        assert_eq!(height.night_far_height_range, 900.0);
    }

    /// Real 56-byte Oblivion HNAM must NOT be interpreted as fog.
    /// Pre-#537 the HNAM arm gated on `>= 16` and would overwrite
    /// FNAM's correct fog values with the first 4 f32 of HNAM's
    /// lighting parameters (`0.7, 4.0, 2.0, 1.0` — fog-far of 4.0
    /// saturated every Oblivion exterior to solid fog_color within a
    /// few units of the camera). The 56-byte arm now captures the
    /// HDR tuning into `oblivion_hdr` and leaves fog to FNAM. See
    /// audit M33-05.
    #[test]
    fn parse_wthr_oblivion_hnam_56byte_does_not_clobber_fnam() {
        let mut fnam_data = vec![0u8; 16];
        fnam_data[0..4].copy_from_slice(&(-500.0_f32).to_le_bytes());
        fnam_data[4..8].copy_from_slice(&16_000.0_f32.to_le_bytes());
        fnam_data[8..12].copy_from_slice(&(-600.0_f32).to_le_bytes());
        fnam_data[12..16].copy_from_slice(&6_000.0_f32.to_le_bytes());
        let mut hnam_data = vec![0u8; 56];
        // Lighting-model values that would be DISASTROUS if read as fog.
        hnam_data[0..4].copy_from_slice(&0.7_f32.to_le_bytes());
        hnam_data[4..8].copy_from_slice(&4.0_f32.to_le_bytes());
        hnam_data[8..12].copy_from_slice(&2.0_f32.to_le_bytes());
        hnam_data[12..16].copy_from_slice(&1.0_f32.to_le_bytes());
        let subs = vec![
            sub(b"EDID", b"OBLMixed\0"),
            sub(b"FNAM", fnam_data),
            sub(b"HNAM", hnam_data),
        ];
        let w = parse_wthr(0xEED, &subs, GameKind::Fallout3NV, &None);
        assert!(
            (w.fog_day_far - 16_000.0).abs() < 0.01,
            "fog_day_far={}",
            w.fog_day_far
        );
        assert!(
            (w.fog_night_far - 6_000.0).abs() < 0.01,
            "fog_night_far={}",
            w.fog_night_far
        );
    }

    /// Regression for #537 / audit M33-05 — a real 56-byte Oblivion
    /// HNAM must decode into `oblivion_hdr` with the 14 UESP-documented
    /// fields in the right order. Values chosen per the audit's live
    /// sample from `SEClearTrans`: first 4 f32 = `0.7, 4.0, 2.0, 1.0`
    /// = eye_adapt_speed / blur_radius / blur_passes / emissive_mult.
    /// Remaining slots filled with sentinel values so an offset slip
    /// surfaces as a wrong field rather than a lucky zero.
    #[test]
    fn parse_wthr_oblivion_hnam_56byte_decodes_to_hdr_fields() {
        // 14 distinct sentinel values so we can tell fields apart.
        let values: [f32; 14] = [
            0.7,  // eye_adapt_speed
            4.0,  // blur_radius
            2.0,  // blur_passes
            1.0,  // emissive_mult
            0.85, // target_lum
            10.0, // upper_lum_clamp
            0.25, // bright_scale
            0.95, // bright_clamp
            1.5,  // lum_ramp_no_tex
            0.05, // lum_ramp_min
            2.5,  // lum_ramp_max
            0.8,  // sunlight_dimmer
            0.9,  // grass_dimmer
            0.75, // tree_dimmer
        ];
        let mut hnam = Vec::with_capacity(56);
        for v in values {
            hnam.extend_from_slice(&v.to_le_bytes());
        }
        assert_eq!(hnam.len(), 56);

        let subs = vec![sub(b"EDID", b"SEClearTrans\0"), sub(b"HNAM", hnam)];
        let w = parse_wthr(0x0100_0001, &subs, GameKind::Fallout3NV, &None);
        let hdr = w
            .oblivion_hdr
            .expect("56-byte HNAM must populate oblivion_hdr");
        assert_eq!(hdr.eye_adapt_speed, 0.7);
        assert_eq!(hdr.blur_radius, 4.0);
        assert_eq!(hdr.blur_passes, 2.0);
        assert_eq!(hdr.emissive_mult, 1.0);
        assert_eq!(hdr.target_lum, 0.85);
        assert_eq!(hdr.upper_lum_clamp, 10.0);
        assert_eq!(hdr.bright_scale, 0.25);
        assert_eq!(hdr.bright_clamp, 0.95);
        assert_eq!(hdr.lum_ramp_no_tex, 1.5);
        assert_eq!(hdr.lum_ramp_min, 0.05);
        assert_eq!(hdr.lum_ramp_max, 2.5);
        assert_eq!(hdr.sunlight_dimmer, 0.8);
        assert_eq!(hdr.grass_dimmer, 0.9);
        assert_eq!(hdr.tree_dimmer, 0.75);

        // Fog fields must stay at defaults — HNAM must NOT leak into
        // the fog slots.
        assert_eq!(w.fog_day_near, 0.0);
        assert!(
            (w.fog_day_far - 10000.0).abs() < 0.01,
            "fog_day_far must retain its default (got {})",
            w.fog_day_far
        );
    }

    /// Sibling: FNV / FO3 / Skyrim+ weather records have no HNAM, so
    /// `oblivion_hdr` must stay `None` — consumers can pattern-match
    /// on `Some` to tell "this is an Oblivion weather" apart.
    #[test]
    fn parse_wthr_non_oblivion_leaves_oblivion_hdr_none() {
        let mut fnam_data = vec![0u8; 16];
        fnam_data[4..8].copy_from_slice(&32_000.0_f32.to_le_bytes());
        let subs = vec![sub(b"EDID", b"FNVDay\0"), sub(b"FNAM", fnam_data)];
        let w = parse_wthr(0x0200_0001, &subs, GameKind::Fallout3NV, &None);
        assert!(w.oblivion_hdr.is_none());
    }

    /// Regression for #535 / audit M33-03: DNAM must be treated as a
    /// cloud-texture-path zstring, never as `[u8; 4]` cloud speeds.
    /// Feeding a 4-byte payload that would previously have decoded to
    /// `cloud_speeds = [1, 2, 3, 4]` now parses as the tiny zstring it
    /// resembles — and `cloud_speeds` no longer exists on the struct.
    #[test]
    fn parse_wthr_dnam_is_texture_path_not_speeds() {
        let subs = vec![
            sub(b"EDID", b"DnamPathCheck\0"),
            sub(b"DNAM", b"sky\\a.dds\0"),
        ];
        let w = parse_wthr(0x5ECD, &subs, GameKind::Fallout3NV, &None);
        assert_eq!(w.cloud_textures[0].as_deref(), Some("sky\\a.dds"));
    }

    /// #6041 — Oblivion names CNAM the *lower* cloud layer and DNAM the
    /// *upper* (xEdit TES4 / UESP), the reverse of FO3/FNV's DNAM = 0;
    /// layer 0 is the lowest deck. Its DATA bytes 1–2 are the lower/upper
    /// cloud speeds, which FO3/FNV leave unused.
    #[test]
    fn parse_wthr_oblivion_cloud_layers_and_data_speeds() {
        let mut data = vec![0u8; 15];
        data[0] = 30;
        data[1] = 42;
        data[2] = 19;
        data[3] = 7;
        let subs = vec![
            sub(b"CNAM", b"sky\\lower.dds\0"),
            sub(b"DNAM", b"sky\\upper.dds\0"),
            sub(b"DATA", data.clone()),
        ];
        let w = parse_wthr(0x0B1, &subs, GameKind::Oblivion, &None);
        assert_eq!(w.cloud_textures[0].as_deref(), Some("sky\\lower.dds"));
        assert_eq!(w.cloud_textures[1].as_deref(), Some("sky\\upper.dds"));
        assert_eq!(w.cloud_layer_velocities[0], [42, 0]);
        assert_eq!(w.cloud_layer_velocities[1], [19, 0]);
        assert_eq!(
            w.cloud_layer_velocities_authored,
            [true, true, false, false]
        );
        assert_eq!(w.wind_speed, 30);
        assert_eq!(w.transition_delta, 7);

        // The same bytes on FO3/FNV are unused: no motion, DNAM stays 0.
        let w = parse_wthr(0x0B2, &subs, GameKind::Fallout3NV, &None);
        assert_eq!(w.cloud_textures[0].as_deref(), Some("sky\\upper.dds"));
        assert_eq!(w.cloud_textures[1].as_deref(), Some("sky\\lower.dds"));
        assert_eq!(w.cloud_layer_velocities_authored, [false; 4]);
    }

    /// #6258 — Oblivion's 160-byte NAM0 carries the cloud tints in groups
    /// 2 (`Clouds-Lower`) and 9 (`Clouds-Upper`); with no PNAM they become
    /// cloud layers 0 and 1, per TOD slot, alpha opaque (the fourth byte is
    /// unused). FO3/FNV read the same groups as unused: tints stay white.
    #[test]
    fn parse_wthr_oblivion_cloud_colours_come_from_nam0_groups_2_and_9() {
        let mut nam0 = vec![0u8; SKY_COLOR_GROUPS * 4 * 4];
        for slot in 0..4 {
            let lower = (SKY_GROUP_2 * 4 + slot) * 4;
            nam0[lower..lower + 4].copy_from_slice(&[10 + slot as u8, 20, 30, 7]);
            let upper = (SKY_GROUP_9 * 4 + slot) * 4;
            nam0[upper..upper + 4].copy_from_slice(&[40 + slot as u8, 50, 60, 0]);
        }
        let subs = vec![sub(b"NAM0", nam0)];
        let w = parse_wthr(0x0B3, &subs, GameKind::Oblivion, &None);
        for slot in 0..4 {
            let s = slot as u8;
            assert_eq!(w.cloud_layer_colors[0][slot], SkyColor { r: 10 + s, g: 20, b: 30, a: 255 });
            assert_eq!(w.cloud_layer_colors[1][slot], SkyColor { r: 40 + s, g: 50, b: 60, a: 255 });
        }
        let white = SkyColor { r: 255, g: 255, b: 255, a: 255 };
        assert_eq!(w.cloud_layer_colors[2], [white; 4], "Oblivion draws two decks");

        let w = parse_wthr(0x0B4, &subs, GameKind::Fallout3NV, &None);
        assert_eq!(w.cloud_layer_colors, [[white; 4]; 4]);
    }

    /// #6042 — FO3/FNV's 24-byte FNAM carries day/night fog power after
    /// the four distances; Oblivion's 16-byte FNAM has none.
    #[test]
    fn parse_wthr_fo3nv_fnam_decodes_fog_power() {
        let mut fnam = Vec::with_capacity(FO3NV_FNAM_SIZE);
        for value in [500.0f32, 15_000.0, 200.0, 8_000.0, 0.25, 0.75] {
            fnam.extend_from_slice(&value.to_le_bytes());
        }
        let w = parse_wthr(0xF3, &[sub(b"FNAM", fnam)], GameKind::Fallout3NV, &None);
        assert_eq!(w.fog_day_far, 15_000.0);
        assert_eq!(w.fog_day_power, 0.25);
        assert_eq!(w.fog_night_power, 0.75);
        assert_eq!(w.fog_day_max, 1.0);
        assert_eq!(w.fog_night_max, 1.0);
        assert!(w.fog_height.is_none());

        let w = parse_wthr(
            0xF4,
            &[sub(b"FNAM", vec![0u8; 16])],
            GameKind::Fallout3NV,
            &None,
        );
        assert_eq!(w.fog_day_power, 1.0);
        assert_eq!(w.fog_night_power, 1.0);
    }

    /// Regression for #533 / audit M33-01: the 160-byte Oblivion/FO3
    /// NAM0 stride (10 groups × 4 TOD slots × 4 B) must parse. The
    /// pre-fix gate demanded 240 B and silently dropped every Oblivion
    /// and FO3 weather — sky colours stayed at `WeatherRecord::default()`
    /// zero RGB. HIGH_NOON / MIDNIGHT are synthesised from DAY / NIGHT
    /// so the six-slot downstream layout remains valid.
    #[test]
    fn parse_wthr_nam0_160_byte_stride() {
        // 10 groups × 4 slots × 4 B = 160 B. Fill each group's 4 slots
        // with distinct colours so we can assert ordering + synthesis.
        let mut nam0_data = vec![0u8; 160];
        for group in 0..SKY_COLOR_GROUPS {
            for slot in 0..4 {
                let off = (group * 4 + slot) * 4;
                nam0_data[off] = (group * 10) as u8;
                nam0_data[off + 1] = (slot * 50) as u8;
                nam0_data[off + 2] = (group + slot * 2) as u8;
                nam0_data[off + 3] = 255;
            }
        }

        let subs = vec![
            sub(b"EDID", b"OblivionClear\0"),
            sub(b"NAM0", nam0_data),
        ];

        let w = parse_wthr(0x2468, &subs, GameKind::Fallout3NV, &None);
        // On-disk slots populate as authored. Indices match #729 / xEdit
        // fopdoc — `SKY_SUN = 5`, `SKY_HORIZON = 8`.
        let sun_sunrise = w.sky_colors[SKY_SUN][TOD_SUNRISE];
        assert_eq!((sun_sunrise.r, sun_sunrise.g), (50, 0));
        let horiz_sunset = w.sky_colors[SKY_HORIZON][TOD_SUNSET];
        assert_eq!((horiz_sunset.r, horiz_sunset.g), (80, 100));

        // Synthesised slots: HIGH_NOON = DAY, MIDNIGHT = NIGHT.
        for (group, colours) in w.sky_colors.iter().enumerate() {
            let day = colours[TOD_DAY];
            let high_noon = colours[TOD_HIGH_NOON];
            assert_eq!(
                (day.r, day.g, day.b),
                (high_noon.r, high_noon.g, high_noon.b),
                "HIGH_NOON should mirror DAY for group {}",
                group,
            );
            let night = colours[TOD_NIGHT];
            let midnight = colours[TOD_MIDNIGHT];
            assert_eq!(
                (night.r, night.g, night.b),
                (midnight.r, midnight.g, midnight.b),
                "MIDNIGHT should mirror NIGHT for group {}",
                group,
            );
        }
    }

    /// Sanity: a NAM0 shorter than 160 B is still silently dropped
    /// (malformed — no downstream should have to guess what the stride
    /// was). The gate stays `>= 160` to preserve that invariant.
    #[test]
    fn parse_wthr_nam0_below_160_drops() {
        let subs = vec![
            sub(b"EDID", b"Truncated\0"),
            sub(b"NAM0", vec![0xFF; 80]),
        ];
        let w = parse_wthr(0xBADD, &subs, GameKind::Fallout3NV, &None);
        // All slots remain at SkyColor::default() (all zero).
        for c in w.sky_colors.iter().flatten() {
            assert_eq!((c.r, c.g, c.b, c.a), (0, 0, 0, 0));
        }
    }

    /// Regression for #729 / EXT-RENDER-1: SKY_* constants must match
    /// the tes5edit fopdoc layout for FNV / FO3 verbatim. Pre-fix the
    /// indices collapsed the index-2 "Unused" slot and renumbered every
    /// group after it by one (so the renderer's "ambient" was actually
    /// the Unused slot, "sunlight" was actually Ambient, etc.). This
    /// test pins the canonical mapping so a future drift surfaces here
    /// rather than as a silent lighting regression in exteriors.
    #[test]
    fn sky_group_indices_match_xedit_fopdoc() {
        assert_eq!(SKY_UPPER, 0);
        assert_eq!(SKY_FOG, 1);
        assert_eq!(SKY_GROUP_2, 2);
        assert_eq!(SKY_AMBIENT, 3);
        assert_eq!(SKY_SUNLIGHT, 4);
        assert_eq!(SKY_SUN, 5);
        assert_eq!(SKY_STARS, 6);
        assert_eq!(SKY_LOWER, 7);
        assert_eq!(SKY_HORIZON, 8);
        assert_eq!(SKY_GROUP_9, 9);
    }

    /// Regression for #729 / EXT-RENDER-1: the parser must place each
    /// authored byte at the slot xEdit documents for it. Build a NAM0
    /// where every group ships a unique sentinel byte at its Day slot
    /// and verify each `SKY_*` constant resolves to the right sentinel —
    /// catches a future re-collapse of the Unused slot from any
    /// direction (constant drift, parser stride math, struct re-order).
    #[test]
    fn parse_wthr_nam0_groups_route_to_documented_slots() {
        let mut nam0 = vec![0u8; SKY_COLOR_GROUPS * SKY_TIME_SLOTS * 4];
        // Sentinel R = group_index * 16 so each group is uniquely
        // identifiable. G/B fixed so an off-by-one slip surfaces as a
        // wrong R-channel value rather than a lucky zero.
        for group in 0..SKY_COLOR_GROUPS {
            let off = (group * SKY_TIME_SLOTS + TOD_DAY) * 4;
            nam0[off] = (group as u8) * 16;
            nam0[off + 1] = 0xAA;
            nam0[off + 2] = 0xBB;
            nam0[off + 3] = 0xFF;
        }
        let subs = vec![sub(b"EDID", b"SlotPin\0"), sub(b"NAM0", nam0)];
        let w = parse_wthr(0x729, &subs, GameKind::Fallout3NV, &None);

        let day = TOD_DAY;
        assert_eq!(w.sky_colors[SKY_UPPER][day].r, 0); // 0  Sky-Upper
        assert_eq!(w.sky_colors[SKY_FOG][day].r, 16); // 1  Fog
        assert_eq!(w.sky_colors[SKY_GROUP_2][day].r, 32); // 2  Unused (FO3/FNV)
        assert_eq!(w.sky_colors[SKY_AMBIENT][day].r, 48); // 3  Ambient
        assert_eq!(w.sky_colors[SKY_SUNLIGHT][day].r, 64); // 4  Sunlight
        assert_eq!(w.sky_colors[SKY_SUN][day].r, 80); // 5  Sun
        assert_eq!(w.sky_colors[SKY_STARS][day].r, 96); // 6  Stars
        assert_eq!(w.sky_colors[SKY_LOWER][day].r, 112); // 7  Sky-Lower
        assert_eq!(w.sky_colors[SKY_HORIZON][day].r, 128); // 8  Horizon
        assert_eq!(w.sky_colors[SKY_GROUP_9][day].r, 144); // 9  Effect Lighting (FNV)
    }

    /// #539 / M33-07 — Skyrim WTHR has a different NAM0 stride (and
    /// different cloud / fog FourCCs), so the FO3-era schema arms must
    /// NOT fire under the Skyrim variant. Pre-fix the parser had no
    /// `GameKind` parameter and would have read the first 240 B of a
    /// hypothetical 320-B Skyrim NAM0 as if they were FNV colours
    /// (silent garbage). With the gate in place the EDID still flows
    /// through (universal across all Bethesda games) but every other
    /// sub-record is dropped until the proper Skyrim parser lands.
    #[test]
    fn parse_wthr_skyrim_skips_fnv_schema_subrecords() {
        // Synthetic 240-B NAM0 (FNV stride). On Skyrim this should be
        // ignored — the real Skyrim NAM0 stride differs and feeding
        // these bytes through the FNV path would produce garbage.
        let mut nam0_data = vec![0u8; 240];
        let off = TOD_DAY * 4;
        nam0_data[off] = 200;
        nam0_data[off + 1] = 100;
        nam0_data[off + 2] = 50;
        nam0_data[off + 3] = 255;

        // FNAM fog fixture — should also be skipped on Skyrim.
        let mut fnam_data = vec![0u8; 16];
        fnam_data[4..8].copy_from_slice(&5_555.0_f32.to_le_bytes());

        // DATA (15 B) — also skipped on Skyrim.
        let mut data_data = vec![0u8; 15];
        data_data[11] = WTHR_RAINY;

        let subs = vec![
            sub(b"EDID", b"SkyrimWeather\0"),
            sub(b"NAM0", nam0_data),
            sub(b"FNAM", fnam_data),
            sub(b"DATA", data_data),
        ];
        let w = parse_wthr(0xDEAD, &subs, GameKind::Skyrim, &None);

        // EDID universal — kept.
        assert_eq!(w.editor_id, "SkyrimWeather");
        // Sky colours stayed at default (no FNV-schema parse).
        let sky_upper_day = w.sky_colors[0][TOD_DAY];
        assert_eq!(sky_upper_day.r, 0);
        assert_eq!(sky_upper_day.g, 0);
        assert_eq!(sky_upper_day.b, 0);
        // Fog stayed at default (FNAM was dropped — default is the
        // 10 000-unit far plane from `WeatherRecord::default()`, NOT
        // the 5 555 we put in the synthetic FNAM payload).
        assert_eq!(w.fog_day_far, 10_000.0);
        // Classification stayed at default (DATA was dropped).
        assert_eq!(w.classification, 0);
    }

    /// Sibling pin: the same fixture under `GameKind::Fallout3NV` MUST
    /// parse cleanly, so the gate doesn't accidentally drop FNV /
    /// FO3 / Oblivion data. Pairs with the Skyrim-skip pin above.
    #[test]
    fn parse_wthr_fnv_schema_still_parses_under_fnv_kind() {
        let mut nam0_data = vec![0u8; 240];
        let off = TOD_DAY * 4;
        nam0_data[off] = 200;
        nam0_data[off + 1] = 100;
        nam0_data[off + 2] = 50;
        nam0_data[off + 3] = 255;

        let mut fnam_data = vec![0u8; 16];
        fnam_data[4..8].copy_from_slice(&5_555.0_f32.to_le_bytes());

        let subs = vec![
            sub(b"EDID", b"FnvWeather\0"),
            sub(b"NAM0", nam0_data),
            sub(b"FNAM", fnam_data),
        ];
        let w = parse_wthr(0xBEEF, &subs, GameKind::Fallout3NV, &None);

        assert_eq!(w.editor_id, "FnvWeather");
        let sky_upper_day = w.sky_colors[0][TOD_DAY];
        assert_eq!(sky_upper_day.r, 200);
        assert_eq!(sky_upper_day.g, 100);
        assert_eq!(sky_upper_day.b, 50);
        assert!((w.fog_day_far - 5_555.0).abs() < 0.001);
    }

    #[test]
    fn sky_color_to_rgb_f32() {
        let c = SkyColor {
            r: 255,
            g: 0,
            b: 128,
            a: 255,
        };
        let rgb = c.to_rgb_f32();
        assert!((rgb[0] - 1.0).abs() < 0.001);
        assert!(rgb[1].abs() < 0.001);
        assert!((rgb[2] - 128.0 / 255.0).abs() < 0.001);
    }

    // ── #539 / M33-04..07 — Skyrim WTHR parser ────────────────────────
    //
    // Pre-fix Skyrim WTHRs were indexed by FormID but every sky / fog /
    // cloud sub-record was silently skipped: the runtime warn cited
    // M32.5 as the gating milestone. Every Skyrim cell fell through to
    // `insert_procedural_fallback_resources` (Mojave-warm defaults),
    // producing the wrong sun colour / wrong ambient / wrong horizon
    // band on every Skyrim render. Markarth was the cell that surfaced
    // it. These tests pin the parser against the on-disk layout
    // sampled from `Skyrim.esm` via `dump_wthr_subs`.

    /// Build a 272-byte Skyrim NAM0 body — 17 groups × 4 TOD slots ×
    /// 4 bytes RGBA. Each group/slot gets a recognisable value so
    /// per-group / per-slot wiring can be asserted in isolation.
    fn build_skyrim_nam0(groups: &[[[u8; 4]; 4]; SKYRIM_NAM0_GROUPS]) -> Vec<u8> {
        let mut out = Vec::with_capacity(SKYRIM_NAM0_GROUPS * SKYRIM_NAM0_TOD_SLOTS * 4);
        for group in groups {
            for slot in group {
                out.extend_from_slice(slot);
            }
        }
        out
    }

    #[test]
    fn parse_skyrim_routes_through_dedicated_branch() {
        // The dispatch in `parse_wthr` must re-route Skyrim records to
        // `parse_wthr_creation` — not run them through the FO3-era
        // branch (which would over-read NAM0 by 32 B and corrupt FNAM).
        // Sanity check: an empty Skyrim record must produce default
        // sky_colors but a non-default `editor_id` if EDID is present.
        let subs = vec![sub(b"EDID", b"SkyrimClear\0")];
        let w = parse_wthr(0xDEAD, &subs, GameKind::Skyrim, &None);
        assert_eq!(w.editor_id, "SkyrimClear");
        assert!(w.skyrim_ambient_cube.is_none());
        // Default fog distances ride through.
        assert_eq!(w.fog_day_far, 10_000.0);
    }

    #[test]
    fn parse_skyrim_nam0_lifts_first_nine_groups() {
        // Stripe each of the 17 groups with a recognisable colour so
        // we can assert which group landed in which slot of the
        // shared `[10][6]` table.
        let mut groups: [[[u8; 4]; 4]; SKYRIM_NAM0_GROUPS] = [[[0u8; 4]; 4]; SKYRIM_NAM0_GROUPS];
        for (g_idx, group) in groups.iter_mut().enumerate() {
            for (s_idx, slot) in group.iter_mut().enumerate() {
                *slot = [g_idx as u8 + 1, s_idx as u8 + 1, 0xAA, 0];
            }
        }
        let nam0 = build_skyrim_nam0(&groups);

        let subs = vec![sub(b"EDID", b"SkyrimCloudy\0"), sub(b"NAM0", nam0)];
        let w = parse_wthr(0x1234, &subs, GameKind::Skyrim, &None);

        // Group 0 (SKY_UPPER), all 4 TOD slots.
        for (slot, colour) in w.sky_colors[SKY_UPPER].iter().enumerate().take(4) {
            assert_eq!(colour.r, 1);
            assert_eq!(colour.g, slot as u8 + 1);
        }
        // Group 5 (SKY_SUN), TOD_SUNRISE.
        assert_eq!(w.sky_colors[SKY_SUN][TOD_SUNRISE].r, 6);
        assert_eq!(w.sky_colors[SKY_SUN][TOD_SUNRISE].g, 1);
        // Group 9 (last that fits in the shared 10-group array — Skyrim
        // "Effect Lighting" / SKY_GROUP_9).
        assert_eq!(w.sky_colors[9][TOD_DAY].r, 10);
        // HIGH_NOON synthesised from DAY (slot 1 colour with `g = 2`).
        assert_eq!(w.sky_colors[SKY_UPPER][TOD_HIGH_NOON].r, 1);
        assert_eq!(w.sky_colors[SKY_UPPER][TOD_HIGH_NOON].g, 2);
        // MIDNIGHT synthesised from NIGHT (slot 3 colour with `g = 4`).
        assert_eq!(w.sky_colors[SKY_UPPER][TOD_MIDNIGHT].r, 1);
        assert_eq!(w.sky_colors[SKY_UPPER][TOD_MIDNIGHT].g, 4);
    }

    /// #6586 — `NAM2` / `NAM3` carry one RGBA per TOD slot: a full table lands in the sun and moon glare, a
    /// body short of [`SKYRIM_GLARE_TABLE_LEN`] is not decoded.
    #[test]
    fn parse_skyrim_glare_tables_need_one_colour_per_tod_slot() {
        let table: Vec<u8> = (0..SKYRIM_NAM0_TOD_SLOTS as u8).flat_map(|slot| [slot + 1, 0x10, 0x20, 0]).collect();
        let w = parse_wthr(0x61A2, &[sub(b"NAM2", table.clone()), sub(b"NAM3", table.clone())], GameKind::Skyrim, &None);
        assert_eq!(w.skyrim_sun_glare[3], SkyColor { r: 4, g: 0x10, b: 0x20, a: 0 });
        assert_eq!(w.skyrim_moon_glare, w.skyrim_sun_glare);
        let short = parse_wthr(0x61A3, &[sub(b"NAM2", &table[..SKYRIM_GLARE_TABLE_LEN - 4])], GameKind::Skyrim, &None);
        assert_eq!(short.skyrim_sun_glare, [SkyColor::default(); 4]);
    }

    /// #6038 — older Skyrim form versions author a prefix of the NAM0 group
    /// table: 14 groups (224 B) on Skyrim.esm's 11 version-35 FX weathers,
    /// 13 (208 B) on the version-31 `TESTCloudyRain`. Requiring the full 272
    /// bytes decoded all of them to an all-zero sky table.
    #[test]
    fn parse_skyrim_older_nam0_decodes_the_authored_groups() {
        let mut groups: [[[u8; 4]; 4]; SKYRIM_NAM0_GROUPS] = [[[0u8; 4]; 4]; SKYRIM_NAM0_GROUPS];
        for (g_idx, group) in groups.iter_mut().enumerate() {
            for (s_idx, slot) in group.iter_mut().enumerate() {
                *slot = [g_idx as u8 + 1, s_idx as u8 + 1, 0xAA, 0];
            }
        }
        let full = build_skyrim_nam0(&groups);
        for authored in [14, 13] {
            let nam0 = full[..authored * SKYRIM_NAM0_TOD_SLOTS * 4].to_vec();
            let w = parse_wthr(0x5EED, &[sub(b"NAM0", nam0)], GameKind::Skyrim, &None);
            assert_eq!(w.sky_colors[SKY_UPPER][TOD_DAY].r, 1, "{authored} groups");
            assert_eq!(w.sky_colors[SKY_SUN][TOD_NIGHT].g, 4, "{authored} groups");
            assert_eq!(w.sky_colors[9][TOD_SUNRISE].r, 10, "{authored} groups");
            assert_eq!(w.sky_colors[SKY_UPPER][TOD_HIGH_NOON].g, 2);
            // Side-table groups 10.. up to the authored count; the rest stay
            // default rather than reading past the sub-record.
            for (extra, colours) in w.skyrim_extra_colors.iter().enumerate() {
                let expected = if 10 + extra < authored {
                    11 + extra as u8
                } else {
                    0
                };
                assert_eq!(
                    colours[TOD_DAY].r, expected,
                    "{authored} groups, extra group {extra}"
                );
            }
        }
    }

    /// #6038 — the version-31 `TESTCloudyRain` authors 24-byte DALCs: the six
    /// ambient axes with no specular colour or fresnel power.
    #[test]
    fn parse_skyrim_24_byte_dalc_keeps_the_six_axes() {
        let mut dalc = vec![0u8; 24];
        for axis in 0..6 {
            dalc[axis * 4] = 0x10 + axis as u8;
        }
        let subs: Vec<_> = (0..4).map(|_| sub(b"DALC", dalc.clone())).collect();
        let w = parse_wthr(0x7E57, &subs, GameKind::Skyrim, &None);
        let cubes = w.skyrim_ambient_cube.expect("24-byte DALC must decode");
        assert_eq!(cubes[0].pos_x.r, 0x10);
        assert_eq!(cubes[3].neg_z.r, 0x15);
        assert_eq!(cubes[0].specular, SkyColor::default());
        assert_eq!(cubes[0].fresnel_power, 1.0);
    }

    #[test]
    fn parse_skyrim_fnam_lifts_distances_power_and_max_opacity() {
        // 8 × f32 = 32 B: four distances followed by day/night power
        // and day/night maximum opacity.
        let mut fnam = Vec::new();
        for v in [
            1_200.0f32, 80_000.0, 1_200.0, 40_000.0, 0.4, 0.4, 0.85, 0.85,
        ] {
            fnam.extend_from_slice(&v.to_le_bytes());
        }
        let subs = vec![sub(b"EDID", b"SkyrimStorm\0"), sub(b"FNAM", fnam)];
        let w = parse_wthr(0xCAFE, &subs, GameKind::Skyrim, &None);
        assert!((w.fog_day_near - 1_200.0).abs() < 0.001);
        assert!((w.fog_day_far - 80_000.0).abs() < 0.001);
        assert!((w.fog_night_near - 1_200.0).abs() < 0.001);
        assert!((w.fog_night_far - 40_000.0).abs() < 0.001);
        assert!((w.fog_day_power - 0.4).abs() < 0.001);
        assert!((w.fog_night_power - 0.4).abs() < 0.001);
        assert!((w.fog_day_max - 0.85).abs() < 0.001);
        assert!((w.fog_night_max - 0.85).abs() < 0.001);
    }

    #[test]
    fn parse_skyrim_data_lifts_wind_and_classification() {
        // 19 bytes. Byte 0 = wind. Byte 11 = classification flags.
        let mut data = vec![0u8; 19];
        data[0] = 0x19; // wind = 25
        data[11] = WTHR_CLOUDY; // classification = cloudy
        let subs = vec![sub(b"EDID", b"SkyrimRainy\0"), sub(b"DATA", data)];
        let w = parse_wthr(0xFACE, &subs, GameKind::Skyrim, &None);
        assert_eq!(w.wind_speed, 25);
        assert_eq!(w.classification, WTHR_CLOUDY);
    }

    /// A Thunder-typed SNAM marks the weather as having lightning, on both the
    /// legacy and the Creation-era decoders; precipitation and wind sounds
    /// do not. Short entries are ignored.
    #[test]
    fn parse_wthr_snam_thunder_sound_sets_the_lightning_signal() {
        let snam = |kind: u32| {
            let mut entry = 0x0001_2345u32.to_le_bytes().to_vec();
            entry.extend_from_slice(&kind.to_le_bytes());
            sub(b"SNAM", entry)
        };
        for game in [
            GameKind::Oblivion,
            GameKind::Fallout3NV,
            GameKind::Skyrim,
            GameKind::Fallout4,
        ] {
            let quiet = parse_wthr(
                1,
                &[snam(0), snam(1), snam(2), sub(b"SNAM", [3u8, 0, 0])],
                game,
                &None,
            );
            assert!(
                !quiet.thunder_sound_authored,
                "{game:?}: no Thunder-typed entry"
            );
            let stormy = parse_wthr(1, &[snam(2), snam(WTHR_SOUND_TYPE_THUNDER)], game, &None);
            assert!(
                stormy.thunder_sound_authored,
                "{game:?}: Thunder-typed entry"
            );
        }
    }

    #[test]
    fn parse_weather_dynamics_keeps_timing_cloud_motion_and_lightning() {
        let mut data = vec![0u8; 15];
        data[0] = 7;
        data[3] = 9;
        data[4] = 20;
        data[5] = 21;
        data[6] = 22;
        data[7] = 23;
        data[8] = 24;
        data[9] = 25;
        data[10] = 26;
        data[11] = WTHR_RAINY;
        data[12..15].copy_from_slice(&[10, 20, 30]);

        let mut onam = vec![11, 22, 33, 44];
        let mut pnam = vec![0u8; 64];
        pnam[2 * 16 + 2 * 4..2 * 16 + 3 * 4].copy_from_slice(&[1, 2, 3, 200]);
        let w = parse_wthr(
            0xD1A,
            &[
                sub(b"DATA", data),
                sub(b"ONAM", std::mem::take(&mut onam)),
                sub(b"PNAM", pnam),
            ],
            GameKind::Fallout3NV,
            &None,
        );
        assert_eq!(w.wind_speed, 7);
        assert_eq!(w.transition_delta, 9);
        assert_eq!(w.sun_glare, 20);
        assert_eq!(w.sun_damage, 21);
        assert_eq!(w.precipitation_fade, [22, 23]);
        assert_eq!(w.thunder_fade, [24, 25]);
        assert_eq!(w.thunder_frequency, 26);
        assert_eq!(w.classification, WTHR_RAINY);
        assert_eq!(w.lightning_color, [10, 20, 30]);
        assert_eq!(w.cloud_layer_velocities[2], [33, 0]);
        // #3985 — ONAM marks every layer it touches as authored, even the
        // ones whose byte happens to be a legal `0` (layer 0 here: `onam[0]
        // = 11`, non-zero, but the presence flag must not depend on the
        // value at all — see the dedicated zero-value test below).
        assert_eq!(w.cloud_layer_velocities_authored, [true; 4]);
        assert_eq!(w.cloud_layer_colors[2][2].r, 1);
        assert_eq!(w.cloud_layer_colors[2][2].a, 200);
    }

    /// #6037 — FalloutNV.esm `NVWastelandClearEast` PNAM, verbatim: 96 B =
    /// 4 layers × 6 TOD slots. Read at the old 16-byte layer stride, layer 1
    /// was words 4..8 — a magenta sunrise and a black day — and layer 3 was
    /// words 12..16. At the authored 24-byte stride layer 3 is a coherent
    /// sunrise/day/sunset/night ramp.
    #[test]
    fn fnv_96_byte_pnam_uses_a_six_slot_layer_stride() {
        // One row per layer: sunrise, day, sunset, night, high noon, midnight.
        #[rustfmt::skip]
        let words: [[u8; 3]; 24] = [
            [252, 234, 214], [87, 196, 90], [6, 255, 150], [30, 30, 30], [255, 0, 128], [0, 0, 0],
            [255, 255, 255], [255, 255, 255], [245, 194, 156], [0, 0, 0], [0, 0, 0], [0, 0, 0],
            [255, 255, 255], [255, 255, 255], [213, 210, 202], [0, 0, 0], [0, 0, 0], [0, 0, 0],
            [230, 190, 182], [241, 238, 228], [253, 203, 189], [24, 28, 35], [241, 238, 228], [37, 44, 56],
        ];
        let pnam: Vec<u8> = words.iter().flat_map(|&[r, g, b]| [r, g, b, 0]).collect();
        assert_eq!(pnam.len(), 96);
        let w = parse_wthr(0x0F12, &[sub(b"PNAM", pnam)], GameKind::Fallout3NV, &None);
        let rgb = |c: SkyColor| [c.r, c.g, c.b];
        for layer in 0..4 {
            for slot in 0..4 {
                assert_eq!(
                    rgb(w.cloud_layer_colors[layer][slot]),
                    words[layer * 6 + slot],
                    "layer {layer} slot {slot}"
                );
            }
        }
        assert_eq!(rgb(w.cloud_layer_colors[1][TOD_DAY]), [255, 255, 255]);
        assert_eq!(rgb(w.cloud_layer_colors[3][TOD_NIGHT]), [24, 28, 35]);
    }

    /// #6037 — FO4/FO76/Starfield author 8 TOD slots per layer at form
    /// version 111+ (1,024 B = 32 layers × 8); the older 512-byte FO4 records
    /// and every Skyrim record keep 4. Each colour encodes `(layer, slot)`.
    #[test]
    fn creation_pnam_layer_stride_follows_the_slot_count() {
        let pnam = |slots: usize| -> Vec<u8> {
            (0..32 * slots)
                .flat_map(|i| [(i / slots) as u8, (i % slots) as u8, 0, 0])
                .collect()
        };
        for (game, slots) in [
            (GameKind::Fallout4, 8),
            (GameKind::Fallout76, 8),
            (GameKind::Starfield, 8),
            (GameKind::Fallout4, 4),
            (GameKind::Skyrim, 4),
        ] {
            // Textured layers 0..3, so the drawn slots are those layers.
            let mut subs = vec![sub(b"PNAM", pnam(slots))];
            for layer in 0..4u8 {
                subs.push(sub(&[b'0' + layer, b'0', b'T', b'X'], b"sky\\c.dds\0"));
            }
            let w = parse_wthr(0xC10, &subs, game, &None);
            for (layer, colours) in w.cloud_layer_colors.iter().enumerate() {
                for (slot, c) in colours.iter().enumerate() {
                    assert_eq!(
                        (c.r as usize, c.g as usize),
                        (layer, slot),
                        "{game:?} {slots}-slot PNAM layer {layer} slot {slot}"
                    );
                }
            }
        }
    }

    #[test]
    fn parse_skyrim_creation_cloud_tables_and_data_tail() {
        // One RNAM/QNAM byte and one JNAM entry per authored layer. The
        // textured layers below are 0, 10, 16, 17 and 31; with no NAM1 the
        // drawn slots are the first four of them.
        let mut rnam = vec![0u8; 32];
        let mut qnam = vec![0u8; 32];
        for (layer, (r, q)) in [(0, (5, 15)), (10, (6, 16)), (16, (7, 17)), (17, (8, 18))] {
            rnam[layer] = r;
            qnam[layer] = q;
        }
        let mut jnam = vec![0u8; 512];
        jnam[16 * 16..16 * 16 + 4].copy_from_slice(&0.25f32.to_le_bytes());
        let mut data = vec![0u8; SKYRIM_DATA_SIZE];
        data[11] = WTHR_SNOW | WTHR_AURORA_FOLLOWS_SUN;
        data[12..15].copy_from_slice(&[90, 100, 110]);
        data[15..19].copy_from_slice(&[3, 4, 180, 20]);
        let w = parse_wthr(
            0xD1B,
            &[
                sub(b"RNAM", rnam),
                sub(b"QNAM", qnam),
                sub(b"JNAM", jnam),
                sub(b"DATA", data),
                sub(b"00TX", b"sky\\cloud0.dds\0"),
                sub(b":0TX", b"sky\\cloud10.dds\0"),
                sub(b"@0TX", b"sky\\cloud16.dds\0"),
                sub(b"A0TX", b"sky\\cloud17.dds\0"),
                sub(b"O0TX", b"sky\\cloud31.dds\0"),
                // Past the 32-layer table: not a cloud FourCC (#6040).
                sub(b"P0TX", b"sky\\bogus.dds\0"),
                sub(b"MNAM", 0x1234_5678u32.to_le_bytes()),
                sub(b"NNAM", 0x8765_4321u32.to_le_bytes()),
            ],
            GameKind::Skyrim,
            &None,
        );
        assert_eq!(w.cloud_layer_sources, [Some(0), Some(10), Some(16), Some(17)]);
        assert_eq!(w.cloud_layer_velocities[0], [15, 5]);
        assert_eq!(w.cloud_layer_velocities[3], [18, 8]);
        assert_eq!(w.cloud_layer_velocities_authored, [true; 4]);
        assert!((w.cloud_layer_alphas[2][0] - 0.25).abs() < 1e-6);
        assert_eq!(w.classification, WTHR_SNOW | WTHR_AURORA_FOLLOWS_SUN);
        assert_eq!(w.lightning_color, [90, 100, 110]);
        assert_eq!(w.visual_effect_window, [3, 4]);
        assert_eq!(w.wind_direction, 180);
        assert_eq!(w.wind_direction_range, 20);
        assert!(w.wind_direction_authored);
        // #6040 — `':'` is layer 10, `'@'` 16, `'A'` 17, `'O'` 31.
        assert_eq!(
            w.skyrim_cloud_textures[10].as_deref(),
            Some("sky\\cloud10.dds")
        );
        assert_eq!(
            w.skyrim_cloud_textures[16].as_deref(),
            Some("sky\\cloud16.dds")
        );
        assert_eq!(
            w.skyrim_cloud_textures[17].as_deref(),
            Some("sky\\cloud17.dds")
        );
        assert_eq!(
            w.skyrim_cloud_textures[31].as_deref(),
            Some("sky\\cloud31.dds")
        );
        assert_eq!(skyrim_cloud_layer_index(b"P0TX"), None);
        assert_eq!(w.cloud_textures[0].as_deref(), Some("sky\\cloud0.dds"));
        assert_eq!(w.skyrim_precipitation_effect, Some(0x1234_5678));
        assert_eq!(w.skyrim_visual_effect, Some(0x8765_4321));
    }

    /// #4131 — MNAM/NNAM were only ever exercised under `&None` (identity)
    /// remap, so a future regression that un-wraps either `remap_fid` call
    /// would compile clean and pass every existing test. Pin both fields
    /// through a non-identity plugin-slot remap the way
    /// `parse_clmt_wlst_remaps_to_global_form_id_space` pins WLST.
    #[test]
    fn parse_wthr_skyrim_mnam_nnam_remap_to_global_form_id_space() {
        let remap = FormIdRemap::regular(2, vec![0]);

        // mod_index 1 == this plugin's own slot (self-reference).
        let precip_self_ref: u32 = 0x0100_0ABC;
        // mod_index 0 == the master's slot; already at its global home.
        let visual_master_ref: u32 = 0x0000_0DEF;

        let w = parse_wthr(
            0xD1D,
            &[
                sub(b"MNAM", precip_self_ref.to_le_bytes()),
                sub(b"NNAM", visual_master_ref.to_le_bytes()),
            ],
            GameKind::Skyrim,
            &Some(remap),
        );

        assert_eq!(
            w.skyrim_precipitation_effect,
            Some(0x0200_0ABC),
            "a self-referencing MNAM must land on the plugin's own global \
             slot, not keep its plugin-local mod index"
        );
        assert_eq!(
            w.skyrim_visual_effect,
            Some(visual_master_ref),
            "a master-slot NNAM reference (mod_index 0) already sits at slot 0"
        );
    }

    /// Regression for #3985 — an authored `0` byte is a legal value and
    /// must still mark the layer as authored (not fall through to the
    /// default-and-therefore-"absent" reading). Distinct from the fields'
    /// own numeric default: a record with NO ONAM/RNAM/QNAM sub-record at
    /// all leaves `cloud_layer_velocities_authored` at its own `[false; 4]`
    /// default, asserted here too.
    #[test]
    fn cloud_layer_velocities_authored_tracks_presence_not_value() {
        // Layer 0 authored as a literal zero via ONAM.
        let onam = vec![0u8, 0, 0, 0];
        let w = parse_wthr(0xD1C, &[sub(b"ONAM", onam)], GameKind::Fallout3NV, &None);
        assert_eq!(
            w.cloud_layer_velocities,
            [[0, 0]; 4],
            "every layer's authored value is the byte 0"
        );
        assert_eq!(
            w.cloud_layer_velocities_authored, [true; 4],
            "ONAM present (even authoring all-zero) must mark every layer authored"
        );

        // No ONAM/RNAM/QNAM at all — the field must stay at its own
        // false default, not be inferred from cloud_layer_velocities.
        let w_absent = parse_wthr(0xD1D, &[], GameKind::Fallout3NV, &None);
        assert_eq!(w_absent.cloud_layer_velocities, [[0, 0]; 4]);
        assert_eq!(
            w_absent.cloud_layer_velocities_authored, [false; 4],
            "no cloud-motion sub-record at all must leave every layer unauthored"
        );
    }

    #[test]
    fn parse_skyrim_dalc_captures_four_ambient_cubes() {
        // 4× DALC entries, each 32 B = 6 RGB+pad axes + RGB+pad spec
        // + f32 fresnel.
        fn make_dalc(slot_marker: u8) -> Vec<u8> {
            let mut buf = vec![0u8; 32];
            // 6 ambient axes — stripe each with slot_marker + axis_id.
            for axis in 0..6 {
                let off = axis * 4;
                buf[off] = slot_marker + axis as u8 * 0x10;
                buf[off + 1] = 0x80;
                buf[off + 2] = 0xC0;
                buf[off + 3] = 0;
            }
            // Specular colour at bytes 24..28.
            buf[24] = 0x88;
            buf[25] = 0x99;
            buf[26] = 0xAA;
            // Fresnel power = 1.0 at bytes 28..32.
            buf[28..32].copy_from_slice(&1.0f32.to_le_bytes());
            buf
        }

        let subs = vec![
            sub(b"EDID", b"SkyrimSnow\0"),
            sub(b"DALC", make_dalc(0x10)), // sunrise
            sub(b"DALC", make_dalc(0x20)), // day
            sub(b"DALC", make_dalc(0x30)), // sunset
            sub(b"DALC", make_dalc(0x40)), // night
        ];
        let w = parse_wthr(0xBABE, &subs, GameKind::Skyrim, &None);
        let cubes = w
            .skyrim_ambient_cube
            .expect("Skyrim DALC must populate the ambient cube");
        // Slot 0 (sunrise) +X = 0x10.
        assert_eq!(cubes[0].pos_x.r, 0x10);
        // Slot 0 (sunrise) -Z (axis 5) = 0x10 + 0x50 = 0x60.
        assert_eq!(cubes[0].neg_z.r, 0x60);
        // Slot 1 (day) +X = 0x20.
        assert_eq!(cubes[1].pos_x.r, 0x20);
        // Slot 3 (night) +X = 0x40.
        assert_eq!(cubes[3].pos_x.r, 0x40);
        // Specular + fresnel ride through.
        assert_eq!(cubes[0].specular.r, 0x88);
        assert!((cubes[0].fresnel_power - 1.0).abs() < 1e-6);
    }

    #[test]
    fn parse_skyrim_dalc_under_four_pads_with_last_authored() {
        // Defensive: a truncated mod record might ship only 2 DALC
        // entries. Missing tail slots get the last authored cube so
        // downstream consumers don't read default-zero ambient for
        // sunset / night when the record only authored sunrise / day.
        fn make_dalc(marker: u8) -> Vec<u8> {
            let mut buf = vec![0u8; 32];
            buf[0] = marker;
            buf[28..32].copy_from_slice(&1.0f32.to_le_bytes());
            buf
        }
        let subs = vec![
            sub(b"EDID", b"TruncatedDalcMod\0"),
            sub(b"DALC", make_dalc(0xAA)),
            sub(b"DALC", make_dalc(0xBB)),
        ];
        let w = parse_wthr(0x9999, &subs, GameKind::Skyrim, &None);
        let cubes = w.skyrim_ambient_cube.expect("partial DALC still populates");
        assert_eq!(cubes[0].pos_x.r, 0xAA);
        assert_eq!(cubes[1].pos_x.r, 0xBB);
        // Sunset / night fall back to last authored (day = 0xBB).
        assert_eq!(cubes[2].pos_x.r, 0xBB);
        assert_eq!(cubes[3].pos_x.r, 0xBB);
    }

    #[test]
    fn parse_skyrim_extra_dalc_clamps_at_four_does_not_overflow() {
        // 5+ DALC entries (some mods do this) clamp at 4 — never
        // overflow the fixed-size buffer.
        fn make_dalc(marker: u8) -> Vec<u8> {
            let mut buf = vec![0u8; 32];
            buf[0] = marker;
            buf[28..32].copy_from_slice(&1.0f32.to_le_bytes());
            buf
        }
        let mut subs = vec![sub(b"EDID", b"OverflowDalc\0")];
        for marker in 0..8u8 {
            subs.push(sub(b"DALC", make_dalc(0x10 + marker)));
        }
        let w = parse_wthr(0x5555, &subs, GameKind::Skyrim, &None);
        let cubes = w.skyrim_ambient_cube.expect("DALC must populate");
        // Only first 4 take.
        assert_eq!(cubes[0].pos_x.r, 0x10);
        assert_eq!(cubes[3].pos_x.r, 0x13);
    }

    #[test]
    fn parse_skyrim_full_record_round_trip() {
        // End-to-end: NAM0 + FNAM + DATA + DALC all populate together.
        let mut groups: [[[u8; 4]; 4]; SKYRIM_NAM0_GROUPS] = [[[0u8; 4]; 4]; SKYRIM_NAM0_GROUPS];
        // Stripe so we can verify cross-group alignment.
        groups[SKY_UPPER][TOD_DAY] = [40, 110, 155, 0];
        groups[SKY_AMBIENT][TOD_DAY] = [160, 180, 195, 0];
        groups[SKY_SUN][TOD_DAY] = [200, 180, 140, 0];

        let mut fnam = Vec::new();
        for v in [1200.0f32, 80000.0, 1200.0, 40000.0, 0.4, 0.4, 0.85, 0.85] {
            fnam.extend_from_slice(&v.to_le_bytes());
        }
        let mut data = vec![0u8; 19];
        data[0] = 0x10;
        data[11] = WTHR_PLEASANT;
        let mut dalc = vec![0u8; 32];
        dalc[16] = 0xC0; // +Z (up) ambient .R = 0xC0
        dalc[28..32].copy_from_slice(&1.0f32.to_le_bytes());

        let subs = vec![
            sub(b"EDID", b"SkyrimFullRoundTrip\0"),
            sub(b"NAM0", build_skyrim_nam0(&groups)),
            sub(b"FNAM", fnam),
            sub(b"DATA", data),
            sub(b"DALC", dalc.clone()),
            sub(b"DALC", dalc.clone()),
            sub(b"DALC", dalc.clone()),
            sub(b"DALC", dalc),
        ];
        let w = parse_wthr(0xC0DE, &subs, GameKind::Skyrim, &None);
        assert_eq!(w.editor_id, "SkyrimFullRoundTrip");
        assert_eq!(w.sky_colors[SKY_UPPER][TOD_DAY].r, 40);
        assert_eq!(w.sky_colors[SKY_AMBIENT][TOD_DAY].g, 180);
        assert_eq!(w.sky_colors[SKY_SUN][TOD_DAY].b, 140);
        // HIGH_NOON synthesised from DAY round-trips.
        assert_eq!(
            w.sky_colors[SKY_SUN][TOD_HIGH_NOON],
            w.sky_colors[SKY_SUN][TOD_DAY]
        );
        assert!((w.fog_day_far - 80_000.0).abs() < 0.001);
        assert_eq!(w.wind_speed, 0x10);
        assert_eq!(w.classification, WTHR_PLEASANT);
        let cubes = w.skyrim_ambient_cube.unwrap();
        assert_eq!(cubes[0].pos_z.r, 0xC0);
    }
}
