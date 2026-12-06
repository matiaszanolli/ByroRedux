//! Messages and text replacement (M47.2).
//!
//! The CK *Message* page: a `MESG` is shown as a **message box** ("a dialog
//! box that pauses the game and waits for a response") when its "Message Box"
//! flag is set, otherwise as a notification ("briefly displayed at the top
//! left of the screen"). *Show - Message* substitutes "the passed-in numbers
//! into the appropriate spots in the text" — `printf` conversions such as
//! `%.0f` (Skyrim.esm: "Current Bounty: %.0f", with `%%` for a literal
//! percent).
//!
//! *Text Replacement* tags are filled from the message's owning quest:
//! `<Alias=Name>` is "the full name of the ref filling alias Name" (`[...]`
//! when the alias is unfilled; `<Alias=Player>` needs no alias),
//! `<Alias.ShortName=Name>` falls back to the full name, and `<Global=Name>`
//! is the global's value ("Float globals are displayed to two decimal
//! places"). "If a tag fails to parse for any reason … the unparsed tag is
//! displayed in the text instead", which is what every other tag does here.

use std::collections::HashMap;

use byroredux_core::ecs::{Resource, World};
use byroredux_plugin::esm::records::{EsmIndex, SettingValue};

use crate::quest_stages::QuestFormId;

/// One `MESG` as the runtime shows it.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct MessageDefinition {
    pub title: String,
    pub text: String,
    pub message_box: bool,
    pub buttons: Vec<String>,
    /// The owning quest text replacement reads, `None` for none.
    pub owner_quest: Option<QuestFormId>,
}

/// The load order's messages, global display names and global editor IDs.
/// `NOT_SAVED_BY_DESIGN`: rebuilt from the records every boot.
#[derive(Debug, Default, Clone)]
pub struct MessageCatalog {
    messages: HashMap<u32, MessageDefinition>,
    /// Base / location FormID → `FULL` name.
    display_names: HashMap<u32, String>,
    /// Lowercased `GLOB` editor ID → (FormID, float-typed).
    globals: crate::name_table::EditorIdTable<(u32, bool)>,
}

impl Resource for MessageCatalog {}

impl MessageCatalog {
    pub fn from_index(index: &EsmIndex) -> Self {
        let messages = index
            .messages
            .values()
            .map(|message| {
                (
                    message.form_id,
                    MessageDefinition {
                        title: message.full_name.clone(),
                        text: message.description.clone(),
                        message_box: message.message_box,
                        buttons: message.buttons.clone(),
                        owner_quest: (message.owner_quest != 0)
                            .then_some(QuestFormId(message.owner_quest)),
                    },
                )
            })
            .collect();
        let mut display_names = HashMap::new();
        for npc in index.npcs.values().chain(index.creatures.values()) {
            if !npc.full_name.is_empty() {
                display_names.insert(npc.form_id, npc.full_name.clone());
            }
        }
        for item in index.items.values() {
            if !item.common.full_name.is_empty() {
                display_names.insert(item.form_id, item.common.full_name.clone());
            }
        }
        for location in index.locations.values() {
            if !location.full_name.is_empty() {
                display_names.insert(location.form_id, location.full_name.clone());
            }
        }
        let globals = crate::name_table::EditorIdTable::from_records(index.globals.values().map(|global| {
            (global.editor_id.as_str(), (global.form_id, matches!(global.value, SettingValue::Float(_))))
        }));
        Self {
            messages,
            display_names,
            globals,
        }
    }

    pub fn message(&self, form_id: u32) -> Option<&MessageDefinition> {
        self.messages.get(&form_id)
    }

    pub fn display_name(&self, form_id: u32) -> Option<&str> {
        self.display_names.get(&form_id).map(String::as_str)
    }
}

/// Install the load order's [`MessageCatalog`]; returns how many messages.
pub fn install_message_catalog(world: &mut World, index: &EsmIndex) -> usize {
    let catalog = MessageCatalog::from_index(index);
    let count = catalog.messages.len();
    world.insert_resource(catalog);
    world.init_resource::<PendingScriptMessages>();
    count
}

