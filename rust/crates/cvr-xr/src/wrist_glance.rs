//! THE IMMERSIVE HUD'S WRIST GLANCE (cvr_settings::launcher::immersive_hud): V checks the off hand's wrist like a watch,
//! and the minimap and the quest tracker float over it (hud_quad.rs's minimap layer, hud_natives' wrist layout); the
//! quest markers in the world show only then (cvr-render world_markers.rs).
//!
//! The gesture is two cones, both in the tracking space at the hands' instant:
//! - the WRIST's: from the watch face on the back of the wrist (a little behind the grip, out on the back of the
//!   hand), along the back of the hand's normal -- it must contain the headset;
//! - the HEADSET's: from the head along its forward -- it must contain the watch face.
//!
//! Each cone's angle is off its axis (cvr_settings::launcher::wrist_cones, the VR menu's sliders). The glance starts
//! once both hold for DWELL_S, and ends once either has been out of its cone widened by a margin for RELEASE_S, so a
//! wrist held at the cone's edge neither flickers nor drops the map at a tremor.
//!
//! Axes are OpenXR's: X right, Y up, -Z forward. The grip pose's +X is the left palm's normal and the right hand's
//! back's (the OpenXR grip pose: "away from the palm" on the left, "into the palm" on the right), +Z back toward the
//! wrist.
use cvr_body::xr::{rotate_vector, Quat, Vec3};
use cvr_host::log;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Mutex;

use crate::hands::Pose;

/// The watch face from the grip's origin: back along the forearm to the wrist, out on the back of the hand.
pub const WRIST_BACK: f32 = 0.07;
pub const WATCH_OUT: f32 = 0.03;
/// Both cones holding this long start the glance; either out of its widened cone this long ends it.
pub const DWELL_S: f32 = 0.12;
pub const RELEASE_S: f32 = 0.30;
/// The cones widened while the glance is on: by half again, at least this many degrees.
pub const MARGIN_MIN_DEG: f32 = 8.0;
/// No glance at a wrist farther than this from the head (a pose gone wrong, an arm held out).
pub const REACH: f32 = 0.9;

/// One sample's measure: the angle off each cone's axis, degrees, and the watch face (tracking space).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Measure {
    pub wrist_deg: f32,
    pub head_deg: f32,
    pub watch: Vec3,
    pub distance: f32,
}

fn sub(a: Vec3, b: Vec3) -> Vec3 {
    Vec3 { x: a.x - b.x, y: a.y - b.y, z: a.z - b.z }
}
fn dot(a: Vec3, b: Vec3) -> f32 {
    a.x * b.x + a.y * b.y + a.z * b.z
}
fn len(a: Vec3) -> f32 {
    dot(a, a).sqrt()
}
fn angle_deg(a: Vec3, b: Vec3) -> f32 {
    let l = len(a) * len(b);
    if l < 1e-6 {
        return 180.0;
    }
    (dot(a, b) / l).clamp(-1.0, 1.0).acos().to_degrees()
}

/// The back of the hand's normal, in the grip's axes: -X on the left hand, +X on the right.
pub fn back_of_hand(left_hand: bool) -> Vec3 {
    Vec3 { x: if left_hand { -1.0 } else { 1.0 }, y: 0.0, z: 0.0 }
}

/// The cones' angles for the off hand's grip and the head (tracking space).
pub fn measure(grip: &Pose, head: &Pose, left_hand: bool) -> Measure {
    let back = back_of_hand(left_hand);
    let local = Vec3 { x: back.x * WATCH_OUT, y: 0.0, z: WRIST_BACK };
    let off = rotate_vector(grip.orientation, local);
    let watch = Vec3 { x: grip.position.x + off.x, y: grip.position.y + off.y, z: grip.position.z + off.z };
    let normal = rotate_vector(grip.orientation, back);
    let forward = rotate_vector(head.orientation, Vec3 { x: 0.0, y: 0.0, z: -1.0 });
    let to_head = sub(head.position, watch);
    Measure {
        wrist_deg: angle_deg(normal, to_head),
        head_deg: angle_deg(forward, sub(watch, head.position)),
        watch,
        distance: len(to_head),
    }
}

/// The glance's state between samples.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Glance {
    pub on: bool,
    /// How long the sample has disagreed with `on`.
    pub pending: f32,
}

