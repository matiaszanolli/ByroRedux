//! Feed the installed Fallout VATS document from the live targeting scan.

use std::collections::VecDeque;

use byroredux_core::ecs::resources::menu_registry::{MenuGame, MenuRegistry};
use byroredux_core::ecs::{EntityId, World};
use byroredux_core::math::{Mat4, Vec2, Vec3};
use byroredux_menuxml::MenuRenderer;
use byroredux_ui::{UiInputEvent, UiLogicalKey, UiMouseButton, UiNamedKey};

use crate::menu_xml_input::wheel_step;
use crate::components::{VatsMenuFeed, VatsMode, VatsState, VatsTargetPart};
use crate::menuxml_document::{MenuDocument, MenuState};
use crate::menuxml_inventory::{button, flag};
use crate::systems::vats::{
    VatsQueueRefusal, player_ap, vats_cancel, vats_confirm, vats_enter, vats_entry_refusal,
    vats_queue_part,
};

pub(crate) const MENU: &str = "VATSMenu";
pub(crate) const CODE: u32 = 1056;
pub(crate) const CANVAS: (u32, u32) = (1280, 900);
const BRANCH: &str = "GlowBranch";
const ACCEPT: &str = "accept_button";
const SELECT: &str = "Select_button";
const CANCEL: &str = "return_button";
const QUEUE: &str = "queued_actions";
const TITLE: &str = "VatsTargetHeading";
const COUNTER: &str = "VatsQueueHeading";
const AP: &str = "VatsActionPointsText";
const NOTICE: &str = "VatsMenuNotice";
const MARKER: &str = "VatsPartMarker";
const PART_SLOTS: usize = 12;
const QUEUE_SLOTS: usize = 6;
const ROW_HEIGHT: f32 = 54.0;
const MAX_PENDING_INPUTS: usize = 32;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Action {
    Target(isize),
    Part(isize),
    Queue,
    QueueRow(usize),
    SelectRow(usize),
    Confirm,
    Cancel,
}

#[derive(Default)]
pub(crate) struct VatsMenu {
    target: Option<EntityId>,
    part: usize,
    offset: usize,
    pending: VecDeque<Action>,
    notice: &'static str,
    last_view: Option<View>,
}

#[derive(PartialEq)]
struct View {
    feed: VatsMenuFeed,
    target_name: String,
    focused: usize,
    queued: usize,
    notice: &'static str,
    marker: Option<Vec2>,
}

impl VatsMenu {
    fn push(&mut self, action: Action) {
        if self.pending.len() == MAX_PENDING_INPUTS {
            self.pending.pop_front();
        }
        self.pending.push_back(action);
    }

    pub(crate) fn route(&mut self, renderer: &mut MenuRenderer, event: &UiInputEvent) -> bool {
        let action = match event {
            UiInputEvent::FocusLost => {
                renderer.cancel_pointer();
                return true;
            }
            UiInputEvent::MouseUp {
                button: UiMouseButton::Right,
                ..
            } => Action::Cancel,
            UiInputEvent::KeyDown { key } => match key.logical_key {
                UiLogicalKey::Named(UiNamedKey::Escape) => Action::Cancel,
                UiLogicalKey::Named(UiNamedKey::Enter) | UiLogicalKey::Character('e' | 'E') => {
                    Action::Confirm
                }
                UiLogicalKey::Character(' ') => Action::Queue,
                UiLogicalKey::Named(UiNamedKey::ArrowLeft) => Action::Target(-1),
                UiLogicalKey::Named(UiNamedKey::ArrowRight) => Action::Target(1),
                UiLogicalKey::Named(UiNamedKey::ArrowUp) => Action::Part(-1),
                UiLogicalKey::Named(UiNamedKey::ArrowDown) => Action::Part(1),
                _ => return false,
            },
            UiInputEvent::MouseMove { x, y } => {
                if let Some(row) = renderer
                    .hit_test(*x as f32, *y as f32)
                    .and_then(|hit| part_slot(hit.name.as_deref()?))
                {
                    self.push(Action::SelectRow(row));
                }
                return false;
            }
            UiInputEvent::MouseWheel { delta } => {
                let Some(step) = wheel_step(*delta) else {
                    return false;
                };
                Action::Part(step.into())
            }
            _ => {
                if !crate::menu_xml_input::route(renderer, event) {
                    return false;
                }
                for hit in renderer.take_activations() {
                    let Some(name) = hit.name.as_deref() else {
                        continue;
                    };
                    let action = match name {
                        "left_arrow" => Action::Target(-1),
                        "right_arrow" => Action::Target(1),
                        SELECT => Action::Queue,
                        ACCEPT => Action::Confirm,
                        CANCEL => Action::Cancel,
                        _ => {
                            let Some(row) = part_slot(name) else { continue };
                            Action::QueueRow(row)
                        }
                    };
                    self.push(action);
                }
                return true;
            }
        };
        self.push(action);
        true
    }