/// A message ready to show: formatted, tags replaced.
#[derive(Debug, Clone, PartialEq)]
pub struct ScriptMessage {
    pub title: String,
    pub text: String,
    pub message_box: bool,
    pub buttons: Vec<String>,
    /// Who reads the box's answer.
    pub answer: MessageAnswer,
}

/// Who reads a message box's answer: the button the player picks goes there.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum MessageAnswer {
    /// Nothing reads it (a `Message.Show` box, a notification).
    #[default]
    Unread,
    /// The ObScript quest whose script raised the box reads it with `GetButtonPressed`.
    ObScript(QuestFormId),
    /// The player's activate choice (PERK-HOOK-007, Q5): button 0 is the default activation and each later
    /// button one perk entry; the engine that raised the box keeps what each button runs.
    ActivateChoice,
    /// M48 #6667 — a Papyrus run waits on `Message.Show()`'s value (CK *Show - Message*: latent,
    /// returns the button pressed): the answer goes to [`PapyrusMessageAnswers`] under this ticket,
    /// and the run resumes with it.
    Papyrus(u32),
}

/// M48 #6667 — the answers Papyrus runs wait on, by ticket ([`MessageAnswer::Papyrus`]).
/// `NOT_SAVED_BY_DESIGN`: a box is UI state, gone with a load; a run whose box a load took
/// resumes with button 0, the box's default.
#[derive(Debug, Default)]
pub struct PapyrusMessageAnswers {
    next: u32,
    /// Raised and not yet answered.
    waiting: std::collections::HashSet<u32>,
    /// Answered and not yet read by the run, button by ticket.
    answered: std::collections::HashMap<u32, i32>,
}

impl Resource for PapyrusMessageAnswers {}

/// At most this many unanswered or unread tickets; past it the oldest are forgotten (a run that
/// later asks for one resumes with its default).
const MAX_PAPYRUS_TICKETS: usize = 64;

impl PapyrusMessageAnswers {
    fn issue(&mut self) -> u32 {
        self.next = self.next.wrapping_add(1).max(1);
        if self.waiting.len() + self.answered.len() >= MAX_PAPYRUS_TICKETS {
            let oldest = self.waiting.iter().chain(self.answered.keys()).min().copied();
            if let Some(oldest) = oldest {
                self.waiting.remove(&oldest);
                self.answered.remove(&oldest);
            }
        }
        self.waiting.insert(self.next);
        self.next
    }

    /// A load took every box: each run waiting on one resumes with its default. The ticket
    /// counter keeps counting, so a ticket a loaded run holds is never issued to a new box.
    pub fn forget_boxes(&mut self) {
        self.waiting.clear();
        self.answered.clear();
    }
}

/// The player answered the Papyrus box `ticket` with `button`.
pub fn record_papyrus_answer(world: &World, ticket: u32, button: usize) {
    if let Some(mut answers) = world.try_resource_mut::<PapyrusMessageAnswers>()
        && answers.waiting.remove(&ticket) {
            answers.answered.insert(ticket, button as i32);
        }
}

/// The answer a run waiting on `ticket` resumes with: the button pressed, `0` (the default)
/// when its box was lost (a load, the ticket cap), or `None` while it is still up.
pub fn take_papyrus_answer(world: &World, ticket: u32) -> Option<i32> {
    let mut answers = world.try_resource_mut::<PapyrusMessageAnswers>()?;
    if let Some(button) = answers.answered.remove(&ticket) {
        return Some(button);
    }
    (!answers.waiting.contains(&ticket)).then_some(0)
}

/// The last answered ObScript message-box button, consumed by the first
/// `GetButtonPressed` call regardless of which quest reads it.
/// `NOT_SAVED_BY_DESIGN`: the answer is UI state, gone with the box.
#[derive(Debug, Default)]
pub struct ButtonPresses(pub Option<i32>);

impl Resource for ButtonPresses {}

/// The player answered an ObScript box with `button`.
pub fn record_button(world: &World, button: usize) {
    if let Some(mut presses) = world.try_resource_mut::<ButtonPresses>() {
        presses.0 = Some(button as i32);
    }
}

