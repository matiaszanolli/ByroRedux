//! Player input actions: physical keys and mouse buttons as stable gameplay
//! intents with edges for each gameplay update.
//!
//! `InputState` remains the platform-facing physical-key snapshot, and
//! [`refresh_action_state`] publishes [`ActionState`] once per gameplay update. The
//! bindings and their settings, the Papyrus key codes and the debug-injected
//! key pulses and holds live here too. World interaction, which reads these
//! actions, is `crate::interaction`.

use std::collections::{HashMap, VecDeque};

use byroredux_core::ecs::{Resource, World};
use byroredux_core::settings::{
    SettingChange, SettingChoice, SettingEntry, SettingValue, SettingsError, SettingsRegistry,
};
use byroredux_sdk::compatibility::PapyrusInputBinding;
use winit::event::MouseButton;
use winit::keyboard::KeyCode;

use crate::components::{InputState, DEFAULT_LOOK_SENSITIVITY};

pub(crate) mod replay;

pub(crate) const MOUSE_SENSITIVITY_SETTING_ID: &str = "controls.mouse_sensitivity";
pub(crate) const INVERT_LOOK_Y_SETTING_ID: &str = "controls.invert_y";

/// Stable gameplay intents, independent of their current physical bindings.
///
/// Movement, jump, sprint, and activation are the first gameplay consumers.
/// The remaining actions establish the same seam for combat, inventory, and
/// pause to migrate onto incrementally.
///
/// #2732 — the three variants with no producer yet carry their own
/// `#[expect(dead_code)]` rather than the enum carrying a blanket
/// `#[allow]`. Two reasons. A blanket allow silently absorbs the *next*
/// unproduced variant as well, so it stops being evidence of anything; and
/// `expect` is self-expiring — the build warns "unfulfilled lint
/// expectation" the moment a variant gains a producer, so the attribute is
/// deleted by whoever wires it up instead of being inherited indefinitely.
/// (`Inventory` was on the audit's dead list and is bound to Tab below, so
/// the enum-level allow had already outlived part of its own justification.)
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[repr(u8)]
pub(crate) enum InputAction {
    MoveForward,
    MoveBackward,
    StrafeLeft,
    StrafeRight,
    Jump,
    Sprint,
    Activate,
    Attack,
    Block,
    Inventory,
    Quicksave,
    Quickload,
    /// #6350 — enter/exit VATS. Vanilla PC default is V on FO3/FNV.
    Vats,
    /// M65 (SNK-STN-001, Q1) — toggle the sneak stance: "Ctrl … Toggle
    /// crouch/sneak mode" (UESP *Oblivion:Controls*, *Skyrim:Controls*), "Left
    /// Ctrl … Sneak / crouch" (Fallout wiki *Fallout: New Vegas (PC)*).
    Sneak,
    /// #6942 — draw or put away the equipped weapon (`WeaponDrawn`, ObScript
    /// `IsWeaponOut`). Vanilla PC binds it to R (Skyrim, FO3, FNV, FO4; FO3/FNV
    /// and FO4 on a hold) and F (Oblivion); here R is Attack and F the fly
    /// toggle, so it defaults to G (`controls.bind.ready_weapon`).
    ReadyWeapon,
    #[allow(dead_code, reason = "no physical input source yet")]
    Pause,
    /// Player-spellcasting (PSC-CST-001, Q2) — cast the readied spell. `C` is the original's PC default for Cast
    /// (UESP *Oblivion:Controls*) and the owner's choice; keyboard Block moves to `X`, the right mouse button stays
    /// Block. The three spell actions are not observable by extensions: they would extend the host contract's
    /// `input-action` enum (`crates/mod-runtime/wit/host.wit`), which the PRD does not promise.
    CastSpell,
    /// Player-spellcasting (PSC-RDY-003) — ready the next castable spell (default Right arrow).
    NextSpell,
    /// Player-spellcasting (PSC-RDY-003) — ready the previous castable spell (default Left arrow).
    PreviousSpell,
    /// Open the wait menu.
    Wait,
}

impl InputAction {
    /// Actions with a live normalized input producer. `Pause` joins this list
    /// when its first physical binding is added. #7181 — `Vats` (bound to V,
    /// read by the VATS system) was missing although the SDK, the host
    /// contract and `sdk_input_action` all name it, so no extension or
    /// Papyrus `Input` call ever saw it; the extensions' guard
    /// `every_engine_action_is_observable_withheld_or_unmapped` now pins the
    /// three lists together.
    pub(crate) const OBSERVABLE: [Self; 15] = [
        Self::MoveForward,
        Self::MoveBackward,
        Self::StrafeLeft,
        Self::StrafeRight,
        Self::Jump,
        Self::Sprint,
        Self::Activate,
        Self::Attack,
        Self::Block,
        Self::Inventory,
        Self::Quicksave,
        Self::Quickload,
        Self::Sneak,
        Self::ReadyWeapon,
        Self::Vats,
    ];

    const fn bit(self) -> u32 {
        1_u32 << self as u8
    }

    const CONFIGURABLE: [Self; 16] = [
        Self::MoveForward,
        Self::MoveBackward,
        Self::StrafeLeft,
        Self::StrafeRight,
        Self::Jump,
        Self::Sprint,
        Self::Activate,
        Self::Attack,
        Self::Block,
        Self::Inventory,
        Self::Vats,
        Self::Sneak,
        Self::ReadyWeapon,
        Self::CastSpell,
        Self::NextSpell,
        Self::PreviousSpell,
    ];

    const fn setting_id(self) -> &'static str {
        match self {
            Self::MoveForward => "controls.bind.move_forward",
            Self::MoveBackward => "controls.bind.move_backward",
            Self::StrafeLeft => "controls.bind.strafe_left",
            Self::StrafeRight => "controls.bind.strafe_right",
            Self::Jump => "controls.bind.jump",
            Self::Sprint => "controls.bind.sprint",
            Self::Activate => "controls.bind.activate",
            Self::Attack => "controls.bind.attack",
            Self::Block => "controls.bind.block",
            Self::Inventory => "controls.bind.inventory",
            Self::Quicksave | Self::Quickload => "",
            Self::Vats => "controls.bind.vats",
            Self::Sneak => "controls.bind.sneak",
            Self::ReadyWeapon => "controls.bind.ready_weapon",
            Self::Pause => "",
            Self::CastSpell => "controls.bind.cast_spell",
            Self::NextSpell => "controls.bind.next_spell",
            Self::PreviousSpell => "controls.bind.previous_spell",
            Self::Wait => "",
        }
    }

    const fn label(self) -> &'static str {
        match self {
            Self::MoveForward => "Move forward",
            Self::MoveBackward => "Move backward",
            Self::StrafeLeft => "Strafe left",
            Self::StrafeRight => "Strafe right",
            Self::Jump => "Jump / ascend",
            Self::Sprint => "Sprint / boost",
            Self::Activate => "Activate",
            Self::Inventory => "Inventory",
            Self::Quicksave => "Quicksave",
            Self::Quickload => "Quickload",
            Self::Vats => "VATS",
            Self::Sneak => "Sneak",
            Self::ReadyWeapon => "Ready weapon",
            Self::Attack => "Attack",
            Self::Block => "Block",
            Self::Pause => "Pause",
            Self::CastSpell => "Cast spell",
            Self::NextSpell => "Next spell",
            Self::PreviousSpell => "Previous spell",
            Self::Wait => "Wait",
        }
    }
}

