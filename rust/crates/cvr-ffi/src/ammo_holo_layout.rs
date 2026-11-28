//! THE AMMO HOLOGRAM'S LAYOUT AND PLACEMENT (mechanics::ammo_holo draws it in the game): what the quad shows and where
//! it floats, kept apart from the game so it can be checked -- and drawn to an image -- without running it.
//!
//! - The readout on the holo template's ink canvas (CW x CH design units): the magazine's three digits, a divider, the
//!   reserve's four digits; the magazine in red when it is low.
//! - The placement: off the hand on the grip (forward to the receiver, up to it, out to the side by a gap plus half the
//!   quad), fixed to the gun -- it moves and turns with the gun, like a sight, rather than turning to the eye: facing
//!   back along the barrel, toed in toward the gun and tilted up, where the eye is in an ordinary hold. World axes as the
//!   game's: X right, Y forward, Z up.
//!
//! The tests (`cargo test -p cvr-ffi ammo_holo_layout`) check the readout's text and fit and the placement's maths.

/// An RGB colour, 0..1 (the ink kit's C3).
pub type C3 = [f64; 3];
pub type V3 = [f64; 3];

/// The holo template's ink canvas.
pub const CW: f64 = 2580.0;
pub const CH: f64 = 1980.0;
/// The quad's width in metres (its height at the canvas's aspect).
pub const QUAD_W: f64 = 0.255;
pub const QUAD_H: f64 = QUAD_W * CH / CW;
/// Where it floats from the grip, in metres: forward to the receiver, up to it, and out to the side by a gap plus half
/// the quad, so its near edge stays clear of the gun.
pub const FORWARD: f64 = 0.06;
pub const UP: f64 = 0.07;
pub const GAP: f64 = 0.05;
pub const SIDE: f64 = GAP + QUAD_W / 2.0;
/// Its fixed angle in the gun's frame: facing back along the barrel, turned this far in toward the gun and tilted this
/// far up -- toward the eye of a shooter holding the gun in front of them (behind it, above it, a little inside).
pub const TOE_IN_DEG: f64 = 20.0;
pub const TILT_UP_DEG: f64 = 15.0;
/// The magazine is low at or under this share of its capacity.
pub const LOW: f64 = 0.25;
/// The HUD's own colours.
pub const CYAN: C3 = [0.369, 0.965, 1.0];
pub const CYAN_DIM: C3 = [0.25, 0.62, 0.66];
pub const RED: C3 = [1.0, 0.36, 0.32];

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Align {
    Left,
    Right,
}
impl Align {
    /// The ink kit's word for it.
    pub fn ink(self) -> &'static str {
        match self {
            Align::Left => "left",
            Align::Right => "right",
        }
    }
}
/// A text's box on the canvas and its font size (design units).
#[derive(Clone, Copy, Debug)]
pub struct TextBox {
    pub x: f64,
    pub y: f64,
    pub w: f64,
    pub h: f64,
    pub size: f64,
    pub align: Align,
}
/// The magazine's count: big, right-aligned against the divider. (Its three figures and the reserve's four fit the
/// canvas with a margin of MARGIN each side: the tests check the widths, figures estimated at DIGIT_ADVANCE of the size.)
pub const MAG: TextBox = TextBox { x: 80.0, y: 340.0, w: 1360.0, h: 1100.0, size: 900.0, align: Align::Right };
/// The divider between them: x, y, w, h, opacity -- a short line standing on the shared baseline (1205), about the
/// reserve's figures' height.
pub const DIVIDER: [f64; 5] = [1500.0, 825.0, 18.0, 380.0, 0.9];
/// The reserve: smaller, left-aligned after the divider, on the magazine's baseline.
pub const RESERVE: TextBox = TextBox { x: 1580.0, y: 694.0, w: 920.0, h: 700.0, size: 460.0, align: Align::Left };
/// The canvas's margin each side, and a figure's advance as a share of the font size (the HUD font's figures are about
/// half an em; this errs wide) -- the readout test's estimate of the numbers' widths.
pub const MARGIN: f64 = 80.0;
pub const DIGIT_ADVANCE: f64 = 0.476;