/// `GetButtonPressed`: the answer once, then -1.
pub fn take_button(world: &World) -> i32 {
    world
        .try_resource_mut::<ButtonPresses>()
        .and_then(|mut presses| presses.0.take())
        .unwrap_or(-1)
}

/// A new ObScript box drops any unread answer. The CS: `GetButtonPressed` "sends -1 while the
/// window is still open", so an earlier answer must not outlive the box (#6013).
fn forget_button(world: &World) {
    if let Some(mut presses) = world.try_resource_mut::<ButtonPresses>() {
        presses.0 = None;
    }
}

/// Fallout's compiled `ShowMessage <MESG> [values]`, raised by `owner`'s script: as
/// [`show_message`], except that a box's answer goes to `GetButtonPressed` (#7772).
/// `false` when the load order carries no such message.
pub fn show_obscript_record(world: &World, owner: QuestFormId, form_id: u32, args: &[f32]) -> bool {
    let message_box = world
        .try_resource::<MessageCatalog>()
        .and_then(|catalog| catalog.message(form_id).map(|definition| definition.message_box));
    let Some(message_box) = message_box else {
        return false;
    };
    if message_box {
        forget_button(world);
    }
    let answer = if message_box { MessageAnswer::ObScript(owner) } else { MessageAnswer::Unread };
    queue_message(world, form_id, args, answer)
}

/// Whether a script's box is raised and the engine has not taken it yet. The engine shows it as a
/// menu-mode menu once taken; until then no `GameMode` block may run, or one that reads
/// `GetButtonPressed` a single time reads -1 and never sees the answer (#7772).
pub fn box_awaiting_presentation(world: &World) -> bool {
    world
        .try_resource::<PendingScriptMessages>()
        .is_some_and(|pending| pending.0.iter().any(|message| message.message_box))
}

/// Queue an ObScript `Message` / `MessageBox` for `quest`: numbers
/// substituted; a box without buttons gets the CS wiki's default "Done".
pub fn show_obscript_message(
    world: &World,
    quest: QuestFormId,
    message: crate::obscript_vm::ObScriptMessage,
) {
    let mut buttons = message.buttons;
    if message.message_box && buttons.is_empty() {
        buttons.push("Done".to_owned());
    }
    if message.message_box {
        forget_button(world);
    }
    if let Some(mut pending) = world.try_resource_mut::<PendingScriptMessages>() {
        pending.0.push(ScriptMessage {
            title: String::new(),
            text: substitute_numbers(&message.text, &message.values),
            message_box: message.message_box,
            buttons,
            answer: if message.message_box { MessageAnswer::ObScript(quest) } else { MessageAnswer::Unread },
        });
    }
}

/// Script messages for the engine's presentation (notifications, the
/// message-box page), drained the frame they are raised;
/// `NOT_SAVED_BY_DESIGN`.
#[derive(Debug, Default)]
pub struct PendingScriptMessages(pub Vec<ScriptMessage>);

impl Resource for PendingScriptMessages {}

/// Largest precision `%.Nf` honours. The text comes from mod plugins and
/// scripts: `format!` panics on a precision of 65 536 or more and a smaller
/// one still emits that many digits per conversion. An `f32` carries about
/// nine significant digits, so anything past this is padding (#6011).
const MAX_PRINTF_PRECISION: usize = 20;

/// Largest field width honoured, for the same reason: a width of 10^9 would
/// allocate that many pad characters per conversion.
const MAX_PRINTF_WIDTH: usize = 64;

/// One parsed `%[flags][width][.precision]` prefix.
#[derive(Default)]
struct PrintfSpec {
    left: bool,
    plus: bool,
    space: bool,
    zero: bool,
    width: usize,
    precision: Option<usize>,
}

impl PrintfSpec {
    /// The conversion's digits `body` of a value with sign `negative`, padded
    /// to the field width. `0` fills between sign and digits unless `-` is
    /// set; a non-finite `body` is padded with spaces.
    fn pad(&self, negative: bool, body: String, finite: bool) -> String {
        let sign = if negative {
            "-"
        } else if self.plus {
            "+"
        } else if self.space {
            " "
        } else {
            ""
        };
        let len = sign.len() + body.len();
        let fill = self.width.saturating_sub(len);
        if self.left {
            format!("{sign}{body}{}", " ".repeat(fill))
        } else if self.zero && finite {
            format!("{sign}{}{body}", "0".repeat(fill))
        } else {
            format!("{}{sign}{body}", " ".repeat(fill))
        }
    }