    fn parts<'a>(&self, vats: &'a VatsState) -> impl Iterator<Item = &'a VatsTargetPart> + use<'a> {
        let target = self.target;
        vats.targets
            .iter()
            .filter(move |part| Some(part.entity) == target)
    }

    fn sync_selection(&mut self, vats: &VatsState) {
        if self.parts(vats).next().is_none() {
            self.target = vats.targets.first().map(|part| part.entity);
            self.part = 0;
            self.offset = 0;
        }
        self.part = self.part.min(self.parts(vats).count().saturating_sub(1));
        self.offset = self
            .offset
            .min(self.part)
            .max(self.part.saturating_sub(PART_SLOTS - 1));
    }

    fn cycle_target(&mut self, vats: &VatsState, delta: isize) {
        // All rows of one actor are emitted contiguously by the scan.
        let targets: Vec<_> = vats
            .targets
            .chunk_by(|a, b| a.entity == b.entity)
            .map(|parts| parts[0].entity)
            .collect();
        if targets.len() > 1 {
            let current = targets
                .iter()
                .position(|&entity| Some(entity) == self.target)
                .unwrap_or(0);
            let next = (current as isize + delta).rem_euclid(targets.len() as isize) as usize;
            self.target = Some(targets[next]);
            self.part = 0;
            self.offset = 0;
        }
    }

    fn apply(&mut self, world: &World, action: Action) {
        let part = {
            let Some(vats) = world.try_resource::<VatsState>() else {
                return;
            };
            self.sync_selection(&vats);
            match action {
                Action::Target(delta) => self.cycle_target(&vats, delta),
                Action::Part(delta) => self.part = self.part.saturating_add_signed(delta),
                Action::SelectRow(slot) | Action::QueueRow(slot) => {
                    self.part = self.offset + slot;
                }
                _ => {}
            }
            self.sync_selection(&vats);
            self.parts(&vats)
                .nth(self.part)
                .map(|part| (part.entity, part.part_index))
        };
        self.notice = match action {
            Action::Queue | Action::QueueRow(_) => {
                match part.map(|(entity, index)| vats_queue_part(world, entity, index)) {
                    Some(Ok(())) => "",
                    Some(Err(VatsQueueRefusal::NotEnoughAp { .. })) => "Not enough AP",
                    _ => "No body part available",
                }
            }
            Action::Confirm => {
                if vats_confirm(world) {
                    ""
                } else {
                    "Queue an affordable attack first"
                }
            }
            Action::Cancel => {
                vats_cancel(world);
                ""
            }
            _ => "",
        };
    }

    fn update(
        &mut self,
        world: &World,
        renderer: &mut MenuRenderer,
    ) -> Option<(VatsMenuFeed, bool)> {
        while let Some(action) = self.pending.pop_front() {
            self.apply(world, action);
            if !targeting(world) {
                return None;
            }
        }
        let (mut feed, queued) = {
            let vats = world.try_resource::<VatsState>()?;
            self.sync_selection(&vats);
            (
                VatsMenuFeed {
                    target: self.target,
                    parts: self
                        .parts(&vats)
                        .skip(self.offset)
                        .take(PART_SLOTS)
                        .cloned()
                        .collect(),
                    queue: vats
                        .queue
                        .iter()
                        .skip(vats.queue.len().saturating_sub(QUEUE_SLOTS))
                        .cloned()
                        .collect(),
                    ap: None,
                    reserved: vats.ap_reserved,
                },
                vats.queue.len(),
            )
        };
        feed.ap = player_ap(world).map(|(_, value)| value);
        let focused = self.part - self.offset;
        let marker = feed
            .parts
            .get(focused)
            .and_then(|part| part.anchor)
            .and_then(|anchor| project_marker(world, anchor));
        let target_name = self
            .target
            .and_then(|entity| {
                let name = crate::systems::npc_dialogue::actor_full_name(world, entity);
                if name.is_empty() {
                    crate::commands::shared::resolve_entity_name(world, entity)
                } else {
                    Some(name)
                }
            })
            .unwrap_or_else(|| {
                if self.target.is_some() {
                    "Target"
                } else {
                    "No targets"
                }
                .into()
            });
        let view = View {
            feed,
            target_name,
            focused,
            queued,
            notice: self.notice,
            marker,
        };
        let changed = self.last_view.as_ref() != Some(&view);
        if changed {
            view.write(renderer);
            self.last_view = Some(view);
        }
        self.last_view
            .as_ref()
            .map(|view| (view.feed.clone(), changed))
    }
}

