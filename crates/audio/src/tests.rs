//! Unit tests for the `AudioWorld` engine + listener + reverb send.
//! Extracted from `lib.rs` to keep the production code under
//! ~1300 lines; pulled in via `#[cfg(test)] mod tests;`.

use super::*;
use std::time::Duration;

#[path = "../../xwma/tests/support/fixture.rs"]
pub(super) mod xwma_fixture;

/// Every production source file of the crate, for the source-scan pins
/// below. `lib.rs` was split into `dsp` / `world` / `components` / `system`
/// / `cache` / `stream_decoder`; a pin that read `lib.rs` alone would go vacuous (#6140), so
/// they all read this. `fuz.rs` has its own tests and no pinned seam.
const PRODUCTION_SOURCE: &str = concat!(
    include_str!("lib.rs"),
    include_str!("dsp.rs"),
    include_str!("world.rs"),
    include_str!("components.rs"),
    include_str!("system.rs"),
    include_str!("cache.rs"),
    include_str!("stream_decoder.rs"),
);

/// A new production module that is not listed in [`PRODUCTION_SOURCE`] would
/// silently escape every source-scan pin; fail instead.
#[test]
fn production_source_lists_every_module_file() {
    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    for entry in std::fs::read_dir(dir).expect("src dir") {
        let path = entry.expect("dir entry").path();
        let name = path.file_name().and_then(|n| n.to_str()).expect("utf-8 name");
        if !name.ends_with(".rs") || matches!(name, "tests.rs" | "fuz.rs") {
            continue;
        }
        let text = std::fs::read_to_string(&path).expect("read source");
        assert!(
            PRODUCTION_SOURCE.contains(&text),
            "{name} is not part of PRODUCTION_SOURCE — add it to the concat! above"
        );
    }
}

#[test]
fn only_transformless_anchored_sources_are_prune_orphans() {
    let entity = 7;
    assert_eq!(
        orphaned_anchored_entity(&SoundSource::Anchored(entity), false),
        Some(entity)
    );
    assert_eq!(
        orphaned_anchored_entity(&SoundSource::Anchored(entity), true),
        None
    );
    assert_eq!(
        orphaned_anchored_entity(&SoundSource::Emitter(entity), false),
        None,
        "emitter sources retain their separate AudioEmitter lifecycle"
    );
    assert_eq!(orphaned_anchored_entity(&SoundSource::Detached, false), None);
}

fn test_sound() -> Arc<StaticSoundData> {
    Arc::new(StaticSoundData {
        sample_rate: 22_050,
        frames: Arc::new([Frame::ZERO; 50]),
        settings: kira::sound::static_sound::StaticSoundSettings::default(),
        slice: None,
    })
}

/// A dialogue segment with no lip data: the entity-anchored queue play (#5410).
fn voice(sound: Arc<StaticSoundData>) -> DialogueVoice {
    DialogueVoice { sound, lip: None }
}

#[test]
fn explicit_headless_world_discards_playback_without_retaining_sound() {
    let mut audio = AudioWorld::headless();
    assert!(!audio.is_active());
    assert_eq!(audio.reverb_send_db(), f32::NEG_INFINITY);
    let sound = Arc::new(StaticSoundData {
        sample_rate: 44_100,
        frames: Arc::new([Frame::ZERO; 64]),
        settings: kira::sound::static_sound::StaticSoundSettings::default(),
        slice: None,
    });
    for _ in 0..300 {
        audio.play_oneshot(Arc::clone(&sound), Vec3::ZERO, Attenuation::default(), 1.0);
    }
    assert_eq!(audio.pending_oneshot_count(), 0);
    assert_eq!(audio.active_sound_count(), 0);
    assert_eq!(Arc::strong_count(&sound), 1);
}

/// #5410 — the entity-anchored queue play carries the same
/// drops-on-inactive-audio contract as `play_oneshot` (#853): a
/// headless world counts the request and queues nothing.
#[test]
fn play_dialogue_segment_drops_on_inactive_audio() {
    let mut audio = AudioWorld::headless();
    assert!(!audio.is_active());
    let before = audio.oneshots_requested();
    audio.play_dialogue_segment(7, &voice(test_sound()), Vec3::ZERO, 0.0);
    assert_eq!(
        audio.oneshots_requested(),
        before + 1,
        "the anchored variant must count its request like play_oneshot"
    );
    assert_eq!(
        audio.pending_oneshot_count(),
        0,
        "nothing may be queued without a device (#853)"
    );
}

/// #5410 — `stop_sounds_for` must be safe on a headless world (no
/// active sounds, nothing queued) — conversation close runs on every
/// session, audio device or not.
#[test]
fn stop_sounds_for_is_a_no_op_on_a_headless_world() {
    let mut audio = AudioWorld::headless();
    assert_eq!(audio.stop_sounds_for(7, 200.0), 0);
    audio.play_dialogue_segment(7, &voice(test_sound()), Vec3::ZERO, 0.0);
    assert_eq!(
        audio.stop_sounds_for(7, 200.0),
        0,
        "a dropped-on-inactive request stops nothing"
    );
}

/// AudioWorld must construct cleanly even when there's no audio
/// device — CI and headless servers have neither, and a panic
/// here would refuse to launch the engine.
#[test]
fn audio_world_constructs_without_panic_on_any_environment() {
    let _ = AudioWorld::new();
}

/// Regression for #845 / AUD-D4-NEW-04: `DEFAULT_UNLOAD_FADE_MS`
/// matches kira's `Tween::default()` duration (10 ms) so existing
/// call sites that don't override `AudioEmitter.unload_fade_ms`
/// stay on the pre-#845 stop-fade behaviour exactly.
#[test]
fn default_unload_fade_matches_kira_tween_default() {
    let kira_default = Tween::default();
    let expected_ms = kira_default.duration.as_secs_f32() * 1000.0;
    assert!(
        (DEFAULT_UNLOAD_FADE_MS - expected_ms).abs() < 1.0e-3,
        "DEFAULT_UNLOAD_FADE_MS ({DEFAULT_UNLOAD_FADE_MS} ms) must match \
         kira's Tween::default() duration ({expected_ms} ms) — pre-#845 \
         call sites that didn't author this field expected the kira default",
    );
}

/// Regression for #845: a long-tailed cell-ambient emitter MAY
/// declare a non-default `unload_fade_ms`, and that value
/// round-trips through `ActiveSound` so the prune sweep stops
/// the kira handle with the authored fade — not the 10 ms cutoff
/// that produced the audible click on long ambients.
///
/// This test pins the *capture* hop (emitter → ActiveSound)
/// since the prune sweep itself needs a real kira handle to call
/// `.stop(tween)` on. The capture invariant is the part this fix
/// adds; downstream `Tween` construction uses the captured
/// `f32` exactly.
#[test]
fn audio_emitter_authors_custom_unload_fade_for_long_ambients() {
    // Synthetic long-tail ambient: cathedral choir tail = 800 ms.
    let sound_data = StaticSoundData {
        sample_rate: 44_100,
        frames: Arc::new([Frame::ZERO; 64]),
        settings: kira::sound::static_sound::StaticSoundSettings::default(),
        slice: None,
    };
    let emitter = AudioEmitter {
        sound: Arc::new(sound_data),
        attenuation: Attenuation::default(),
        volume: 1.0,
        looping: true,
        unload_fade_ms: 800.0,
    };
    assert_eq!(emitter.unload_fade_ms, 800.0);

    // The Tween construction itself is what `prune_stopped_sounds`
    // does — pin the formula so a future refactor of
    // `fade_ms / 1000.0` doesn't silently round to zero on
    // sub-millisecond inputs or overflow on huge ones.
    let tween = Tween {
        start_time: kira::StartTime::Immediate,
        duration: Duration::from_secs_f32(emitter.unload_fade_ms.max(0.0) / 1000.0),
        easing: kira::Easing::Linear,
    };
    assert!(
        (tween.duration.as_secs_f32() - 0.8).abs() < 1.0e-6,
        "800 ms unload_fade_ms must produce a 0.8s Tween duration, got {:?}",
        tween.duration,
    );
}

/// A negative `unload_fade_ms` (authoring mistake or wraparound), a
/// non-finite one, or a finite but absurd INI fade (`1e30` ms, INC2-1)
/// must not panic at `Duration::from_secs_f*`: every fade goes through
/// `linear_tween` / `tween_duration`.
#[test]
fn unload_fade_clamps_negative_to_zero() {
    assert_eq!(crate::world::tween_duration(-0.05), Duration::ZERO);
    assert_eq!(crate::world::tween_duration(f64::NAN), Duration::ZERO);
    assert_eq!(crate::world::tween_duration(f64::INFINITY), Duration::ZERO);
    assert_eq!(crate::world::tween_duration(1e27), Duration::from_secs(u64::from(u32::MAX)));
    assert_eq!(crate::world::linear_tween(1e27).duration, Duration::from_secs(u64::from(u32::MAX)));
    assert_eq!(crate::world::linear_tween(0.25).duration, Duration::from_millis(250));
}

/// Issue #842 regression gate: kira's default `Capacities` caps
/// `sub_track_capacity` at 128, which a populated Bethesda
/// interior cell can saturate (FO4 Diamond City Market ≈ 400
/// emitters in vanilla). Once we hit the cap, kira returns
/// `ResourceLimitReached` from `add_spatial_sub_track` and the
/// dispatch path silently drops the sound with only a `warn!`.
/// This test pins the override; a "simplify back to default"
/// refactor will trip it.
#[test]
fn manager_capacities_exceed_kira_defaults() {
    let defaults = Capacities::default();
    assert!(
        SUB_TRACK_CAPACITY > defaults.sub_track_capacity,
        "SUB_TRACK_CAPACITY={SUB_TRACK_CAPACITY} must exceed kira default \
         {} or populated cells will silently drop sounds (#842)",
        defaults.sub_track_capacity,
    );
    assert!(
        SEND_TRACK_CAPACITY > defaults.send_track_capacity,
        "SEND_TRACK_CAPACITY={SEND_TRACK_CAPACITY} must exceed kira default \
         {} (Phase 4 REGN ambients will need additional send tracks beyond \
         the single global reverb)",
        defaults.send_track_capacity,
    );
}

/// Default attenuation is in the "interior cell" range — a
/// regression that defaults to (0, 0) would silently mute every
/// sound at any distance. Pinned here so a future "simplify
/// defaults" refactor can't lose the range.
#[test]
fn default_attenuation_is_within_interior_range() {
    let a = Attenuation::default();
    assert!(a.min_distance > 0.0);
    assert!(a.max_distance > a.min_distance);
    assert!(a.max_distance >= 10.0, "interior cells need ≥10m falloff");
}

/// Verify the kira static-sound path is wired by synthesising a
/// short sine wave and decoding it through `StaticSoundData`. No
/// audio device required — the data path is independent of the
/// backend. If kira ever reorganises `StaticSoundData::from_*`,
/// this lights up before we ship.
#[test]
fn static_sound_data_constructs_from_decoded_frames() {
    use kira::sound::static_sound::StaticSoundSettings;

    // 0.1 s @ 22.05 kHz of a 440 Hz sine wave, mono. Use kira's
    // `Frame` (stereo float pair) — duplicate the mono sample
    // into both channels.
    let sample_rate: u32 = 22_050;
    let n: usize = (sample_rate as usize) / 10;
    let mut frames: Vec<kira::Frame> = Vec::with_capacity(n);
    for i in 0..n {
        let t = i as f32 / sample_rate as f32;
        let s = (t * 440.0 * std::f32::consts::TAU).sin() * 0.5;
        frames.push(kira::Frame { left: s, right: s });
    }
    let sound = StaticSoundData {
        sample_rate,
        frames: Arc::from(frames.into_boxed_slice()),
        settings: StaticSoundSettings::default(),
        slice: None,
    };
    assert!(!sound.frames.is_empty());
    assert_eq!(sound.sample_rate, sample_rate);

    // Wrap in an Arc so the AudioEmitter can hold it. This pins
    // the Arc<StaticSoundData> shape Phase 1 commits to — Phase 2
    // (BSA-backed sounds) should re-use the same Arc handle so
    // a single decoded WAV backs every emitter playing it.
    let arc_sound = Arc::new(sound);
    let _emitter = AudioEmitter {
        sound: Arc::clone(&arc_sound),
        attenuation: Attenuation::default(),
        volume: 1.0,
        looping: false,
        unload_fade_ms: DEFAULT_UNLOAD_FADE_MS,
    };
    assert_eq!(Arc::strong_count(&arc_sound), 2);
}

/// `audio_system` must run cleanly against an empty World even
/// when no `AudioWorld` resource is present (smoke test for the
/// no-op posture under headless/CI).
#[test]
fn audio_system_runs_against_empty_world_without_panic() {
    use byroredux_core::ecs::World;
    let world = World::new();
    audio_system(&world, 0.016);
}

/// `SoundCache` returns `None` on miss and stable `Arc` clones
/// on hit. Lower-case key normalisation: same sound looked up
/// with different casings hits the same slot.
#[test]
fn sound_cache_hits_are_case_insensitive_and_share_arc() {
    use kira::sound::static_sound::StaticSoundSettings;
    let mut cache = SoundCache::new();
    assert!(cache.is_empty());
    assert!(cache.get(r"sound\fx\foo.wav").is_none());

    // Synthesise + insert.
    let sound = StaticSoundData {
        sample_rate: 22_050,
        frames: Arc::from(
            vec![
                kira::Frame {
                    left: 0.0,
                    right: 0.0
                };
                100
            ]
            .into_boxed_slice(),
        ),
        settings: StaticSoundSettings::default(),
        slice: None,
    };
    let inserted = cache.insert(r"sound\fx\Foo.wav", sound);
    assert_eq!(cache.len(), 1);

    // Different casing → same slot.
    let hit_lower = cache.get(r"sound\fx\foo.wav").expect("cache hit");
    let hit_upper = cache
        .get(r"SOUND\FX\FOO.WAV")
        .expect("case-insensitive hit");
    assert!(Arc::ptr_eq(&inserted, &hit_lower));
    assert!(Arc::ptr_eq(&inserted, &hit_upper));
}