    /// `%f`: fixed notation.
    fn fixed(&self, value: f32, default_precision: usize) -> String {
        let precision = self.precision.unwrap_or(default_precision).min(MAX_PRINTF_PRECISION);
        let body = format!("{:.precision$}", value.abs());
        self.pad(value.is_sign_negative() && !value.is_nan(), body, value.is_finite())
    }

    /// `%e`: scientific notation in the form the CS wiki documents for the
    /// game's formatter, `1.23E+005` (upper-case `E`, three exponent digits).
    fn scientific(&self, value: f32, default_precision: usize) -> String {
        if !value.is_finite() {
            return self.fixed(value, default_precision);
        }
        let precision = self.precision.unwrap_or(default_precision).min(MAX_PRINTF_PRECISION);
        // Rust writes `1.230e5` / `1.230e-5`; split it into mantissa and exponent.
        let text = format!("{:.precision$e}", f64::from(value.abs()));
        let (mantissa, exponent) = text.split_once('e').unwrap_or((&text, "0"));
        let exponent: i32 = exponent.parse().unwrap_or(0);
        let body = format!("{mantissa}E{}{:03}", if exponent < 0 { '-' } else { '+' }, exponent.abs());
        self.pad(value.is_sign_negative(), body, true)
    }

    /// `%g`: "usually works just like `%.0f`"; from 1000000 up "the game
    /// displays it in scientific notation (1E+006)".
    fn general(&self, value: f32) -> String {
        if value.abs() >= 1_000_000.0 {
            self.scientific(value, 0)
        } else {
            self.fixed(value, 0)
        }
    }

    /// `%d` / `%i`.
    fn integer(&self, value: f32) -> String {
        let value = value as i64;
        self.pad(value < 0, value.unsigned_abs().to_string(), true)
    }
}

/// Substitute `args` into `text`'s `printf` conversions:
/// `%[+- 0][width][.precision](f|e|g|d|i)` (the switches of the CS wiki's
/// *MessageFormatting* template) and `%%`. A conversion past the last
/// argument reads 0 (the `Show` defaults); anything else after `%` stays as
/// written and consumes no argument.
pub fn substitute_numbers(text: &str, args: &[f32]) -> String {
    let mut out = String::with_capacity(text.len());
    let mut chars = text.chars().peekable();
    let mut next = 0usize;
    while let Some(c) = chars.next() {
        if c != '%' {
            out.push(c);
            continue;
        }
        if chars.peek() == Some(&'%') {
            chars.next();
            out.push('%');
            continue;
        }
        // The spec as written, kept to emit it back if no conversion follows.
        let mut raw = String::new();
        let mut spec = PrintfSpec::default();
        while let Some(&d) = chars.peek() {
            match d {
                '-' => spec.left = true,
                '+' => spec.plus = true,
                ' ' => spec.space = true,
                '0' => spec.zero = true,
                // C's alternate form: accepted, no effect on these conversions.
                '#' => {}
                _ => break,
            }
            raw.push(d);
            chars.next();
        }
        let mut width = String::new();
        while let Some(&d) = chars.peek().filter(|d| d.is_ascii_digit()) {
            width.push(d);
            chars.next();
        }
        spec.width = if width.is_empty() {
            0
        } else {
            width.parse::<usize>().unwrap_or(MAX_PRINTF_WIDTH).min(MAX_PRINTF_WIDTH)
        };
        raw.push_str(&width);
        if chars.peek() == Some(&'.') {
            chars.next();
            let mut precision = String::new();
            while let Some(&d) = chars.peek().filter(|d| d.is_ascii_digit()) {
                precision.push(d);
                chars.next();
            }
            // `%.f` is `%.0f`; a precision too large to parse is clamped.
            spec.precision = Some(if precision.is_empty() {
                0
            } else {
                precision.parse::<usize>().unwrap_or(MAX_PRINTF_PRECISION)
            });
            raw.push('.');
            raw.push_str(&precision);
        }
        let value = args.get(next).copied().unwrap_or(0.0);
        let converted = match chars.peek() {
            Some('f') => Some(spec.fixed(value, 6)),
            Some('e') => Some(spec.scientific(value, 6)),
            Some('g') => Some(spec.general(value)),
            Some('d') | Some('i') => Some(spec.integer(value)),
            _ => None,
        };
        match converted {
            Some(converted) => {
                chars.next();
                next += 1;
                out.push_str(&converted);
            }
            None => {
                out.push('%');
                out.push_str(&raw);
            }
        }
    }
    out
}