fn part_slot(name: &str) -> Option<usize> {
    name.strip_prefix("VatsPart")?
        .parse::<usize>()
        .ok()
        .filter(|&slot| slot < PART_SLOTS)
}

fn project_marker(world: &World, anchor: Vec3) -> Option<Vec2> {
    use byroredux_core::ecs::{ActiveCamera, Camera, Transform};
    let camera = world.try_resource::<ActiveCamera>()?.0;
    let projection = world.get::<Camera>(camera)?.projection_matrix();
    let transform = world.get::<Transform>(camera)?;
    let view = Camera::view_matrix(&transform);
    project_visible(projection * view, anchor)
}

fn project_visible(view_projection: Mat4, anchor: Vec3) -> Option<Vec2> {
    let clip = view_projection * anchor.extend(1.0);
    if !clip.is_finite() || clip.w <= 0.0 || !(0.0..=clip.w).contains(&clip.z) {
        return None;
    }
    let ndc = Vec2::new(clip.x, clip.y) / clip.w;
    if ndc.abs().max_element() > 1.0 {
        return None;
    }
    // Camera::projection_matrix already flips Y for Vulkan.
    Some((ndc + Vec2::ONE) * Vec2::new(CANVAS.0 as f32, CANVAS.1 as f32) * 0.5)
}

fn row_text(part: &VatsTargetPart) -> String {
    format!("{:.0}%    {:.0} AP", part.hit_chance, part.ap_cost)
}

fn queue_text(part: &VatsTargetPart) -> String {
    format!("{}   {}", part.part_name, row_text(part))
}

impl View {
    fn write(&self, renderer: &mut MenuRenderer) {
        renderer.set_override_str(TITLE, "string", &self.target_name);
        renderer.set_override_str(COUNTER, "string", &format!("Queue ({})", self.queued));
        renderer.set_override_str(NOTICE, "string", self.notice);
        renderer.set_override(MARKER, "visible", flag(self.marker.is_some()));
        if let Some(marker) = self.marker {
            renderer.set_override(MARKER, "x", marker.x);
            renderer.set_override(MARKER, "y", marker.y - 14.0);
        }
        let ap = self.feed.ap.map_or_else(
            || "AP —".into(),
            |ap| format!("AP {:.0}   Reserved {:.0}", ap, self.feed.reserved),
        );
        renderer.set_override_str(AP, "string", &ap);
        renderer.set_override(ACCEPT, "target", flag(self.queued > 0));
        renderer.set_override(ACCEPT, "alpha", if self.queued > 0 { 255.0 } else { 145.0 });
        renderer.set_override(SELECT, "target", flag(!self.feed.parts.is_empty()));
        for slot in 0..PART_SLOTS {
            let name = format!("VatsPart{slot}");
            let part = self.feed.parts.get(slot);
            renderer.set_override(&name, "visible", flag(part.is_some()));
            if let Some(part) = part {
                renderer.set_override(
                    &name,
                    "alpha",
                    if slot == self.focused { 255.0 } else { 175.0 },
                );
                renderer.set_override_str(&name, "_LimbName", &part.part_name);
                renderer.set_override_str(&name, "string", &row_text(part));
            }
        }
        for slot in 0..QUEUE_SLOTS {
            let name = format!("VatsQueued{slot}");
            let part = self.feed.queue.get(slot);
            renderer.set_override(&name, "visible", flag(part.is_some()));
            if let Some(part) = part {
                renderer.set_override_str(&name, "string", &queue_text(part));
            }
        }
    }
}

