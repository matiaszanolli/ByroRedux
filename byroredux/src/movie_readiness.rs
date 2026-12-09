//! #7861 — the bounded wait a Scaleform menu driver gives its movie before it falls back.
//!
//! A movie that loads may still never expose the clip its driver feeds: an interface override
//! whose clip paths differ, or a movie Ruffle cannot run. A driver that only queued its feed would
//! then leave an unfed (or, for a message box, unanswerable) menu up for the movie's life. Each
//! driver waits at most [`READY_FRAMES`] frames for its clip and then hands the menu to its fallback
//! surface: the Skyrim item list and the Fallout 4 container lists (their own feed is the probe),
//! and the dialogue and message box movies (their root clip, through [`MovieWait`]). The rest,
//! loading and console drivers bound by attempts instead.

use byroredux_ui::{PathOp, PathOutcome, UiLayer, WhenAbsent};

/// Frames a driver waits for its movie's clip before it falls back (two seconds at 60 fps).
pub(crate) const READY_FRAMES: u16 = 120;

/// Where a movie's wait stands this frame.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Readiness {
    /// The clip exists: feed it.
    Ready,
    /// Not yet: feed nothing, ask again next frame.
    Waiting,
    /// The bound passed without the clip: fall back.
    TimedOut,
}

/// One movie's wait for its root clip; once found it stays ready.
#[derive(Debug, Default)]
pub(crate) struct MovieWait {
    ready: bool,
    frames: u16,
}

impl MovieWait {
    /// Ask whether the clip at `root` exists yet, counting this frame against the bound.
    pub(crate) fn poll(&mut self, layer: &mut UiLayer, root: &str) -> Readiness {
        if self.ready {
            return Readiness::Ready;
        }
        let found = matches!(layer.path_op(PathOp::Get(root.to_owned()), WhenAbsent::Refuse), PathOutcome::Found(_));
        self.observe(found)
    }

    fn observe(&mut self, found: bool) -> Readiness {
        if found {
            self.ready = true;
        }
        if self.ready {
            return Readiness::Ready;
        }
        self.frames = self.frames.saturating_add(1);
        if self.frames >= READY_FRAMES { Readiness::TimedOut } else { Readiness::Waiting }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_movie_that_never_shows_its_clip_times_out_at_the_bound() {
        let mut wait = MovieWait::default();
        for _ in 1..READY_FRAMES {
            assert_eq!(wait.observe(false), Readiness::Waiting);
        }
        assert_eq!(wait.observe(false), Readiness::TimedOut);
    }

    #[test]
    fn a_clip_that_appears_in_time_stays_ready() {
        let mut wait = MovieWait::default();
        for _ in 0..10 {
            assert_eq!(wait.observe(false), Readiness::Waiting);
        }
        assert_eq!(wait.observe(true), Readiness::Ready);
        for _ in 0..(READY_FRAMES * 2) {
            assert_eq!(wait.observe(false), Readiness::Ready, "found once is ready for good");
        }
    }

    fn body<'a>(src: &'a str, function: &str) -> &'a str {
        let start = src.split(function).nth(1).unwrap_or_else(|| panic!("{function}"));
        start.split("\n    }\n").next().unwrap()
    }

    /// The drivers' fallbacks on a timed-out wait. Tests have no movie stack, so the wiring is
    /// pinned in the source: the dialogue and message box movies move their menu to the native
    /// page and stay off for the session (their open skips an unready movie), and a Fallout 4
    /// container whose lists never appeared takes everything.
    #[test]
    fn a_timed_out_movie_hands_its_menu_to_the_fallback() {
        let main = include_str!("main.rs");
        let drivers = include_str!("menu_drivers.rs");
        assert!(body(main, "fn step_dialogue_movie(").contains("self.abandon_dialogue_movie()"));
        assert!(body(main, "fn abandon_dialogue_movie(").contains("self.open_dialogue_menu()"));
        assert!(body(main, "fn open_dialogue_movie(").contains("unready_movies.contains"));
        assert!(body(drivers, "fn step_message_box(").contains("self.abandon_message_box_movie()"));
        assert!(body(drivers, "fn abandon_message_box_movie(").contains("self.open_native_message_box()"));
        assert!(body(drivers, "fn open_message_box_movie(").contains("unready_movies.contains"));
        let container = body(include_str!("scaleform_fo4_container.rs"), "fn step_fo4_container(");
        let timeout = container.split("READY_FRAMES").nth(1).expect("the container's bound");
        assert!(timeout.contains("transfer_loot(&self.world, player, source, LootSelection::All)"));
    }
}