/// Replace the *Text Replacement* tags the runtime can fill: `<Alias=…>`,
/// `<Alias.ShortName=…>` and `<Global=…>`. Unfillable tags stay as written.
pub fn replace_tags(world: &World, text: &str, quest: Option<QuestFormId>) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(start) = rest.find('<') {
        out.push_str(&rest[..start]);
        let tail = &rest[start..];
        let Some(end) = tail.find('>') else {
            out.push_str(tail);
            return out;
        };
        let tag = &tail[1..end];
        match fill_tag(world, tag, quest) {
            Some(filled) => out.push_str(&filled),
            None => out.push_str(&tail[..=end]),
        }
        rest = &tail[end + 1..];
    }
    out.push_str(rest);
    out
}

fn fill_tag(world: &World, tag: &str, quest: Option<QuestFormId>) -> Option<String> {
    let (kind, name) = tag.split_once('=')?;
    match kind.to_ascii_lowercase().as_str() {
        // `ShortName` "the short name if it exists (otherwise just uses the
        // normal full name)"; short names are not parsed.
        "alias" | "alias.shortname" => alias_name(world, name.trim(), quest),
        "global" => global_text(world, name.trim()),
        _ => None,
    }
}

fn alias_name(world: &World, name: &str, quest: Option<QuestFormId>) -> Option<String> {
    // The catalog guard is taken last and held only for the name lookups: the alias registry, the
    // bindings and the actor's base form are read first without it, so no lock is ever acquired
    // while `MessageCatalog` is held (a `Message.Show()` run already holds quest locks when it
    // reads the catalog — acquiring more behind it closed a lock-order cycle).
    if name.eq_ignore_ascii_case("player") {
        return world
            .try_resource::<MessageCatalog>()?
            .display_name(crate::relationships::PLAYER_BASE)
            .map(str::to_owned);
    }
    let quest = quest?;
    let alias = world
        .try_resource::<crate::scene::SceneQuestAliasRegistry>()?
        .aliases_of(quest)?
        .iter()
        .find(|alias| alias.name.eq_ignore_ascii_case(name))
        .map(|alias| (alias.alias_id, alias.is_location))?;
    let form = if alias.1 {
        world
            .try_resource::<crate::LocationAliasBindings>()?
            .resolve(quest, alias.0)
    } else {
        let entity = world
            .try_resource::<crate::scene::SceneActorBindings>()?
            .resolve(quest, alias.0);
        match entity {
            Some(entity) => crate::relationships::actor_base(world, entity),
            None => None,
        }
    };
    let catalog = world.try_resource::<MessageCatalog>()?;
    // "If the resulting text is '[...]', then that means the alias wasn't
    // filled."
    let Some(form) = form else {
        return Some("[...]".to_owned());
    };
    catalog.display_name(form).map(str::to_owned)
}

fn global_text(world: &World, name: &str) -> Option<String> {
    let (form_id, float) = world
        .try_resource::<MessageCatalog>()?
        .globals
        .get(name)
        .copied()?;
    let value = world
        .try_resource::<crate::Globals>()
        .and_then(|globals| globals.get(form_id))?;
    Some(if float {
        format!("{value:.2}")
    } else {
        format!("{}", value as i64)
    })
}

/// Format message `form_id` with `args` and queue it for presentation.
/// `false` when the load order carries no such message.
pub fn show_message(world: &World, form_id: u32, args: &[f32]) -> bool {
    queue_message(world, form_id, args, MessageAnswer::Unread)
}