/// Runtime-remappable keyboard bindings.
///
/// Mouse/gamepad sources will join this resource when their physical state is
/// promoted into `InputState`; action consumers do not need to change.
#[derive(Debug, Clone)]
pub(crate) struct ActionBindings {
    keyboard: HashMap<KeyCode, InputAction>,
    mouse: HashMap<MouseButton, InputAction>,
}

impl Resource for ActionBindings {}

impl Default for ActionBindings {
    fn default() -> Self {
        Self {
            keyboard: HashMap::from([
                (KeyCode::KeyW, InputAction::MoveForward),
                (KeyCode::KeyS, InputAction::MoveBackward),
                (KeyCode::KeyA, InputAction::StrafeLeft),
                (KeyCode::KeyD, InputAction::StrafeRight),
                (KeyCode::Space, InputAction::Jump),
                (KeyCode::ShiftLeft, InputAction::Sprint),
                (KeyCode::KeyE, InputAction::Activate),
                (KeyCode::KeyR, InputAction::Attack),
                // Keyboard Block moved off `C` (now Cast, the original's PC default); the right mouse button still blocks.
                (KeyCode::KeyX, InputAction::Block),
                (KeyCode::Tab, InputAction::Inventory),
                (KeyCode::F5, InputAction::Quicksave),
                (KeyCode::F9, InputAction::Quickload),
                (KeyCode::KeyV, InputAction::Vats),
                (KeyCode::ControlLeft, InputAction::Sneak),
                (KeyCode::KeyG, InputAction::ReadyWeapon),
                // Player-spellcasting (Q2): Cast on `C`, the spell cycle on the arrow keys.
                (KeyCode::KeyC, InputAction::CastSpell),
                (KeyCode::ArrowRight, InputAction::NextSpell),
                (KeyCode::ArrowLeft, InputAction::PreviousSpell),
                (KeyCode::KeyT, InputAction::Wait),
            ]),
            mouse: HashMap::from([
                (MouseButton::Left, InputAction::Attack),
                (MouseButton::Right, InputAction::Block),
            ]),
        }
    }
}

impl ActionBindings {
    /// Replace the action produced by a physical keyboard key.
    #[cfg(test)]
    pub(crate) fn bind_key(&mut self, key: KeyCode, action: InputAction) {
        self.rebind_key(key, action);
    }

    /// Assign one physical key to an action. If the key already belongs to a
    /// different action, that action receives the target action's old key.
    /// This keeps every configured action reachable and every key unique.
    fn rebind_key(&mut self, key: KeyCode, action: InputAction) -> Option<(InputAction, KeyCode)> {
        let old_key = self.key_for_action(action)?;
        if old_key == key {
            return None;
        }
        let displaced = self.keyboard.remove(&key);
        self.keyboard.remove(&old_key);
        if let Some(displaced_action) = displaced.filter(|other| *other != action) {
            self.keyboard.insert(old_key, displaced_action);
            self.keyboard.insert(key, action);
            return Some((displaced_action, old_key));
        }
        self.keyboard.insert(key, action);
        None
    }

    pub(crate) fn key_for_action(&self, action: InputAction) -> Option<KeyCode> {
        self.keyboard
            .iter()
            .find_map(|(key, bound)| (*bound == action).then_some(*key))
    }

    pub(crate) fn binding_label(&self, action: InputAction) -> &'static str {
        self.key_for_action(action)
            .map(key_label)
            .unwrap_or("Unbound")
    }

    fn held_mask(
        &self,
        keys_held: &std::collections::HashSet<KeyCode>,
        mouse_buttons_held: &std::collections::HashSet<MouseButton>,
    ) -> u32 {
        let keyboard = keys_held
            .iter()
            .filter_map(|key| self.keyboard.get(key))
            .fold(0, |mask, action| mask | action.bit());
        mouse_buttons_held
            .iter()
            .filter_map(|button| self.mouse.get(button))
            .fold(keyboard, |mask, action| mask | action.bit())
    }

    pub(crate) fn action_for_key(&self, key: KeyCode) -> Option<InputAction> {
        self.keyboard.get(&key).copied()
    }

    /// Project the live keyboard bindings into SKSE's read-only Input view.
    ///
    /// The engine currently owns a normalized keyboard action table, so mouse
    /// and gamepad bindings are intentionally absent until their physical
    /// binding resources become first-class. The control names match the
    /// canonical SKSE names rather than the UI labels used by this module.
    pub(crate) fn papyrus_bindings(&self) -> Vec<PapyrusInputBinding> {
        InputAction::OBSERVABLE
            .into_iter()
            .filter_map(|action| {
                let key = self.key_for_action(action)?;
                Some(PapyrusInputBinding {
                    control: papyrus_control_name(action).to_owned(),
                    device_type: 0,
                    keycode: papyrus_keycode(key)?,
                })
            })
            .collect()
    }
}

fn papyrus_control_name(action: InputAction) -> &'static str {
    match action {
        InputAction::MoveForward => "Forward",
        InputAction::MoveBackward => "Back",
        InputAction::StrafeLeft => "Strafe Left",
        InputAction::StrafeRight => "Strafe Right",
        InputAction::Jump => "Jump",
        InputAction::Sprint => "Sprint",
        InputAction::Activate => "Activate",
        InputAction::Attack => "Left Attack/Block",
        InputAction::Block => "Right Attack/Block",
        InputAction::Inventory => "Quick Inventory",
        InputAction::Quicksave => "Quicksave",
        InputAction::Quickload => "Quickload",
        InputAction::Vats => "VATS",
        InputAction::Sneak => "Sneak",
        InputAction::ReadyWeapon => "Ready Weapon",
        InputAction::Pause => "Pause",
        // Not observable, so never projected into the SKSE view; named for completeness.
        InputAction::CastSpell => "Cast Spell",
        InputAction::NextSpell => "Next Spell",
        InputAction::PreviousSpell => "Previous Spell",
        InputAction::Wait => "Wait",
    }
}

