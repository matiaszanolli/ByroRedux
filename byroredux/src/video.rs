//! The movie player (PRD `bink-video-playback`, #6855): carries out the `PlayBink` requests scripts
//! raise (`byroredux_scripting::obscript_more::PendingVideos`) with the in-process Bink 1 decoder
//! (`byroredux_video`, BIK-DEC-005).
//!
//! A movie plays full-screen through the same overlay quad the loading cover and the HUD use, its
//! sound on the audio crate's movie slot, and holds the game still while it runs (`dt` is pinned to
//! 0.0 like the loading cover, BIK-PRES-002). Its mute and pause-music flags pause the world's sounds
//! and the music layers for its length (BIK-PRES-005). The picture follows the soundtrack's playback
//! position, so the two stay within a frame (BIK-PRES-003); a movie with no sound runs on the wall
//! clock. Escape ends an interruptable movie (BIK-PRES-004); so does `video.skip`, which the headless
//! gates drive (BIK-RPT-003). A movie the build cannot decode is reported Skipped and a missing or
//! damaged file Failed, never a stall (§3 outcomes). Design: `docs/engine/video-playback.md`.

use std::path::{Path, PathBuf};
use std::time::Instant;

use byroredux_core::ecs::{Resource, World};
use byroredux_renderer::VulkanContext;
use byroredux_scripting::obscript_more::{PendingVideos, VideoRequest};
use byroredux_video::{Movie, Playhead};

/// How a movie request ended (PRD §3).
#[derive(Debug, Clone, PartialEq)]
pub(crate) enum VideoOutcome {
    /// Every frame shown, or ended early by Escape / `video.skip` on an interruptable request.
    Played { ended_early: bool },
    /// This build has no decoder for its format (Bink 2, another Bink revision).
    Skipped(String),
    /// The file is missing, does not open, or a frame did not decode (BIK-DEC-004).
    Failed(String),
}

/// The movie being shown, as `video.status` reports it.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct PlayingVideo {
    pub(crate) request: VideoRequest,
    pub(crate) frame: u64,
    pub(crate) frames: u64,
    /// #7139 — why its sound is missing or ends before its picture (`Movie::soundtrack_problem`).
    pub(crate) soundtrack_problem: Option<String>,
}

/// What the player is doing and how the last request ended (BIK-RPT-001). `NOT_SAVED_BY_DESIGN`:
/// session telemetry, a load starts none.
#[derive(Debug, Default)]
pub(crate) struct VideoStatus {
    pub(crate) playing: Option<PlayingVideo>,
    pub(crate) last: Option<(String, VideoOutcome)>,
    /// #7139 — the last movie's soundtrack problem, beside its outcome: a movie whose sound never
    /// started or stopped early still ends `Played`.
    pub(crate) last_soundtrack_problem: Option<String>,
}

impl Resource for VideoStatus {}

/// Escape and `video.skip` raise `skip`; the player consumes it. `NOT_SAVED_BY_DESIGN`: consumed the
/// frame it is raised.
#[derive(Debug, Default)]
pub(crate) struct VideoControl {
    pub(crate) skip: bool,
}

impl Resource for VideoControl {}

struct Active {
    movie: Movie,
    request: VideoRequest,
    /// When the first frame was shown: the movie clock starts there, with its audio.
    started: Option<Instant>,
    /// How the movie ended on its own (the last frame passed, or a frame did not decode,
    /// BIK-DEC-004); the next `step` reports it.
    ended: Option<VideoOutcome>,
}

/// The movie player the app owns.
#[derive(Default)]
pub(crate) struct VideoPlayer {
    active: Option<Active>,
    /// The overlay texture frames are uploaded into, kept between movies.
    texture: Option<u32>,
    /// BIK-REQ-004 — the game's start sequence has been queued (or skipped) this run.
    start_sequence_done: bool,
}

/// BIK-REQ-004 — one game's start-sequence settings: the default INI the install ships, and the
/// compiled-in defaults of `sIntroSequence:General` and `sMainMenuMovieIntro:General`, read out of
/// each game's executable on 2026-11-13 (the setting object's default value precedes the pointer to
/// its name; `docs/engine/video-playback.md` §5). An INI key that is present, even empty, overrides
/// the compiled-in value.
struct StartSettings {
    intro_sequence: &'static str,
    main_menu_movie_intro: &'static str,
}

