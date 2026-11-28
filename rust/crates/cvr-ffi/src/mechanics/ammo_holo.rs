//! THE IMMERSIVE HUD'S AMMO HOLOGRAM (cvr_settings::launcher::immersive_hud): the drawn gun's magazine count and its
//! reserve on a small glass quad floating beside the gun -- to its left in the right hand, to its right in the left --
//! by the receiver, fixed to the gun (it moves and turns with it, facing back toward the shooter), drawn over the
//! world as V's implant overlay (cvr_xr::ammo_overlay: an OpenXR quad layer of its ink; the quad's own mesh is never
//! shown), in place of the HUD's ammo counter (hidden while the immersive HUD is on,
//! hud_layout.rs).
//!
//! It shows when the game would show its own counter (hud_natives::game_ammo_counter_shown: once V has the hand
//! implant, with a ranged weapon out, outside scenes), with a gun -- not a melee weapon, the fists or the arm
//! cyberware -- whose magazine has a capacity. What it shows and where it floats are crate::ammo_holo_layout (checked
//! and drawn to images by its tests, without the game). The quad is the lobby's
//! holo template (vr_lobby_holo.ent, its ink canvas CW x CH) scaled down through its display mesh's visualScale, as the
//! VR menu sizes its glass; it is spawned once while the immersive HUD is on and a player exists, placed every frame off
//! the hand that holds the gun (VRHandRawWorld: it is on the grip, so the receiver is just ahead of and above it,
//! whatever the barrel's length), turned with the gun -- the weapon entity's rotation, so its face is set by the
//! barrel (not the muzzle slot's rotation, which follows the hand) -- and deleted when the switch goes off, the player
//! goes, or the session ends.
use super::lobby_ink as ink;
use super::lobby_spawn::{self as sp, quad_pose, Surface, V3};
use crate::ammo_holo_layout::{self as layout, CH, CW, QUAD_W};
use crate::script_call::Value;
use cvr_host::log;
use red4ext_abi::handle::Handle;
use std::sync::Mutex;

const ENT: &str = "vrport\\ui\\vr_lobby_holo.ent";
const UI: &str = "vrp_lobby_ui";
const TAG: &str = "VRAmmoHolo";
/// Fade in and out, per second.
const FADE: f64 = 6.0;
/// A failed spawn is tried again after this long.
const RETRY_S: f64 = 2.0;
/// The player must have been there this long before the quad is spawned: one spawned while a save is still loading is
/// never given its world widget's entry, so never painted.
const SETTLE_S: f64 = 2.0;
/// A quad not painted this long after its spawn is deleted and spawned again.
const READY_TIMEOUT_S: f64 = 5.0;

#[derive(Default)]
struct State {
    s: Surface,
    scaled: bool,
    built: bool,
    ready: bool,
    body: Handle,
    mag: Handle,
    reserve: Handle,
    shown: Option<layout::Readout>,
    alpha: f64,
    shown_alpha: Option<f64>,
    retry_in: f64,
    /// The player the quad was spawned for, and how long it has been there.
    player: usize,
    settled: f64,
    /// Seconds since the spawn, while not ready.
    waiting: f64,
    /// The last reason it was or was not shown, logged on each change.
    why: &'static str,
}
// SAFETY: touched on the game's main thread only (the mechanics' tick and shutdown).
unsafe impl Send for State {}

static STATE: Mutex<Option<State>> = Mutex::new(None);

/// Where tracking puts the hand holding the gun, world space.
fn grip(left_hand: bool) -> Option<V3> {
    let p = sp::native::<[f32; 4]>("VRHandRawWorld", &[Value::Int32(if left_hand { 0 } else { 1 })])?;
    (p[3] >= 0.5 && p[..3].iter().all(|v| v.is_finite())).then(|| [p[0], p[1], p[2]].map(f64::from))
}

fn despawn(st: &mut State) {
    cvr_xr::ammo_overlay::publish(None);
    sp::delete(st.s.id);
    *st = State::default();
}

/// The quad, relative to the game's camera at `view` (its world position and rotation), handed to the overlay with the
/// ink target it shows: drawn over the frame's picture as V's implant (cvr_xr::ammo_overlay), never the world mesh.
fn publish(st: &State, c: V3, r: V3, u: V3, view: (V3, [f64; 4]), scale: f64) {
    let Some(source) = cvr_rig::vrik::menu_surface::surface_resource(st.s.comp.instance as usize) else {
        cvr_xr::ammo_overlay::publish(None);
        return;
    };
    let (vp, vq) = view;
    let inverse = [-vq[0], -vq[1], -vq[2], vq[3]];
    let local = |v: V3| layout::rotate(inverse, v).map(|x| x as f32);
    cvr_xr::ammo_overlay::publish(Some(cvr_xr::ammo_overlay::Placement {
        source,
        centre: local([c[0] - vp[0], c[1] - vp[1], c[2] - vp[2]]),
        right: local(r),
        up: local(u),
        width: (QUAD_W * scale) as f32,
        height: (layout::QUAD_H * scale) as f32,
    }));
}

fn text(body: &Handle, b: &layout::TextBox, colour: layout::C3) -> Handle {
    ink::text(body, b.x, b.y, b.w, b.h, "", b.size, colour, b.align.ink(), false, None)
}

fn build(st: &mut State) {
    let body = ink::canvas(&st.s.root, 0.0, 0.0, CW, CH);
    st.mag = text(&body, &layout::MAG, layout::CYAN);
    let [x, y, w, h, a] = layout::DIVIDER;
    ink::rect(&body, x, y, w, h, layout::CYAN_DIM, a);
    st.reserve = text(&body, &layout::RESERVE, layout::CYAN_DIM);
    ink::opacity(&body, 0.0);
    st.shown_alpha = Some(0.0);
    st.body = body;
    st.built = true;
}

