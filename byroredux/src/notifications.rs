//! Transient player feedback, independent of debug-panel visibility.
use byroredux_core::ecs::{Resource, World};
use std::collections::VecDeque;

const MAX_PENDING: usize = 8;

/// Script message boxes that may wait for the player at once. A box drains
/// only when the player answers it, and the text comes from mod scripts, so
/// an unconditional `MessageBox` in a polled quest block would otherwise
/// queue one (up to 64 KB) per tick without bound (#6012).
const MAX_PENDING_BOXES: usize = 16;

#[derive(Default)]
pub(crate) struct PlayerNotifications(VecDeque<String>);
impl Resource for PlayerNotifications {}

pub(crate) fn push(world: &World, message: impl Into<String>) {
    let Some(mut queue) = world.try_resource_mut::<PlayerNotifications>() else {
        return;
    };
    if queue.0.len() == MAX_PENDING {
        queue.0.pop_front();
    }
    queue.0.push_back(message.into());
}

pub(crate) fn drain(world: &World) -> Vec<String> {
    world
        .try_resource_mut::<PlayerNotifications>()
        .map(|mut queue| queue.0.drain(..).collect())
        .unwrap_or_default()
}

/// M47.2 — script message boxes waiting for the player's answer, shown one
/// at a time on the native message-box page. `NOT_SAVED_BY_DESIGN`: like a
/// notification, a box is presentation of a fragment that already ran.
#[derive(Default)]
pub(crate) struct MessageBoxQueue(pub(crate) VecDeque<byroredux_scripting::ScriptMessage>);
impl Resource for MessageBoxQueue {}

pub(crate) fn open_engine_message_box(world: &World, text: impl Into<String>) {
    if let Some(mut boxes) = world.try_resource_mut::<MessageBoxQueue>()
        && boxes.0.len() < MAX_PENDING_BOXES
    {
        boxes.0.push_back(byroredux_scripting::ScriptMessage {
            title: String::new(),
            text: text.into(),
            message_box: true,
            buttons: Vec::new(),
            answer: byroredux_scripting::MessageAnswer::Unread,
        });
    }
}

/// Route this frame's script messages: boxes queue for the message-box page,
/// everything else is a notification. Returns whether a box is waiting.
pub(crate) fn route_script_messages(world: &World) -> bool {
    let raised = world
        .try_resource_mut::<byroredux_scripting::PendingScriptMessages>()
        .map(|mut pending| std::mem::take(&mut pending.0))
        .unwrap_or_default();
    // #7297 — the tickets of refused Papyrus boxes, answered once the queue's guard is gone.
    let mut lost = Vec::new();
    for message in raised {
        if message.message_box {
            if let Some(mut boxes) = world.try_resource_mut::<MessageBoxQueue>() {
                // Refuse rather than drop the oldest: the front box is the one
                // the player is reading and the one whose answer is awaited.
                if boxes.0.len() >= MAX_PENDING_BOXES {
                    log::warn!(
                        "script message box dropped, {MAX_PENDING_BOXES} already waiting: {:?}",
                        message.text.chars().take(80).collect::<String>()
                    );
                    if let byroredux_scripting::MessageAnswer::Papyrus(ticket) = message.answer {
                        lost.push(ticket);
                    }
                } else {
                    boxes.0.push_back(message);
                }
            }
        } else {
            push(world, message.text);
        }
    }
    // A refused box is a box lost, like one a load took: the run waiting on it resumes with its
    // default, button 0, instead of parking until a load or the ticket cap evicts it.
    for ticket in lost {
        byroredux_scripting::messages::record_papyrus_answer(world, ticket, 0);
    }
    world
        .try_resource::<MessageBoxQueue>()
        .is_some_and(|boxes| !boxes.0.is_empty())
}

/// Whether a message box is waiting for an answer.
pub(crate) fn message_box_waiting(world: &World) -> bool {
    world
        .try_resource::<MessageBoxQueue>()
        .is_some_and(|boxes| !boxes.0.is_empty())
}