/// M48 #6667 — the first half of a `Message.Show()` whose value a Papyrus run reads: whether
/// `form_id` is a message box, and if so a new ticket for its answer. A message that is not a box
/// (a notification) has no answer to wait on. #7298 — the run holds the quest guards here, so this
/// reads the catalog and writes the answers, two leaf resources; building the box (its text reads
/// `Globals` and the alias registry through [`replace_tags`]) waits for [`show_reserved_box`], which
/// the run's deferred effects call once the guards drop.
pub fn reserve_papyrus_box(world: &World, form_id: u32) -> Option<u32> {
    let is_box = world
        .try_resource::<MessageCatalog>()
        .and_then(|catalog| catalog.message(form_id).map(|definition| definition.message_box))?;
    if !is_box {
        return None;
    }
    Some(world.try_resource_mut::<PapyrusMessageAnswers>()?.issue())
}

/// A ticket for a box that is not a `MESG` record (SkyUI's `ShowMessage`, LMC-UI-002); `None` without
/// the answers store.
pub fn reserve_papyrus_ticket(world: &World) -> Option<u32> {
    Some(world.try_resource_mut::<PapyrusMessageAnswers>()?.issue())
}

/// Queue a box with its own `text` and `buttons`, its answer going to `ticket`. A box that cannot be
/// queued is a lost box: its run resumes with the default, button 0.
pub fn show_text_box(world: &World, text: String, buttons: Vec<String>, ticket: u32) {
    let message = ScriptMessage {
        title: String::new(),
        text,
        message_box: true,
        buttons,
        answer: MessageAnswer::Papyrus(ticket),
    };
    match world.try_resource_mut::<PendingScriptMessages>() {
        Some(mut pending) => pending.0.push(message),
        None => record_papyrus_answer(world, ticket, 0),
    }
}

/// #7298 — queue the box a [`reserve_papyrus_box`] ticket stands for. A box that cannot be queued
/// is a lost box: its run resumes with the default, button 0.
pub fn show_reserved_box(world: &World, form_id: u32, args: &[f32], ticket: u32) {
    if !queue_message(world, form_id, args, MessageAnswer::Papyrus(ticket)) {
        record_papyrus_answer(world, ticket, 0);
    }
}

fn queue_message(world: &World, form_id: u32, args: &[f32], answer: MessageAnswer) -> bool {
    let Some(definition) = world
        .try_resource::<MessageCatalog>()
        .and_then(|catalog| catalog.message(form_id).cloned())
    else {
        return false;
    };
    let text = replace_tags(
        world,
        &substitute_numbers(&definition.text, args),
        definition.owner_quest,
    );
    let title = replace_tags(world, &definition.title, definition.owner_quest);
    let message = ScriptMessage {
        title,
        text,
        message_box: definition.message_box,
        buttons: definition.buttons,
        answer,
    };
    match world.try_resource_mut::<PendingScriptMessages>() {
        Some(mut pending) => {
            pending.0.push(message);
            true
        }
        None => false,
    }
}

/// The pickup notice for a scripted add to the player (#5913), worded like the
/// engine's own pickup notice: `Added <name>` or `Added <name> (<count>)`, the
/// name from the load order's `FULL` (`Item <FormID>` when it has none).
pub fn item_added_text(world: &World, item_form_id: u32, count: u32) -> String {
    let name = world
        .try_resource::<MessageCatalog>()
        .and_then(|catalog| catalog.display_name(item_form_id).map(str::to_owned))
        .unwrap_or_else(|| format!("Item {item_form_id:08X}"));
    if count > 1 {
        format!("Added {name} ({count})")
    } else {
        format!("Added {name}")
    }
}

/// Queue a plain notification (`Debug.Notification`).
pub fn notify(world: &World, text: String) {
    if let Some(mut pending) = world.try_resource_mut::<PendingScriptMessages>() {
        pending.0.push(ScriptMessage {
            title: String::new(),
            text,
            message_box: false,
            buttons: Vec::new(),
            answer: MessageAnswer::Unread,
        });
    }
}

pub fn register(world: &mut World) {
    world.init_resource::<PendingScriptMessages>();
    world.init_resource::<ButtonPresses>();
    world.init_resource::<PapyrusMessageAnswers>();
}

#[cfg(test)]
mod tests;