/// Convert the winit key identity to the DirectInput-style code used by the
/// SKSE Input contract (and MCM Helper's hotkeys, which name keys the same way):
/// the `DIK_*` scancodes, the extended keys at `0x80 |` their make code. A key
/// with no DirectInput code is omitted rather than exposed with an invented one.
pub(crate) fn papyrus_keycode(key: KeyCode) -> Option<i32> {
    use KeyCode::*;
    Some(match key {
        Escape => 0x01,
        Digit1 => 0x02,
        Digit2 => 0x03,
        Digit3 => 0x04,
        Digit4 => 0x05,
        Digit5 => 0x06,
        Digit6 => 0x07,
        Digit7 => 0x08,
        Digit8 => 0x09,
        Digit9 => 0x0A,
        Digit0 => 0x0B,
        Minus => 0x0C,
        Equal => 0x0D,
        Backspace => 0x0E,
        Tab => 0x0F,
        KeyQ => 0x10,
        KeyW => 0x11,
        KeyE => 0x12,
        KeyR => 0x13,
        KeyT => 0x14,
        KeyY => 0x15,
        KeyU => 0x16,
        KeyI => 0x17,
        KeyO => 0x18,
        KeyP => 0x19,
        BracketLeft => 0x1A,
        BracketRight => 0x1B,
        Enter => 0x1C,
        ControlLeft => 0x1D,
        KeyA => 0x1E,
        KeyS => 0x1F,
        KeyD => 0x20,
        KeyF => 0x21,
        KeyG => 0x22,
        KeyH => 0x23,
        KeyJ => 0x24,
        KeyK => 0x25,
        KeyL => 0x26,
        Semicolon => 0x27,
        Quote => 0x28,
        Backquote => 0x29,
        ShiftLeft => 0x2A,
        Backslash => 0x2B,
        KeyZ => 0x2C,
        KeyX => 0x2D,
        KeyC => 0x2E,
        KeyV => 0x2F,
        KeyB => 0x30,
        KeyN => 0x31,
        KeyM => 0x32,
        Comma => 0x33,
        Period => 0x34,
        Slash => 0x35,
        ShiftRight => 0x36,
        NumpadMultiply => 0x37,
        AltLeft => 0x38,
        Space => 0x39,
        CapsLock => 0x3A,
        F1 => 0x3B,
        F2 => 0x3C,
        F3 => 0x3D,
        F4 => 0x3E,
        F5 => 0x3F,
        F6 => 0x40,
        F7 => 0x41,
        F8 => 0x42,
        F9 => 0x43,
        F10 => 0x44,
        NumLock => 0x45,
        ScrollLock => 0x46,
        Numpad7 => 0x47,
        Numpad8 => 0x48,
        Numpad9 => 0x49,
        NumpadSubtract => 0x4A,
        Numpad4 => 0x4B,
        Numpad5 => 0x4C,
        Numpad6 => 0x4D,
        NumpadAdd => 0x4E,
        Numpad1 => 0x4F,
        Numpad2 => 0x50,
        Numpad3 => 0x51,
        Numpad0 => 0x52,
        NumpadDecimal => 0x53,
        F11 => 0x57,
        F12 => 0x58,
        NumpadEnter => 0x9C,
        ControlRight => 0x9D,
        NumpadDivide => 0xB5,
        PrintScreen => 0xB7,
        AltRight => 0xB8,
        Pause => 0xC5,
        Home => 0xC7,
        ArrowUp => 0xC8,
        PageUp => 0xC9,
        ArrowLeft => 0xCB,
        ArrowRight => 0xCD,
        End => 0xCF,
        ArrowDown => 0xD0,
        PageDown => 0xD1,
        Insert => 0xD2,
        Delete => 0xD3,
        _ => return None,
    })
}

/// A mouse button as the SKSE Input contract numbers it: 256 + the button's index (left, right,
/// middle, then the extra buttons), MCM Helper's `kMacro_MouseButtonOffset`.
pub(crate) fn papyrus_mouse_keycode(button: winit::event::MouseButton) -> Option<i32> {
    use winit::event::MouseButton::*;
    let index = match button {
        Left => 0,
        Right => 1,
        Middle => 2,
        Back => 3,
        Forward => 4,
        Other(n) => i32::from(n),
    };
    (0..8).contains(&index).then_some(256 + index)
}

/// Register the player-control settings owned by the action layer.
pub(crate) fn register_input_settings(
    registry: &mut SettingsRegistry,
) -> Result<(), SettingsError> {
    registry.register(SettingEntry::slider(
        MOUSE_SENSITIVITY_SETTING_ID,
        "Controls",
        "Mouse sensitivity",
        "Scale horizontal and vertical mouse-look speed.",
        1.0,
        0.1,
        4.0,
        0.05,
        "×",
    ))?;
    registry.register(SettingEntry::toggle(
        INVERT_LOOK_Y_SETTING_ID,
        "Controls",
        "Invert vertical look",
        "Move the view up when the mouse moves down, and vice versa.",
        false,
    ))?;

    let defaults = ActionBindings::default();
    for action in InputAction::CONFIGURABLE {
        let key = defaults
            .key_for_action(action)
            .expect("every configurable action has a default binding");
        registry.register(SettingEntry::choice(
            action.setting_id(),
            "Controls",
            action.label(),
            "Selecting a key already in use swaps the two bindings.",
            key_id(key),
            key_choices(),
        ))?;
    }
    Ok(())
}

/// Apply a control-owned setting to live input state. A key collision returns
/// the companion registry update produced by the binding swap.
pub(crate) fn apply_control_setting(
    world: &World,
    change: &SettingChange,
) -> Option<SettingChange> {
    match (change.id.as_str(), &change.value) {
        (MOUSE_SENSITIVITY_SETTING_ID, SettingValue::Number(multiplier)) => {
            world.resource_mut::<InputState>().look_sensitivity =
                DEFAULT_LOOK_SENSITIVITY * multiplier;
            None
        }
        (INVERT_LOOK_Y_SETTING_ID, SettingValue::Bool(inverted)) => {
            world.resource_mut::<InputState>().invert_look_y = *inverted;
            None
        }
        (id, SettingValue::Choice(key)) => {
            let action = action_for_setting(id)?;
            let key = parse_key_id(key)?;
            let swapped = world
                .resource_mut::<ActionBindings>()
                .rebind_key(key, action);
            // A held key must not migrate into a newly-bound action halfway
            // through a press. The next physical press establishes fresh
            // held/pressed edges.
            world.resource_mut::<InputState>().clear_held();
            swapped.map(|(other, other_key)| {
                SettingChange::new(
                    other.setting_id(),
                    SettingValue::Choice(key_id(other_key).to_owned()),
                )
            })
        }
        _ => None,
    }
}

/// Reapply all registered controls after persisted settings are overlaid.
pub(crate) fn sync_registered_settings(world: &World) {
    let changes: Vec<SettingChange> = world
        .resource::<SettingsRegistry>()
        .entries()
        .filter(|entry| {
            entry.id == MOUSE_SENSITIVITY_SETTING_ID
                || entry.id == INVERT_LOOK_Y_SETTING_ID
                || action_for_setting(&entry.id).is_some()
        })
        .map(|entry| SettingChange::new(&entry.id, entry.value.clone()))
        .collect();

    for change in changes {
        if let Some(companion) = apply_control_setting(world, &change)
            && let Err(error) = world
                .resource_mut::<SettingsRegistry>()
                .set(&companion.id, companion.value)
            {
                log::warn!("could not synchronize swapped binding: {error}");
            }
    }
}

fn action_for_setting(id: &str) -> Option<InputAction> {
    InputAction::CONFIGURABLE
        .into_iter()
        .find(|action| action.setting_id() == id)
}

fn key_choices() -> Vec<SettingChoice> {
    SUPPORTED_KEYS
        .iter()
        .map(|key| SettingChoice::new(key_id(*key), key_label(*key)))
        .collect()
}