fn start_settings(game: byroredux_plugin::esm::reader::GameKind) -> Option<StartSettings> {
    use byroredux_plugin::esm::reader::GameKind;
    Some(match game {
        // Oblivion.exe; `Oblivion_default.ini` names the same four logos and the menu intro.
        GameKind::Oblivion => StartSettings {
            intro_sequence: "bethesda softworks HD720p.bik,2k games.bik,game studios.bik,Oblivion Legal.bik",
            main_menu_movie_intro: "Oblivion iv logo.bik",
        },
        // Fallout3.exe: every movie setting is empty; `Fallout_default.ini` (FO3 and FNV) leaves
        // `SIntroSequence` and `SMainMenuMovieIntro` empty too.
        GameKind::Fallout3NV => StartSettings { intro_sequence: "", main_menu_movie_intro: "" },
        // SkyrimSE.exe: `BGS_Logo.bik`; `Skyrim_Default.ini` names no movie.
        GameKind::Skyrim => StartSettings { intro_sequence: "BGS_Logo.bik", main_menu_movie_intro: "" },
        // Fallout4.exe: `GameIntro_V3_B.bk2`; the exe has no `sMainMenuMovieIntro`.
        GameKind::Fallout4 => StartSettings { intro_sequence: "GameIntro_V3_B.bk2", main_menu_movie_intro: "" },
        // Starfield.exe: `BGS_LOGO_1080p_BinkVersion.bk2`; no `sMainMenuMovieIntro`.
        GameKind::Starfield => StartSettings {
            intro_sequence: "BGS_LOGO_1080p_BinkVersion.bk2",
            main_menu_movie_intro: "",
        },
        // Fallout 76 is out of scope (BIK-NG-005).
        _ => return None,
    })
}

/// BIK-REQ-004 — the movies `game` plays at launch, in order: `sIntroSequence` (a comma- or
/// semicolon-separated list), then `sMainMenuMovieIntro`, each from the install's default INI when
/// it sets the key and the executable's compiled-in default otherwise. `ini_text` is that INI.
pub(crate) fn start_sequence(game: byroredux_plugin::esm::reader::GameKind, ini_text: Option<&str>) -> Vec<String> {
    let Some(settings) = start_settings(game) else {
        return Vec::new();
    };
    let setting = |key: &str, compiled: &str| ini_text.and_then(|text| crate::game_ini::ini_value(text, "General", key)).unwrap_or_else(|| compiled.to_string());
    let intro = setting("sIntroSequence", settings.intro_sequence);
    let menu = setting("sMainMenuMovieIntro", settings.main_menu_movie_intro);
    intro
        .split([',', ';'])
        .chain(std::iter::once(menu.as_str()))
        .map(str::trim)
        .filter(|file| !file.is_empty())
        .map(str::to_string)
        .collect()
}

/// BIK-REQ-004 (#6897) — the movie the original plays at a new game, if `game` has one: Oblivion's
/// `sOblivionIntro` (compiled-in `OblivionIntro.bik`; `Oblivion_default.ini` does not set it) and
/// Fallout 3's `sIntroMovie` (compiled-in empty; `Fallout_default.ini` sets `Fallout INTRO Vsk.bik`).
/// Both executables play it once, after the new-game starter and not at launch
/// (`docs/engine/video-playback.md` §5). An INI key that is present, even empty, overrides the
/// compiled-in value. `ini_text` is the install's default INI.
pub(crate) fn new_game_movie(game: byroredux_plugin::esm::reader::GameKind, ini_text: Option<&str>) -> Option<String> {
    use byroredux_plugin::esm::reader::GameKind;
    let (key, compiled) = match game {
        GameKind::Oblivion => ("sOblivionIntro", "OblivionIntro.bik"),
        GameKind::Fallout3NV => ("sIntroMovie", ""),
        _ => return None,
    };
    let value = ini_text.and_then(|text| crate::game_ini::ini_value(text, "General", key)).unwrap_or_else(|| compiled.to_string());
    let value = value.trim();
    (!value.is_empty()).then(|| value.to_string())
}