/// The box the message-box page shows.
pub(crate) fn front_message_box(world: &World) -> Option<byroredux_native_ui::MessageBoxView> {
    let boxes = world.try_resource::<MessageBoxQueue>()?;
    let message = boxes.0.front()?;
    // A Skyrim box's words may be `$` keys (`$Accept`, a mod's own); the native page has no movie to
    // translate them, and a movie's own pass leaves translated text alone.
    let tr = crate::ui_translate::translate;
    Some(byroredux_native_ui::MessageBoxView {
        title: tr(&message.title),
        text: tr(&message.text),
        buttons: message.buttons.iter().map(|button| tr(button)).collect(),
    })
}

/// The front box is answered with `choice` (`None`: dismissed without one,
/// as with no UI); an ObScript box's answer reaches the first subsequent
/// `GetButtonPressed` call, regardless of its quest. Returns whether another
/// box is waiting.
pub(crate) fn answer_message_box(world: &World, choice: Option<usize>) -> bool {
    let (answered, more) = {
        let Some(mut boxes) = world.try_resource_mut::<MessageBoxQueue>() else {
            return false;
        };
        let answered = boxes.0.pop_front();
        (answered, !boxes.0.is_empty())
    };
    match answered.map(|answered| answered.answer) {
        Some(byroredux_scripting::MessageAnswer::ObScript(_)) => {
            if let Some(choice) = choice {
                byroredux_scripting::messages::record_button(world, choice);
            }
        }
        // PERK-HOOK-007 — the player's activation waits on this answer.
        Some(byroredux_scripting::MessageAnswer::ActivateChoice) => {
            crate::perk_activate::answer_activate_choice(world, choice)
        }
        // M48 #6667 — a Papyrus `Message.Show()` waits on its button; dismissed is the default.
        Some(byroredux_scripting::MessageAnswer::Papyrus(ticket)) => {
            byroredux_scripting::messages::record_papyrus_answer(world, ticket, choice.unwrap_or(0))
        }
        Some(byroredux_scripting::MessageAnswer::Unread) | None => {}
    }
    more
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn feedback_is_bounded_ordered_and_consumed_once() {
        let mut world = World::new();
        world.insert_resource(PlayerNotifications::default());
        for i in 0..12 {
            push(&world, format!("Message {i}"));
        }
        assert_eq!(
            drain(&world),
            (4..12).map(|i| format!("Message {i}")).collect::<Vec<_>>()
        );
        assert!(drain(&world).is_empty());
    }

    #[test]
    fn script_messages_split_into_notifications_and_boxes() {
        use byroredux_scripting::{PendingScriptMessages, ScriptMessage};
        let mut world = World::new();
        world.insert_resource(PlayerNotifications::default());
        world.insert_resource(MessageBoxQueue::default());
        let message = |text: &str, message_box: bool| ScriptMessage {
            title: String::new(),
            text: text.to_owned(),
            message_box,
            buttons: Vec::new(),
            answer: byroredux_scripting::MessageAnswer::Unread,
        };
        world.insert_resource(PendingScriptMessages(vec![
            message("Current Bounty: 40", false),
            message("Rest here?", true),
            message("Leave?", true),
        ]));
        assert!(route_script_messages(&world));
        assert_eq!(drain(&world), vec!["Current Bounty: 40".to_owned()]);
        assert_eq!(front_message_box(&world).unwrap().text, "Rest here?");
        assert!(answer_message_box(&world, Some(0)), "a second box waits");
        assert_eq!(front_message_box(&world).unwrap().text, "Leave?");
        assert!(!answer_message_box(&world, Some(0)));
        assert!(!route_script_messages(&world), "raised once");
    }

    /// #7297 — a Papyrus box the full queue refuses is a lost box: its waiting run gets the default,
    /// button 0, at once, instead of waiting until a load or the ticket cap evicts it.
    #[test]
    fn a_refused_papyrus_box_answers_its_run_with_the_default() {
        use byroredux_scripting::messages::{reserve_papyrus_box, show_reserved_box, take_papyrus_answer, PapyrusMessageAnswers};
        use byroredux_scripting::{PendingScriptMessages, ScriptMessage};
        const MESSAGE: u32 = 0x0001_0F10;
        let mut world = World::new();
        world.insert_resource(PlayerNotifications::default());
        world.insert_resource(MessageBoxQueue::default());
        world.insert_resource(PapyrusMessageAnswers::default());
        world.insert_resource(PendingScriptMessages::default());
        let mut index = byroredux_plugin::esm::records::EsmIndex::default();
        index.messages.insert(
            MESSAGE,
            byroredux_plugin::esm::records::MesgRecord {
                form_id: MESSAGE,
                description: "Again?".into(),
                message_box: true,
                buttons: vec!["No".into(), "Yes".into()],
                ..Default::default()
            },
        );
        byroredux_scripting::install_message_catalog(&mut world, &index);
        world.resource_mut::<MessageBoxQueue>().0.extend((0..MAX_PENDING_BOXES).map(|i| ScriptMessage {
            title: String::new(),
            text: format!("Box {i}"),
            message_box: true,
            buttons: Vec::new(),
            answer: byroredux_scripting::MessageAnswer::Unread,
        }));
        let ticket = reserve_papyrus_box(&world, MESSAGE).expect("a box is issued");
        show_reserved_box(&world, MESSAGE, &[], ticket);
        assert_eq!(take_papyrus_answer(&world, ticket), None, "waiting before it is routed");
        route_script_messages(&world);
        assert_eq!(world.resource::<MessageBoxQueue>().0.len(), MAX_PENDING_BOXES, "refused");
        assert_eq!(take_papyrus_answer(&world, ticket), Some(0), "its run resumes with the default");
    }

    #[test]
    fn message_box_queue_is_bounded_and_keeps_the_oldest() {
        use byroredux_scripting::{PendingScriptMessages, ScriptMessage};
        let mut world = World::new();
        world.insert_resource(PlayerNotifications::default());
        world.insert_resource(MessageBoxQueue::default());
        world.insert_resource(PendingScriptMessages(
            (0..MAX_PENDING_BOXES + 10)
                .map(|i| ScriptMessage {
                    title: String::new(),
                    text: format!("Box {i}"),
                    message_box: true,
                    buttons: Vec::new(),
                    answer: byroredux_scripting::MessageAnswer::Unread,
                })
                .collect(),
        ));
        assert!(route_script_messages(&world));
        assert_eq!(world.resource::<MessageBoxQueue>().0.len(), MAX_PENDING_BOXES);
        assert_eq!(front_message_box(&world).unwrap().text, "Box 0");
        // Answering frees room for a later box.
        answer_message_box(&world, None);
        world.insert_resource(PendingScriptMessages(vec![ScriptMessage {
            title: String::new(),
            text: "Late".to_owned(),
            message_box: true,
            buttons: Vec::new(),
            answer: byroredux_scripting::MessageAnswer::Unread,
        }]));
        route_script_messages(&world);
        assert_eq!(
            world.resource::<MessageBoxQueue>().0.back().unwrap().text,
            "Late"
        );
    }

    #[test]
    fn obscript_button_answer_is_consumed_globally_once() {
        use byroredux_scripting::messages::{take_button, ButtonPresses};
        use byroredux_scripting::{quest_stages::QuestFormId, ScriptMessage};

        let mut world = World::new();
        world.insert_resource(ButtonPresses::default());
        world.insert_resource(MessageBoxQueue(VecDeque::from([ScriptMessage {
            title: String::new(),
            text: "Continue?".to_owned(),
            message_box: true,
            buttons: vec!["Yes".to_owned(), "No".to_owned()],
            answer: byroredux_scripting::MessageAnswer::ObScript(QuestFormId(0x0001_C3D0)),
        }])));

        assert!(!answer_message_box(&world, Some(1)));
        assert_eq!(take_button(&world), 1);
        assert_eq!(take_button(&world), -1);
    }

    /// #7772 — `step_menus` publishes before the frame's boxes are taken, so the taking publishes
    /// again; without it the next tick's `GameMode` blocks run while the box is unanswered.
    #[test]
    fn a_taken_message_box_is_published_as_a_menu_at_once() {
        let frame = byroredux_core::source_scan::production_text(include_str!("app_frame.rs"));
        let body = &frame[frame.find("fn present_script_messages(").expect("the router's caller")..];
        let taken = body.find("route_script_messages(&self.world)").expect("boxes are routed");
        let published = body.find("self.publish_menu_registry();").expect("and published");
        let surfaced = body.find("self.open_message_box_surface()").expect("and shown");
        assert!(taken < published && published < surfaced);
    }
}