const SUPPORTED_KEYS: &[KeyCode] = &[
    KeyCode::KeyW,
    KeyCode::KeyA,
    KeyCode::KeyS,
    KeyCode::KeyD,
    KeyCode::KeyE,
    // F (walk/fly toggle) and Q (fly-camera descend) remain global debug
    // controls, so exposing either here would create a binding that fires two
    // actions at once. Add them only after those paths join ActionState.
    KeyCode::KeyR,
    // #6350 — the VATS key (vanilla FO3/FNV PC default).
    KeyCode::KeyV,
    // #6942 — the Ready Weapon key (see `InputAction::ReadyWeapon` for why not R or F).
    KeyCode::KeyG,
    KeyCode::KeyC,
    KeyCode::KeyI,
    KeyCode::KeyJ,
    KeyCode::KeyK,
    KeyCode::KeyL,
    KeyCode::KeyX,
    KeyCode::KeyZ,
    KeyCode::ArrowUp,
    KeyCode::ArrowDown,
    KeyCode::ArrowLeft,
    KeyCode::ArrowRight,
    KeyCode::Space,
    KeyCode::ShiftLeft,
    KeyCode::ControlLeft,
    KeyCode::AltLeft,
    KeyCode::Tab,
    KeyCode::Enter,
];

fn key_id(key: KeyCode) -> &'static str {
    match key {
        KeyCode::KeyW => "key_w",
        KeyCode::KeyA => "key_a",
        KeyCode::KeyS => "key_s",
        KeyCode::KeyD => "key_d",
        KeyCode::KeyE => "key_e",
        KeyCode::KeyF => "key_f",
        KeyCode::KeyQ => "key_q",
        KeyCode::KeyR => "key_r",
        KeyCode::KeyV => "key_v",
        KeyCode::KeyG => "key_g",
        KeyCode::KeyC => "key_c",
        KeyCode::KeyI => "key_i",
        KeyCode::KeyJ => "key_j",
        KeyCode::KeyK => "key_k",
        KeyCode::KeyL => "key_l",
        KeyCode::KeyX => "key_x",
        KeyCode::KeyZ => "key_z",
        KeyCode::ArrowUp => "arrow_up",
        KeyCode::ArrowDown => "arrow_down",
        KeyCode::ArrowLeft => "arrow_left",
        KeyCode::ArrowRight => "arrow_right",
        KeyCode::Space => "space",
        KeyCode::ShiftLeft => "left_shift",
        KeyCode::ControlLeft => "left_control",
        KeyCode::AltLeft => "left_alt",
        KeyCode::Tab => "tab",
        KeyCode::Enter => "enter",
        _ => "unsupported",
    }
}

fn parse_key_id(id: &str) -> Option<KeyCode> {
    SUPPORTED_KEYS
        .iter()
        .copied()
        .find(|key| key_id(*key) == id)
}

fn key_label(key: KeyCode) -> &'static str {
    match key {
        KeyCode::KeyW => "W",
        KeyCode::KeyA => "A",
        KeyCode::KeyS => "S",
        KeyCode::KeyD => "D",
        KeyCode::KeyE => "E",
        KeyCode::KeyF => "F",
        KeyCode::KeyQ => "Q",
        KeyCode::KeyR => "R",
        KeyCode::KeyT => "T",
        KeyCode::KeyV => "V",
        KeyCode::KeyG => "G",
        KeyCode::KeyC => "C",
        KeyCode::KeyI => "I",
        KeyCode::KeyJ => "J",
        KeyCode::KeyK => "K",
        KeyCode::KeyL => "L",
        KeyCode::KeyX => "X",
        KeyCode::KeyZ => "Z",
        KeyCode::ArrowUp => "Up",
        KeyCode::ArrowDown => "Down",
        KeyCode::ArrowLeft => "Left",
        KeyCode::ArrowRight => "Right",
        KeyCode::Space => "Space",
        KeyCode::ShiftLeft => "Left Shift",
        KeyCode::ControlLeft => "Left Ctrl",
        KeyCode::AltLeft => "Left Alt",
        KeyCode::Tab => "Tab",
        KeyCode::Enter => "Enter",
        KeyCode::F5 => "F5",
        KeyCode::F9 => "F9",
        _ => "Unknown",
    }
}

/// One-frame physical-key pulse used by real-data smoke automation.
///
/// This is deliberately upstream of [`ActionState`]: `input.press activate`
/// exercises the same E-key binding and edge detector as the window event
/// path, while releasing automatically on the following frame.
#[derive(Debug, Default, Clone, Copy)]
pub(crate) struct InjectedKeyPulse {
    key: Option<KeyCode>,
}

impl Resource for InjectedKeyPulse {}

/// Bounded physical-key hold used by real-data traversal automation.
///
/// Like [`InjectedKeyPulse`], this sits upstream of [`ActionState`]. The
/// command resolves an action to its *current* keyboard binding once, then
/// feeds that physical key through the normal binding map for exactly the
/// requested number of action refreshes. It therefore exercises the same
/// held/pressed/released edges as a real keyboard hold without depending on
/// wall-clock sleeps in smoke scripts.
#[derive(Debug, Default, Clone, Copy)]
pub(crate) struct InjectedKeyHold {
    key: Option<KeyCode>,
    remaining_frames: u32,
    simulated: SimulatedHold,
}

impl Resource for InjectedKeyHold {}

pub(crate) const SIMULATED_INPUT_STEP_SECONDS: f32 = crate::fixed_simulation::STEP_SECONDS;

#[derive(Debug, Default, Clone, Copy)]
struct SimulatedHold {
    id: u64,
    steps: u32,
    consumed: u32,
    interrupted: bool,
}

impl SimulatedHold {
    fn active(self) -> bool {
        self.consumed < self.steps && !self.interrupted
    }
}

impl InjectedKeyHold {
    fn take_key_for_frame(&mut self) -> Option<KeyCode> {
        if self.remaining_frames == 0 {
            self.key = None;
            return None;
        }
        self.remaining_frames -= 1;
        if self.simulated.active() {
            self.simulated.consumed += 1;
        }
        let key = self.key;
        if self.remaining_frames == 0 {
            self.key = None;
        }
        key
    }

    fn clear(&mut self) {
        if self.simulated.active() {
            self.simulated.interrupted = true;
        }
        self.key = None;
        self.remaining_frames = 0;
    }
}