/// BIK-REQ-005 — whether this run plays the start sequence: not with `--skip-movies`, and not in a
/// benchmark (`--bench-frames`, which measures the world, as every headless gate does) unless
/// `--start-movies` asks for it.
pub(crate) fn start_movies_wanted(args: &[String]) -> bool {
    let has = |flag: &str| args.iter().any(|a| a == flag);
    !has("--skip-movies") && (!has("--bench-frames") || has("--start-movies"))
}

impl VideoPlayer {
    /// Whether a movie is on screen: the game is held still, input goes to the movie.
    pub(crate) fn active(&self) -> bool {
        self.active.is_some()
    }

    /// BIK-REQ-004 / BIK-REQ-005 — once a run, when the world is up (`ready`): queue the game's start
    /// sequence ahead of anything else, or log why it is skipped. Engine-started movies may be ended
    /// with Escape (an engine choice; the original's is not recorded) and hold the world like a
    /// muted, letterboxed `PlayBink`.
    pub(crate) fn queue_start_sequence(&mut self, world: &World, ready: bool) {
        if self.start_sequence_done || !ready {
            return;
        }
        let Some(game) = world.try_resource::<crate::cell_loader::LoadedCellIndex>().map(|index| index.0.game) else {
            return;
        };
        self.start_sequence_done = true;
        let args = crate::cli_args::effective_args();
        let ini = crate::game_ini::read_default_ini(&args, game);
        let movies = start_sequence(game, ini.as_deref());
        // #6897 — a new game also plays the game's new-game movie, after the start sequence. Fallout
        // 3 and New Vegas share a game kind and an INI, and New Vegas does not ship `sIntroMovie`'s
        // file (its VCG00 plays its own intro), so a file that is not installed is not queued.
        let new_game = crate::components::NewGameStart::active(world)
            .then(|| new_game_movie(game, ini.as_deref()))
            .flatten()
            .filter(|file| {
                let installed = movie_path(file).is_some();
                if !installed {
                    log::info!("video: new-game movie '{file}' is not installed; not queued");
                }
                installed
            });
        if movies.is_empty() && new_game.is_none() {
            return;
        }
        if !start_movies_wanted(&args) {
            log::info!(
                "video: start sequence skipped ({} movie(s); --skip-movies, or a benchmark without --start-movies)",
                movies.len() + usize::from(new_game.is_some())
            );
            return;
        }
        log::info!("video: start sequence {movies:?}, new-game movie {new_game:?}");
        if let Some(mut pending) = world.try_resource_mut::<PendingVideos>() {
            let requests = movies.into_iter().map(|file| (file, false)).chain(new_game.map(|file| (file, true))).map(|(file, new_game)| VideoRequest {
                file,
                interruptable: true,
                mute_audio: true,
                pause_music: true,
                letterbox: true,
                new_game,
            });
            let queued: Vec<VideoRequest> = requests.chain(pending.0.drain(..)).collect();
            pending.0 = queued;
        }
    }

    /// Raise a skip request (Escape pressed during a movie).
    pub(crate) fn request_skip(world: &World) {
        if let Some(mut control) = world.try_resource_mut::<VideoControl>() {
            control.skip = true;
        }
    }

    /// Once a frame: end the movie that finished or was skipped, then start the next queued request
    /// when idle. `window` is the swapchain extent the frames are decoded to fill.
    pub(crate) fn step(&mut self, world: &World, window: Option<(u32, u32)>) {
        let skipped = world.try_resource_mut::<VideoControl>().is_some_and(|mut control| std::mem::take(&mut control.skip));
        if let Some(active) = &self.active {
            if let Some(outcome) = active.ended.clone() {
                self.finish(world, outcome);
            } else if skipped && active.request.interruptable {
                self.finish(world, VideoOutcome::Played { ended_early: true });
            } else if skipped {
                log::info!("video: Escape ignored — '{}' is not interruptable", active.request.file);
            }
        }
        while self.active.is_none() {
            let Some(request) = world
                .try_resource_mut::<PendingVideos>()
                .and_then(|mut pending| (!pending.0.is_empty()).then(|| pending.0.remove(0)))
            else {
                break;
            };
            self.start(world, request, window);
        }
    }