/// What the readout says.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Readout {
    pub mag: String,
    pub reserve: String,
    pub low: bool,
}
/// The magazine and the reserve as the HUD writes them (three and four digits), low at or under LOW of the capacity.
pub fn readout(mag: i32, reserve: i32, capacity: i32) -> Readout {
    Readout {
        mag: format!("{:03}", mag.clamp(0, 999)),
        reserve: format!("{:04}", reserve.clamp(0, 9999)),
        low: f64::from(mag) <= LOW * f64::from(capacity),
    }
}
/// The magazine's colour.
pub fn mag_colour(r: &Readout) -> C3 {
    if r.low { RED } else { CYAN }
}

fn add(a: V3, b: V3) -> V3 {
    [a[0] + b[0], a[1] + b[1], a[2] + b[2]]
}
#[cfg(test)]
fn sub(a: V3, b: V3) -> V3 {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}
fn mul(a: V3, s: f64) -> V3 {
    [a[0] * s, a[1] * s, a[2] * s]
}
fn cross(a: V3, b: V3) -> V3 {
    [a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]]
}
fn norm(v: V3) -> V3 {
    let l = (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt();
    if l > 1e-6 { mul(v, 1.0 / l) } else { [0.0, 0.0, 1.0] }
}
/// `v` turned by the unit quaternion `q` (x, y, z, w).
pub fn rotate(q: [f64; 4], v: V3) -> V3 {
    let u = [q[0], q[1], q[2]];
    let t = mul(cross(u, v), 2.0);
    add(add(v, mul(t, q[3])), cross(u, t))
}

/// The player's adjustment (the settings' sliders): `offset` metres out to the side away from the gun, up and forward,
/// and `scale` of the quad's size (its near edge kept GAP clear of the gun).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Adjust {
    pub offset: V3,
    pub scale: f64,
}
impl Default for Adjust {
    fn default() -> Self {
        Adjust { offset: [0.0; 3], scale: 1.0 }
    }
}

