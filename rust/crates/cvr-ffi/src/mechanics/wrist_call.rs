//! THE IMMERSIVE HUD'S CALLS: while a call rings or is answered (UI_ComDevice.PhoneCallInformation's callPhase
//! IncomingCall or StartCall), the wrist panel (cvr-xr wrist_glance.rs) opens by itself over the off hand's wrist, as if
//! V had glanced at it, with the call -- the caller's video -- in the map's place (hud_natives' wrist layout), and
//! closes when the call ends.
use cvr_host::log;
use red4ext_abi::cname::CName;

/// How often the board is read, seconds.
const PERIOD_S: f64 = 0.1;

static STATE: std::sync::Mutex<(f64, bool)> = std::sync::Mutex::new((0.0, false));

/// The call's phase is IncomingCall or StartCall.
fn in_call() -> bool {
    (|| -> Result<bool, String> {
        let defs = super::boards::defs()?;
        let d = super::boards::definition(&defs, "UI_ComDevice")?;
        let board = super::boards::system_board(d)?;
        if board.is_null() {
            return Ok(false);
        }
        let incoming = super::lobby_rtti::enum_value("questPhoneCallPhase", "IncomingCall") as i64;
        let started = super::lobby_rtti::enum_value("questPhoneCallPhase", "StartCall") as i64;
        let phase = super::boards::variant_struct(&board, super::boards::field(d, "PhoneCallInformation")?, |data, class| {
            let p = class.property(CName::hashed("callPhase"))?;
            // SAFETY: the PhoneCallInformation value's enum field; its low byte holds the phase.
            Some(i64::from(unsafe { *p.value_ptr::<u8>(data) }))
        })?;
        Ok(phase.is_some_and(|p| p == incoming || p == started))
    })()
    .unwrap_or(false)
}

/// Every frame on the main thread.
pub(in crate::mechanics) fn tick(dt: f32) {
    let mut s = STATE.lock().unwrap_or_else(|p| p.into_inner());
    s.0 += f64::from(dt);
    if s.0 < PERIOD_S {
        return;
    }
    s.0 = 0.0;
    let call = in_call();
    let on = cvr_settings::launcher::immersive_hud() && call;
    // the phone's hotkey, with nothing to read and no call, hidden (phone_badge.rs)
    super::phone_badge::idle_hidden(cvr_settings::launcher::immersive_hud() && !call);
    if on != s.1 {
        log!("[wrist-glance] {}\n", if on { "a call: the wrist panel opens with it" } else { "no call" });
        s.1 = on;
    }
    cvr_xr::wrist_glance::set_held_open(on);
}

/// The session's end.
pub(in crate::mechanics) fn shutdown() {
    *STATE.lock().unwrap_or_else(|p| p.into_inner()) = (0.0, false);
    cvr_xr::wrist_glance::set_held_open(false);
}
