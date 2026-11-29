//! Request a loaded music type for a playback check and inspect the controller's status.

use super::shared::*;
use byroredux_scripting::obscript_more::{MusicTracks, PendingMusic};

/// `music.play <formid>` sends a loaded MUSC to the regular scripted music layer.
pub(crate) struct MusicPlayCommand;

impl ConsoleCommand for MusicPlayCommand {
    fn name(&self) -> &str {
        "music.play"
    }

    fn description(&self) -> &str {
        "Play a loaded MUSC record on the active audio device: music.play <formid>"
    }

    fn execute(&self, world: &World, args: &str) -> CommandOutput {
        let Some(form) = parse_console_form_id(args.trim()) else {
            return CommandOutput::error("usage: music.play <formid>");
        };
        if !world.try_resource::<byroredux_audio::AudioWorld>().is_some_and(|audio| audio.is_active()) {
            return CommandOutput::error("music.play requires an active audio device");
        }
        let Some(track) = world.try_resource::<MusicTracks>().and_then(|tracks| tracks.by_form(form).cloned()) else {
            return CommandOutput::error(format!("music.play: {form:#010X} is not a loaded music type"));
        };
        let Some(mut pending) = world.try_resource_mut::<PendingMusic>() else {
            return CommandOutput::error("music.play: pending music resource is unavailable");
        };
        pending.0.push(track);
        CommandOutput::line(format!("music.play: queued {form:#010X}"))
    }
}

/// `music.status` — the Hold flag, then each layer's outcome, source record, file and position.
pub(crate) struct MusicStatusCommand;

impl ConsoleCommand for MusicStatusCommand {
    fn name(&self) -> &str {
        "music.status"
    }
    fn description(&self) -> &str {
        "The music: Hold, then each layer (Sting, Script, Battle, Location) with its outcome, source, file and position"
    }
    fn execute(&self, world: &World, _args: &str) -> CommandOutput {
        CommandOutput::lines(crate::music::status_lines(world))
    }
}
