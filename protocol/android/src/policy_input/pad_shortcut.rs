//! JNI for the controller combos that send a saved keyboard shortcut (nightjar#381): one physical
//! controller's gate (`nightjar_policy::controller::pad_shortcut`), which shortcut has which combo
//! (`nightjar_policy::shortcuts::pad`), and a combo's name on the controller in use.

use jni::JNIEnv;
use jni::objects::{JClass, JIntArray, JString};
use jni::sys::{jboolean, jint, jlong, jstring};
use nightjar_policy::controller::pad_shortcut::{Combo, Gate, MOONLIGHT, trigger_pulled};
use nightjar_policy::input_glyphs::Style;
use nightjar_policy::shortcuts::pad::{PadShortcuts, Target};
use serde::Deserialize;

use super::{new_jstring, write_ints};
use crate::string;

/// The controller holds `held` now.
const STEP: i32 = 0;
/// The timer the last answer asked for ran.
const TICK: i32 = 1;
/// The controller is not the game's now.
const OFF: i32 = 2;
/// Something without a place in the combos was pressed.
const PASS: i32 = 3;

/// One change of the controller, on the gate in `state`. The answer: what the PC may see, whether it
/// has to be sent other buttons first and which, the combo that fired or -1, and the milliseconds
/// until the next `TICK` or -1.
fn gate_op(state: &mut [i32; 5], op: i32, held: u32, assigned: u8, now_ms: u64) -> [i32; 5] {
    let mut gate = Gate::unpack(&MOONLIGHT, state.map(|v| v as u32));
    let step = match op {
        STEP => gate.step(held, assigned, now_ms),
        TICK => {
            gate.tick(now_ms);
            Default::default()
        }
        PASS => {
            gate.pass_on(now_ms);
            Default::default()
        }
        _ => {
            debug_assert_eq!(op, OFF);
            gate.off(held);
            Default::default()
        }
    };
    *state = gate.pack().map(|v| v as i32);
    [
        gate.visible(held) as i32,
        i32::from(step.before.is_some()),
        step.before.unwrap_or(0) as i32,
        step.fired.map_or(-1, |combo| combo.index() as i32),
        gate.due_in(now_ms)
            .map_or(-1, |ms| i32::try_from(ms).unwrap_or(i32::MAX)),
    ]
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_com_limelight_nvstream_jni_NightjarInputJni_padShortcutGate(
    mut env: JNIEnv,
    _: JClass,
    state: JIntArray,
    op: jint,
    held: jint,
    assigned: jint,
    now_ms: jlong,
    out: JIntArray,
) {
    let mut raw = [0i32; 5];
    if !crate::bridge::read_ints(&env, &state, &mut raw) {
        // The controller plays on as if there were no combos.
        write_ints(&mut env, &out, &[held, 0, 0, -1, -1]);
        return;
    }
    let answer = gate_op(
        &mut raw,
        op,
        held as u32,
        assigned as u8,
        u64::try_from(now_ms).unwrap_or(0),
    );
    write_ints(&mut env, &state, &raw);
    write_ints(&mut env, &out, &answer);
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_com_limelight_nvstream_jni_NightjarInputJni_padShortcutTrigger(
    _: JNIEnv,
    _: JClass,
    before: jint,
    now: jint,
) -> jboolean {
    let byte = |value: jint| value.clamp(0, 255) as u8;
    trigger_pulled(byte(before), byte(now)).into()
}

#[derive(Deserialize)]
struct Saved {
    id: String,
    keys: Vec<String>,
}

/// The combos in `text` that still fit the `saved` shortcuts (`[{"id","keys"}]`), after giving the
/// shortcut `change.0` the combo at `change.1` (-1: none). `ok` is false when another shortcut has
/// that combo or the shortcut is gone: nothing changes then. A text this version cannot read stays
/// as it is until a combo is chosen here.
fn assignments(text: &str, saved: &str, change: Option<(&str, i32)>) -> serde_json::Value {
    let saved: Vec<Saved> = serde_json::from_str(saved).unwrap_or_default();
    let targets = || {
        saved.iter().map(|s| Target {
            id: &s.id,
            keys: &s.keys,
        })
    };
    let read = PadShortcuts::parse(text);
    let unreadable = read.is_err() && !text.is_empty();
    let mut pads = read.unwrap_or_default();
    pads.retain(targets());
    let ok = change.is_none_or(|(id, combo)| {
        targets().find(|t| t.id == id).is_some_and(|target| {
            pads.assign(
                target,
                usize::try_from(combo).ok().and_then(Combo::from_index),
            )
        })
    });
    let owners: Vec<_> = Combo::ALL.map(|combo| pads.owner(combo)).to_vec();
    let text = if !pads.is_empty() {
        Some(pads.encode())
    } else if unreadable {
        Some(text.to_owned())
    } else {
        None
    };
    serde_json::json!({
        "ok": ok,
        "text": text,
        "owners": owners,
    })
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_com_limelight_nvstream_jni_NightjarInputJni_padShortcutAssignments(
    mut env: JNIEnv,
    _: JClass,
    text: JString,
    saved: JString,
    id: JString,
    combo: jint,
) -> jstring {
    let text = string(&mut env, &text).unwrap_or_default();
    let saved = string(&mut env, &saved).unwrap_or_default();
    let id = string(&mut env, &id);
    let answer = assignments(&text, &saved, id.as_deref().map(|id| (id, combo)));
    new_jstring(&mut env, &answer.to_string())
}

fn label(combo: i32, vendor: i32, direction: &str) -> Option<String> {
    let combo = Combo::from_index(usize::try_from(combo).ok()?)?;
    let style = Style::of_vendor(u16::try_from(vendor).unwrap_or(0));
    Some(combo.label(style, direction))
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_com_limelight_nvstream_jni_NightjarInputJni_padShortcutLabel(
    mut env: JNIEnv,
    _: JClass,
    combo: jint,
    vendor: jint,
    direction: JString,
) -> jstring {
    let direction = string(&mut env, &direction).unwrap_or_default();
    match label(combo, vendor, &direction) {
        Some(label) => new_jstring(&mut env, &label),
        None => std::ptr::null_mut(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use nightjar_policy::gamepad_constants::button::{BACK, X};

    #[test]
    fn a_combo_runs_through_the_packed_gate() {
        let mut state = [0; 5];
        let (back, both) = (BACK as i32, (BACK | X) as i32);
        assert_eq!(gate_op(&mut state, STEP, BACK, 1, 100), [0, 0, 0, -1, 250]);
        assert_eq!(
            gate_op(&mut state, STEP, BACK | X, 1, 150),
            [0, 0, 0, 0, -1]
        );
        assert_eq!(
            gate_op(&mut state, OFF, BACK | X, 1, 160),
            [0, 0, 0, -1, -1]
        );
        assert_eq!(gate_op(&mut state, STEP, 0, 1, 170), [0, 0, 0, -1, -1]);
        gate_op(&mut state, STEP, BACK, 1, 200);
        assert_eq!(
            gate_op(&mut state, TICK, BACK, 1, 450),
            [back, 0, 0, -1, -1]
        );
        gate_op(&mut state, STEP, 0, 0, 460);
        gate_op(&mut state, STEP, BACK, 2, 500);
        assert_eq!(
            gate_op(&mut state, STEP, BACK | X, 2, 510),
            [both, 1, back, -1, -1]
        );
    }

    #[test]
    fn assignments_follow_the_saved_shortcuts() {
        let saved = r#"[{"id":"a","keys":["WIN"]},{"id":"b","keys":["WIN","TAB"]}]"#;
        let first = assignments("", saved, Some(("a", 0)));
        assert_eq!(
            (&first["ok"], &first["owners"][0]),
            (&true.into(), &"a".into())
        );
        let text = first["text"].as_str().unwrap();
        let taken = assignments(text, saved, Some(("b", 0)));
        assert_eq!(taken["ok"], false);
        assert_eq!(taken["text"], first["text"]);
        assert_eq!(assignments(text, saved, Some(("gone", 1)))["ok"], false);
        assert!(assignments(text, saved, Some(("a", -1)))["text"].is_null());
        assert!(assignments(text, r#"[{"id":"a","keys":["TAB"]}]"#, None)["text"].is_null());
        assert_eq!(assignments(text, saved, None)["text"], first["text"]);
        // A newer version's text outlives a save here, until a combo is chosen.
        let newer = r#"{"version":2,"data":[]}"#;
        assert_eq!(assignments(newer, saved, None)["text"], newer);
        assert_eq!(assignments(newer, saved, Some(("a", -1)))["text"], newer);
        assert_eq!(
            assignments(newer, saved, Some(("a", 0)))["text"],
            first["text"]
        );
    }

    #[test]
    fn a_trigger_passes_a_waiting_select_on() {
        let mut state = [0; 5];
        gate_op(&mut state, STEP, BACK, 1, 100);
        let back = BACK as i32;
        assert_eq!(
            gate_op(&mut state, PASS, BACK, 1, 150),
            [back, 0, 0, -1, -1]
        );
        // Let go at once: the PC sees it for the rest of its shortest press.
        assert_eq!(gate_op(&mut state, STEP, 0, 1, 160), [back, 0, 0, -1, 40]);
    }

    #[test]
    fn labels_carry_the_controllers_own_names() {
        assert_eq!(label(0, 0x054C, "").as_deref(), Some("Share+□"));
        assert_eq!(label(3, 0, "D-pad up").as_deref(), Some("Select+D-pad up"));
        assert_eq!(label(7, 0, ""), None);
        assert_eq!(label(-1, 0, ""), None);
    }
}