/// The cones widened while on.
pub fn widened(cone: f32) -> f32 {
    cone + (cone * 0.5).max(MARGIN_MIN_DEG)
}

/// One step: `m` the sample (None: no pose, or the glance not wanted), `cones` the wrist's and the headset's, `dt` the
/// seconds since the last.
pub fn step(g: &mut Glance, m: Option<&Measure>, cones: (f32, f32), dt: f32) {
    let inside = m.is_some_and(|m| {
        let (w, h) = if g.on { (widened(cones.0), widened(cones.1)) } else { cones };
        m.distance <= REACH && m.wrist_deg <= w && m.head_deg <= h
    });
    if inside == g.on {
        g.pending = 0.0;
        return;
    }
    if m.is_none() {
        // nothing to look at: gone at once
        *g = Glance::default();
        return;
    }
    g.pending += dt.max(0.0);
    if g.pending >= if g.on { RELEASE_S } else { DWELL_S } {
        g.on = inside;
        g.pending = 0.0;
    }
}

struct State {
    glance: Glance,
    time: i64,
    watch: Vec3,
    head: Vec3,
    /// The off hand was located at the last sample (the watch face is current).
    tracked: bool,
}
static STATE: Mutex<State> = Mutex::new(State {
    glance: Glance { on: false, pending: 0.0 },
    time: 0,
    watch: Vec3 { x: 0.0, y: 0.0, z: 0.0 },
    head: Vec3 { x: 0.0, y: 0.0, z: 0.0 },
    tracked: false,
});
static ON: AtomicBool = AtomicBool::new(false);

/// The glance is on: the map and the quest tracker over the wrist, the quest markers in the world.
pub fn active() -> bool {
    ON.load(Ordering::Relaxed)
}

/// The panel held open without a glance (cvr-ffi mechanics/wrist_call.rs: a call ringing or answered). The quest markers in the
/// world still wait for the glance itself.
static HELD_OPEN: AtomicBool = AtomicBool::new(false);
pub fn set_held_open(on: bool) {
    HELD_OPEN.store(on, Ordering::Relaxed);
}
/// A call holds the panel open (the HUD lays the call's picture in the map's place).
pub fn held_open() -> bool {
    HELD_OPEN.load(Ordering::Relaxed)
}

/// Where the panel is shown -- the watch face and the head (tracking space) -- while V glances at the wrist or it is
/// held open, the off hand tracked.
pub fn anchor() -> Option<(Vec3, Vec3)> {
    if !active() && !HELD_OPEN.load(Ordering::Relaxed) {
        return None;
    }
    let s = STATE.lock().unwrap_or_else(|p| p.into_inner());
    s.tracked.then_some((s.watch, s.head))
}

/// The off hand: the left, or the right with the left-handed controls.
pub fn off_hand() -> usize {
    if cvr_settings::lc!(xrLeftHanded) != 0 { 1 } else { 0 }
}

/// Each locate of the off hand (cvr_xr_locate_hands): its grip, None when it was not located, and the raw head, in the
/// tracking space at `time` (ns).
pub fn update(hand: usize, grip: Option<&Pose>, head: &Pose, time: i64) {
    let mut s = STATE.lock().unwrap_or_else(|p| p.into_inner());
    let dt = if s.time != 0 && time > s.time { ((time - s.time) as f32 * 1e-9).min(0.1) } else { 0.0 };
    s.time = time;
    let wanted = cvr_settings::launcher::immersive_hud();
    let m = grip.filter(|_| wanted).map(|g| measure(g, head, hand == 0));
    let (w, h) = cvr_settings::launcher::wrist_cones();
    let was = s.glance.on;
    step(&mut s.glance, m.as_ref(), (w as f32, h as f32), dt);
    s.tracked = m.is_some();
    if let Some(m) = m {
        s.watch = m.watch;
        s.head = head.position;
    }
    if s.glance.on != was {
        match m {
            Some(m) => log!(
                "[wrist-glance] {} (wrist {:.1} of {w} deg, view {:.1} of {h} deg, {:.2} m)\n",
                if s.glance.on { "on" } else { "off" },
                m.wrist_deg,
                m.head_deg,
                m.distance
            ),
            None => log!("[wrist-glance] off (no hand pose, or the immersive HUD is off)\n"),
        }
    }
    ON.store(s.glance.on, Ordering::Relaxed);
}