fn prepare(document: &mut MenuDocument) -> Result<(), String> {
    let renderer = &mut document.renderer;
    renderer.set_default_font(7);
    renderer.set_override(MENU, "alpha", 255.0);
    let instantiate = |renderer: &mut MenuRenderer, template: &str, container: &str, name: &str| {
        renderer
            .instantiate_template(template, container, name)
            .map_err(|error| error.to_string())
    };
    for (name, x, y) in [
        (TITLE, 640., 46.),
        (COUNTER, 873., 326.),
        (AP, 873., 780.),
        (NOTICE, 873., 736.),
        (MARKER, 0., 0.),
    ] {
        instantiate(renderer, "template_aiming_text", BRANCH, name)?;
        renderer.set_override(name, "visible", flag(true));
        renderer.set_override(name, "x", x);
        renderer.set_override(name, "y", y);
        renderer.set_override(name, "font", 7.0);
        renderer.set_override(
            name,
            "justify",
            if name == TITLE || name == MARKER {
                1.0
            } else {
                0.0
            },
        );
    }
    renderer.set_override_str(MARKER, "string", "+");
    for slot in 0..PART_SLOTS {
        let name = format!("VatsPart{slot}");
        instantiate(renderer, "body_part_percent", BRANCH, &name)?;
        for (trait_name, value) in [
            ("x", 125.),
            ("y", 140. + slot as f32 * ROW_HEIGHT),
            ("width", 360.),
            ("height", ROW_HEIGHT),
            ("target", flag(true)),
            ("_chanceToHitType", 1.),
            ("_LimbNameVisible", flag(true)),
        ] {
            renderer.set_override(&name, trait_name, value);
        }
    }
    // Position the authored label and bracket inside their clickable row.
    for (name, x, y) in [
        ("chance_bracket", -15., 16.),
        ("limb_name", 20., 0.),
        ("chance_to_hit", 192., 0.),
    ] {
        renderer.set_override(name, "x", x);
        renderer.set_override(name, "y", y);
    }
    renderer.set_override("meter", "visible", flag(false));
    renderer.set_override(QUEUE, "locus", flag(true));
    renderer.set_override(QUEUE, "x", 870.);
    renderer.set_override(QUEUE, "y", 360.);
    renderer.set_override(QUEUE, "height", 240.);
    for slot in 0..QUEUE_SLOTS {
        let name = format!("VatsQueued{slot}");
        instantiate(renderer, "queued_action", QUEUE, &name)?;
        renderer.set_override(&name, "listindex", slot as f32);
        renderer.set_override(&name, "y", slot as f32 * 36.0);
    }
    renderer.set_override("ListItemText", "justify", 0.0);
    renderer.set_override("ListItemText", "y", 0.0);
    renderer.set_override("separator", "visible", flag(false));
    for (name, text, y) in [
        (SELECT, "Queue", 120.),
        (ACCEPT, "Accept", 170.),
        (CANCEL, "Return", 220.),
    ] {
        button(renderer, name, text, y, true);
        renderer.set_override(name, "_x", 1110.);
        renderer.set_override_str(name, "_PCButtonText", "");
    }
    for name in ["special_attack_button", "special_attack_2_button"] {
        renderer.set_override(name, "visible", flag(false));
    }
    document.state = MenuState::FalloutVats(VatsMenu::default());
    Ok(())
}

fn targeting(world: &World) -> bool {
    world.try_resource::<VatsState>().is_some_and(|vats| {
        matches!(
            vats.mode,
            VatsMode::TargetSelect | VatsMode::MenuMode | VatsMode::ScanMode
        )
    })
}