    fn start(&mut self, world: &World, request: VideoRequest, window: Option<(u32, u32)>) {
        let note = |world: &World, outcome: VideoOutcome, request: &VideoRequest| {
            log::info!("video: '{}' {outcome:?}", request.file);
            if let Some(mut status) = world.try_resource_mut::<VideoStatus>() {
                status.last = Some((request.file.clone(), outcome));
                status.last_soundtrack_problem = None;
            }
        };
        let Some(window) = window else {
            return note(world, VideoOutcome::Skipped("there is no window to show it in".into()), &request);
        };
        let Some(path) = movie_path(&request.file) else {
            return note(world, VideoOutcome::Failed("the file is not under the data folder's Video".into()), &request);
        };
        let movie = match Movie::open(&path, window, request.letterbox) {
            Ok(movie) => movie,
            Err(byroredux_video::VideoError::Unsupported(reason)) => return note(world, VideoOutcome::Skipped(reason), &request),
            Err(error) => return note(world, VideoOutcome::Failed(error.to_string()), &request),
        };
        let info = movie.info();
        let frames = (info.duration_secs * info.fps).round().max(0.0) as u64;
        log::info!(
            "video: playing '{}' ({}x{} at {:.2} fps, {:.1} s, {} audio track(s), soundtrack={}) interruptable={} mute={} pause_music={} letterbox={} new_game={}",
            request.file,
            info.width,
            info.height,
            info.fps,
            info.duration_secs,
            info.audio_tracks,
            match (movie.audio_path().is_some(), movie.soundtrack_problem()) {
                (true, None) => "yes".to_owned(),
                (false, None) => "no".to_owned(),
                (has, Some(problem)) => format!("{} ({problem})", if has { "partial" } else { "no" }),
            },
            request.interruptable,
            request.mute_audio,
            request.pause_music,
            request.letterbox,
            request.new_game
        );
        if let Some(mut status) = world.try_resource_mut::<VideoStatus>() {
            let soundtrack_problem = movie.soundtrack_problem().map(str::to_owned);
            status.playing = Some(PlayingVideo { request: request.clone(), frame: 0, frames, soundtrack_problem });
        }
        // BIK-PRES-005 — the flags hold the world's sound and the music for the movie's length.
        if let Some(mut audio) = world.try_resource_mut::<byroredux_audio::AudioWorld>() {
            audio.hold_for_movie(request.mute_audio, request.pause_music);
        }
        self.active = Some(Active { movie, request, started: None, ended: None });
    }

    fn finish(&mut self, world: &World, outcome: VideoOutcome) {
        let Some(active) = self.active.take() else {
            return;
        };
        if let Some(mut audio) = world.try_resource_mut::<byroredux_audio::AudioWorld>() {
            audio.stop_movie_sound();
            audio.release_movie_hold();
        }
        log::info!("video: '{}' {outcome:?} after {} frame(s)", active.request.file, active.movie.frames_shown());
        if let Some(mut status) = world.try_resource_mut::<VideoStatus>() {
            status.playing = None;
            status.last = Some((active.request.file.clone(), outcome));
            status.last_soundtrack_problem = active.movie.soundtrack_problem().map(str::to_owned);
        }
    }