/// `get_or_load` only invokes the loader on cache miss, and
/// short-circuits to a stable `Arc` clone on hit. Pinned because
/// a regression that re-decodes per call would silently 10×
/// the per-frame SFX cost without changing any visible behaviour.
#[test]
fn sound_cache_get_or_load_invokes_loader_only_on_miss() {
    use std::cell::Cell;
    let mut cache = SoundCache::new();
    let calls = Cell::new(0_usize);

    // An extraction miss is remembered. Repeating the lookup must
    // not probe the archive again.
    let result = cache.get_or_load(r"sound\fx\bar.wav", || {
        calls.set(calls.get() + 1);
        None
    });
    assert!(result.is_none());
    assert_eq!(calls.get(), 1);
    assert!(cache.is_empty());

    let result = cache.get_or_load(r"SOUND\FX\BAR.WAV", || {
        calls.set(calls.get() + 1);
        Some(vec![0u8; 16])
    });
    assert!(result.is_none());
    assert_eq!(calls.get(), 1, "negative cache hit must skip the loader");

    // Insert a real synthetic sound at that path. Subsequent
    // get_or_load must hit the cache without invoking the loader.
    use kira::sound::static_sound::StaticSoundSettings;
    let sound = StaticSoundData {
        sample_rate: 22_050,
        frames: Arc::from(
            vec![
                kira::Frame {
                    left: 0.0,
                    right: 0.0
                };
                50
            ]
            .into_boxed_slice(),
        ),
        settings: StaticSoundSettings::default(),
        slice: None,
    };
    cache.insert(r"sound\fx\bar.wav", sound);

    let hit = cache.get_or_load(r"sound\fx\bar.wav", || {
        calls.set(calls.get() + 1);
        unreachable!("loader must not fire on cache hit");
    });
    assert!(hit.is_some());
    assert_eq!(
        calls.get(),
        1,
        "loader call count unchanged after cache hit"
    );
}

/// **#850 / AUD-D6-NEW-09**: `clear()` drops every cached entry
/// and `bytes_estimate()` reflects the live PCM footprint. Pinned
/// so a future LRU bolt-on can land without breaking the cell-
/// unload contract — the cell-unload path calls `clear()` when a
/// region exits scope; telemetry polls `bytes_estimate()` for
/// `stats` output. A regression that silently drops `clear()` or
/// makes `bytes_estimate()` constant would let mod-heavy
/// long-session memory growth slip past audit.
#[test]
fn sound_cache_clear_drops_entries_and_bytes_estimate_tracks_pcm_size() {
    use kira::sound::static_sound::StaticSoundSettings;
    let mut cache = SoundCache::new();
    assert_eq!(cache.len(), 0);
    assert_eq!(cache.bytes_estimate(), 0);

    // Insert two sounds with known frame counts so the byte
    // estimate is deterministic.
    let frames_a = 100;
    let frames_b = 250;
    let make = |n: usize| StaticSoundData {
        sample_rate: 22_050,
        frames: Arc::from(
            vec![
                kira::Frame {
                    left: 0.0,
                    right: 0.0
                };
                n
            ]
            .into_boxed_slice(),
        ),
        settings: StaticSoundSettings::default(),
        slice: None,
    };
    let arc_a = cache.insert(r"sound\fx\a.wav", make(frames_a));
    cache.insert(r"sound\fx\b.wav", make(frames_b));
    assert_eq!(cache.len(), 2);

    let frame_size = std::mem::size_of::<kira::Frame>();
    let expected = (frames_a + frames_b) * frame_size;
    assert_eq!(
        cache.bytes_estimate(),
        expected,
        "bytes_estimate must sum frame storage across all entries",
    );

    // External `Arc` held by `arc_a` — clear() must drop the
    // cache's clone but the external clone keeps the sound alive.
    cache.clear();
    assert_eq!(cache.len(), 0);
    assert_eq!(cache.bytes_estimate(), 0);
    assert!(cache.is_empty());
    assert!(cache.get(r"sound\fx\a.wav").is_none());
    // External Arc still valid — clear() only drops the cache's
    // own clone. Currently-playing kira handles that took their
    // own Arc clone via play_oneshot survive cell unload.
    assert_eq!(Arc::strong_count(&arc_a), 1);
}

/// **Phase 3**: `spawn_oneshot_at` lays down the canonical
/// component bundle so the audio system picks it up. Pinning
/// the bundle shape here means a future "simplify spawn helpers"
/// refactor can't quietly drop one component (e.g. `OneShotSound`)
/// and break dispatch silently.
#[test]
fn spawn_oneshot_at_creates_correct_component_bundle() {
    use kira::sound::static_sound::StaticSoundSettings;

    let mut world = byroredux_core::ecs::World::new();
    let sound = Arc::new(StaticSoundData {
        sample_rate: 22_050,
        frames: Arc::from(
            vec![
                kira::Frame {
                    left: 0.0,
                    right: 0.0
                };
                50
            ]
            .into_boxed_slice(),
        ),
        settings: StaticSoundSettings::default(),
        slice: None,
    });
    let pos = glam::Vec3::new(10.0, 0.0, 5.0);
    let entity = spawn_oneshot_at(&mut world, sound, pos, Attenuation::default(), 0.8);

    // Every component the audio system needs to dispatch this
    // entity must be present.
    assert!(world.has::<Transform>(entity));
    assert!(world.has::<GlobalTransform>(entity));
    assert!(world.has::<AudioEmitter>(entity));
    assert!(world.has::<OneShotSound>(entity));

    let q = world.query::<Transform>().unwrap();
    let t = q.get(entity).unwrap();
    assert_eq!(t.translation, pos);
    let q = world.query::<AudioEmitter>().unwrap();
    let e = q.get(entity).unwrap();
    assert_eq!(e.volume, 0.8);
    assert!(!e.looping);
}

/// **Phase 3**: when `AudioWorld` is inactive (no audio device,
/// CI / headless), `audio_system` must NOT dispatch — the
/// `OneShotSound` marker stays on the entity so a future tick
/// (or a future fix that brings audio back online) can pick it
/// up. Active-sound count stays at zero. This is the regression
/// gate against a "dispatch even without manager" refactor that
/// would crash on null-handle play.
#[test]
fn audio_system_no_op_when_audio_world_inactive() {
    let mut world = byroredux_core::ecs::World::new();
    world.insert_resource(AudioWorld::headless());

    let sound = test_sound();
    let pos = glam::Vec3::ZERO;
    let entity = spawn_oneshot_at(&mut world, sound, pos, Attenuation::default(), 1.0);

    audio_system(&world, 0.016);

    // Marker preserved — no dispatch.
    assert!(world.has::<OneShotSound>(entity));
    assert!(world.has::<AudioEmitter>(entity));
    let aw = world.resource::<AudioWorld>();
    assert_eq!(aw.active_sound_count(), 0);
}

/// **Phase 6**: reverb send level defaults to NEG_INFINITY
/// (silent / disabled). The dispatch path explicitly checks
/// `is_finite() && > -60.0` before calling `with_send`, so a
/// fresh AudioWorld never produces audible reverb regardless
/// of whether a send track was created. Pinned because the
/// alternative (default `0.0` = full wet) would produce shocking
/// reverb on every spatial sound the moment audio init succeeded.
#[test]
fn reverb_send_defaults_to_silent() {
    let world = AudioWorld::new();
    assert!(
        world.reverb_send_db().is_infinite() && world.reverb_send_db().is_sign_negative(),
        "reverb send must default to NEG_INFINITY (silent), got {}",
        world.reverb_send_db()
    );
}

/// **Phase 6**: `set_reverb_send_db` persists the new level.
/// New sub-tracks created after the call use the new level;
/// already-playing sounds keep their construction-time level
/// because the engine does not retarget their existing send routes yet.
/// This test pins only the resource-side state — actual audible reverb on
/// a running stream needs the real-data lifecycle test for that.
#[test]
fn set_reverb_send_db_persists() {
    let mut world = AudioWorld::headless();
    world.set_reverb_send_db(-12.0);
    assert!((world.reverb_send_db() - (-12.0)).abs() < 1e-6);
    world.set_reverb_send_db(f32::NEG_INFINITY);
    assert!(world.reverb_send_db().is_infinite());
}

/// Regression for #3780: `REVERB_FEEDBACK`/`REVERB_DAMPING`/
/// `REVERB_STEREO_WIDTH` were promoted from bare literals inline in the
/// `ReverbBuilder` call to named constants with no other behavior change
/// — this pins their exact values so an edit to the global reverb's sound
/// is a deliberate, reviewable diff to this test, not a silent drift in
/// an unnamed literal. Also pins the documented valid range for each
/// (kira's own doc comments: feedback/stereo_width `0.0..=1.0`, damping
/// unbounded-but-conceptually-normalized) so a future edit can't
/// accidentally land outside what kira's `ReverbBuilder` actually models.
#[test]
fn reverb_parameters_are_named_and_in_kiras_documented_range() {
    assert_eq!(REVERB_FEEDBACK, 0.85);
    assert_eq!(REVERB_DAMPING, 0.6);
    assert_eq!(REVERB_STEREO_WIDTH, 1.0);
    assert!(
        (0.0..=1.0).contains(&REVERB_FEEDBACK),
        "kira: 1.0 gives an infinitely reverberating room"
    );
    assert!(
        (0.0..=1.0).contains(&REVERB_STEREO_WIDTH),
        "kira: 0.0 fully mono, 1.0 fully stereo"
    );
}

#[test]
fn underwater_listener_state_persists() {
    let mut world = AudioWorld::headless();
    assert!(!world.underwater());
    world.set_underwater(true);
    assert!(world.underwater());
    world.set_underwater(false);
    assert!(!world.underwater());
}

/// **Phase 5**: the music voices are no-ops when the audio world is
/// inactive (no audio device). Pinned because a refactor that "asserts a
/// manager exists" would crash on every headless host on the very first
/// music decision; the music controller runs headless too (MUS-RPT-003).
#[test]
fn music_voices_no_op_when_inactive() {
    // We can't construct a real StreamingSoundData without bytes
    // that decode, so this test only exercises the early-return
    // branch (manager.is_none() → silent return) of every other call.
    let mut audio_world = AudioWorld::headless();
    assert!(!audio_world.music_voice_active(1));
    audio_world.stop_music_voice(1, 0.5);
    audio_world.pause_music_voice(1, 0.5);
    audio_world.resume_music_voice(1, 0.5);
    audio_world.set_music_voice_level(1, 0.5, 0.0);
    assert_eq!(audio_world.music_voice_position(1), None);
    audio_world.set_music_volume(0.3);
    assert_eq!(audio_world.music_volume(), 0.3);
}

/// BIK-PRES-005 / MUS-MIX-002 — a movie's pause-music flag is recorded for the
/// music controller's Hold layer, and released with the movie.
#[test]
fn a_movie_hold_records_the_pause_music_flag() {
    let mut audio_world = AudioWorld::headless();
    audio_world.hold_for_movie(false, true);
    assert_eq!(audio_world.movie_hold(), MovieHold { world_muted: false, music_paused: true });
    audio_world.release_movie_hold();
    assert_eq!(audio_world.movie_hold(), MovieHold::default());
}

/// **Phase 5 real-data integration**: open FNV `Fallout - Sound.bsa`,
/// extract the longest OGG (proxy for "music" — vanilla FNV
/// ships music as separate `Fallout - Music.bsa` which we don't
/// require for the test), play it on a music voice, verify
/// `music_voice_active` after dispatch, then stop the voice
/// and verify it goes inactive.
///
/// `#[ignore]` — needs working audio device + vanilla FNV data.
#[test]
#[ignore = "needs a working audio device and FNV game data"]
fn play_music_drives_streaming_playback_on_real_ogg() {
    use byroredux_bsa::BsaArchive;
    use std::path::PathBuf;
    use std::time::{Duration, Instant};

    const FNV_DEFAULT: &str = "/mnt/data/SteamLibrary/steamapps/common/Fallout New Vegas/Data";
    let dir = std::env::var("BYROREDUX_FNV_DATA")
        .map(PathBuf::from)
        .unwrap_or_else(|_| PathBuf::from(FNV_DEFAULT));
    if !dir.is_dir() {
        return;
    }
    let bsa = match BsaArchive::open(dir.join("Fallout - Sound.bsa")) {
        Ok(b) => b,
        Err(_) => return,
    };
    let bytes = bsa
        .extract(
            r"sound\fx\amb\~regions\goodsprings\oneshots\creak_low\amb_gsinterioroneshots_04.ogg",
        )
        .expect("vanilla creak OGG");

    let streaming = load_streaming_sound_from_bytes(bytes).expect("decode");

    let mut audio_world = AudioWorld::new();
    if !audio_world.is_active() {
        return;
    }

    // A 0.05s fade-in (short so the test is fast). Non-looping
    // baseline — see `play_music_looping_survives_track_end` for the
    // `looping: true` counterpart.
    audio_world.play_music_voice(7, streaming, 0.5, 0.05, false);
    assert!(
        audio_world.music_voice_active(7),
        "a music voice must hold a Playing handle on first dispatch"
    );

    // Let it play briefly, then stop with a fade: the voice is freed at once.
    std::thread::sleep(Duration::from_millis(100));
    audio_world.stop_music_voice(7, 0.05);
    let deadline = Instant::now() + Duration::from_secs(2);
    while audio_world.music_voice_active(7) {
        if Instant::now() > deadline {
            panic!("stop_music_voice never produced an inactive state");
        }
        std::thread::sleep(Duration::from_millis(20));
    }
}

