//! A one-branch schematic workbench, assembled statement by statement, for this crate's tests and
//! the binary's. The seven vanilla branches are checked against `Fallout3.esm` by
//! `tests/schematics_real_data.rs`.

use byroredux_plugin::esm::records::{ScriptRecord, ScriptRef, ScriptType};

use super::*;

pub const NOTE: u32 = 0xA1;
pub const SCRAP: u32 = 0xB1;
pub const CAPS: u32 = 0xB2;
pub const WEAPON: u32 = 0xC1;
pub const BONUS: u32 = 0xD1;
pub const MSG: u32 = 0xE1;

// `SCRO` slots, 1-based.
const R_PLAYER: u8 = 1;
const R_NOTE: u8 = 2;
const R_SCRAP: u8 = 3;
const R_CAPS: u8 = 4;
const R_WEAPON: u8 = 5;
const R_BONUS: u8 = 6;
const R_MSG: u8 = 7;
// Locals.
const BUTTON: u8 = 1;
const CONDITION: u8 = 2;

pub fn statement(op: u16, payload: &[u8]) -> Vec<u8> {
    let mut out = op.to_le_bytes().to_vec();
    out.extend_from_slice(&(payload.len() as u16).to_le_bytes());
    out.extend_from_slice(payload);
    out
}

pub fn on_player(cmd: u16, payload: &[u8]) -> Vec<u8> {
    let mut out = vec![0x1c, 0, R_PLAYER, 0];
    out.extend(statement(cmd, payload));
    out
}

fn set(tag: u8, slot: u8, expr: &[u8]) -> Vec<u8> {
    let mut payload = vec![tag, slot, 0, expr.len() as u8, 0];
    payload.extend_from_slice(expr);
    statement(0x15, &payload)
}

fn arm(op: u16, expr: &[u8]) -> Vec<u8> {
    let mut payload = vec![0, 0, expr.len() as u8, 0];
    payload.extend_from_slice(expr);
    statement(op, &payload)
}

fn otherwise() -> Vec<u8> {
    statement(0x17, &[0, 0])
}

fn end_if() -> Vec<u8> {
    statement(0x19, &[])
}

/// `' X' cmd` (implicit caller) or `' r<player>' 'X' cmd`, with one argument.
fn call(on_player: bool, cmd: u16, arg: &[u8]) -> Vec<u8> {
    let mut out = if on_player { vec![b' ', b'r', R_PLAYER, 0, b'X'] } else { vec![b' ', b'X'] };
    out.extend_from_slice(&cmd.to_le_bytes());
    out.extend_from_slice(&(2 + arg.len() as u16).to_le_bytes());
    out.extend_from_slice(&[1, 0]);
    out.extend_from_slice(arg);
    out
}

fn form(slot: u8) -> [u8; 3] {
    [b'r', slot, 0]
}

fn int(value: i32) -> Vec<u8> {
    [&b"n"[..], &value.to_le_bytes()].concat()
}

pub fn show() -> Vec<u8> {
    statement(SHOW_MESSAGE, &[1, 0, b'r', R_MSG, 0, 0, 0, 0, 0, 0, 0])
}

fn remove(item: u8, count: i32) -> Vec<u8> {
    on_player(REMOVE_ITEM, &[&[3, 0][..], &form(item), &int(count), &int(1)].concat())
}

/// A workbench script (form id 1) whose one branch is button 2, with `extra` spliced into its commit.
/// It checks for one [`SCRAP`] and ten [`CAPS`], removes `caps_removed` caps and adds one [`WEAPON`]
/// at `Repair / 100` times [`BONUS`], gated on [`NOTE`].
pub fn workbench(extra: Vec<u8>, caps_removed: i32) -> ScriptRecord {
    let local = |slot: u8| vec![b' ', b's', slot, 0];
    let locked = [call(false, GET_HAS_NOTE, &form(R_NOTE)), b" 0 ==".to_vec()].concat();
    let enough = [
        call(true, GET_ITEM_COUNT, &form(R_SCRAP)),
        b" 0 >".to_vec(),
        call(true, GET_ITEM_COUNT, &form(R_CAPS)),
        b" 10 >= &&".to_vec(),
    ]
    .concat();
    let commit = [
        show(),
        remove(R_SCRAP, 1),
        remove(R_CAPS, caps_removed),
        set(b'f', CONDITION, &[&[b' ', b'f', CONDITION, 0][..], &[b' ', b'G', R_BONUS, 0], b" *"].concat()),
        arm(0x16, &[&[b' ', b'f', CONDITION, 0][..], b" 100 >"].concat()),
        set(b'f', CONDITION, b" 100"),
        end_if(),
        on_player(ADD_ITEM_HEALTH_PERCENT, &[&[3, 0][..], &form(R_WEAPON), &int(1), &[b'f', CONDITION, 0]].concat()),
        extra,
    ]
    .concat();
    let repair = call(true, GET_ACTOR_VALUE, &[39, 0]);
    let body = [
        set(b's', BUTTON, &[&b" X"[..], &GET_BUTTON_PRESSED.to_le_bytes(), &[0, 0]].concat()),
        arm(0x16, &[local(BUTTON), b" 0 >".to_vec()].concat()),
        set(b'f', CONDITION, &[repair, b" 100 /".to_vec()].concat()),
        arm(0x16, &[local(BUTTON), b" 2 ==".to_vec()].concat()),
        arm(0x16, &locked),
        show(),
        otherwise(),
        arm(0x16, &enough),
        commit,
        otherwise(),
        show(),
        end_if(),
        end_if(),
        end_if(),
        end_if(),
    ]
    .concat();
    let compiled = [
        statement(0x1d, &[]),
        statement(0x10, &[0, 0, 0, 0, 0, 0]),
        body,
        statement(0x11, &[]),
    ]
    .concat();
    ScriptRecord {
        form_id: 1,
        script_type: ScriptType::Object,
        compiled_size: compiled.len() as u32,
        compiled,
        refs: [PLAYER_REFERENCE, NOTE, SCRAP, CAPS, WEAPON, BONUS, MSG].map(ScriptRef::Object).to_vec(),
        ..Default::default()
    }
}