    /// Once a frame while drawing: the overlay texture to composite over the world, with the frame
    /// the movie clock wants uploaded into it. `None` when no movie is on screen.
    pub(crate) fn tick(&mut self, ctx: &mut VulkanContext, world: &World) -> Option<u32> {
        let Self { active, texture, .. } = self;
        let active = active.as_mut()?;
        let audio_path: Option<PathBuf> = if active.started.is_none() { active.movie.audio_path().map(Path::to_path_buf) } else { None };
        let (width, height) = active.movie.size();
        report_soundtrack_error(world, &active.movie);
        let elapsed = movie_clock(world, active.started);
        match active.movie.advance(elapsed) {
            Playhead::Waiting => *texture,
            Playhead::Finished => {
                active.ended = Some(VideoOutcome::Played { ended_early: false });
                *texture
            }
            Playhead::Failed(reason) => {
                active.ended = Some(VideoOutcome::Failed(reason.to_owned()));
                *texture
            }
            Playhead::Frame { index, pixels, new } => {
                if active.started.is_none() {
                    active.started = Some(Instant::now());
                    if let Some(path) = audio_path {
                        play_audio(world, &path);
                    }
                }
                if new {
                    let upload_ctx = byroredux_renderer::upload_ctx!(ctx);
                    let uploaded = match *texture {
                        Some(handle) => ctx.texture_registry.update_rgba(upload_ctx, handle, width, height, pixels).map(|()| handle),
                        None => ctx.texture_registry.register_rgba(upload_ctx, width, height, pixels),
                    };
                    match uploaded {
                        Ok(handle) => *texture = Some(handle),
                        Err(error) => log::error!("video: frame {index} upload failed: {error:#}"),
                    }
                    if let Some(mut status) = world.try_resource_mut::<VideoStatus>()
                        && let Some(playing) = &mut status.playing {
                            playing.frame = index;
                        }
                }
                *texture
            }
        }
    }
}

/// BIK-PRES-003 — the movie's clock: its soundtrack's playback position while one plays, so the
/// frame shown is the one the sound is at; the wall clock since the first frame otherwise (no sound
/// in the file, no audio device, or the soundtrack shorter than the picture).
fn movie_clock(world: &World, started: Option<Instant>) -> f64 {
    let Some(started) = started else {
        return 0.0;
    };
    world
        .try_resource::<byroredux_audio::AudioWorld>()
        .and_then(|audio| audio.movie_sound_position())
        .unwrap_or_else(|| started.elapsed().as_secs_f64())
}

/// #7827 — a soundtrack that stopped on a decode error: reported once (`snd.failed`) and shown by
/// `video.status`; the picture goes on by the wall clock.
fn report_soundtrack_error(world: &World, movie: &Movie) {
    let Some(error) = world.try_resource_mut::<byroredux_audio::AudioWorld>().and_then(|mut audio| audio.take_movie_sound_error())
    else {
        return;
    };
    let path = movie.audio_path().map_or_else(|| "movie soundtrack".to_owned(), |path| path.display().to_string());
    match world.try_resource::<byroredux_audio::SoundFailures>() {
        Some(failures) => failures.record(&path, &error),
        None => log::warn!("video: '{path}' stopped on a decode error: {error}"),
    }
    if let Some(mut status) = world.try_resource_mut::<VideoStatus>()
        && let Some(playing) = &mut status.playing
    {
        playing.soundtrack_problem = Some(format!("the soundtrack stopped on a decode error: {error}"));
    }
}

/// The movie's soundtrack on the audio crate's movie slot, from the start.
fn play_audio(world: &World, wav: &Path) {
    match byroredux_audio::load_streaming_sound_from_file(wav) {
        Ok(sound) => {
            if let Some(mut audio) = world.try_resource_mut::<byroredux_audio::AudioWorld>() {
                audio.play_movie_sound(sound);
            }
        }
        Err(error) => log::warn!("video: its soundtrack could not be opened: {error}"),
    }
}

/// `file` under an active root's `Video`, highest priority first. One leading `..\` climbs out of
/// `Video` into that root (the GECK's `PlayBink "..\sound\videos\x.bik"`). The shared path resolver
/// rejects traversal beyond it (INC4-3).
fn movie_path(file: &str) -> Option<PathBuf> {
    resolve_movie(&crate::cli_args::effective_args(), file)
}

fn resolve_movie(args: &[String], file: &str) -> Option<PathBuf> {
    let roots = crate::asset_provider::loose_dirs(args);
    roots.iter()
        .rev()
        .find_map(|root| resolve_under(root, file))
        .or_else(|| {
            let data = crate::asset_provider::game_data_dir(args)?;
            if roots.contains(&data) { return None; }
            resolve_under(&data, file)
        })
}