pub(crate) fn queue_debug_action_press(world: &World, action_name: &str) -> Result<String, String> {
    if replay::is_running(world) {
        return Err("a tick replay owns player input".into());
    }
    let action =
        debug_action(action_name).ok_or_else(|| format!("unknown action `{action_name}`"))?;
    let (key, label) = {
        let bindings = world
            .try_resource::<ActionBindings>()
            .ok_or_else(|| "ActionBindings resource is not installed".to_string())?;
        let key = bindings
            .key_for_action(action)
            .ok_or_else(|| format!("{} is unbound", action.label()))?;
        (key, bindings.binding_label(action))
    };
    // Quicksave/Quickload never enter `ActionState`: the window-event path
    // resolves F5/F9 to a `PlayerSaveAction` and defers it past the
    // scheduler (#3113), so the debug press joins that same canonical queue
    // instead of pulsing a held bit no save consumer reads.
    if let Some(save_action) = match action {
        InputAction::Quicksave => Some(crate::save_io::PlayerSaveAction::Quicksave),
        InputAction::Quickload => Some(crate::save_io::PlayerSaveAction::Quickload),
        _ => None,
    } {
        crate::save_io::queue_player_save_action(world, save_action)
            .map_err(|error| error.to_string())?;
        log::debug!("input.pulse: queued {key:?} for {}", action.label());
        return Ok(format!(
            "input.press: queued action={} binding={label}; player save action deferred",
            action.label()
        ));
    }
    let mut pulse = world
        .try_resource_mut::<InjectedKeyPulse>()
        .ok_or_else(|| "InjectedKeyPulse resource is not installed".to_string())?;
    pulse.key = Some(key);
    log::debug!("input.pulse: queued {key:?} for {}", action.label());
    // Machine-readable tokens are part of the playable-slice smoke contract.
    // Keep the prose-free `action=... binding=...` shape stable so a harmless
    // wording change cannot silently make the P0/P1/P2 gates unusable again.
    Ok(format!(
        "input.press: queued action={} binding={label}",
        action.label()
    ))
}

/// Queue a finite physical-key hold for a named gameplay action.
///
/// The debug frontend is intentionally only an alternate input source: the
/// returned key still passes through [`ActionBindings`] and the ordinary
/// character controller on subsequent frames.
pub(crate) fn queue_debug_action_hold(
    world: &World,
    action_name: &str,
    frames: u32,
) -> Result<String, String> {
    queue_action_hold(world, action_name, frames, false)
}

pub(crate) fn queue_simulated_action_hold(world: &World, action_name: &str, steps: u32) -> Result<String, String> {
    queue_action_hold(world, action_name, steps, true)
}

fn queue_action_hold(world: &World, action_name: &str, frames: u32, simulated: bool) -> Result<String, String> {
    if replay::is_running(world) {
        return Err("a tick replay owns player input".into());
    }
    if frames == 0 {
        return Err("frame count must be greater than zero".to_string());
    }
    let action =
        debug_action(action_name).ok_or_else(|| format!("unknown action `{action_name}`"))?;
    let (key, label) = {
        let bindings = world
            .try_resource::<ActionBindings>()
            .ok_or_else(|| "ActionBindings resource is not installed".to_string())?;
        let key = bindings
            .key_for_action(action)
            .ok_or_else(|| format!("{} is unbound", action.label()))?;
        (key, bindings.binding_label(action))
    };
    let mut hold = world
        .try_resource_mut::<InjectedKeyHold>()
        .ok_or_else(|| "InjectedKeyHold resource is not installed".to_string())?;
    if simulated && hold.remaining_frames > 0 {
        return Err("another hold is still active".into());
    }
    hold.clear();
    hold.key = Some(key);
    hold.remaining_frames = frames;
    if simulated {
        hold.simulated = SimulatedHold {
            id: hold.simulated.id.wrapping_add(1),
            steps: frames,
            ..SimulatedHold::default()
        };
        return Ok(format!("input.hold.sim: queued id={} steps={frames}", hold.simulated.id));
    }
    Ok(format!(
        "input.hold: queued {} through the {label} binding for {frames} frames",
        action.label()
    ))
}

pub(crate) fn simulated_input_active(world: &World) -> bool {
    world.try_resource::<InjectedKeyHold>().is_some_and(|hold| hold.simulated.active())
}

/// A paused or zero-delta frame cannot consume simulated time even if the
/// scheduler still refreshes input for the overlay.
pub(crate) fn interrupt_simulated_input(world: &World) {
    if let Some(mut hold) = world.try_resource_mut::<InjectedKeyHold>()
        && hold.simulated.active()
    {
        hold.clear();
    }
}

pub(crate) fn simulated_input_status(world: &World) -> String {
    let Some(hold) = world.try_resource::<InjectedKeyHold>() else {
        return "input.hold.sim: unavailable".into();
    };
    let run = hold.simulated;
    let status = match (run.steps, run.interrupted, run.active()) {
        (0, _, _) => "idle",
        (_, true, _) => "interrupted",
        (_, false, true) => "running",
        (_, false, false) => "complete",
    };
    format!("input.hold.sim: id={} status={status} consumed={} steps={}", run.id, run.consumed, run.steps)
}

fn debug_action(name: &str) -> Option<InputAction> {
    match name.trim().to_ascii_lowercase().as_str() {
        "forward" | "move_forward" | "w" => Some(InputAction::MoveForward),
        "backward" | "move_backward" | "s" => Some(InputAction::MoveBackward),
        "left" | "strafe_left" | "a" => Some(InputAction::StrafeLeft),
        "right" | "strafe_right" | "d" => Some(InputAction::StrafeRight),
        "jump" | "space" => Some(InputAction::Jump),
        "sprint" | "shift" => Some(InputAction::Sprint),
        "activate" | "e" => Some(InputAction::Activate),
        "attack" | "r" => Some(InputAction::Attack),
        "block" | "x" => Some(InputAction::Block),
        "inventory" | "tab" => Some(InputAction::Inventory),
        "quicksave" | "f5" => Some(InputAction::Quicksave),
        "quickload" | "f9" => Some(InputAction::Quickload),
        "sneak" | "ctrl" => Some(InputAction::Sneak),
        "ready_weapon" | "g" => Some(InputAction::ReadyWeapon),
        // Player-spellcasting (Q2): Cast is on `C`, the cycle on the arrow keys.
        "cast" | "cast_spell" | "c" => Some(InputAction::CastSpell),
        "next_spell" | "next" => Some(InputAction::NextSpell),
        "previous_spell" | "previous" | "prev" => Some(InputAction::PreviousSpell),
        "wait" => Some(InputAction::Wait),
        _ => None,
    }
}

/// Cancel all synthetic physical input when a modal frontend takes focus.
pub(crate) fn clear_debug_input(world: &World) {
    if let Some(mut pulse) = world.try_resource_mut::<InjectedKeyPulse>() {
        if let Some(key) = pulse.key {
            log::debug!("input.pulse: cancelled {key:?} by input focus transfer");
        }
        pulse.key = None;
    }
    if let Some(mut hold) = world.try_resource_mut::<InjectedKeyHold>() {
        hold.clear();
    }
}

pub(crate) fn injected_hold_frames_remaining(world: &World) -> u32 {
    world
        .try_resource::<InjectedKeyHold>()
        .map(|hold| hold.remaining_frames)
        .unwrap_or(0)
}

/// Physical action changes waiting for the next fixed gameplay update.
#[derive(Default)]
pub(crate) struct FixedActionInput {
    held: u32,
    pending: VecDeque<u32>,
    replay: Option<replay::TickReplay>,
}

impl FixedActionInput {
    fn record(&mut self, held: u32) {
        if held != self.pending.back().copied().unwrap_or(self.held) {
            self.pending.push_back(held);
        }
    }