/// The panel's pose over the watch face, facing the head, upright: its bottom edge `lift` metres over the watch face,
/// `height` tall. Returns the orientation and the centre.
pub fn panel_pose(watch: Vec3, head: Vec3, lift: f32, height: f32) -> (Quat, Vec3) {
    let centre = Vec3 { x: watch.x, y: watch.y + lift + height * 0.5, z: watch.z };
    // the quad's +Z toward the eye, its +Y kept in the vertical plane through it
    let mut z = sub(head, centre);
    let l = len(z);
    z = if l > 1e-4 { Vec3 { x: z.x / l, y: z.y / l, z: z.z / l } } else { Vec3 { x: 0.0, y: 0.0, z: 1.0 } };
    let up = Vec3 { x: 0.0, y: 1.0, z: 0.0 };
    let mut x = Vec3 { x: up.y * z.z - up.z * z.y, y: up.z * z.x - up.x * z.z, z: up.x * z.y - up.y * z.x };
    let lx = len(x);
    x = if lx > 1e-4 { Vec3 { x: x.x / lx, y: x.y / lx, z: x.z / lx } } else { Vec3 { x: 1.0, y: 0.0, z: 0.0 } };
    let y = Vec3 { x: z.y * x.z - z.z * x.y, y: z.z * x.x - z.x * x.z, z: z.x * x.y - z.y * x.x };
    (quat_from_axes(x, y, z), centre)
}