fn resolve_under(data_root: &Path, file: &str) -> Option<PathBuf> {
    use byroredux_core::paths::{find_entry_ci, find_path_ci};

    let path = match file.strip_prefix("..\\").or_else(|| file.strip_prefix("../")) {
        Some(rest) => find_path_ci(data_root, rest),
        None => find_path_ci(&find_entry_ci(data_root, "Video", Path::is_dir)?, file),
    };
    // The shared resolver rejects any further `..` path component.
    path.filter(|path| path.is_file())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn movies_layer_mod_roots_over_the_install_with_a_mod_session_plugin() {
        let tmp = tempfile::tempdir().unwrap();
        let data = tmp.path().join("Game/Data");
        let quest = tmp.path().join("QuestMod");
        let movies = tmp.path().join("MoviesMod");
        for root in [&data, &quest, &movies] {
            std::fs::create_dir_all(root.join("VIDEO")).unwrap();
            std::fs::write(root.join("VIDEO/Intro.bik"), b"intro").unwrap();
        }
        std::fs::write(data.join("VIDEO/Vanilla.bik"), b"vanilla").unwrap();
        let mut args = vec![
            "--master".to_owned(), data.join("Skyrim.esm").display().to_string(),
            "--esm".to_owned(), quest.join("QuestMod.esp").display().to_string(),
        ];
        assert_eq!(resolve_movie(&args, "intro.bik"), Some(quest.join("VIDEO/Intro.bik")));
        assert_eq!(resolve_movie(&args, "vanilla.bik"), Some(data.join("VIDEO/Vanilla.bik")));
        for root in [&data, &quest, &movies] {
            args.extend(["--loose-root".to_owned(), root.display().to_string()]);
        }
        assert_eq!(resolve_movie(&args, "intro.bik"), Some(movies.join("VIDEO/Intro.bik")));
        assert_eq!(resolve_movie(&args, "vanilla.bik"), Some(data.join("VIDEO/Vanilla.bik")));
        assert_eq!(resolve_movie(&args, "..\\..\\intro.bik"), None);
    }

    /// The GECK's `PlayBink` paths: relative to `Video`, any case, and `..\` out of it.
    #[test]
    fn a_movie_resolves_under_video_in_any_case_and_a_dotdot_climbs_out() {
        let dir = tempfile::tempdir().unwrap();
        let resolve = |file| resolve_under(dir.path(), file);
        let video = dir.path().join("Video");
        std::fs::create_dir_all(video.join("Mymod")).unwrap();
        std::fs::create_dir_all(dir.path().join("sound").join("videos")).unwrap();
        std::fs::write(video.join("FNVIntro.bik"), b"x").unwrap();
        std::fs::write(video.join("Mymod").join("MyNew.bik"), b"x").unwrap();
        std::fs::write(dir.path().join("sound").join("videos").join("Other.bik"), b"x").unwrap();

        assert_eq!(resolve("fnvintro.BIK"), Some(video.join("FNVIntro.bik")));
        assert_eq!(resolve("Mymod\\MyNew.bik"), Some(video.join("Mymod").join("MyNew.bik")));
        assert_eq!(resolve("..\\sound\\videos\\Other.bik"), Some(dir.path().join("sound").join("videos").join("Other.bik")));
        assert_eq!(resolve("Missing.bik"), None);
        assert_eq!(resolve("Mymod"), None, "a folder is no movie");
        // INC4-3: a script's path never leaves the data folder.
        std::fs::write(dir.path().join("secret.bik"), b"x").unwrap();
        assert_eq!(resolve("..\\..\\secret.bik"), None, "one `..` at most");
        assert_eq!(resolve("Mymod\\..\\..\\secret.bik"), None, "no `..` inside the path");
        assert_eq!(resolve("..\\secret.bik"), Some(dir.path().join("secret.bik")), "the data folder itself is in reach");
        // #7142: nor a drive prefix or any `:`, which on Windows re-roots the walk. Each target
        // exists here under that literal name, so only the component rule refuses it on any host.
        #[cfg(unix)]
        {
            std::fs::create_dir_all(video.join("C:")).unwrap();
            for name in ["C:/x.bik", "D:x.bik", "x.bik:stream"] {
                std::fs::write(video.join(name), b"x").unwrap();
            }
        }
        for path in ["C:\\x.bik", "C:/x.bik", "D:x.bik", "x.bik:stream", "Mymod\\C:\\x.bik"] {
            assert_eq!(resolve(path), None, "{path:?}");
        }
    }

    /// A request with nothing to decode it is reported and dropped; one that cannot start never
    /// leaves the player holding the game.
    #[test]
    fn a_request_without_a_window_is_skipped_and_reported() {
        let mut world = World::new();
        world.insert_resource(PendingVideos(vec![VideoRequest {
            file: "FNVIntro.bik".into(),
            interruptable: true,
            mute_audio: true,
            pause_music: false,
            letterbox: true,
            new_game: false,
        }]));
        world.insert_resource(VideoStatus::default());
        world.insert_resource(VideoControl::default());
        let mut player = VideoPlayer::default();
        player.step(&world, None);
        assert!(!player.active(), "nothing to hold the game for");
        assert!(world.resource::<PendingVideos>().0.is_empty(), "the request was consumed");
        let status = world.resource::<VideoStatus>();
        assert_eq!(status.last.as_ref().map(|(file, _)| file.as_str()), Some("FNVIntro.bik"));
        assert!(matches!(status.last, Some((_, VideoOutcome::Skipped(_)))));
    }

    /// Escape only ends an interruptable movie, and a skip raised with no movie is not left armed.
    #[test]
    fn a_skip_ends_only_an_interruptable_movie_and_is_always_consumed() {
        let mut world = World::new();
        world.insert_resource(PendingVideos::default());
        world.insert_resource(VideoStatus::default());
        world.insert_resource(VideoControl { skip: true });
        let mut player = VideoPlayer::default();
        player.step(&world, Some((64, 48)));
        assert!(!world.resource::<VideoControl>().skip, "a stray skip does not wait for the next movie");

        let request = |interruptable| VideoRequest { file: "x.bik".into(), interruptable, mute_audio: true, pause_music: true, letterbox: true, new_game: false };
        let frames = || Movie::from_frames(byroredux_video::MovieInfo { width: 2, height: 2, fps: 10.0, duration_secs: 1.0, audio_tracks: 0 }, (2, 2), vec![vec![0; 16]]);
        for (interruptable, ends) in [(false, false), (true, true)] {
            player.active = Some(Active { movie: frames(), request: request(interruptable), started: None, ended: None });
            world.resource_mut::<VideoControl>().skip = true;
            player.step(&world, Some((64, 48)));
            assert_eq!(player.active(), !ends, "interruptable={interruptable}");
        }
        assert!(matches!(world.resource::<VideoStatus>().last, Some((_, VideoOutcome::Played { ended_early: true }))));
    }

    /// BIK-DEC-004 — a movie whose frame did not decode is reported Failed with the decoder's reason,
    /// not Played: the playhead's verdict reaches `video.status` through the next `step`.
    #[test]
    fn a_frame_that_does_not_decode_is_reported_failed() {
        let mut world = World::new();
        world.insert_resource(PendingVideos::default());
        world.insert_resource(VideoStatus::default());
        world.insert_resource(VideoControl::default());
        let info = byroredux_video::MovieInfo { width: 2, height: 2, fps: 10.0, duration_secs: 1.0, audio_tracks: 0 };
        let reason = "x.bik: frame 1 does not decode: bad block";
        let mut movie = Movie::failing_after(info, (2, 2), vec![vec![0; 16]], reason);
        let ended = match movie.advance(0.15) {
            Playhead::Failed(reason) => Some(VideoOutcome::Failed(reason.to_owned())),
            other => panic!("expected the decode failure, got {other:?}"),
        };
        let request = VideoRequest { file: "x.bik".into(), interruptable: false, mute_audio: true, pause_music: true, letterbox: true, new_game: false };
        let mut player = VideoPlayer { active: Some(Active { movie, request, started: None, ended }), ..Default::default() };
        player.step(&world, Some((64, 48)));
        assert!(!player.active());
        assert_eq!(world.resource::<VideoStatus>().last, Some(("x.bik".to_string(), VideoOutcome::Failed(reason.to_string()))));
    }

    /// BIK-REQ-004 — the start sequence comes from the shipped default INI where it sets the key
    /// (even to nothing) and from the executable's compiled-in default otherwise: Oblivion's four
    /// logos then its menu intro, Skyrim's logo, nothing on Fallout 3 / New Vegas.
    #[test]
    fn the_start_sequence_reads_the_default_ini_over_the_compiled_in_settings() {
        use byroredux_plugin::esm::reader::GameKind;
        let oblivion_ini = "[General]\nSMainMenuMovieIntro=Oblivion iv logo.bik\nSIntroSequence=bethesda softworks HD720p.bik,2k games.bik,game studios.bik,Oblivion Legal.bik\n";
        assert_eq!(
            start_sequence(GameKind::Oblivion, Some(oblivion_ini)),
            ["bethesda softworks HD720p.bik", "2k games.bik", "game studios.bik", "Oblivion Legal.bik", "Oblivion iv logo.bik"]
        );
        assert_eq!(start_sequence(GameKind::Oblivion, None).len(), 5, "the exe defaults agree");
        assert_eq!(start_sequence(GameKind::Skyrim, Some("[Display]\nfGamma=1\n")), ["BGS_Logo.bik"], "no key: the exe default");
        assert!(start_sequence(GameKind::Skyrim, Some("[General]\nsIntroSequence=\n")).is_empty(), "set to nothing: none");
        assert!(start_sequence(GameKind::Fallout3NV, Some("[General]\nSIntroSequence=\nsIntroMovie=Fallout INTRO Vsk.bik\n")).is_empty());
        assert_eq!(start_sequence(GameKind::Fallout4, None), ["GameIntro_V3_B.bk2"]);
        assert_eq!(start_sequence(GameKind::Starfield, None), ["BGS_LOGO_1080p_BinkVersion.bk2"]);
    }

    /// BIK-REQ-004 (#6897) — Oblivion's new-game movie is its compiled-in `sOblivionIntro`, Fallout 3's
    /// is `sIntroMovie` from the shipped INI (empty compiled-in), and the other games have none.
    #[test]
    fn the_new_game_movie_comes_from_the_setting_the_executable_reads() {
        use byroredux_plugin::esm::reader::GameKind;
        assert_eq!(new_game_movie(GameKind::Oblivion, None).as_deref(), Some("OblivionIntro.bik"));
        assert_eq!(new_game_movie(GameKind::Oblivion, Some("[General]\nSIntroSequence=\n")).as_deref(), Some("OblivionIntro.bik"));
        assert_eq!(new_game_movie(GameKind::Oblivion, Some("[General]\nsOblivionIntro=Mine.bik\n")).as_deref(), Some("Mine.bik"));
        assert_eq!(new_game_movie(GameKind::Oblivion, Some("[General]\nsOblivionIntro=\n")), None, "set to nothing: none");
        assert_eq!(new_game_movie(GameKind::Fallout3NV, None), None, "compiled-in empty");
        let fallout = "[General]\nsIntroMovie=Fallout INTRO Vsk.bik\n";
        assert_eq!(new_game_movie(GameKind::Fallout3NV, Some(fallout)).as_deref(), Some("Fallout INTRO Vsk.bik"));
        assert_eq!(new_game_movie(GameKind::Skyrim, Some(fallout)), None);
        assert_eq!(new_game_movie(GameKind::Fallout4, None), None);
    }

    /// BIK-REQ-005 — `--skip-movies` skips the start sequence; a benchmark skips it unless
    /// `--start-movies` asks for it.
    #[test]
    fn the_start_sequence_honours_the_skip_flags() {
        let args = |list: &[&str]| list.iter().map(|a| a.to_string()).collect::<Vec<_>>();
        assert!(start_movies_wanted(&args(&["byroredux", "--esm", "x.esm"])));
        assert!(!start_movies_wanted(&args(&["byroredux", "--skip-movies"])));
        assert!(!start_movies_wanted(&args(&["byroredux", "--bench-frames", "30"])));
        assert!(start_movies_wanted(&args(&["byroredux", "--bench-frames", "30", "--start-movies"])));
        assert!(!start_movies_wanted(&args(&["byroredux", "--bench-frames", "30", "--start-movies", "--skip-movies"])));
    }
}