/// The quad's centre, right and up, fixed to the gun: off the hand on the grip, in the gun's rotation `q` (the weapon
/// entity's: forward +Y along the barrel, right +X, up +Z), its face (r x u) back along the barrel, toed in and tilted
/// up, moved and sized by `adj`. In the right hand it floats to the gun's left, in the left hand to its right (the
/// toe-in and the side offset mirrored with it).
pub fn frame(grip: V3, q: [f64; 4], left_hand: bool, adj: Adjust) -> (V3, V3, V3) {
    let (right, fwd, up) = (rotate(q, [1.0, 0.0, 0.0]), rotate(q, [0.0, 1.0, 0.0]), rotate(q, [0.0, 0.0, 1.0]));
    let side = if left_hand { right } else { mul(right, -1.0) };
    let out = GAP + QUAD_W * adj.scale / 2.0 + adj.offset[0];
    let c = add(add(add(grip, mul(fwd, FORWARD + adj.offset[2])), mul(side, out)), mul(up, UP + adj.offset[1]));
    let (toe, tilt) = (TOE_IN_DEG.to_radians(), TILT_UP_DEG.to_radians());
    let n = norm(add(add(mul(fwd, -toe.cos() * tilt.cos()), mul(side, -toe.sin() * tilt.cos())), mul(up, tilt.sin())));
    let r = norm(cross(up, n));
    (c, r, cross(n, r))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_readout_writes_counts_as_the_hud() {
        assert_eq!(readout(12, 240, 30), Readout { mag: "012".into(), reserve: "0240".into(), low: false });
        assert_eq!(readout(7, 466, 30).low, true);
        assert_eq!(readout(-3, 12345, 30), Readout { mag: "000".into(), reserve: "9999".into(), low: true });
        // the boxes stay on the canvas and do not overlap the divider
        for b in [MAG, RESERVE] {
            assert!(b.x >= 0.0 && b.y >= 0.0 && b.x + b.w <= CW && b.y + b.h <= CH);
        }
        assert!(MAG.x + MAG.w <= DIVIDER[0] && DIVIDER[0] + DIVIDER[2] <= RESERVE.x);
        assert!(MAG.x >= MARGIN && RESERVE.x + RESERVE.w <= CW - MARGIN);
        // the widest readouts fit their boxes at the estimated figure width
        assert!(3.0 * MAG.size * DIGIT_ADVANCE <= MAG.w && 4.0 * RESERVE.size * DIGIT_ADVANCE <= RESERVE.w);
        // the reserve sits on the magazine's baseline (the figures centred in their boxes, 0.7 of the size tall)
        let base = |b: &TextBox| b.y + (b.h + 0.7 * b.size) / 2.0;
        assert!((base(&MAG) - base(&RESERVE)).abs() < 1.0);
        // the divider stands on that baseline, no taller than the reserve's figures with a little over
        assert!((DIVIDER[1] + DIVIDER[3] - base(&MAG)).abs() < 1.0 && DIVIDER[3] <= 0.7 * RESERVE.size * 1.25);
    }

    // ---------------------------------------------------------------- the placement
    #[test]
    fn it_floats_beside_the_receiver_fixed_to_the_gun() {
        let dot = |a: V3, b: V3| (0..3).map(|i| a[i] * b[i]).sum::<f64>();
        let close = |a: V3, b: V3| (0..3).all(|i| (a[i] - b[i]).abs() < 1e-9);
        let level = [0.0, 0.0, 0.0, 1.0];
        let (c, r, u) = frame([0.0; 3], level, false, Adjust::default());
        assert!(close(c, [-SIDE, FORWARD, UP]));
        // its near edge clear of the gun's axis by the gap
        assert!((c[0].abs() - QUAD_W / 2.0 - GAP).abs() < 1e-9);
        // upright, its right the viewer's right, facing back along the barrel
        let n = cross(r, u);
        assert!(u[2] > 0.9 && r[0] > 0.5 && n[1] < -0.85);
        // toward the eye of an ordinary hold (behind the gun, above it, a little inside), within about 15 degrees
        let eye = [0.05, -0.45, 0.25];
        assert!(dot(n, norm(sub(eye, c))) > 0.965, "the panel faces {n:?}");
        // the left hand mirrors it, the toe-in too
        let (cl, rl, ul) = frame([0.0; 3], level, true, Adjust::default());
        let nl = cross(rl, ul);
        assert!(close(cl, [SIDE, FORWARD, UP]) && (nl[0] + n[0]).abs() < 1e-9 && (nl[1] - n[1]).abs() < 1e-9);
        // fixed to the gun: turned with it, whatever the eye does (a gun yawed 90 degrees left, then one rolled 30)
        let s = core::f64::consts::FRAC_1_SQRT_2;
        let (h, k) = (15f64.to_radians().sin(), 15f64.to_radians().cos());
        for q in [[0.0, 0.0, s, s], [0.0, h, 0.0, k]] {
            let grip = [1.0, -2.0, 0.5];
            let (ct, rt, ut) = frame(grip, q, false, Adjust::default());
            assert!(close(sub(ct, grip), rotate(q, c)) && close(rt, rotate(q, r)) && close(ut, rotate(q, u)));
        }
        // the player's offset in the gun's frame (out mirrored per hand), the scale keeping the near edge clear
        let adj = Adjust { offset: [0.02, 0.03, -0.04], scale: 2.0 };
        let (ca, ra, ua) = frame([0.0; 3], level, false, adj);
        assert!(close(ca, [-(GAP + QUAD_W + 0.02), FORWARD - 0.04, UP + 0.03]) && close(ra, r) && close(ua, u));
        assert!(close(frame([0.0; 3], level, true, adj).0, [GAP + QUAD_W + 0.02, FORWARD - 0.04, UP + 0.03]));
    }
}