/// The rotation taking X, Y, Z to the orthonormal `x`, `y`, `z`.
pub fn quat_from_axes(x: Vec3, y: Vec3, z: Vec3) -> Quat {
    let (m00, m11, m22) = (x.x, y.y, z.z);
    let trace = m00 + m11 + m22;
    let q = if trace > 0.0 {
        let s = (trace + 1.0).sqrt() * 2.0;
        Quat { w: 0.25 * s, x: (y.z - z.y) / s, y: (z.x - x.z) / s, z: (x.y - y.x) / s }
    } else if m00 > m11 && m00 > m22 {
        let s = (1.0 + m00 - m11 - m22).sqrt() * 2.0;
        Quat { w: (y.z - z.y) / s, x: 0.25 * s, y: (y.x + x.y) / s, z: (z.x + x.z) / s }
    } else if m11 > m22 {
        let s = (1.0 + m11 - m00 - m22).sqrt() * 2.0;
        Quat { w: (z.x - x.z) / s, x: (y.x + x.y) / s, y: 0.25 * s, z: (z.y + y.z) / s }
    } else {
        let s = (1.0 + m22 - m00 - m11).sqrt() * 2.0;
        Quat { w: (x.y - y.x) / s, x: (z.x + x.z) / s, y: (z.y + y.z) / s, z: 0.25 * s }
    };
    let n = (q.x * q.x + q.y * q.y + q.z * q.z + q.w * q.w).sqrt();
    Quat { x: q.x / n, y: q.y / n, z: q.z / n, w: q.w / n }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn v(x: f32, y: f32, z: f32) -> Vec3 {
        Vec3 { x, y, z }
    }
    fn axis_angle(axis: Vec3, deg: f32) -> Quat {
        let (s, c) = ((deg.to_radians() * 0.5).sin(), (deg.to_radians() * 0.5).cos());
        Quat { x: axis.x * s, y: axis.y * s, z: axis.z * s, w: c }
    }
    fn close(a: Vec3, b: Vec3) -> bool {
        len(sub(a, b)) < 1e-4
    }

    /// The left hand raised in front of the chest, the forearm across the body, the back of the wrist turned up to
    /// the eyes: the grip's -X (the back of the left hand) points up and the hand's forward (-Z) to the right.
    fn checking_the_watch() -> (Pose, Pose) {
        let head = Pose { orientation: axis_angle(v(1.0, 0.0, 0.0), -40.0), position: v(0.0, 1.7, 0.0) };
        // -X up: a roll of -90 degrees about Z takes -X to +Y; then -Z to +X: a yaw of -90 about Y first.
        let q = cvr_body::xr::multiply_quat(axis_angle(v(0.0, 1.0, 0.0), -90.0), axis_angle(v(0.0, 0.0, 1.0), -90.0));
        let grip = Pose { orientation: q, position: v(-0.02, 1.32, -0.42) };
        (grip, head)
    }

    #[test]
    fn the_back_of_the_wrist_toward_the_eyes_is_a_glance() {
        let (grip, head) = checking_the_watch();
        let back = rotate_vector(grip.orientation, back_of_hand(true));
        assert!(close(back, v(0.0, 1.0, 0.0)), "the back of the hand is up: {back:?}");
        let m = measure(&grip, &head, true);
        // the watch face behind the grip (toward the elbow, on the left) and up on the back of the hand
        assert!(close(m.watch, v(-0.09, 1.35, -0.42)), "{:?}", m.watch);
        assert!(m.head_deg < 30.0, "{m:?}");
        // the wrist's angle is its back's (straight up here) to the head
        assert!((m.wrist_deg - angle_deg(v(0.0, 1.0, 0.0), sub(head.position, m.watch))).abs() < 0.01, "{m:?}");
        // turned 50 degrees on toward the eyes, about the forearm: inside a 12 degree cone
        let turned = Pose { orientation: cvr_body::xr::multiply_quat(axis_angle(v(1.0, 0.0, 0.0), 50.0), grip.orientation), ..grip };
        assert!(measure(&turned, &head, true).wrist_deg < 12.0, "{:?}", measure(&turned, &head, true));
        // the hand turned palm up is no glance, nor the right hand's mirror of the pose
        let palm_up = Pose { orientation: cvr_body::xr::multiply_quat(grip.orientation, axis_angle(v(0.0, 0.0, 1.0), 180.0)), ..grip };
        assert!(measure(&palm_up, &head, true).wrist_deg > 120.0);
        assert!(measure(&grip, &head, false).wrist_deg > 120.0);
        // looking away from it
        let away = Pose { orientation: axis_angle(v(0.0, 1.0, 0.0), 90.0), ..head };
        assert!(measure(&grip, &away, true).head_deg > 60.0);
    }

    #[test]
    fn the_glance_dwells_and_holds_past_its_cones() {
        let at = |w: f32, h: f32| Measure { wrist_deg: w, head_deg: h, watch: v(0.0, 0.0, 0.0), distance: 0.5 };
        let cones = (10.0, 30.0);
        let mut g = Glance::default();
        step(&mut g, Some(&at(5.0, 10.0)), cones, 0.05);
        assert!(!g.on, "not before the dwell");
        step(&mut g, Some(&at(5.0, 10.0)), cones, 0.08);
        assert!(g.on);
        // past the cone, inside the widened one: held
        step(&mut g, Some(&at(16.0, 40.0)), cones, 1.0);
        assert!(g.on && g.pending == 0.0);
        // out of it: released after RELEASE_S, not before
        step(&mut g, Some(&at(19.0, 10.0)), cones, 0.2);
        assert!(g.on);
        step(&mut g, Some(&at(5.0, 10.0)), cones, 0.01);
        step(&mut g, Some(&at(19.0, 10.0)), cones, 0.2);
        assert!(g.on, "a moment back inside starts the release again");
        step(&mut g, Some(&at(19.0, 10.0)), cones, 0.15);
        assert!(!g.on);
        // too far, or no pose
        let mut g = Glance { on: true, pending: 0.0 };
        step(&mut g, None, cones, 0.0);
        assert!(!g.on);
        let far = Measure { distance: 1.5, ..at(1.0, 1.0) };
        step(&mut g, Some(&far), cones, 1.0);
        assert!(!g.on);
    }

    #[test]
    fn the_panel_stands_over_the_wrist_facing_the_eye() {
        let (watch, head) = (v(0.1, 1.3, -0.4), v(0.0, 1.7, 0.0));
        let (q, c) = panel_pose(watch, head, 0.05, 0.12);
        assert!(close(c, v(0.1, 1.41, -0.4)));
        let z = rotate_vector(q, v(0.0, 0.0, 1.0));
        let to_eye = sub(head, c);
        assert!(angle_deg(z, to_eye) < 0.1, "it faces the eye");
        let x = rotate_vector(q, v(1.0, 0.0, 0.0));
        assert!(x.y.abs() < 1e-5, "level: {x:?}");
        let y = rotate_vector(q, v(0.0, 1.0, 0.0));
        assert!(y.y > 0.0, "upright");
    }
}