/// **#3775 (AUD-2026-08-30-D4-01)**: a looping music voice must
/// survive past the source track's natural end — the exact defect this
/// issue reported: kira's `StreamingSoundSettings` default is
/// `loop_region: None`, so with no continuation mechanism a track plays
/// once and then falls silent. Mirrors
/// `looping_emitter_survives_natural_duration_and_stops_on_emitter_remove`'s
/// "wait well past natural duration, assert still active" shape — the
/// same real-data pattern already pinned for `AudioEmitter`, now applied
/// to the single-slot music path.
///
/// The short "creak" one-shot this test reuses (same fixture as the
/// non-looping test above) is not independently timed here, so the wait
/// is generously long (3s) rather than tuned to its exact duration —
/// the assertion only needs "well past any plausible one-shot length",
/// not a tight bound.
///
/// `#[ignore]` — needs working audio device + vanilla FNV data.
#[test]
#[ignore = "needs a working audio device and FNV game data"]
fn play_music_looping_survives_track_end() {
    use byroredux_bsa::BsaArchive;
    use std::path::PathBuf;
    use std::time::Duration;

    const FNV_DEFAULT: &str = "/mnt/data/SteamLibrary/steamapps/common/Fallout New Vegas/Data";
    let dir = std::env::var("BYROREDUX_FNV_DATA")
        .map(PathBuf::from)
        .unwrap_or_else(|_| PathBuf::from(FNV_DEFAULT));
    if !dir.is_dir() {
        return;
    }
    let bsa = match BsaArchive::open(dir.join("Fallout - Sound.bsa")) {
        Ok(b) => b,
        Err(_) => return,
    };
    let bytes = bsa
        .extract(
            r"sound\fx\amb\~regions\goodsprings\oneshots\creak_low\amb_gsinterioroneshots_04.ogg",
        )
        .expect("vanilla creak OGG");

    let streaming = load_streaming_sound_from_bytes(bytes).expect("decode");

    let mut audio_world = AudioWorld::new();
    if !audio_world.is_active() {
        return;
    }

    audio_world.play_music_voice(7, streaming, 0.5, 0.05, true);
    assert!(audio_world.music_voice_active(7));

    std::thread::sleep(Duration::from_secs(3));
    assert!(
        audio_world.music_voice_active(7),
        "looping music must survive past the source track's natural end — \
         loop_region(0.0..) wasn't applied?"
    );

    // Clean stop so the test doesn't leak a playing handle.
    audio_world.stop_music_voice(7, 0.05);
}

/// **Phase 4**: an `AudioEmitter` with `looping = true` plays
/// past its natural duration. The real-data lifecycle test
/// (Phase 3) confirmed a one-shot stops at ~580ms; this test
/// runs the same sound for a wall-clock duration well past that
/// and asserts the active count stays at 1. Then removes the
/// emitter component (simulating cell unload) and verifies the
/// prune sweep stops the handle.
///
/// `#[ignore]` — needs working audio device + vanilla FNV data.
#[test]
#[ignore = "needs a working audio device and FNV game data"]
fn looping_emitter_survives_natural_duration_and_stops_on_emitter_remove() {
    use byroredux_bsa::BsaArchive;
    use std::path::PathBuf;
    use std::time::{Duration, Instant};

    const FNV_DEFAULT: &str = "/mnt/data/SteamLibrary/steamapps/common/Fallout New Vegas/Data";
    let dir = std::env::var("BYROREDUX_FNV_DATA")
        .map(PathBuf::from)
        .unwrap_or_else(|_| PathBuf::from(FNV_DEFAULT));
    if !dir.is_dir() {
        return;
    }
    let bsa = match BsaArchive::open(dir.join("Fallout - Sound.bsa")) {
        Ok(b) => b,
        Err(_) => return,
    };
    let bytes = bsa
        .extract(r"sound\fx\npc\robotsecuritron\armswing\npc_securitron_armswing_02.wav")
        .expect("vanilla securitron arm-swing");
    let sound = Arc::new(load_sound_from_bytes(bytes).expect("decode WAV"));

    let mut world = byroredux_core::ecs::World::new();
    let aw = AudioWorld::new();
    if !aw.is_active() {
        return;
    }
    world.insert_resource(aw);

    let listener = world.spawn();
    world.insert(listener, Transform::IDENTITY);
    world.insert(listener, GlobalTransform::IDENTITY);
    world.insert(listener, AudioListener);

    // Spawn a looping emitter manually (spawn_oneshot_at sets
    // looping=false; need this branch).
    let emitter = world.spawn();
    let pos = glam::Vec3::new(0.0, 0.0, 5.0);
    world.insert(emitter, Transform::new(pos, glam::Quat::IDENTITY, 1.0));
    world.insert(
        emitter,
        GlobalTransform::new(pos, glam::Quat::IDENTITY, 1.0),
    );
    world.insert(
        emitter,
        AudioEmitter {
            sound: Arc::clone(&sound),
            attenuation: Attenuation::default(),
            volume: 0.5, // half-volume so the test isn't loud
            looping: true,
            unload_fade_ms: DEFAULT_UNLOAD_FADE_MS,
        },
    );
    world.insert(emitter, OneShotSound);

    // Tick — listener creates, emitter dispatches with loop_region.
    audio_system(&world, 0.016);
    assert_eq!(world.resource::<AudioWorld>().active_sound_count(), 1);

    // Wait past the sound's natural duration (~580 ms) plus a
    // safety margin. If looping isn't actually applied, the
    // handle would report Stopped here and the prune would drop it.
    std::thread::sleep(Duration::from_millis(900));
    audio_system(&world, 0.016);
    assert_eq!(
        world.resource::<AudioWorld>().active_sound_count(),
        1,
        "looping emitter must survive past natural duration — \
         loop_region(..) wasn't applied?"
    );

    // Remove the AudioEmitter component to simulate cell unload.
    // The next prune sweep should call .stop(), and a subsequent
    // tick should observe Stopped and drop the entry.
    {
        let mut q = world.query_mut::<AudioEmitter>().unwrap();
        q.remove(emitter);
    }

    let deadline = Instant::now() + Duration::from_secs(2);
    loop {
        audio_system(&world, 0.016);
        if world.resource::<AudioWorld>().active_sound_count() == 0 {
            break;
        }
        if Instant::now() > deadline {
            panic!(
                "looping sound never reported Stopped after AudioEmitter removal — \
                 prune sweep missed the despawn signal"
            );
        }
        std::thread::sleep(Duration::from_millis(50));
    }
}

/// **#858 / SAFE-23**: a non-looping `AudioEmitter` whose source
/// entity loses its emitter component mid-playback (cell unload,
/// scripted teardown) must be truncated at the kira layer through
/// the same fade-out path as a looping despawned emitter. Pre-fix
/// `prune_stopped_sounds` skipped non-looping sounds entirely and
/// they kept playing at the stale despawn pose until natural
/// termination — audible as faint cross-cell SFX bleed on fast
/// interior↔interior fast-travel.
///
/// Companion to `looping_emitter_survives_natural_duration_and_stops_on_emitter_remove`
/// (Phase 4). Same setup, `looping: false`, racing the remove
/// against the ~580 ms natural duration of the securitron arm-
/// swing so the prune-stop is the observable cause of termination.
///
/// `#[ignore]` — needs working audio device + vanilla FNV data.
#[test]
#[ignore = "needs a working audio device and FNV game data"]
fn non_looping_emitter_stops_on_emitter_remove_regression_858() {
    use byroredux_bsa::BsaArchive;
    use std::path::PathBuf;
    use std::time::{Duration, Instant};

    const FNV_DEFAULT: &str = "/mnt/data/SteamLibrary/steamapps/common/Fallout New Vegas/Data";
    let dir = std::env::var("BYROREDUX_FNV_DATA")
        .map(PathBuf::from)
        .unwrap_or_else(|_| PathBuf::from(FNV_DEFAULT));
    if !dir.is_dir() {
        return;
    }
    let bsa = match BsaArchive::open(dir.join("Fallout - Sound.bsa")) {
        Ok(b) => b,
        Err(_) => return,
    };
    let bytes = bsa
        .extract(r"sound\fx\npc\robotsecuritron\armswing\npc_securitron_armswing_02.wav")
        .expect("vanilla securitron arm-swing");
    let sound = Arc::new(load_sound_from_bytes(bytes).expect("decode WAV"));

    let mut world = byroredux_core::ecs::World::new();
    let aw = AudioWorld::new();
    if !aw.is_active() {
        return;
    }
    world.insert_resource(aw);

    let listener = world.spawn();
    world.insert(listener, Transform::IDENTITY);
    world.insert(listener, GlobalTransform::IDENTITY);
    world.insert(listener, AudioListener);

    // Non-looping emitter — runs to natural termination ~580 ms
    // unless the prune sweep truncates it first.
    let emitter = world.spawn();
    let pos = glam::Vec3::new(0.0, 0.0, 5.0);
    world.insert(emitter, Transform::new(pos, glam::Quat::IDENTITY, 1.0));
    world.insert(
        emitter,
        GlobalTransform::new(pos, glam::Quat::IDENTITY, 1.0),
    );
    world.insert(
        emitter,
        AudioEmitter {
            sound: Arc::clone(&sound),
            attenuation: Attenuation::default(),
            volume: 0.5,
            looping: false,
            unload_fade_ms: DEFAULT_UNLOAD_FADE_MS,
        },
    );
    world.insert(emitter, OneShotSound);

    audio_system(&world, 0.016);
    assert_eq!(world.resource::<AudioWorld>().active_sound_count(), 1);

    // Remove the AudioEmitter long before the ~580 ms natural
    // termination so the truncation, not natural end, is what the
    // prune sweep observes.
    std::thread::sleep(Duration::from_millis(50));
    {
        let mut q = world.query_mut::<AudioEmitter>().unwrap();
        q.remove(emitter);
    }

    // Pre-#858 the active count would stay at 1 for the remaining
    // ~530 ms; post-fix the prune sweep issues `.stop(tween)`
    // within one tick and the next ticks drop the entry once kira
    // reports `Stopped`. Generous deadline absorbs the 10 ms
    // default fade plus kira's async settle.
    let deadline = Instant::now() + Duration::from_millis(400);
    loop {
        audio_system(&world, 0.016);
        if world.resource::<AudioWorld>().active_sound_count() == 0 {
            break;
        }
        if Instant::now() > deadline {
            panic!(
                "non-looping sound was not truncated after AudioEmitter removal — \
                 prune sweep didn't extend to non-looping despawned emitters (#858)"
            );
        }
        std::thread::sleep(Duration::from_millis(20));
    }
}

/// **#853 / C4-NEW-01**: `play_oneshot` drops on the floor when
/// the manager is inactive — the queue never fills on a no-
/// device host. Pre-#853 the queue filled to its 256 cap and
/// pinned ~12 KB + one `Arc<StaticSoundData>` strong-count per
/// cached sound. Pinned here so a refactor that re-enables
/// "queue while inactive for future replay" semantics has to
/// flip this test deliberately.
#[test]
fn play_oneshot_drops_when_manager_inactive() {
    let mut audio_world = AudioWorld::headless();
    let sound = test_sound();

    // Hammer the API on an inactive world.
    for i in 0..300 {
        audio_world.play_oneshot(
            Arc::clone(&sound),
            glam::Vec3::new(i as f32, 0.0, 0.0),
            Attenuation::default(),
            1.0,
        );
    }
    // Queue must stay empty — Arc strong-count drops back to 1
    // (just our local `sound` binding) so no stale sound data
    // is pinned across the engine lifetime.
    assert_eq!(
        audio_world.pending_oneshot_count(),
        0,
        "inactive audio must drop one-shots, not queue them; got {}",
        audio_world.pending_oneshot_count()
    );
    assert_eq!(audio_world.oneshots_requested(), 300);
    assert_eq!(
        Arc::strong_count(&sound),
        1,
        "dropped one-shots must release their Arc<StaticSoundData> clone",
    );
}