/// The readout (layout::readout), written only when it changed.
fn fill(st: &mut State, r: layout::Readout) {
    if st.shown.as_ref() == Some(&r) {
        return;
    }
    ink::set_text(&st.mag, &r.mag);
    ink::tint(&st.mag, layout::mag_colour(&r));
    ink::set_text(&st.reserve, &r.reserve);
    st.shown = Some(r);
}

/// Every frame on the main thread, after the weapon frame.
pub(in crate::mechanics) fn tick(dt: f32) {
    let dt = f64::from(dt);
    let mut guard = STATE.lock().unwrap_or_else(|p| p.into_inner());
    let st = guard.get_or_insert_with(State::default);
    let p = super::menu_rt::player();
    if !cvr_settings::launcher::immersive_hud() || p.is_null() || st.player != p.instance as usize {
        if st.s.id.is_some() {
            despawn(st);
        }
        st.player = if cvr_settings::launcher::immersive_hud() { p.instance as usize } else { 0 };
        st.settled = 0.0;
        if p.is_null() || !cvr_settings::launcher::immersive_hud() {
            return;
        }
    }
    st.settled += dt;
    if st.settled < SETTLE_S {
        return;
    }
    // what it would show, and where
    let wpn = super::weapon::active_weapon(&p);
    let melee = !wpn.is_null() && super::weapon::is_melee(&wpn);
    let capacity = if wpn.is_null() || melee { 0 } else { super::reload_core::mag_capacity(&wpn) };
    let left_hand = super::left_handed::left_handed();
    let rotation = if capacity > 0 { super::weapon::weapon_rotation(&wpn) } else { None };
    let pose = rotation.and_then(|q| grip(left_hand).map(|g| (g, q)));
    let view = sp::view_world();
    let eye = view.map(|(e, _)| e);
    let game = crate::hud_natives::game_ammo_counter_shown();
    let why = match () {
        _ if wpn.is_null() => "no weapon drawn",
        _ if melee => "a melee weapon or the fists",
        _ if capacity <= 0 => "no magazine",
        _ if rotation.is_none() => "no weapon rotation",
        _ if pose.is_none() => "no hand pose",
        _ if eye.is_none() => "no view",
        _ if !game => "the game hides its ammo counter",
        _ => "shown",
    };
    let want = why == "shown";
    if st.why != why {
        log!("[ammo-holo] {why}\n");
        st.why = why;
    }

    if st.s.id.is_none() {
        st.retry_in -= dt;
        if st.retry_in > 0.0 {
            return;
        }
        let at = eye.unwrap_or([0.0; 3]);
        st.s.id = sp::spawn_tagged(ENT, "", at, [0.0, 0.0, 0.0, 1.0], &[TAG]);
        if st.s.id.is_none() {
            log!("[ammo-holo] spawn of {ENT} failed; retrying in {RETRY_S} s\n");
            st.retry_in = RETRY_S;
            return;
        }
        st.waiting = 0.0;
        log!("[ammo-holo] spawned\n");
    }
    if !st.ready {
        st.waiting += dt;
        if st.waiting > READY_TIMEOUT_S {
            log!("[ammo-holo] not painted {READY_TIMEOUT_S} s after its spawn; spawning it again\n");
            let (player, settled) = (st.player, st.settled);
            despawn(st);
            (st.player, st.settled) = (player, settled);
            return;
        }
    }
    if !st.s.resolve(UI) {
        return;
    }
    if !st.scaled {
        let display = sp::find_comp(&st.s.entity, "display");
        if display.is_null() {
            return;
        }
        // SAFETY: the mesh component's Vector3 property.
        if let Some(v) = unsafe { crate::script_call::property(display.instance, "visualScale") } {
            unsafe { *(v as *mut [f32; 3]) = [QUAD_W as f32, (QUAD_W * CH / CW) as f32, 1.0] };
        }
        super::belt::toggle(&display, false);
        st.scaled = true;
    }
    if !st.built {
        build(st);
    }
    if !st.ready {
        if !st.s.painted() {
            return;
        }
        // Its display mesh stays off: the surface is painted all the same, and the overlay shows it.
        st.ready = true;
        log!("[ammo-holo] quad ready ({QUAD_W} m wide, drawn as an overlay)\n");
    }

    if let (true, Some((grip, q)), Some(view)) = (want, pose, view) {
        let (offset, scale) = cvr_settings::launcher::ammo_placement();
        let adj = layout::Adjust { offset, scale };
        let (c, r, u) = layout::frame(grip, q, left_hand, adj);
        // the hidden mesh kept with the gun, so its widget is painted as a nearby one
        sp::set_world(&st.s.entity, c, quad_pose(r, u));
        let mag = super::reload_core::mag_ammo(&wpn).unwrap_or(0);
        let reserve = super::reload_core::reserve_ammo(&wpn);
        fill(st, layout::readout(mag, reserve, capacity));
        publish(st, c, r, u, view, scale);
    } else {
        cvr_xr::ammo_overlay::publish(None);
    }
    let target = if want { 1.0 } else { 0.0 };
    st.alpha = if st.alpha < target { (st.alpha + FADE * dt).min(target) } else { (st.alpha - FADE * dt).max(target) };
    if st.shown_alpha != Some(st.alpha) {
        ink::opacity(&st.body, st.alpha);
        st.shown_alpha = Some(st.alpha);
    }
}

/// The session's end: the quad goes with it.
pub(in crate::mechanics) fn shutdown() {
    let mut guard = STATE.lock().unwrap_or_else(|p| p.into_inner());
    if let Some(st) = guard.as_mut() {
        despawn(st);
    }
}