impl crate::App {
    pub(crate) fn is_fallout_vats_binding(&self, key: winit::keyboard::KeyCode) -> bool {
        self.world
            .try_resource::<MenuRegistry>()
            .is_some_and(|registry| registry.game() == MenuGame::Fallout3NV)
            && self
                .world
                .try_resource::<crate::interaction::ActionBindings>()
                .and_then(|bindings| bindings.key_for_action(crate::interaction::InputAction::Vats))
                == Some(key)
    }

    pub(crate) fn cancel_vats_on_bound_key(&mut self, key: winit::keyboard::KeyCode) -> bool {
        let owns_input = self
            .world
            .try_resource::<MenuRegistry>()
            .is_some_and(|registry| crate::menu_xml_input::owns_input(&registry, MENU));
        if owns_input && self.is_fallout_vats_binding(key) {
            let _ = self.close_fallout_vats_menu(false);
            return true;
        }
        false
    }

    pub(crate) fn open_fallout_vats_menu(&mut self) -> Result<(), &'static str> {
        if self.menu_document_mut(CODE).is_some() {
            return Ok(());
        }
        if self.cover_holds_game()
            || self.interior_transition.is_some()
            || !self.ui.menu_documents.is_empty()
            || self
                .ui
                .manager
                .as_ref()
                .is_some_and(byroredux_ui::UiManager::has_input_focus)
            || self
                .debug_ui
                .as_ref()
                .is_some_and(|ui| ui.game_menu_visible() || ui.visible)
        {
            return Err("another surface owns input");
        }
        if !targeting(&self.world)
            && let Some(reason) = vats_entry_refusal(&self.world)
        {
            return Err(reason);
        }
        if !self.open_menu_document(MenuGame::Fallout3NV, CODE, "VATS", prepare) {
            return Err("the VATS document is unavailable");
        }
        if let Err(reason) = vats_enter(&self.world) {
            self.close_menu_document(CODE);
            return Err(reason);
        }
        self.release_world_input_for_ui();
        Ok(())
    }

    pub(crate) fn close_fallout_vats_menu(&mut self, accept: bool) -> Result<(), &'static str> {
        if accept {
            if !vats_confirm(&self.world) {
                return Err("queue an affordable attack before accepting");
            }
        } else {
            vats_cancel(&self.world);
        }
        self.close_menu_document(CODE);
        Ok(())
    }

    pub(crate) fn step_fallout_vats_menu(&mut self) {
        if !targeting(&self.world) {
            self.ui.vats_menu_attempted = false;
            self.close_menu_document(CODE);
            return;
        }
        if self.cover_holds_game() {
            self.close_menu_document(CODE);
            return;
        }
        if self.menu_document_mut(CODE).is_none() {
            let fallout = self
                .world
                .try_resource::<MenuRegistry>()
                .is_some_and(|registry| registry.game() == MenuGame::Fallout3NV);
            if !fallout || self.ui.vats_menu_attempted {
                return;
            }
            match self.open_fallout_vats_menu() {
                Ok(()) => self.ui.vats_menu_attempted = true,
                Err("another surface owns input") => return,
                Err(error) => {
                    self.ui.vats_menu_attempted = true;
                    log::warn!("VATS: {error}");
                    return;
                }
            }
        }
        let feed = self
            .ui
            .menu_documents
            .iter_mut()
            .find(|doc| doc.code == CODE)
            .and_then(|doc| {
                let menu = doc.state.fallout_vats_mut()?;
                let (feed, changed) = menu.update(&self.world, &mut doc.renderer)?;
                if changed {
                    doc.touch();
                }
                Some(feed)
            });
        if let Some(mut vats) = self.world.try_resource_mut::<VatsState>() {
            vats.menu_feed = feed;
        }
        if !targeting(&self.world) {
            self.close_menu_document(CODE);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::hud::{HudAssets, HudGameProfile};
    use byroredux_plugin::esm::test_paths::{fnv_data_dir, fo3_data_dir};
    use byroredux_ui::{UiKeyDescriptor, UiKeyLocation, UiPhysicalKey};

    fn part(entity: EntityId, name: &str) -> VatsTargetPart {
        VatsTargetPart {
            entity,
            part_index: 0,
            part_name: name.into(),
            hit_chance: 65.0,
            ap_cost: 17.0,
            damage_mult: 1.0,
            body_location: None,
            limb_actor_value: 255,
            anchor: None,
        }
    }

    fn key(key: UiNamedKey) -> UiInputEvent {
        UiInputEvent::KeyDown {
            key: UiKeyDescriptor {
                logical_key: UiLogicalKey::Named(key),
                physical_key: UiPhysicalKey::Unknown,
                key_location: UiKeyLocation::Standard,
            },
        }
    }

    #[test]
    fn the_marker_projects_only_visible_part_anchors() {
        assert_eq!(
            project_visible(Mat4::IDENTITY, Vec3::new(0., 0., 0.5)),
            Some(Vec2::new(640., 450.))
        );
        assert!(project_visible(Mat4::IDENTITY, Vec3::new(1.01, 0., 0.5)).is_none());
        assert!(project_visible(Mat4::IDENTITY, Vec3::new(0., 0., -0.5)).is_none());
    }

    #[test]
    #[ignore = "needs the installed Fallout 3 and New Vegas UI archives"]
    fn installed_fallout_vats_documents_render_and_route_the_scan() {
        let registry = MenuRegistry::new(MenuGame::Fallout3NV);
        let def = registry.table().by_code(CODE).unwrap();
        assert_eq!(def.name, MENU);
        for (profile, data) in [
            (HudGameProfile::fallout3(), fo3_data_dir()),
            (HudGameProfile::fallout_nv(), fnv_data_dir()),
        ] {
            let assets = HudAssets::open_in(profile, &data).unwrap();
            let mut doc = MenuDocument::headless(
                CODE,
                MENU,
                def.document.as_deref().unwrap(),
                assets,
                CANVAS,
            );
            prepare(&mut doc).unwrap();
            let MenuState::FalloutVats(mut menu) = std::mem::take(&mut doc.state) else {
                panic!("prepare installs the VATS menu");
            };
            let mut world = World::new();
            world.insert_resource(VatsState {
                mode: VatsMode::TargetSelect,
                targets: vec![part(2, "Head"), part(3, "Torso")],
                ..Default::default()
            });
            let (first, _) = menu.update(&world, &mut doc.renderer).unwrap();
            assert_eq!(first.target, Some(2));
            assert!(
                matches!(doc.renderer.value("VatsPart0", "string"), Some(byroredux_menuxml::Scalar::Str(text)) if text == "65%    17 AP")
            );
            assert!(doc.render().as_chunks::<4>().0.iter().any(|pixel| pixel[3] > 0));
            menu.route(&mut doc.renderer, &key(UiNamedKey::ArrowRight));
            let (second, _) = menu.update(&world, &mut doc.renderer).unwrap();
            assert_eq!(second.target, Some(3));
            let tile = doc.renderer.tile("VatsPart0").unwrap();
            let hit = doc
                .renderer
                .hit_targets()
                .into_iter()
                .find(|hit| hit.tile == tile)
                .unwrap();
            let x = f64::from(hit.rect.x + hit.rect.w * 0.5);
            let y = f64::from(hit.rect.y + hit.rect.h * 0.5);
            menu.route(
                &mut doc.renderer,
                &UiInputEvent::MouseDown {
                    x,
                    y,
                    button: UiMouseButton::Left,
                },
            );
            menu.route(
                &mut doc.renderer,
                &UiInputEvent::MouseUp {
                    x,
                    y,
                    button: UiMouseButton::Left,
                },
            );
            let (queued, _) = menu.update(&world, &mut doc.renderer).unwrap();
            assert_eq!(queued.queue, [part(3, "Torso")]);
            assert_eq!(queued.reserved, 17.0);
            menu.route(&mut doc.renderer, &key(UiNamedKey::Escape));
            assert!(menu.update(&world, &mut doc.renderer).is_none());
            let vats = world.resource::<VatsState>();
            assert_eq!((vats.mode, vats.ap_reserved), (VatsMode::None, 0.0));
        }
    }
}