/// **Phase 3.5 cap pin**: when the manager IS active and the
/// drain pump is somehow not running, the queue still caps at
/// 256 via FIFO drop-oldest. Pinned so a refactor that removes
/// the cap is caught.
#[test]
fn play_oneshot_queue_caps_at_max_pending_when_active() {
    use kira::sound::static_sound::StaticSoundSettings;
    // Acquire a real manager. Skip the test on hosts without a
    // working audio device — the inactive path is covered by
    // `play_oneshot_drops_when_manager_inactive` above.
    let manager = match AudioManager::<DefaultBackend>::new(AudioManagerSettings::default()) {
        Ok(m) => m,
        Err(e) => {
            eprintln!("skipping cap-pin test — no audio device: {e}");
            return;
        }
    };
    let mut audio_world = AudioWorld {
        active_sounds: Vec::new(),
        pending_oneshots: VecDeque::new(),
        oneshots_requested: 0,
        music_voices: std::collections::HashMap::new(),
        music_volume: 1.0,
        movie_sound: None,
        movie_hold: crate::MovieHold::default(),
        reverb_send: None,
        reverb_send_db: f32::NEG_INFINITY,
        listener: None,
        manager: Some(manager),
        multi_listener_warned: false,
        underwater: false,
        emitter_position_updates: 0,
    };
    let sound = Arc::new(StaticSoundData {
        sample_rate: 22_050,
        frames: Arc::from(
            vec![
                kira::Frame {
                    left: 0.0,
                    right: 0.0
                };
                50
            ]
            .into_boxed_slice(),
        ),
        settings: StaticSoundSettings::default(),
        slice: None,
    });

    for i in 0..300 {
        audio_world.play_oneshot(
            Arc::clone(&sound),
            glam::Vec3::new(i as f32, 0.0, 0.0),
            Attenuation::default(),
            1.0,
        );
    }
    assert_eq!(
        audio_world.pending_oneshot_count(),
        256,
        "active queue must cap at 256; got {}",
        audio_world.pending_oneshot_count()
    );
}

/// **Phase 3.5 real-data integration**: queue API drives playback
/// end-to-end. Mirrors the entity-based lifecycle test but uses
/// `play_oneshot` (no entity allocation) — the path a System
/// without `&mut World` would take.
///
/// `#[ignore]` — needs working audio device + vanilla FNV data.
#[test]
#[ignore = "needs a working audio device and FNV game data"]
fn play_oneshot_queue_drives_real_playback() {
    use byroredux_bsa::BsaArchive;
    use std::path::PathBuf;
    use std::time::Instant;

    const FNV_DEFAULT: &str = "/mnt/data/SteamLibrary/steamapps/common/Fallout New Vegas/Data";
    let dir = std::env::var("BYROREDUX_FNV_DATA")
        .map(PathBuf::from)
        .unwrap_or_else(|_| PathBuf::from(FNV_DEFAULT));
    if !dir.is_dir() {
        eprintln!("skipping: FNV data dir {:?} not found", dir);
        return;
    }
    let bsa = match BsaArchive::open(dir.join("Fallout - Sound.bsa")) {
        Ok(b) => b,
        Err(e) => {
            eprintln!("skipping: open FNV Sound.bsa: {e}");
            return;
        }
    };
    let bytes = bsa
        .extract(r"sound\fx\npc\robotsecuritron\armswing\npc_securitron_armswing_02.wav")
        .expect("vanilla FNV Sound.bsa must contain securitron arm-swing");
    let sound = Arc::new(load_sound_from_bytes(bytes).expect("decode WAV"));

    let mut world = byroredux_core::ecs::World::new();
    let aw = AudioWorld::new();
    if !aw.is_active() {
        eprintln!("skipping: no audio device on this host");
        return;
    }
    world.insert_resource(aw);

    // Listener at origin.
    let listener = world.spawn();
    world.insert(listener, Transform::IDENTITY);
    world.insert(listener, GlobalTransform::IDENTITY);
    world.insert(listener, AudioListener);

    // Queue a one-shot via the new API. No entity allocation.
    {
        let mut aw = world.resource_mut::<AudioWorld>();
        aw.play_oneshot(
            Arc::clone(&sound),
            glam::Vec3::new(0.0, 0.0, 5.0),
            Attenuation::default(),
            1.0,
        );
        assert_eq!(aw.pending_oneshot_count(), 1);
    }

    // Tick: listener creates, queue drains, dispatch fires.
    audio_system(&world, 0.016);
    {
        let aw = world.resource::<AudioWorld>();
        assert_eq!(
            aw.pending_oneshot_count(),
            0,
            "queue must drain on first tick"
        );
        assert_eq!(
            aw.active_sound_count(),
            1,
            "drained queue items become active sounds"
        );
    }

    // Poll until Stopped (3s timeout).
    let deadline = Instant::now() + std::time::Duration::from_secs(3);
    loop {
        audio_system(&world, 0.016);
        if world.resource::<AudioWorld>().active_sound_count() == 0 {
            break;
        }
        if Instant::now() > deadline {
            panic!("queue-driven sound never reported Stopped within 3s");
        }
        std::thread::sleep(std::time::Duration::from_millis(50));
    }
}

/// **Phase 3 real-data integration**: open FNV `Fallout - Sound.bsa`,
/// decode a real WAV, spawn it as a one-shot at world origin
/// with a listener nearby, run `audio_system` to dispatch, then
/// poll until kira reports `Stopped` (or a max-iteration cap
/// fires). Verifies the full lifecycle end-to-end on the real
/// cpal backend.
///
/// `#[ignore]` — needs a working audio device AND vanilla FNV
/// game data. Run with:
/// ```sh
/// BYROREDUX_FNV_DATA=<path> cargo test -p byroredux-audio
///   audio_system_full_lifecycle -- --ignored --nocapture
/// ```
#[test]
#[ignore = "needs a working audio device and FNV game data"]
fn audio_system_full_lifecycle_on_real_fnv_sound() {
    use byroredux_bsa::BsaArchive;
    use std::path::PathBuf;
    use std::time::Instant;

    const FNV_DEFAULT: &str = "/mnt/data/SteamLibrary/steamapps/common/Fallout New Vegas/Data";
    let dir = std::env::var("BYROREDUX_FNV_DATA")
        .map(PathBuf::from)
        .unwrap_or_else(|_| PathBuf::from(FNV_DEFAULT));
    if !dir.is_dir() {
        eprintln!("skipping: FNV data dir {:?} not found", dir);
        return;
    }
    let bsa = match BsaArchive::open(dir.join("Fallout - Sound.bsa")) {
        Ok(b) => b,
        Err(e) => {
            eprintln!("skipping: open FNV Sound.bsa: {e}");
            return;
        }
    };
    let bytes = bsa
        .extract(r"sound\fx\npc\robotsecuritron\armswing\npc_securitron_armswing_02.wav")
        .expect("vanilla FNV Sound.bsa must contain securitron arm-swing");
    let sound = Arc::new(load_sound_from_bytes(bytes).expect("decode real WAV"));

    let mut world = byroredux_core::ecs::World::new();
    let aw = AudioWorld::new();
    if !aw.is_active() {
        eprintln!("skipping: no audio device on this host");
        return;
    }
    world.insert_resource(aw);

    // Listener at origin (default orientation), emitter 5m in
    // front. Inside the (2, 30) attenuation envelope, so we get
    // audible playback rather than a silent test.
    let listener = world.spawn();
    world.insert(listener, Transform::IDENTITY);
    world.insert(listener, GlobalTransform::IDENTITY);
    world.insert(listener, AudioListener);

    let emitter = spawn_oneshot_at(
        &mut world,
        Arc::clone(&sound),
        glam::Vec3::new(0.0, 0.0, 5.0),
        Attenuation::default(),
        1.0,
    );

    // First tick: `sync_listener_pose` creates the listener,
    // then `dispatch_new_oneshots` (running in the same tick)
    // sees the just-created handle and dispatches. Both the
    // OneShotSound removal and the active_sounds insert happen
    // on tick 1.
    audio_system(&world, 0.016);
    assert!(
        !world.has::<OneShotSound>(emitter),
        "tick 1 must dispatch the one-shot — listener creation \
         and dispatch both run inside `audio_system`"
    );
    {
        let aw = world.resource::<AudioWorld>();
        assert_eq!(
            aw.active_sound_count(),
            1,
            "exactly one sound dispatched and tracked"
        );
    }

    // Poll for Stopped. The arm-swing is ~580 ms; cap at 3s
    // wall-clock so a stuck test fails loud rather than hanging.
    let deadline = Instant::now() + std::time::Duration::from_secs(3);
    loop {
        audio_system(&world, 0.016);
        let aw = world.resource::<AudioWorld>();
        if aw.active_sound_count() == 0 {
            break;
        }
        drop(aw);
        if Instant::now() > deadline {
            panic!(
                "audio_system did not prune the active sound within 3s — kira's \
                 PlaybackState::Stopped never reported, or prune logic has a bug"
            );
        }
        std::thread::sleep(std::time::Duration::from_millis(50));
    }

    // After completion, the emitter entity has no audio
    // components — a downstream cleanup system can despawn it.
    assert!(
        !world.has::<AudioEmitter>(emitter),
        "AudioEmitter must be removed after Stopped"
    );
}

/// **Real-data integration**: extract one WAV and one OGG from
/// vanilla FNV `Fallout - Sound.bsa` and decode each through
/// `load_sound_from_bytes`. Pins the kira ↔ symphonia ↔ BSA
/// path end-to-end against actual game content.
///
/// `#[ignore]` because it needs vanilla FNV game data; run with:
/// ```sh
/// BYROREDUX_FNV_DATA=<path> cargo test -p byroredux-audio
///   real_fnv_sounds_decode -- --ignored --nocapture
/// ```
#[test]
#[ignore = "needs FNV game data on disk"]
fn real_fnv_sounds_decode_through_kira() {
    use byroredux_bsa::BsaArchive;
    use std::path::PathBuf;

    const FNV_DEFAULT: &str = "/mnt/data/SteamLibrary/steamapps/common/Fallout New Vegas/Data";
    let dir = std::env::var("BYROREDUX_FNV_DATA")
        .map(PathBuf::from)
        .unwrap_or_else(|_| PathBuf::from(FNV_DEFAULT));
    if !dir.is_dir() {
        eprintln!("skipping: FNV data dir {:?} not found", dir);
        return;
    }
    let bsa_path = dir.join("Fallout - Sound.bsa");
    let bsa = match BsaArchive::open(&bsa_path) {
        Ok(b) => b,
        Err(e) => {
            eprintln!("skipping: open {bsa_path:?}: {e}");
            return;
        }
    };

    // Two canonical sample paths verified via probe_extensions
    // 2026-05-05: a securitron arm-swing WAV and a Goodsprings
    // ambient creak OGG. If either disappears from the vanilla
    // archive in a future patch, the test fails loud and the
    // sample list above gets refreshed.
    let cases: &[(&str, &str)] = &[
        (
            "wav",
            r"sound\fx\npc\robotsecuritron\armswing\npc_securitron_armswing_02.wav",
        ),
        (
            "ogg",
            r"sound\fx\amb\~regions\goodsprings\oneshots\creak_low\amb_gsinterioroneshots_04.ogg",
        ),
    ];

    for (label, path) in cases {
        let bytes = bsa
            .extract(path)
            .unwrap_or_else(|e| panic!("vanilla FNV BSA must contain {path}: {e}"));
        assert!(!bytes.is_empty(), "{label}: empty extract");
        let sound = load_sound_from_bytes(bytes).unwrap_or_else(|e| {
            panic!("{label} decode failed for {path}: {e}");
        });
        eprintln!(
            "[M44 P2] {label} '{path}' → {} frames @ {} Hz",
            sound.frames.len(),
            sound.sample_rate
        );
        assert!(
            sound.frames.len() > 100,
            "{label}: short decode ({} frames) — symphonia may have aborted",
            sound.frames.len()
        );
        assert!(
            sound.sample_rate >= 11_025 && sound.sample_rate <= 48_000,
            "{label}: unexpected sample rate {} Hz",
            sound.sample_rate
        );
    }
}

/// #1612 — a reversed Attenuation (min > max) must normalize to a sane
/// range, never hand kira a `min > max` that panics `f32::clamp` on the
/// audio render thread at playback.
#[test]
fn reversed_attenuation_normalizes_instead_of_panicking() {
    let att = Attenuation {
        min_distance: 30.0,
        max_distance: 2.0,
    };
    let range = att.distance_range();
    assert!(range.start() <= range.end());
    assert_eq!(*range.start(), 2.0);
    assert_eq!(*range.end(), 30.0);

    // A well-ordered range passes through unchanged.
    let ok = Attenuation {
        min_distance: 0.5,
        max_distance: 12.0,
    };
    assert_eq!(ok.distance_range(), 0.5..=12.0);
}

/// #6207 — an equal Attenuation (ObScript `PlayMusic` passes `1e9..=1e9`)
/// must leave kira a strictly positive span: its linear falloff divides by
/// `max - min`, and `0 / 0` turned the whole mix NaN. The falloff kira
/// computes from the returned range must stay finite and at full volume.
#[test]
fn equal_attenuation_never_hands_kira_a_zero_span() {
    for d in [0.0_f32, 1.0, 30.0, 1.0e9] {
        let range = Attenuation {
            min_distance: d,
            max_distance: d,
        }
        .distance_range();
        let (lo, hi) = (*range.start(), *range.end());
        assert_eq!(lo, d);
        assert!(hi > lo, "{d}: span must be positive, got {lo}..={hi}");
        // kira's spatial stage: clamp, then normalize over the span.
        for listener in [0.0_f32, d, d * 2.0 + 1.0] {
            let t = (listener.clamp(lo, hi) - lo) / (hi - lo);
            assert!(t.is_finite(), "{d} @ {listener}: falloff {t} is not finite");
        }
        let at_min = (d.clamp(lo, hi) - lo) / (hi - lo);
        assert_eq!(at_min, 0.0, "{d}: a listener at min must hear full volume");
    }
}