    pub(crate) fn release_all(&mut self) {
        self.pending.clear();
        self.record(0);
        if let Some(replay) = &mut self.replay {
            replay.interrupt("input focus or bindings changed");
        }
    }

    fn advance(&mut self) {
        let mut changed = 0;
        while let Some(&next) = self.pending.front() {
            let edges = self.held ^ next;
            // ActionState can publish one transition per action per tick.
            // Leave a tap's second edge and later events for the next tick.
            if edges & changed != 0 {
                break;
            }
            changed |= edges;
            self.held = next;
            self.pending.pop_front();
        }
    }
}

/// Record a gameplay event after the window has updated its physical state.
pub(crate) fn record_fixed_actions(world: &World, input: &mut InputState) {
    if let Some(actions) = &mut input.fixed_actions
        && !actions.replay.as_ref().is_some_and(replay::TickReplay::is_running)
    {
        let held = world
            .resource::<ActionBindings>()
            .held_mask(&input.keys_held, &input.mouse_buttons_held);
        actions.record(held);
    }
}

pub(crate) fn advance_fixed_actions(world: &World) {
    let mut input = world.resource_mut::<InputState>();
    if let Some(actions) = &mut input.fixed_actions {
        if let Some(look) = actions.replay.as_mut().and_then(|replay| replay.begin_tick(world)) {
            [input.yaw, input.pitch] = look;
        } else {
            actions.advance();
        }
    }
}

/// Derived action state with held/pressed/released semantics.
#[derive(Debug, Default, Clone, Copy)]
pub(crate) struct ActionState {
    held: u32,
    pressed: u32,
    released: u32,
}

impl Resource for ActionState {}

impl ActionState {
    fn refresh(&mut self, next_held: u32) {
        self.pressed = next_held & !self.held;
        self.released = self.held & !next_held;
        self.held = next_held;
    }

    /// Hold `action` down, for tests of the systems that read it.
    #[cfg(test)]
    pub(crate) fn press_for_test(&mut self, action: InputAction) {
        self.held |= action.bit();
    }

    pub(crate) fn is_held(&self, action: InputAction) -> bool {
        self.held & action.bit() != 0
    }

    pub(crate) fn was_pressed(&self, action: InputAction) -> bool {
        self.pressed & action.bit() != 0
    }

    /// Consume a press handled by a modal presenter. The scheduler can be
    /// paused across menu frames, so its next edge snapshot may not run yet.
    pub(crate) fn take_pressed(&mut self, action: InputAction) -> bool {
        let pressed = self.was_pressed(action);
        self.pressed &= !action.bit();
        pressed
    }

    pub(crate) fn was_released(&self, action: InputAction) -> bool {
        self.released & action.bit() != 0
    }
}