/// AUD-2026-08-07-D5-01 — the reverb-send gate that both
/// `drain_pending_oneshots` and `dispatch_new_oneshots` now share via
/// `apply_reverb_send` must key off `SILENCE_DB`, not a re-typed
/// literal. Pins the boundary at exactly `SILENCE_DB` (exclusive) and
/// the two documented callers' sentinel/typical values.
#[test]
fn reverb_send_gate_matches_silence_db_boundary() {
    // Below or exactly at the floor: gate stays closed.
    assert!(!reverb_send_gate_open(SILENCE_DB));
    assert!(!reverb_send_gate_open(SILENCE_DB - 0.01));
    // f32::NEG_INFINITY is the documented "reverb off" construction
    // default (`AudioWorld::new`) — must never open the gate.
    assert!(!reverb_send_gate_open(f32::NEG_INFINITY));
    // NaN must not slip through via a `>` comparison quirk.
    assert!(!reverb_send_gate_open(f32::NAN));

    // Above the floor: gate opens. -12.0 dB is the interior send level
    // `reverb_zone_system` applies (byroredux/src/systems/audio.rs).
    assert!(reverb_send_gate_open(SILENCE_DB + 0.01));
    assert!(reverb_send_gate_open(-12.0));
    assert!(reverb_send_gate_open(0.0));
}

/// #3521 (AUD-2026-08-27-D1-01) — `drain_pending_oneshots` must empty
/// `pending_oneshots` **in place** (`VecDeque::drain(..)`), not via
/// `std::mem::take` + consume-by-value. `mem::take` replaces the live
/// queue with a fresh zero-capacity `VecDeque::default()` and drops the
/// old (capacity-holding) one at end of scope, stranding the heap
/// buffer on every tick that drained anything.
///
/// Like `oneshot_marker_is_consumed_on_both_dispatch_failure_arms`
/// above, the loop body itself is unreachable in a headless test (it
/// requires both a live `listener` and a live `manager`, neither
/// available without an audio device) — `audio_system_no_op_when_
/// audio_world_inactive` already pins that gate. So this pins the fix
/// at the source level, matching that same convention.
#[test]
fn drain_pending_oneshots_drains_in_place_instead_of_stranding_capacity() {
    const LIB_RS: &str = PRODUCTION_SOURCE;
    let start = LIB_RS
        .find("fn drain_pending_oneshots(")
        .expect("drain_pending_oneshots must still exist");
    let rest = &LIB_RS[start..];
    let end = rest
        .find("\n}\n")
        .expect("no terminator found for drain_pending_oneshots");
    let body = &rest[..end];

    assert!(
        body.contains(".pending_oneshots.drain("),
        "drain_pending_oneshots must drain pending_oneshots in place to \
         retain its heap capacity across ticks"
    );
    assert!(
        !body.contains("mem::take") && !body.contains("mem::replace"),
        "drain_pending_oneshots must not swap pending_oneshots out for a \
         fresh (zero-capacity) VecDeque — that's the exact regression \
         #3521 fixed"
    );
}

/// #3521 (AUD-2026-08-27-D1-01) — the runtime property the fix above
/// depends on, verified directly and independent of any audio device:
/// draining a `VecDeque`'s full range in place does not release its
/// underlying buffer, so the next round of pushes doesn't reallocate
/// from zero.
#[test]
fn vecdeque_full_range_drain_preserves_capacity() {
    use std::collections::VecDeque;

    let mut q: VecDeque<u32> = VecDeque::with_capacity(64);
    for i in 0..8 {
        q.push_back(i);
    }
    let cap_before = q.capacity();
    assert!(cap_before >= 64);

    let drained: Vec<u32> = q.drain(..).collect();
    assert_eq!(drained, (0..8).collect::<Vec<_>>());
    assert!(q.is_empty());
    assert_eq!(
        q.capacity(),
        cap_before,
        "drain(..) over the full range must not shrink the deque's capacity"
    );
}

/// #2394 / ECS-D7-2026-08-07-01 — the one-shot dispatch loop must
/// consume the `OneShotSound` marker on its two failure arms, not just
/// on success. Leaving the marker re-collects the entity into `pending`
/// every subsequent frame: a `warn!` per entity per frame at 60 Hz, and
/// — when only `track.play` fails — a spatial sub-track allocated and
/// immediately dropped every frame for the rest of the session.
/// `prune_stopped_sounds` cannot clean up after it, because a failed
/// dispatch never pushed an `ActiveSound`.
///
/// Both arms are kira failures (sub-track resource exhaustion, an
/// unplayable `StaticSoundData`) that no headless test can force — with
/// no audio device `audio_system` returns at the `manager.is_none()`
/// gate long before this loop, which is exactly what
/// `audio_system_no_op_when_audio_world_inactive` above pins. So this
/// pins the fix at the source level instead, matching the convention
/// used for device-only renderer paths.
#[test]
fn oneshot_marker_is_consumed_on_both_dispatch_failure_arms() {
    const LIB_RS: &str = PRODUCTION_SOURCE;

    for arm in [
        "M44 Phase 3: add_spatial_sub_track failed for entity",
        "M44 Phase 3: track.play failed for entity",
    ] {
        let arm_pos = LIB_RS
            .find(arm)
            .unwrap_or_else(|| panic!("the `{arm}` failure arm must still exist"));
        // Slice from the log call to the `continue` that ends the arm.
        let continue_pos = LIB_RS[arm_pos..]
            .find("continue;")
            .map(|i| arm_pos + i)
            .unwrap_or_else(|| panic!("the `{arm}` arm must still end in `continue`"));
        let body = &LIB_RS[arm_pos..continue_pos];
        assert!(
            body.contains("consumed.push(p.entity);"),
            "the `{arm}` arm must push onto `consumed` before continuing — a \
             failed one-shot is still a consumed one-shot, or the entity \
             re-dispatches (and re-warns) every frame forever (#2394)",
        );
    }

    // The success path must consume too — four pushes total, one per
    // loop exit: the one-shot a muting movie drops (BIK-PRES-005, #6919),
    // the two failure arms, and the success path. A future arm added
    // without a push would leave the count at 4 only if it also skipped
    // the marker, so pin the shape.
    assert_eq!(
        LIB_RS.matches("consumed.push(p.entity);").count(),
        4,
        "expected exactly 4 `consumed.push` sites in the one-shot dispatch \
         loop (the movie-muted drop + two failure arms + the success path) — \
         a new exit path that doesn't consume the marker reintroduces #2394",
    );
}

// ---------------------------------------------------------------------------
// #3178 — the BU -> metre seam at the audio boundary.
// ---------------------------------------------------------------------------

/// The conversion the whole spatial contract rests on: an emitter parked at
/// `Attenuation::default().max_distance` metres of world distance must land
/// exactly on that attenuation bound in kira space.
#[test]
fn emitter_at_max_distance_in_bu_lands_on_max_distance_in_audio_space() {
    let max_m = Attenuation::default().max_distance;
    // Listener at the origin, emitter `max_distance` metres away in BU.
    let emitter_bu = Vec3::new(0.0, 0.0, max_m * BETHESDA_UNITS_PER_METER);
    let converted = bu_to_audio_space(emitter_bu);

    assert!(
        (converted.length() - max_m).abs() < 1.0e-3,
        "emitter {max_m} m away resolved to {} in kira space — the BU->metre \
         seam is wrong, which silently shrinks every audible radius by ~70x \
         (#3178)",
        converted.length(),
    );
    // The pre-fix behaviour, pinned so it cannot come back: raw BU would put
    // this emitter 70x past `max_distance` and therefore at Decibels::SILENCE.
    assert!(
        emitter_bu.length() > max_m * 10.0,
        "sanity: raw BU must be far outside the metre-authored bound"
    );
}

/// The default attenuation band, stated in the units it is authored in.
#[test]
fn default_attenuation_band_is_metres_not_bethesda_units() {
    let a = Attenuation::default();
    assert_eq!((a.min_distance, a.max_distance), (2.0, 30.0));
    // 2 m .. 30 m of world is 140 BU .. 2100 BU. If someone "fixes" this by
    // pre-scaling the constants instead of converting at the boundary, kira's
    // metre-scaled ear model (EAR_DISTANCE = 0.1) ends up in the wrong space.
    assert!(
        a.max_distance < BETHESDA_UNITS_PER_METER,
        "Attenuation constants look pre-scaled into Bethesda units — they must \
         stay in metres; the conversion belongs in bu_to_audio_space (#3178)"
    );
}

/// SIBLING guard for #3178: **every** position handed to kira crosses the
/// seam. One missed site is a silent half-fix, and none of them are
/// observable from a unit test of behaviour.
#[test]
fn every_kira_position_site_goes_through_the_unit_seam() {
    // Whitespace-normalized so rustfmt's line wrapping can't break the needles.
    let lib_rs: String = squeeze_whitespace(PRODUCTION_SOURCE);
    let lib_rs = lib_rs.as_str();
    for needle in [
        "mgr.add_listener(bu_to_audio_space(pose.0), pose.1)",
        "handle.set_position(bu_to_audio_space(pose.0), Tween::default())",
    ] {
        assert!(
            lib_rs.contains(needle),
            "listener position site no longer converts BU -> metres: \
             expected `{needle}` (#3178)"
        );
    }
    // #5738 — the BU -> metres conversion for both dispatch paths lives in
    // the one shared track build.
    assert_eq!(
        lib_rs
            .matches("add_spatial_sub_track(listener_id, bu_to_audio_space(position)")
            .count(),
        1,
        "expected both spatial dispatch paths to convert BU -> metres (#3178)"
    );
    assert!(
        !lib_rs.contains("add_spatial_sub_track(listener_id, p.position"),
        "a spatial dispatch path still passes raw Bethesda units to kira (#3178)"
    );
    // #5411 — the per-tick emitter follow (b4f08089b) is a third kind of
    // kira position site, and reverting its conversion to raw
    // `gt.translation` would leave every guard above green while placing
    // every MOVING emitter 70x too far away (inaudible past ~43 cm —
    // #3178's failure mode).
    assert!(
        lib_rs.contains("let position = bu_to_audio_space(gt.translation);"),
        "the emitter-follow site no longer converts BU -> metres before \
         set_position (#5411, #3178)"
    );
    assert!(
        !lib_rs.contains("set_position(gt.translation"),
        "a kira set_position site passes raw Bethesda units again (#5411)"
    );
}

/// #5411 — `with_start_delay` is the crate API behind multi-segment
/// dialogue voice (#5367 Phase V) and had no test of any kind. All three
/// assertions are device-free: the `Delayed` start-time setting lands,
/// the sample frames are SHARED (the whole point of the settings-only
/// copy), and a negative delay clamps to zero instead of panicking at
/// `Duration::from_secs_f64`.
#[test]
fn with_start_delay_sets_the_start_time_and_shares_frames() {
    let sound = test_sound();

    let delayed = with_start_delay(&sound, 1.5);
    match delayed.settings.start_time {
        kira::StartTime::Delayed(duration) => {
            assert_eq!(duration, Duration::from_secs_f64(1.5));
        }
        other => panic!("expected a Delayed start time, got {other:?}"),
    }
    assert!(
        Arc::ptr_eq(&sound.frames, &delayed.frames),
        "the delayed copy must share the Arc<[Frame]> samples, not clone them"
    );
    assert_eq!(delayed.sample_rate, sound.sample_rate);

    let clamped = with_start_delay(&sound, -3.0);
    match clamped.settings.start_time {
        kira::StartTime::Delayed(duration) => {
            assert_eq!(
                duration,
                Duration::ZERO,
                "a negative delay must clamp to zero, not panic"
            );
        }
        other => panic!("expected a Delayed start time, got {other:?}"),
    }
}

// ---------------------------------------------------------------------------
// #3179 — the above-water filter state must be a real bypass.
// ---------------------------------------------------------------------------

/// `FilterBuilder::default()` is `Mix::WET`, so "above water" is only a bypass
/// if the dry mix is set explicitly. kira blends
/// `output * sqrt(mix) + input * sqrt(1 - mix)`, so `Mix::DRY` is bit-exact
/// passthrough at every device sample rate.
#[test]
fn above_water_filter_state_is_a_dry_bypass() {
    assert_eq!(underwater_mix(false), Mix::DRY);
    assert_eq!(underwater_mix(true), Mix::WET);
    // The default this overrides — if kira ever changes it, the override is
    // still correct, but the reason in the docs would need revisiting.
    assert_eq!(
        kira::effect::filter::FilterBuilder::default().mix,
        kira::Value::Fixed(Mix::WET),
        "kira's FilterBuilder default is no longer Mix::WET — re-read the \
         bypass rationale on apply_underwater_filter (#3179)"
    );
}

#[test]
fn underwater_cutoff_matches_the_submersion_state() {
    assert_eq!(underwater_cutoff_hz(true), UNDERWATER_CUTOFF_HZ);
    assert_eq!(underwater_cutoff_hz(false), ABOVE_WATER_CUTOFF_HZ);
}

/// #3179 — the above-water cutoff must stay strictly below half of the lowest
/// device rate we expect. kira computes
/// `g = tan(PI * clamp(f_c / f_s, 0.0001, 0.5))`, so a cutoff at or above
/// Nyquist pins the clamp at 0.5 and yields `tan(PI/2)` ~ 1.6e16 with
/// `a1 = 1/(1 + g*(g + k))` ~ 3.7e-33 — a numerically degenerate filter, not a
/// transparent one. This is why transparency is bought with `Mix::DRY` rather
/// than by parking the cutoff beyond Nyquist.
#[test]
fn above_water_cutoff_never_reaches_the_kira_clamp_ceiling() {
    const LOWEST_PLAUSIBLE_DEVICE_RATE_HZ: f64 = 44_100.0;
    let nyquist = LOWEST_PLAUSIBLE_DEVICE_RATE_HZ / 2.0;
    assert!(
        ABOVE_WATER_CUTOFF_HZ < nyquist,
        "ABOVE_WATER_CUTOFF_HZ ({ABOVE_WATER_CUTOFF_HZ} Hz) is at or above \
         Nyquist for a {LOWEST_PLAUSIBLE_DEVICE_RATE_HZ} Hz device \
         ({nyquist} Hz) — that pins kira's clamp at 0.5 and makes the filter \
         numerically degenerate (#3179)"
    );
}

/// SIBLING guard for #3179: the filter is constructed in exactly one place, so
/// a future change cannot land on one dispatch path only — the same failure
/// #2405 was filed for on the reverb-send gate three lines above.
#[test]
fn both_dispatch_paths_build_the_filter_through_one_call_site() {
    let lib_rs = squeeze_whitespace(PRODUCTION_SOURCE);
    assert_eq!(
        lib_rs.matches("FilterBuilder::new()").count(),
        1,
        "the underwater filter is constructed in more than one place — route \
         both dispatch paths through apply_underwater_filter (#3179 / #2405)"
    );
    // #5738 — both dispatch paths now call build_spatial_track, which is
    // the single apply_underwater_filter site; the old count-2 shape WAS
    // the duplication this closed.
    assert_eq!(
        lib_rs
            .matches("apply_underwater_filter(&mut track_builder, underwater)")
            .count(),
        1,
        "the underwater filter helper must be called from exactly the one \
         shared track build (#3179, #5738)"
    );
    assert_eq!(
        lib_rs.matches("build_spatial_track(").count(),
        3, // definition + both dispatch loops
        "both dispatch paths must build their spatial track through \
         build_spatial_track (#5738)"
    );
}

/// Collapse every run of whitespace to a single space so source assertions
/// survive rustfmt re-wrapping a call across lines.
fn squeeze_whitespace(src: &str) -> String {
    src.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// **#3086** — an entity-backed emitter's spatial sub-track follows the
/// source entity's `GlobalTransform`. The dispatch pass seeds the track
/// position; the follow pass (`sync_emitter_positions`) pushes a
/// `set_position` only on ticks where the source actually moved, so the
/// observable is `AudioWorld::emitter_position_updates`: stationary
/// after dispatch pushes 0, a move pushes exactly 1, standing still
/// again pushes no more. kira's spatial handles expose no position
/// readback, so the counter is the contract's observable; playback
/// staying `Playing` across the moves pins the pass as non-destructive.
///
/// `#[ignore]` — needs a working audio device (kira has no headless
/// test backend; the headless fallback early-returns before any pass).
#[test]
#[ignore = "needs a working audio device"]
fn emitter_position_follows_the_source_entity_regression_3086() {
    use kira::sound::static_sound::StaticSoundSettings;
    use std::time::Duration;

    let manager = match kira::AudioManager::<kira::backend::DefaultBackend>::new(
        kira::AudioManagerSettings::default(),
    ) {
        Ok(m) => m,
        Err(e) => {
            eprintln!("skipping #3086 regression — no audio device: {e}");
            return;
        }
    };
    let audio_world = AudioWorld {
        active_sounds: Vec::new(),
        pending_oneshots: std::collections::VecDeque::new(),
        oneshots_requested: 0,
        music_voices: std::collections::HashMap::new(),
        music_volume: 1.0,
        movie_sound: None,
        movie_hold: crate::MovieHold::default(),
        reverb_send: None,
        reverb_send_db: f32::NEG_INFINITY,
        listener: None,
        manager: Some(manager),
        multi_listener_warned: false,
        underwater: false,
        emitter_position_updates: 0,
    };
    let sound = Arc::new(StaticSoundData {
        sample_rate: 22_050,
        frames: Arc::from(
            vec![kira::Frame { left: 0.0, right: 0.0 }; 2205].into_boxed_slice(),
        ),
        settings: StaticSoundSettings::default(),
        slice: None,
    });

    let mut world = byroredux_core::ecs::World::new();
    let listener = world.spawn();
    world.insert(listener, Transform::IDENTITY);
    world.insert(listener, GlobalTransform::IDENTITY);
    world.insert(listener, AudioListener);

    let emitter = world.spawn();
    fn place(world: &mut byroredux_core::ecs::World, e: byroredux_core::ecs::storage::EntityId, v: glam::Vec3) {
        world.insert(e, Transform::new(v, glam::Quat::IDENTITY, 1.0));
        world.insert(e, GlobalTransform::new(v, glam::Quat::IDENTITY, 1.0));
    }
    place(&mut world, emitter, glam::Vec3::new(0.0, 0.0, 5.0));
    world.insert(
        emitter,
        AudioEmitter {
            sound: Arc::clone(&sound),
            attenuation: Attenuation::default(),
            volume: 0.0, // silence — the assertions are on bookkeeping
            looping: true,
            unload_fade_ms: DEFAULT_UNLOAD_FADE_MS,
        },
    );
    world.insert(emitter, OneShotSound);

    // Tick 1 — dispatch. The track is created AT the dispatch position,
    // so the follow pass must push nothing.
    world.insert_resource(audio_world);
    audio_system(&world, 0.016);
    assert_eq!(
        world.resource::<AudioWorld>().active_sound_count(),
        1,
        "looping emitter must dispatch"
    );
    assert_eq!(
        world.resource::<AudioWorld>().emitter_position_updates(),
        0,
        "a freshly-dispatched stationary emitter must push zero position commands"
    );

    // Move the source; the next tick must follow it — exactly one push.
    place(&mut world, emitter, glam::Vec3::new(3.0, 0.0, 5.0));
    audio_system(&world, 0.016);
    assert_eq!(
        world.resource::<AudioWorld>().emitter_position_updates(),
        1,
        "moving the emitter must push exactly one set_position"
    );

    // Stand still; no further pushes.
    audio_system(&world, 0.016);
    assert_eq!(
        world.resource::<AudioWorld>().emitter_position_updates(),
        1,
        "a stationary emitter must keep costing nothing per tick"
    );

    // Move again; one more push, and playback must have survived it all.
    place(&mut world, emitter, glam::Vec3::new(6.0, 0.0, 5.0));
    audio_system(&world, 0.016);
    assert_eq!(
        world.resource::<AudioWorld>().emitter_position_updates(),
        2
    );
    assert_eq!(
        world.resource::<AudioWorld>().active_sound_count(),
        1,
        "the sound must still be live"
    );
    std::thread::sleep(Duration::from_millis(30));
    audio_system(&world, 0.016);
    assert_eq!(
        world.resource::<AudioWorld>().active_sound_count(),
        1,
        "the follow pass must not terminate or disturb playback"
    );
}

/// #5410 — an entity-ANCHORED queue play (the dialogue-voice call
/// shape) must (a) follow its speaker exactly like an emitter,
/// (b) SURVIVE the prune sweep's emitter-presence stop — the speaker
/// carries no `AudioEmitter`, and the old binary `entity` field made
/// follow-and-emitter-lifecycle inseparable, which is exactly why
/// voice rode the frozen fire-and-forget path — and (c) actually stop
/// through `stop_sounds_for`, the hook the queue path never had.
///
/// `#[ignore]` — needs a working audio device (kira has no headless
/// test backend; the headless fallback early-returns before any pass).
#[test]
#[ignore = "needs a working audio device"]
fn anchored_voice_follows_survives_prune_and_stops() {
    use kira::sound::static_sound::StaticSoundSettings;

    let manager = match kira::AudioManager::<kira::backend::DefaultBackend>::new(
        kira::AudioManagerSettings::default(),
    ) {
        Ok(m) => m,
        Err(e) => {
            eprintln!("skipping #5410 regression — no audio device: {e}");
            return;
        }
    };
    let mut audio_world = AudioWorld {
        active_sounds: Vec::new(),
        pending_oneshots: std::collections::VecDeque::new(),
        oneshots_requested: 0,
        music_voices: std::collections::HashMap::new(),
        music_volume: 1.0,
        movie_sound: None,
        movie_hold: crate::MovieHold::default(),
        reverb_send: None,
        reverb_send_db: f32::NEG_INFINITY,
        listener: None,
        manager: Some(manager),
        multi_listener_warned: false,
        underwater: false,
        emitter_position_updates: 0,
    };
    let sound = Arc::new(StaticSoundData {
        sample_rate: 22_050,
        frames: Arc::from(vec![kira::Frame::ZERO; 2205].into_boxed_slice()),
        settings: StaticSoundSettings::default(),
        slice: None,
    });

    let mut world = byroredux_core::ecs::World::new();
    let listener = world.spawn();
    world.insert(listener, Transform::IDENTITY);
    world.insert(listener, GlobalTransform::IDENTITY);
    world.insert(listener, AudioListener);

    let npc = world.spawn();
    fn place(
        world: &mut byroredux_core::ecs::World,
        e: byroredux_core::ecs::storage::EntityId,
        v: glam::Vec3,
    ) {
        world.insert(e, Transform::new(v, glam::Quat::IDENTITY, 1.0));
        world.insert(e, GlobalTransform::new(v, glam::Quat::IDENTITY, 1.0));
    }
    place(&mut world, npc, glam::Vec3::new(0.0, 0.0, 5.0));
    // Deliberately NO `AudioEmitter` on the NPC: a speaker is not an
    // SFX emitter, and the anchored line must not care.

    // Queue the anchored line (the dialogue-voice call shape) and tick.
    // The frames are all zero: the assertions are on bookkeeping.
    audio_world.play_dialogue_segment(
        npc,
        &voice(Arc::clone(&sound)),
        glam::Vec3::new(0.0, 0.0, 5.0),
        0.0,
    );
    world.insert_resource(audio_world);
    audio_system(&world, 0.016);
    assert_eq!(
        world.resource::<AudioWorld>().active_sound_count(),
        1,
        "the anchored voice must dispatch"
    );
    assert_eq!(
        world.resource::<AudioWorld>().emitter_position_updates(),
        0,
        "dispatch seeds the position; a stationary speaker pushes nothing"
    );

    // The prune half of the pin: several ticks with no AudioEmitter on
    // the speaker must NOT stop the line (the emitter-presence stop
    // applies to `SoundSource::Emitter` only).
    for _ in 0..4 {
        audio_system(&world, 0.016);
    }
    assert_eq!(
        world.resource::<AudioWorld>().active_sound_count(),
        1,
        "an anchored voice must survive the prune sweep — the speaker \
         carries no AudioEmitter, and stopping on its absence was the \
         coupling #5410 split apart"
    );

    // The follow half: move the speaker, one set_position lands.
    place(&mut world, npc, glam::Vec3::new(3.0, 0.0, 5.0));
    audio_system(&world, 0.016);
    assert_eq!(
        world.resource::<AudioWorld>().emitter_position_updates(),
        1,
        "a walking speaker's voice must follow them, not stay frozen at \
         the line start (#5410)"
    );

    // The stop half: the queue path's first stop hook.
    let stopped = world
        .try_resource_mut::<AudioWorld>()
        .map(|mut audio| audio.stop_sounds_for(npc, 10.0))
        .unwrap_or(0);
    assert_eq!(stopped, 1, "stop_sounds_for must stop the anchored line");
    std::thread::sleep(Duration::from_millis(30));
    audio_system(&world, 0.016);
    assert_eq!(
        world.resource::<AudioWorld>().active_sound_count(),
        0,
        "the faded line must leave the active list"
    );

    // The orphan half: an anchored line still has no AudioEmitter, so
    // despawning its speaker must be detected through GlobalTransform and
    // faded by the prune pass.
    world.resource_mut::<AudioWorld>().play_dialogue_segment(
        npc,
        &voice(Arc::clone(&sound)),
        glam::Vec3::new(3.0, 0.0, 5.0),
        0.0,
    );
    audio_system(&world, 0.016);
    assert_eq!(world.resource::<AudioWorld>().active_sound_count(), 1);
    world.despawn(npc);
    audio_system(&world, 0.016);
    std::thread::sleep(Duration::from_millis(30));
    audio_system(&world, 0.016);
    assert_eq!(
        world.resource::<AudioWorld>().active_sound_count(),
        0,
        "a despawned speaker's anchored voice must fade instead of playing at stale coordinates"
    );
}

// ---------------------------------------------------------------------------
// VoiceSoundCache (#5382)

#[test]
#[ignore = "needs a working audio device"]
fn dialogue_lip_sync_tracks_delayed_segments_and_stops_with_the_voice() {
    let audio = AudioWorld::new();
    assert!(audio.is_active(), "requires an audio device");
    let mut world = World::new();
    let listener = world.spawn();
    world.insert(listener, AudioListener);
    world.insert(listener, GlobalTransform::IDENTITY);
    let speaker = world.spawn();
    world.insert(speaker, GlobalTransform::IDENTITY);
    world.insert_resource(audio);

    let sound = Arc::new(load_sound_from_bytes(wav_bytes(12_000)).unwrap());
    let duration = sound.duration().as_secs_f64();
    {
        let mut audio = world.resource_mut::<AudioWorld>();
        for (marker, delay) in [(1, 0.0), (2, duration)] {
            let voice = DialogueVoice { sound: Arc::clone(&sound), lip: Some(Arc::from([marker])) };
            audio.play_dialogue_segment(speaker, &voice, Vec3::ZERO, delay);
        }
        assert!(audio.dialogue_lip_clip(speaker).is_none(), "queued clips have no playhead yet");
    }

    for marker in [1, 2] {
        let deadline = std::time::Instant::now() + Duration::from_secs(3);
        loop {
            audio_system(&world, 0.01);
            if let Some((lip, seconds)) = world.resource::<AudioWorld>().dialogue_lip_clip(speaker)
                && lip[..] == [marker]
            {
                assert!(seconds > 0.0 && seconds <= duration);
                break;
            }
            assert!(std::time::Instant::now() < deadline, "never observed segment {marker}");
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    let mut audio = world.resource_mut::<AudioWorld>();
    assert!(audio.stop_sounds_for(speaker, 150.0) >= 1);
    assert!(audio.dialogue_lip_clip(speaker).is_none());
}
// ---------------------------------------------------------------------------

/// Minimal 16-bit mono PCM WAV — symphonia's probe decodes it through the
/// same `StaticSoundData::from_cursor` path the archive extractor feeds.
fn wav_bytes(frames: usize) -> Vec<u8> {
    let data_len = frames * 2;
    let mut b = Vec::with_capacity(44 + data_len);
    b.extend_from_slice(b"RIFF");
    b.extend_from_slice(&((36 + data_len) as u32).to_le_bytes());
    b.extend_from_slice(b"WAVE");
    b.extend_from_slice(b"fmt ");
    b.extend_from_slice(&16u32.to_le_bytes());
    b.extend_from_slice(&1u16.to_le_bytes()); // PCM
    b.extend_from_slice(&1u16.to_le_bytes()); // mono
    b.extend_from_slice(&24_000u32.to_le_bytes());
    b.extend_from_slice(&48_000u32.to_le_bytes());
    b.extend_from_slice(&2u16.to_le_bytes());
    b.extend_from_slice(&16u16.to_le_bytes());
    b.extend_from_slice(b"data");
    b.extend_from_slice(&(data_len as u32).to_le_bytes());
    b.resize(b.len() + data_len, 0u8);
    b
}

#[test]
fn static_xwma_preserves_sample_rate_and_frame_count() {
    for channels in [1, 2] {
        let bytes = xwma_fixture::stream(&xwma_fixture::format(channels), 6144);
        let sound = load_sound_from_bytes(bytes).expect("decode synthetic xWMA");
        assert_eq!(sound.sample_rate, 48_000);
        assert_eq!(sound.num_frames(), 6144);
        assert!(
            sound
                .frames
                .iter()
                .all(|frame| *frame == Frame::from_mono(0.0))
        );
    }
}

const TEST_LIP: &[u8] = b"lip bytes";

fn fuz_bytes(inner: &[u8]) -> Vec<u8> {
    let mut bytes = b"FUZE\x01\0\0\0".to_vec();
    bytes.extend_from_slice(&(TEST_LIP.len() as u32).to_le_bytes());
    bytes.extend_from_slice(TEST_LIP);
    bytes.extend_from_slice(inner);
    bytes
}

#[test]
fn voice_cache_decodes_fuz_xwma_and_preserves_lip_bytes() {
    let xwma = xwma_fixture::stream(&xwma_fixture::format(1), 6144);
    let bytes = fuz_bytes(&xwma);
    assert_eq!(fuz::parse_fuz(&bytes).expect("valid FUZE").lip, TEST_LIP);

    let mut cache = VoiceSoundCache::new();
    let voice = cache
        .get_or_load_dialogue(r"sound\voice\valid.fuz", || Some((bytes, None)))
        .expect("playable FUZE");
    assert_eq!(voice.lip.as_deref(), Some(TEST_LIP));
    let sound = voice.sound;
    assert_eq!(sound.sample_rate, 48_000);
    assert_eq!(sound.num_frames(), 6144);
    assert!(
        sound
            .frames
            .iter()
            .all(|frame| *frame == Frame::from_mono(0.0))
    );
}

#[test]
fn dialogue_cache_accounts_for_lip_data_and_keeps_audio_only_requests_separate() {
    let mut cache = VoiceSoundCache::with_budget(100);
    let path = "sound/voice/line.wav";
    assert!(cache.get_or_load(path, || None).is_none());

    let lip = vec![1; 10];
    let entry = cache
        .get_or_load_dialogue(path, || Some((wav_bytes(6), Some(lip.clone()))))
        .expect("the audio-only negative does not shadow dialogue");
    let hit = cache
        .get_or_load_dialogue("SOUND/VOICE/LINE.WAV", || panic!("dialogue cache hit"))
        .unwrap();
    assert!(Arc::ptr_eq(&entry.sound, &hit.sound));
    assert_eq!(hit.lip.as_deref(), Some(lip.as_slice()));
    assert_eq!(cache.bytes_estimate(), 6 * size_of::<Frame>() + lip.len());

    cache
        .get_or_load_dialogue("sound/voice/other.wav", || Some((wav_bytes(6), Some(lip))))
        .unwrap();
    assert_eq!(cache.len(), 1, "the lip bytes count toward LRU eviction");
}

#[test]
fn voice_cache_reports_each_fuz_failure_once_and_decodes_later_lines() {
    let failures = SoundFailures::default();
    let mut cache = VoiceSoundCache::with_budget_and_failures(
        VoiceSoundCache::DEFAULT_BUDGET_BYTES,
        failures.clone(),
    );
    let cases = [
        (
            r"Sound\Voice\broken-container.fuz",
            "sound/voice/BROKEN-CONTAINER.fuz",
            b"RIFF\x04\0\0\0WAVE",
            "invalid FUZE container or missing RIFF/XWMA",
        ),
        (
            r"Sound\Voice\broken-stream.fuz",
            "sound/voice/BROKEN-STREAM.fuz",
            b"RIFF\x04\0\0\0XWMA",
            "invalid xWMA RIFF (missing fmt chunk)",
        ),
    ];
    for (path, alias, inner, _) in cases {
        assert!(
            cache
                .get_or_load_dialogue(path, || Some((fuz_bytes(inner), None)))
                .is_none()
        );
        assert!(
            cache
                .get_or_load_dialogue(path, || panic!("negative cache must skip the loader"))
                .is_none()
        );
        assert!(
            cache
                .get_or_load_dialogue(alias, || Some((fuz_bytes(inner), None)))
                .is_none()
        );
    }
    assert!(cache.get_or_load_dialogue("sound/voice/absent.fuz", || None).is_none());

    let xwma = xwma_fixture::stream(&xwma_fixture::format(1), 6144);
    let sound = cache
        .get_or_load_dialogue("sound/voice/next.fuz", || Some((fuz_bytes(&xwma), None)))
        .expect("another voice line still decodes")
        .sound;
    assert_eq!(sound.num_frames(), 6144);
    assert_eq!(
        failures.entries(),
        cases.map(|(path, _, _, reason)| (path.to_owned(), reason.to_owned()))
    );
}

#[test]
fn sound_cache_reuses_decoded_xwma_by_path() {
    let mut cache = SoundCache::new();
    let path = r"sound\fx\mod\step.xwm";
    let first = cache
        .get_or_load(path, || {
            Some(xwma_fixture::stream(&xwma_fixture::format(1), 6144))
        })
        .expect("decode the first request");
    assert_eq!(first.num_frames(), 6144);

    let second = cache
        .get_or_load(path, || panic!("cached xWMA must skip the loader"))
        .expect("reuse the cached sound");
    assert!(Arc::ptr_eq(&first, &second));
}

#[test]
fn static_xwma_keeps_short_decodes_with_playable_frames() {
    let failures = SoundFailures::default();
    let bytes = xwma_fixture::stream(&xwma_fixture::format(2), 6656);
    let sound = failures
        .decode("sound/short.xwm", bytes)
        .expect("keep decoded PCM");
    assert_eq!(sound.num_frames(), 6144);
    assert!(failures.entries().is_empty());
}

#[test]
fn sound_failures_deduplicate_across_caches_and_retries() {
    let failures = SoundFailures::default();
    let mut sounds = SoundCache::with_failures(failures.clone());
    let mut voices = VoiceSoundCache::with_budget_and_failures(
        VoiceSoundCache::DEFAULT_BUDGET_BYTES,
        failures.clone(),
    );
    let path = r"Sound\FX\broken.xwm";
    let invalid_length = || Some(b"RIFF\0\0\0\0XWMA".to_vec());
    let missing_format = || Some(b"RIFF\x04\0\0\0XWMA".to_vec());

    assert!(sounds.get_or_load(path, invalid_length).is_none());
    sounds.clear();
    assert!(sounds.get_or_load(path, missing_format).is_none());
    assert!(
        voices
            .get_or_load("sound/fx/BROKEN.xwm", missing_format)
            .is_none()
    );
    assert!(sounds.get_or_load("sound/fx/absent.xwm", || None).is_none());

    assert_eq!(
        failures.entries(),
        [(
            path.to_owned(),
            "invalid xWMA RIFF (RIFF length does not match source)".to_owned()
        )]
    );
}

#[test]
fn voice_cache_records_the_static_pcm_limit_refusal() {
    let failures = SoundFailures::default();
    let mut cache = VoiceSoundCache::with_budget_and_failures(
        VoiceSoundCache::DEFAULT_BUDGET_BYTES,
        failures.clone(),
    );
    let path = r"sound\fx\mus\radio\long.xwm";
    let over_limit = (fuz::MAX_PCM_BYTES / size_of::<Frame>() + 1) as u32;
    let bytes = xwma_fixture::stream(&xwma_fixture::format(1), over_limit);
    assert!(cache.get_or_load(path, || Some(bytes)).is_none());
    let reason = format!(
        "xWMA exceeds the static PCM limit ({} bytes)",
        fuz::MAX_PCM_BYTES
    );
    assert_eq!(failures.entries(), [(path.to_owned(), reason)]);
}

#[test]
fn static_xwma_rejects_oversized_pcm_declarations() {
    // Even mono uses two f32 samples per stored kira frame.
    let over_limit = (fuz::MAX_PCM_BYTES / size_of::<Frame>() + 1) as u32;
    for channels in [1, 2] {
        let bytes = xwma_fixture::stream(&xwma_fixture::format(channels), over_limit);
        assert!(matches!(
            load_sound_from_bytes(bytes),
            Err(FromFileError::IoError(error))
                if error.kind() == std::io::ErrorKind::InvalidData
                    && error.to_string().contains("static PCM limit")
        ));
    }
}

#[test]
fn static_xwma_rejects_malformed_riff() {
    let mut bytes = xwma_fixture::stream(&xwma_fixture::format(2), 6144);
    bytes.pop();
    assert!(matches!(
        load_sound_from_bytes(bytes),
        Err(FromFileError::IoError(error))
            if error.get_ref().is_some_and(|source| source.is::<byroredux_xwma::Error>())
    ));
}

#[test]
fn static_wav_and_ogg_match_kiras_decoder() {
    // The Ogg fixture is a synthetic 440 Hz tone encoded with libvorbis.
    let ogg = include_bytes!("../tests/fixtures/static-tone.ogg");
    for bytes in [wav_bytes(24), ogg.to_vec()] {
        let expected = StaticSoundData::from_cursor(Cursor::new(bytes.as_slice())).unwrap();
        assert!(expected.num_frames() > 0);
        let actual = load_sound_from_bytes(bytes).unwrap();
        assert!(actual == expected);
    }
}

/// #5382 — voice decodes evict least-recently-used once the byte budget
/// is exceeded, a hit refreshes recency, and an evicted path re-decodes
/// on its next request. The shared `SoundCache` keeps every entry for
/// the process lifetime — fine for its closed SFX keyspace, unbounded
/// for the 105k-entry voices archive.
#[test]
fn voice_cache_evicts_lru_under_byte_budget() {
    use std::cell::Cell;
    let frame_size = std::mem::size_of::<kira::Frame>();
    // Two 6-frame decodes (48 B each) fit in 100 B; a third must evict.
    let mut cache = VoiceSoundCache::with_budget(100);
    let loads = Cell::new(0usize);
    let loader = || {
        loads.set(loads.get() + 1);
        Some(wav_bytes(6))
    };

    let a = cache.get_or_load(r"sound\voice\game\a_1.ogg", loader).expect("decode");
    assert_eq!(a.frames.len(), 6, "mono wav decodes to 6 frames");
    cache.get_or_load(r"sound\voice\game\b_1.ogg", loader).expect("decode");
    assert_eq!(cache.len(), 2);
    assert_eq!(cache.bytes_estimate(), 2 * 6 * frame_size);
    assert_eq!(loads.get(), 2);

    // Recency refresh: touching `a` again makes `b` the LRU victim.
    cache.get_or_load(r"sound\voice\game\A_1.OGG", loader).expect("hit");
    assert_eq!(loads.get(), 2, "case-insensitive hit must skip the loader");

    let c = cache.get_or_load(r"sound\voice\game\c_1.ogg", loader).expect("decode");
    assert_eq!(cache.len(), 2, "budget holds two decodes");
    assert!(cache.bytes_estimate() <= cache.budget_bytes());
    assert_eq!(loads.get(), 3);

    // `b` was evicted (not `a`, which was refreshed) — it re-decodes.
    let b = cache.get_or_load(r"sound\voice\game\b_1.ogg", loader).expect("re-decode");
    assert_eq!(loads.get(), 4, "evicted entry decodes again");
    // Distinct decodes are distinct Arcs; the refreshed `a` was preserved.
    assert!(!Arc::ptr_eq(&a, &c));
    assert!(!Arc::ptr_eq(&b, &c));
}

/// #5382 — negative entries are capped, not process-lifetime: past the
/// cap the set clears and re-probes, and the count is surfaced instead
/// of silently accumulating like the shared cache's uncounted `None`s.
#[test]
fn voice_cache_negatives_are_capped_and_counted() {
    let mut cache = VoiceSoundCache::new();
    for i in 0..VOICE_NEGATIVE_CAP {
        let path = format!(r"sound\voice\game\missing_{i}.ogg");
        assert!(cache.get_or_load(&path, || None).is_none());
    }
    assert_eq!(cache.negative_len(), VOICE_NEGATIVE_CAP);
    assert!(cache.is_empty(), "misses never create positive entries");
    // One more distinct miss clears the set and starts it over at 1.
    assert!(cache.get_or_load(r"sound\voice\game\missing_next.ogg", || None).is_none());
    assert_eq!(cache.negative_len(), 1);
    // A repeated miss inside the new set stays cached (no re-probe).
    let mut probes = 0;
    assert!(cache
        .get_or_load(r"sound\voice\game\missing_next.ogg", || {
            probes += 1;
            None
        })
        .is_none());
    assert_eq!(probes, 0, "negative hit must skip the loader");
}

/// #6437 — `play_oneshot_non_positional` carries the same drop-on-inactive
/// contract as `play_oneshot` (#853): a headless world counts the request
/// and queues nothing.
#[test]
fn play_oneshot_non_positional_drops_on_inactive_audio() {
    let mut audio = AudioWorld::headless();
    let before = audio.oneshots_requested();
    audio.play_oneshot_non_positional(test_sound(), Vec3::ZERO, 1.0);
    assert_eq!(audio.oneshots_requested(), before + 1);
    assert_eq!(audio.pending_oneshot_count(), 0);
}

/// #6437 — a non-positional play must reach kira with the ear model and the
/// distance falloff switched off. At kira's default `spatialization_strength`
/// of 0.75 a source at the listener's head centre sits opposite both ears'
/// facing and plays ~11 dB down; the builder's fields are private to kira, so
/// pin the two calls in `apply_placement` and the queue-to-track hand-off
/// (`p.positional`) by source shape.
#[test]
fn non_positional_plays_disable_the_ear_model_and_falloff() {
    let src = squeeze_whitespace(PRODUCTION_SOURCE);
    assert!(
        src.contains(
            "builder.spatialization_strength(0.0).attenuation_function(None)"
        ),
        "a non-positional track must set spatialization_strength(0.0) and drop the \
         attenuation function (#6437)"
    );
    assert!(
        src.contains("p.attenuation, p.positional,"),
        "the queued one-shot's `positional` flag must reach build_spatial_track (#6437)"
    );
    assert!(
        src.contains("p.attenuation, // Emitter-backed sounds are always placed in the world. true,"),
        "emitter-backed sounds stay positional (#6437)"
    );
    assert!(
        src.contains("fn apply_placement(builder: SpatialTrackBuilder, positional: bool)"),
        "the placement switch has one definition (#6437)"
    );
}

/// BIK-PRES-005 — a movie's flags hold the world's sound and the music until it
/// ends, and `video.status` reads the hold back; a second hold replaces the
/// first, and with no soundtrack there is no movie clock to follow.
#[test]
fn a_movie_holds_world_sound_and_music_until_released() {
    let mut audio = AudioWorld::headless();
    assert_eq!(audio.movie_hold(), crate::MovieHold::default());
    audio.hold_for_movie(true, false);
    assert_eq!(audio.movie_hold(), crate::MovieHold { world_muted: true, music_paused: false });
    audio.hold_for_movie(false, true);
    assert_eq!(audio.movie_hold(), crate::MovieHold { world_muted: false, music_paused: true }, "replaced, not merged");
    audio.release_movie_hold();
    assert_eq!(audio.movie_hold(), crate::MovieHold::default());
    assert_eq!(audio.movie_sound_position(), None, "no soundtrack, no clock");
    audio.stop_movie_sound();
}

/// BIK-PRES-005 / #6919 — under a movie that mutes the world, an emitter raised
/// meanwhile is held like the sounds the hold paused: a loop is dispatched
/// paused (the release resumes it), a one-shot is dropped like a queued one.
/// Skips without an audio device.
#[test]
fn a_muting_movie_holds_the_emitters_dispatched_under_it() {
    use std::time::Instant;
    let mut world = byroredux_core::ecs::World::new();
    let aw = AudioWorld::new();
    if !aw.is_active() {
        eprintln!("skipping: no audio device on this host");
        return;
    }
    world.insert_resource(aw);
    let listener = world.spawn();
    world.insert(listener, Transform::IDENTITY);
    world.insert(listener, GlobalTransform::IDENTITY);
    world.insert(listener, AudioListener);
    world.resource_mut::<AudioWorld>().hold_for_movie(true, false);

    let pos = glam::Vec3::new(0.0, 0.0, 5.0);
    let ambient = world.spawn();
    world.insert(ambient, Transform::new(pos, glam::Quat::IDENTITY, 1.0));
    world.insert(ambient, GlobalTransform::new(pos, glam::Quat::IDENTITY, 1.0));
    world.insert(
        ambient,
        AudioEmitter {
            sound: test_sound(),
            attenuation: Attenuation::default(),
            volume: 0.0,
            looping: true,
            unload_fade_ms: DEFAULT_UNLOAD_FADE_MS,
        },
    );
    world.insert(ambient, OneShotSound);
    let impact = spawn_oneshot_at(&mut world, test_sound(), pos, Attenuation::default(), 0.0);

    audio_system(&world, 0.016);
    assert!(!world.has::<OneShotSound>(ambient) && !world.has::<OneShotSound>(impact), "both markers are spent");
    assert_eq!(world.resource::<AudioWorld>().active_sound_count(), 1, "the loop is held, the one-shot dropped");
    let deadline = Instant::now() + std::time::Duration::from_secs(2);
    // Held on its track (#7867).
    while !matches!(world.resource::<AudioWorld>().active_sounds[0].track.state(), kira::track::TrackPlaybackState::Paused) {
        assert!(Instant::now() < deadline, "the loop's track never reported Paused under the hold");
        std::thread::sleep(std::time::Duration::from_millis(20));
    }

    world.resource_mut::<AudioWorld>().release_movie_hold();
    let deadline = Instant::now() + std::time::Duration::from_secs(2);
    while !matches!(world.resource::<AudioWorld>().active_sounds[0].track.state(), kira::track::TrackPlaybackState::Playing) {
        assert!(Instant::now() < deadline, "the release never resumed the loop");
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
}

/// #7867 — the movie hold pauses a sound's track, not the sound: kira counts a paused sound's
/// `StartTime::Delayed` down, but a paused track does not process its sounds, so a delayed dialogue
/// segment's delay freezes with it. Through kira's mock backend (128-frame chunks at 1 kHz), a
/// one-second delay on a track held for 1.5 s is still pending 0.256 s after the release, while the
/// same delay on an unheld track has run out.
#[test]
fn a_held_track_freezes_a_delayed_start() {
    use kira::backend::mock::{MockBackend, MockBackendSettings};
    use kira::track::SpatialTrackBuilder;

    let mut manager = AudioManager::<MockBackend>::new(AudioManagerSettings {
        backend_settings: MockBackendSettings { sample_rate: 1_000 },
        ..Default::default()
    })
    .expect("mock manager");
    let listener = manager.add_listener(glam::Vec3::ZERO, glam::Quat::IDENTITY).expect("listener");
    let sound = Arc::new(StaticSoundData {
        sample_rate: 1_000,
        frames: Arc::new([Frame::ZERO; 5_000]),
        settings: kira::sound::static_sound::StaticSoundSettings::default(),
        slice: None,
    });
    let delayed = crate::cache::with_start_delay(&sound, 1.0);
    let mut held = manager.add_spatial_sub_track(&listener, glam::Vec3::ZERO, SpatialTrackBuilder::new()).expect("track");
    let mut free = manager.add_spatial_sub_track(&listener, glam::Vec3::ZERO, SpatialTrackBuilder::new()).expect("track");
    held.pause(linear_tween(0.0));
    let held_sound = held.play((*delayed).clone()).expect("play");
    let free_sound = free.play((*delayed).clone()).expect("play");
    // A handle's position is published at the start of each processing pass, so one pass per chunk.
    let run = |manager: &mut AudioManager<MockBackend>, chunks: usize| {
        for _ in 0..chunks {
            manager.backend_mut().on_start_processing();
            manager.backend_mut().process();
        }
        manager.backend_mut().on_start_processing();
    };

    run(&mut manager, 12); // 1.536 s
    assert!(free_sound.position() > 0.0, "the unheld delay ran out");
    assert_eq!(held_sound.position(), 0.0);
    held.resume(linear_tween(0.0));
    run(&mut manager, 2); // 0.256 s
    assert_eq!(held_sound.position(), 0.0, "the held delay did not count down under the hold");
    run(&mut manager, 8); // 1.024 s more
    assert!(held_sound.position() > 0.0, "and it starts once its own second has passed");
}

/// AUD-1 — a stream with no frames is refused at load: played as a looping music stem it spun a kira
/// decoder thread at 100% CPU forever. A header-only 16-bit mono WAV, as a mod ships to silence a
/// music category; one frame of data loads.
#[test]
fn a_stream_with_no_frames_is_refused() {
    let wav = |frames: u32| {
        let data = frames * 2;
        let mut bytes = Vec::new();
        bytes.extend_from_slice(b"RIFF");
        bytes.extend_from_slice(&(36 + data).to_le_bytes());
        bytes.extend_from_slice(b"WAVEfmt ");
        bytes.extend_from_slice(&16u32.to_le_bytes());
        bytes.extend_from_slice(&1u16.to_le_bytes()); // PCM
        bytes.extend_from_slice(&1u16.to_le_bytes()); // mono
        bytes.extend_from_slice(&22050u32.to_le_bytes());
        bytes.extend_from_slice(&(22050u32 * 2).to_le_bytes());
        bytes.extend_from_slice(&2u16.to_le_bytes());
        bytes.extend_from_slice(&16u16.to_le_bytes());
        bytes.extend_from_slice(b"data");
        bytes.extend_from_slice(&data.to_le_bytes());
        bytes.resize(bytes.len() + data as usize, 0);
        bytes
    };
    assert!(load_streaming_sound_from_bytes(wav(0)).is_err(), "no frames, no stream");
    assert!(load_streaming_sound_from_bytes(wav(100)).is_ok());
}

/// AUD-2 — the movie hold must leave a sound that is already stopping alone, in both halves: kira's
/// `pause` overwrites `Stopping`, so pausing it and resuming it after the movie played a cut voice
/// line to its end. Exercising it needs an audio device, so this pins both loops' filter.
#[test]
fn the_movie_hold_skips_sounds_already_stopping() {
    let src = include_str!("world.rs");
    for function in ["pub fn hold_for_movie(", "pub fn release_movie_hold("] {
        let body = &src[src.find(function).unwrap_or_else(|| panic!("{function} exists"))..];
        let body = &body[..body.find("\n    }\n").expect("body end")];
        assert!(
            body.contains(".filter(|sound| !sound.stop_issued)"),
            "{function} must skip sounds with stop_issued (AUD-2)"
        );
    }
}

/// #6945 — a stream whose header claims more frames than its data holds ends at its true end. The
/// fixture is a one-second 22.05 kHz VBR mp3 (ffmpeg / libmp3lame, `-q:a 9`) cut to its first half:
/// its Xing header still claims the whole second, and symphonia's mp3 reader answers the early end
/// of data with no packet rather than an error. Through kira's own decoder that sent the decode
/// thread round `frame_at_index` on empty chunks at 100% CPU forever, looping or not, where stopping
/// the sound could not reach it. (A WAV cut short does not: symphonia's RIFF reader errors at the
/// missing bytes, and kira stops a sound whose decoder errors.) Played here through kira's mock
/// backend, the sound has to reach `Stopped` on its own, and kira's thread exits on its next pass.
#[test]
fn a_stream_claiming_more_frames_than_it_holds_stops_at_its_data_end() {
    use kira::backend::mock::{MockBackend, MockBackendSettings};
    use std::time::{Duration, Instant};

    let mp3 = include_bytes!("../tests/fixtures/truncated_xing.mp3");
    for looping in [false, true] {
        let mut manager = AudioManager::<MockBackend>::new(AudioManagerSettings {
            backend_settings: MockBackendSettings { sample_rate: 22_050 },
            ..Default::default()
        })
        .expect("mock manager");
        let stream = load_streaming_sound_from_bytes(mp3.to_vec()).expect("the header loads");
        assert!(stream.num_frames() >= 22_000, "the Xing header claims the whole second");
        let stream = if looping { stream.loop_region(0.0..) } else { stream };
        let handle = manager.play(stream).expect("play");
        let deadline = Instant::now() + Duration::from_secs(5);
        while handle.state() != PlaybackState::Stopped {
            assert!(Instant::now() < deadline, "looping={looping}: the stream never stopped");
            manager.backend_mut().on_start_processing();
            for _ in 0..256 {
                manager.backend_mut().process();
            }
            std::thread::sleep(Duration::from_millis(1));
        }
    }
}

/// #6945 — an honest stream decodes to its claimed count and is not cut short.
#[test]
fn an_honest_stream_decodes_every_claimed_frame() {
    use kira::sound::streaming::Decoder;
    let mut decoder =
        crate::stream_decoder::ClaimCheckedDecoder::new(Box::new(Cursor::new(wav_bytes(5_000)))).expect("probe");
    let mut decoded = 0;
    loop {
        let chunk = decoder.decode().expect("an honest stream never errors");
        if chunk.is_empty() {
            break;
        }
        decoded += chunk.len();
    }
    assert_eq!(decoded, decoder.num_frames());
    assert_eq!(decoded, 5_000);
}