/// Refresh the physical-input → gameplay-action snapshot once per update.
///
/// Runs as the first `Stage::Early` exclusive (#8041), so every action
/// consumer — VATS and sneak in Early, the Update gameplay systems, and
/// `player_controller_system` in PrePhysics — observes this frame's edges.
/// Refreshing once prevents a second refresh from consuming one-frame presses
/// before activation runs.
pub(crate) fn refresh_action_state(world: &World) {
    let Some(input) = world.try_resource::<InputState>() else {
        return;
    };
    if let Some(replay) = input.fixed_actions.as_ref().and_then(|actions| actions.replay.as_ref())
        && let Some(held) = replay.prepared_actions()
    {
        let starting = replay.is_first_tick();
        drop(input);
        if let Some(mut state) = world.try_resource_mut::<ActionState>() {
            if starting {
                state.held = 0;
            }
            state.refresh(held);
        }
        return;
    }
    // #3060 — the two `HashSet` clones this used to make existed purely
    // to release `input`'s guard before acquiring `InjectedKeyPulse` /
    // `InjectedKeyHold` (both `_mut`) and `ActionBindings`. Since those
    // are three independent resource types with their own locks, holding
    // `input`'s READ guard alongside them costs nothing — RwLock readers
    // never conflict with a different type's guard, and nothing here
    // re-enters `InputState` itself. Keeping `input` alive through
    // `held_mask` below reads its two sets directly instead of cloning
    // them, then drops it in the same place the clones used to.
    let injected_key = world
        .try_resource_mut::<InjectedKeyPulse>()
        .and_then(|mut pulse| pulse.key.take());
    let injected_held_key = world
        .try_resource_mut::<InjectedKeyHold>()
        .and_then(|mut hold| hold.take_key_for_frame());
    let Some(bindings) = world.try_resource::<ActionBindings>() else {
        return;
    };
    let mut next_held = input.fixed_actions.as_ref().map_or_else(
        || bindings.held_mask(&input.keys_held, &input.mouse_buttons_held),
        |actions| actions.held,
    );
    drop(input);
    if let Some(action) = injected_key.and_then(|key| bindings.action_for_key(key)) {
        next_held |= action.bit();
    }
    if let Some(action) = injected_held_key.and_then(|key| bindings.action_for_key(key)) {
        next_held |= action.bit();
    }
    drop(bindings);

    let Some(mut state) = world.try_resource_mut::<ActionState>() else {
        return;
    };
    state.refresh(next_held);
    if let Some(key) = injected_key {
        log::debug!(
            "input.pulse: refreshed {key:?} held={:#06x} pressed={:#06x}",
            state.held,
            state.pressed,
        );
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    /// A world holding the input resources and the player save-action queue.
    pub(crate) fn input_world() -> World {
        let mut world = World::new();
        world.insert_resource(InputState::default());
        world.insert_resource(ActionBindings::default());
        world.insert_resource(ActionState::default());
        world.insert_resource(InjectedKeyPulse::default());
        world.insert_resource(InjectedKeyHold::default());
        world.insert_resource(crate::save_io::PendingPlayerSaveActions::default());
        world
    }

    #[test]
    fn simulated_hold_keeps_its_completion_after_the_key_is_released() {
        let world = input_world();
        let queued = queue_simulated_action_hold(&world, "left", 2).unwrap();
        assert!(queued.contains("id=1 steps=2"));
        assert!(simulated_input_active(&world));
        refresh_action_state(&world);
        assert!(world.resource::<ActionState>().was_pressed(InputAction::StrafeLeft));
        assert!(simulated_input_status(&world).contains("status=running consumed=1 steps=2"));
        refresh_action_state(&world);
        assert!(!simulated_input_active(&world));
        refresh_action_state(&world);
        assert!(world.resource::<ActionState>().was_released(InputAction::StrafeLeft));
        assert!(simulated_input_status(&world).contains("status=complete consumed=2 steps=2"));
    }

    #[test]
    fn interrupted_simulated_hold_preserves_its_partial_duration() {
        let world = input_world();
        queue_simulated_action_hold(&world, "forward", 3).unwrap();
        refresh_action_state(&world);
        assert!(queue_simulated_action_hold(&world, "backward", 1).is_err());
        interrupt_simulated_input(&world);
        assert!(!simulated_input_active(&world));
        assert!(simulated_input_status(&world).contains("id=1 status=interrupted consumed=1 steps=3"));
        assert!(queue_simulated_action_hold(&world, "backward", 1).unwrap().contains("id=2 steps=1"));
    }

    #[test]
    fn action_state_emits_edges_once_while_key_is_held() {
        let world = input_world();
        world
            .resource_mut::<InputState>()
            .keys_held
            .insert(KeyCode::KeyE);

        refresh_action_state(&world);
        {
            let actions = world.resource::<ActionState>();
            assert!(actions.is_held(InputAction::Activate));
            assert!(actions.was_pressed(InputAction::Activate));
        }
        refresh_action_state(&world);
        assert!(
            !world
                .resource::<ActionState>()
                .was_pressed(InputAction::Activate),
            "held key must not auto-repeat"
        );

        world
            .resource_mut::<InputState>()
            .keys_held
            .remove(&KeyCode::KeyE);
        refresh_action_state(&world);
        assert!(world
            .resource::<ActionState>()
            .was_released(InputAction::Activate));
    }

    #[test]
    fn fixed_actions_retain_ordered_taps_and_coalesce_a_held_key_repeat() {
        let world = input_world();
        let mut input = world.resource_mut::<InputState>();
        input.fixed_actions = Some(FixedActionInput::default());
        input.keys_held.insert(KeyCode::KeyW);
        record_fixed_actions(&world, &mut input);
        input.keys_held.insert(KeyCode::Space);
        record_fixed_actions(&world, &mut input);
        record_fixed_actions(&world, &mut input); // OS repeat
        input.keys_held.remove(&KeyCode::Space);
        record_fixed_actions(&world, &mut input);
        input.mouse_buttons_held.insert(MouseButton::Left);
        record_fixed_actions(&world, &mut input);
        input.keys_held.insert(KeyCode::Space);
        record_fixed_actions(&world, &mut input);
        input.mouse_buttons_held.remove(&MouseButton::Left);
        record_fixed_actions(&world, &mut input);
        input.keys_held.clear();
        record_fixed_actions(&world, &mut input);
        drop(input);

        let forward = InputAction::MoveForward.bit();
        let jump = InputAction::Jump.bit();
        let attack = InputAction::Attack.bit();
        for (held, pressed, released) in [
            (forward | jump, forward | jump, 0),
            (forward | attack, attack, jump),
            (forward | jump, jump, attack),
            (0, 0, forward | jump),
            (0, 0, 0),
        ] {
            advance_fixed_actions(&world);
            refresh_action_state(&world);
            let actions = world.resource::<ActionState>();
            assert_eq!((actions.held, actions.pressed, actions.released), (held, pressed, released));
        }
    }

    #[test]
    fn fixed_actions_discard_pending_input_at_modal_focus_transfer() {
        let world = input_world();
        let mut input = world.resource_mut::<InputState>();
        input.fixed_actions = Some(FixedActionInput::default());
        input.keys_held.insert(KeyCode::KeyW);
        record_fixed_actions(&world, &mut input);
        drop(input);
        advance_fixed_actions(&world);
        refresh_action_state(&world);

        let mut input = world.resource_mut::<InputState>();
        input.keys_held.insert(KeyCode::Space);
        record_fixed_actions(&world, &mut input);
        drop(input);
        crate::ui_input::release_world_input(&world);

        // The same key can be pressed again after the menu closes, before any tick.
        let mut input = world.resource_mut::<InputState>();
        input.keys_held.insert(KeyCode::KeyW);
        record_fixed_actions(&world, &mut input);
        drop(input);

        let forward = InputAction::MoveForward.bit();
        for (held, pressed, released) in [(0, 0, forward), (forward, forward, 0)] {
            advance_fixed_actions(&world);
            refresh_action_state(&world);
            let actions = world.resource::<ActionState>();
            assert_eq!((actions.held, actions.pressed, actions.released), (held, pressed, released));
        }
    }

    #[test]
    fn bindings_can_remap_activate_without_changing_consumers() {
        let world = input_world();
        world
            .resource_mut::<ActionBindings>()
            .bind_key(KeyCode::KeyR, InputAction::Activate);
        world
            .resource_mut::<InputState>()
            .keys_held
            .insert(KeyCode::KeyR);

        refresh_action_state(&world);
        assert!(world
            .resource::<ActionState>()
            .was_pressed(InputAction::Activate));
    }

    #[test]
    fn injected_e_key_pulse_uses_binding_and_releases_next_frame() {
        let world = input_world();
        let message = queue_debug_action_press(&world, "activate").unwrap();
        assert_eq!(message, "input.press: queued action=Activate binding=E");

        refresh_action_state(&world);
        assert!(world
            .resource::<ActionState>()
            .is_held(InputAction::Activate));
        refresh_action_state(&world);
        assert!(world
            .resource::<ActionState>()
            .was_released(InputAction::Activate));
    }

    #[test]
    fn injected_hold_uses_remapped_binding_for_exact_frame_count() {
        let world = input_world();
        world
            .resource_mut::<ActionBindings>()
            .bind_key(KeyCode::KeyR, InputAction::MoveForward);
        let queued = queue_debug_action_hold(&world, "forward", 3).unwrap();
        assert!(queued.contains("through the R binding for 3 frames"));

        for frame in 0..3 {
            refresh_action_state(&world);
            let actions = world.resource::<ActionState>();
            assert!(actions.is_held(InputAction::MoveForward), "frame {frame}");
            assert_eq!(
                actions.was_pressed(InputAction::MoveForward),
                frame == 0,
                "only the first held frame is a press edge"
            );
        }

        refresh_action_state(&world);
        let actions = world.resource::<ActionState>();
        assert!(!actions.is_held(InputAction::MoveForward));
        assert!(actions.was_released(InputAction::MoveForward));
    }

    #[test]
    fn movement_jump_and_sprint_follow_remappable_actions() {
        let world = input_world();
        world
            .resource_mut::<ActionBindings>()
            .bind_key(KeyCode::KeyR, InputAction::MoveForward);
        world.resource_mut::<InputState>().keys_held.extend([
            KeyCode::KeyR,
            KeyCode::KeyD,
            KeyCode::Space,
            KeyCode::ShiftLeft,
        ]);

        refresh_action_state(&world);
        let actions = world.resource::<ActionState>();
        for action in [
            InputAction::MoveForward,
            InputAction::StrafeRight,
            InputAction::Jump,
            InputAction::Sprint,
        ] {
            assert!(actions.is_held(action), "{action:?} binding was ignored");
        }
    }

    #[test]
    fn mouse_buttons_drive_attack_and_block_actions() {
        let world = input_world();
        world
            .resource_mut::<InputState>()
            .mouse_buttons_held
            .extend([MouseButton::Left, MouseButton::Right]);

        refresh_action_state(&world);
        let actions = world.resource::<ActionState>();
        assert!(actions.was_pressed(InputAction::Attack));
        assert!(actions.is_held(InputAction::Block));
    }

    #[test]
    fn injected_attack_pulse_uses_the_live_keyboard_binding() {
        let world = input_world();
        world
            .resource_mut::<ActionBindings>()
            .bind_key(KeyCode::KeyX, InputAction::Attack);
        let message = queue_debug_action_press(&world, "attack").unwrap();
        assert_eq!(message, "input.press: queued action=Attack binding=X");

        refresh_action_state(&world);
        assert!(world
            .resource::<ActionState>()
            .was_pressed(InputAction::Attack));
    }

    #[test]
    fn quicksave_press_joins_the_player_save_queue_through_the_f5_binding() {
        let world = input_world();
        let message = queue_debug_action_press(&world, "quicksave").unwrap();
        assert_eq!(
            message,
            "input.press: queued action=Quicksave binding=F5; player save action deferred"
        );
        let pending = world.resource::<crate::save_io::PendingPlayerSaveActions>();
        assert_eq!(pending.queued(), [crate::save_io::PlayerSaveAction::Quicksave]);

        // The save path owns the action; no gameplay pulse may be consumed
        // from it, or a second refresh would double-fire on the same press.
        refresh_action_state(&world);
        assert!(!world.resource::<ActionState>().is_held(InputAction::Quicksave));
    }

    #[test]
    fn quickload_press_joins_the_player_save_queue_through_the_f9_binding() {
        let world = input_world();
        let message = queue_debug_action_press(&world, "quickload").unwrap();
        assert_eq!(
            message,
            "input.press: queued action=Quickload binding=F9; player save action deferred"
        );
        let pending = world.resource::<crate::save_io::PendingPlayerSaveActions>();
        assert_eq!(pending.queued(), [crate::save_io::PlayerSaveAction::Quickload]);
    }

    #[test]
    fn save_action_press_reports_a_missing_save_queue_instead_of_silent_no_op() {
        let mut world = World::new();
        world.insert_resource(ActionBindings::default());
        let error = queue_debug_action_press(&world, "quicksave").unwrap_err();
        assert_eq!(error, "player save-action queue not installed");
    }

    #[test]
    fn rebinding_an_occupied_key_swaps_actions_and_clears_held_input() {
        let world = input_world();
        world
            .resource_mut::<InputState>()
            .keys_held
            .insert(KeyCode::KeyW);

        let companion = apply_control_setting(
            &world,
            &SettingChange::new(
                InputAction::Activate.setting_id(),
                SettingValue::Choice("key_w".to_owned()),
            ),
        )
        .expect("W was occupied by MoveForward, so the swap must be reported");

        let bindings = world.resource::<ActionBindings>();
        assert_eq!(
            bindings.key_for_action(InputAction::Activate),
            Some(KeyCode::KeyW)
        );
        assert_eq!(
            bindings.key_for_action(InputAction::MoveForward),
            Some(KeyCode::KeyE)
        );
        assert_eq!(bindings.binding_label(InputAction::Activate), "W");
        drop(bindings);
        assert_eq!(companion.id, InputAction::MoveForward.setting_id());
        assert_eq!(companion.value, SettingValue::Choice("key_e".to_owned()));
        assert!(world.resource::<InputState>().keys_held.is_empty());
    }

    #[test]
    fn registered_control_settings_apply_sensitivity_and_invert_y() {
        let world = input_world();
        apply_control_setting(
            &world,
            &SettingChange::new(MOUSE_SENSITIVITY_SETTING_ID, SettingValue::Number(2.5)),
        );
        apply_control_setting(
            &world,
            &SettingChange::new(INVERT_LOOK_Y_SETTING_ID, SettingValue::Bool(true)),
        );
        let input = world.resource::<InputState>();
        assert_eq!(input.look_sensitivity, DEFAULT_LOOK_SENSITIVITY * 2.5);
        assert!(input.invert_look_y);
    }

    /// Player-spellcasting (Q2): Cast is `C`, the original's PC default; keyboard Block moved to `X` and the right mouse
    /// button still blocks; the spell cycle is on the arrow keys. The 19 actions need more than 16 mask bits.
    #[test]
    fn the_spell_actions_have_their_default_keys_and_the_masks_hold_them() {
        let bindings = ActionBindings::default();
        assert_eq!(bindings.action_for_key(KeyCode::KeyC), Some(InputAction::CastSpell));
        assert_eq!(bindings.action_for_key(KeyCode::KeyX), Some(InputAction::Block));
        assert_eq!(bindings.action_for_key(KeyCode::ArrowRight), Some(InputAction::NextSpell));
        assert_eq!(bindings.action_for_key(KeyCode::ArrowLeft), Some(InputAction::PreviousSpell));
        assert_eq!(bindings.binding_label(InputAction::CastSpell), "C");
        let world = input_world();
        world.resource_mut::<InputState>().mouse_buttons_held.insert(MouseButton::Right);
        refresh_action_state(&world);
        assert!(world.resource::<ActionState>().is_held(InputAction::Block), "the right mouse button still blocks");
        world.resource_mut::<InputState>().keys_held.extend([KeyCode::KeyC, KeyCode::ArrowLeft]);
        refresh_action_state(&world);
        let actions = world.resource::<ActionState>();
        assert!(actions.was_pressed(InputAction::CastSpell) && actions.was_pressed(InputAction::PreviousSpell));
        assert!(!actions.was_pressed(InputAction::NextSpell));
        assert!(actions.is_held(InputAction::Block), "unchanged by the other bits");
    }

    #[test]
    fn every_configurable_action_registers_a_valid_binding_setting() {
        let mut registry = SettingsRegistry::default();
        register_input_settings(&mut registry).unwrap();
        assert_eq!(
            registry.entries().len(),
            InputAction::CONFIGURABLE.len() + 2
        );
        for action in InputAction::CONFIGURABLE {
            let entry = registry
                .get(action.setting_id())
                .expect("missing configurable action setting");
            assert!(matches!(entry.value, SettingValue::Choice(_)));
        }
        assert!(parse_key_id("key_f").is_none());
        assert!(parse_key_id("key_q").is_none());
    }

    #[test]
    fn modal_input_focus_releases_actions_without_retriggering_them() {
        let world = input_world();
        world
            .resource_mut::<InputState>()
            .keys_held
            .extend([KeyCode::KeyW, KeyCode::KeyE]);
        world
            .resource_mut::<InputState>()
            .mouse_buttons_held
            .insert(MouseButton::Left);
        refresh_action_state(&world);

        queue_debug_action_hold(&world, "forward", 30).unwrap();

        assert!(!crate::ui_input::release_world_input(&world));
        refresh_action_state(&world);

        let actions = world.resource::<ActionState>();
        for action in [
            InputAction::MoveForward,
            InputAction::Activate,
            InputAction::Attack,
        ] {
            assert!(!actions.is_held(action));
            assert!(actions.was_released(action));
            assert!(!actions.was_pressed(action));
        }
    }

    #[test]
    fn save_actions_have_conventional_default_bindings() {
        let bindings = ActionBindings::default();
        assert_eq!(
            bindings.action_for_key(KeyCode::F5),
            Some(InputAction::Quicksave)
        );
        assert_eq!(
            bindings.action_for_key(KeyCode::F9),
            Some(InputAction::Quickload)
        );
    }
}
