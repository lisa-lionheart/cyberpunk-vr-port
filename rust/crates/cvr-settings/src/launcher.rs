//! What the launcher decided (formerly LoadLauncherConfig and SaveLauncherConfig in src/Core/LauncherConfig.cpp): one
//! eye's render size, the headset kind, the debug switch, whether the launcher shows and how long it waits, in
//! config\vrport-launcher.ini. Read through the C runtime as the C++ half read it -- `_fsopen`, `fgets` into 128 bytes,
//! `sscanf_s` with and without blanks around '=' -- and written the same way.
//!
//! The values stay the C++ half's globals (g_launcherWidth ... in Core/VrCore.cpp, which the rest of the plugin reads);
//! they and the file's path are attached here.
use core::ffi::{CStr, c_char};
use core::sync::atomic::{AtomicI32, AtomicPtr, Ordering};

use crate::crt;

/// The launcher's values.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Launcher {
    pub width: i32,
    pub height: i32,
    pub hmd_type: i32,
    pub debug: i32,
    pub show: i32,
    pub delay_ms: i32,
    /// 1: width x height was typed or slid in the launcher, not a ladder entry -- kept as it is (engine stereo).
    pub custom_res: i32,
    /// 0: the launcher chose the desktop game; the plugin declines to load.
    pub vr_enabled: i32,
    /// cvr::MonitorOutput: 0 the game's output, 1 the left eye, 2 the right eye; 3, 4 and 5 the same in an ordinary
    /// window the player sizes (desktop_window.rs).
    pub monitor_output: i32,
    /// The launcher's weapon-plane pick, until the live ini has saved it; -1 uses xr_weapon_plane_as_scene.
    pub weapon_plane: i32,
    /// How the VR menu is called (MENU_CALL_*): the right hand's swipe down with its modifier.
    pub menu_call: i32,
    /// The windowed outputs' window (desktop_window.rs): its restored rectangle (x, y, width, height; zero until
    /// first placed), maximised, borderless fullscreen.
    pub desktop_rect: [i32; 4],
    pub desktop_maximized: i32,
    pub desktop_fullscreen: i32,
    /// The immersive HUD (cvr-ffi mechanics::immersive_hud): the HUD's ammo, quick slots, crouch and button hints hidden,
    /// the ammo shown on the weapon instead.
    pub immersive_hud: i32,
    /// The immersive HUD's wrist glance (cvr-xr wrist_glance.rs), in degrees off each cone's axis: the back of the
    /// off-hand's wrist toward the headset, and the headset's forward toward the wrist.
    pub wrist_cone: i32,
    pub wrist_head_cone: i32,
    /// The immersive HUD's ammo hologram (cvr-ffi ammo_holo_layout.rs): moved from its place by the gun, millimetres in
    /// the gun's frame (X out to the side away from the gun, Y up, Z forward along the barrel), and its size, percent.
    pub ammo_offset: [i32; 3],
    pub ammo_scale: i32,
}

/// Before the file says otherwise.
pub const DEFAULTS: Launcher = Launcher {
    width: 2048,
    height: 2048,
    hmd_type: 0,
    debug: 0,
    show: 1,
    delay_ms: 1000,
    custom_res: 0,
    vr_enabled: 1,
    monitor_output: 0,
    weapon_plane: -1,
    menu_call: MENU_CALL_AUTO,
    desktop_rect: [0; 4],
    desktop_maximized: 0,
    desktop_fullscreen: 0,
    immersive_hud: 0,
    wrist_cone: WRIST_CONE_DEFAULT,
    wrist_head_cone: WRIST_HEAD_CONE_DEFAULT,
    ammo_offset: [0; 3],
    ammo_scale: 100,
};

/// g_launcherVrEnabled, cvr::GetMonitorOutput, g_pendingLauncherWeaponPlane, g_launcherCustomRes (main's VrCore.cpp and
/// LauncherConfig.cpp): Rust's own.
pub static VR_ENABLED: AtomicI32 = AtomicI32::new(1);
pub static MONITOR_OUTPUT: AtomicI32 = AtomicI32::new(0);
pub static PENDING_WEAPON_PLANE: AtomicI32 = AtomicI32::new(-1);
pub static CUSTOM_RES: AtomicI32 = AtomicI32::new(0);
/// The launcher's "VR menu" pick, read by the menu's swipe (cvr-rig vr_menu.rs).
pub static MENU_CALL: AtomicI32 = AtomicI32::new(MENU_CALL_AUTO);
/// The immersive HUD switch (the launcher's and the settings panel's), read live by the HUD and the hologram.
pub static IMMERSIVE_HUD: AtomicI32 = AtomicI32::new(0);

/// The wrist glance's cones (Launcher::wrist_cone, wrist_head_cone), degrees, read live by the XR thread.
pub const WRIST_CONE_DEFAULT: i32 = 20;
pub const WRIST_HEAD_CONE_DEFAULT: i32 = 60;
pub static WRIST_CONE: AtomicI32 = AtomicI32::new(WRIST_CONE_DEFAULT);
pub static WRIST_HEAD_CONE: AtomicI32 = AtomicI32::new(WRIST_HEAD_CONE_DEFAULT);
/// The wrist glance's cones, degrees: the wrist's, the headset's.
pub fn wrist_cones() -> (i32, i32) {
    (WRIST_CONE.load(Ordering::Relaxed), WRIST_HEAD_CONE.load(Ordering::Relaxed))
}
/// The settings panel's sliders: set and saved with the launcher's file.
pub fn set_wrist_cones(wrist: i32, head: i32) {
    let (wrist, head) = (wrist.clamp(1, 90), head.clamp(1, 90));
    let a = WRIST_CONE.swap(wrist, Ordering::Relaxed);
    let b = WRIST_HEAD_CONE.swap(head, Ordering::Relaxed);
    if a != wrist || b != head {
        cvr_launcher_save(0, 0);
    }
}

/// The ammo hologram's offset (mm) and size (percent): Launcher::ammo_offset, ammo_scale, read live by the hologram.
pub const AMMO_OFFSET_MAX_MM: i32 = 300;
pub const AMMO_SCALE_RANGE: (i32, i32) = (25, 300);
pub static AMMO_OFFSET: [AtomicI32; 3] = [const { AtomicI32::new(0) }; 3];
pub static AMMO_SCALE: AtomicI32 = AtomicI32::new(100);
/// The ammo hologram's offset in metres (out from the gun, up, forward) and its scale (1 its first size).
pub fn ammo_placement() -> ([f64; 3], f64) {
    let o = core::array::from_fn(|i| f64::from(AMMO_OFFSET[i].load(Ordering::Relaxed)) * 0.001);
    (o, f64::from(AMMO_SCALE.load(Ordering::Relaxed)) * 0.01)
}
/// The settings panel's sliders: set and saved with the launcher's file.
pub fn set_ammo_placement(offset_mm: [i32; 3], scale: i32) {
    let mut changed = false;
    for (slot, v) in AMMO_OFFSET.iter().zip(offset_mm) {
        let v = v.clamp(-AMMO_OFFSET_MAX_MM, AMMO_OFFSET_MAX_MM);
        changed |= slot.swap(v, Ordering::Relaxed) != v;
    }
    let scale = scale.clamp(AMMO_SCALE_RANGE.0, AMMO_SCALE_RANGE.1);
    changed |= AMMO_SCALE.swap(scale, Ordering::Relaxed) != scale;
    if changed {
        cvr_launcher_save(0, 0);
    }
}

/// The immersive HUD is on.
pub fn immersive_hud() -> bool {
    IMMERSIVE_HUD.load(Ordering::Relaxed) != 0
}
/// The settings panel's switch: set and saved with the launcher's file at once.
pub fn set_immersive_hud(on: bool) {
    if IMMERSIVE_HUD.swap(on as i32, Ordering::Relaxed) != on as i32 {
        cvr_launcher_save(0, 0);
    }
}

/// The VR menu's call: by the headset picked (Quest 3: its thumbrest, every other headset: the left stick held in),
/// the thumbrest, the left stick held in, or the right grip held -- each with the right hand's swipe down.
pub const MENU_CALL_AUTO: i32 = 0;
pub const MENU_CALL_THUMBREST: i32 = 1;
pub const MENU_CALL_STICK: i32 = 2;
pub const MENU_CALL_GRIP: i32 = 3;
/// The headset whose controllers the automatic call takes the thumbrest of (launcher_presets: Meta Quest 3).
pub const HMD_QUEST3: i32 = 2;

/// A menu_call value, an unknown one automatic.
pub fn parse_menu_call(value: i32) -> i32 {
    if (MENU_CALL_AUTO..=MENU_CALL_GRIP).contains(&value) { value } else { MENU_CALL_AUTO }
}
/// The call in effect: the automatic one resolved by the headset picked in the launcher.
pub fn menu_call_effective() -> i32 {
    match MENU_CALL.load(Ordering::Relaxed) {
        MENU_CALL_AUTO => {
            // SAFETY: the C++ half's launcher int, alive for the process.
            let hmd = globals().map_or(-1, |g| unsafe { *g.hmd_type });
            if hmd == HMD_QUEST3 { MENU_CALL_THUMBREST } else { MENU_CALL_STICK }
        }
        call => call,
    }
}

/// cvr::ParseMonitorOutput: missing and unrecognized values use the game's output.
pub fn parse_monitor_output(value: i32) -> i32 {
    if (0..=5).contains(&value) { value } else { 0 }
}
/// The picture a monitor_output shows: 0 the game's output, 1 the left eye, 2 the right eye.
pub fn monitor_output_eye(value: i32) -> i32 {
    parse_monitor_output(value) % 3
}
/// A monitor_output in an ordinary window (desktop_window.rs), not the window the port fits to its monitor.
pub fn monitor_output_windowed(value: i32) -> bool {
    parse_monitor_output(value) >= 3
}

/// `sscanf_s(line, "key=%d")` or `"key = %d"`, as the C++ loop tried both.
///
/// # Safety
/// `line` is a C string.
unsafe fn key(line: *const c_char, tight: &CStr, spaced: &CStr) -> Option<i32> {
    let mut v = 0i32;
    // SAFETY: the caller's C string and an int slot.
    unsafe {
        if crt::scan(line, tight, &[crt::ptr(&mut v)]) == 1
            || crt::scan(line, spaced, &[crt::ptr(&mut v)]) == 1
        {
            return Some(v);
        }
    }
    None
}

/// One line of the file into `l`; the first key that matches takes the line.
///
/// # Safety
/// `line` is a C string.
pub unsafe fn parse_line(line: *const c_char, l: &mut Launcher) {
    // SAFETY: the caller's C string.
    unsafe {
        let (mut v, mut trailing) = (0i32, 0 as c_char);
        // "monitor_output = %d %c" assigning one field: the number and nothing after it.
        if crt::scan(line, c"monitor_output = %d %c", &[crt::ptr(&mut v), crt::ptr(&mut trailing), 1usize as *mut core::ffi::c_void]) == 1 {
            l.monitor_output = parse_monitor_output(v);
        } else if crt::scan(line, c"vr_enabled = %d", &[crt::ptr(&mut v)]) == 1 {
            l.vr_enabled = (v != 0) as i32;
        } else if crt::scan(line, c"weapon_plane = %d", &[crt::ptr(&mut v)]) == 1 {
            l.weapon_plane = (v != 0) as i32;
        } else if crt::scan(line, c"menu_call = %d", &[crt::ptr(&mut v)]) == 1 {
            l.menu_call = parse_menu_call(v);
        } else if crt::scan(line, c"desktop_window_rect = %d,%d,%d,%d", &[crt::ptr(&mut l.desktop_rect[0]), crt::ptr(&mut l.desktop_rect[1]), crt::ptr(&mut l.desktop_rect[2]), crt::ptr(&mut l.desktop_rect[3])]) == 4 {
        } else if crt::scan(line, c"immersive_hud = %d", &[crt::ptr(&mut v)]) == 1 {
            l.immersive_hud = (v != 0) as i32;
        } else if crt::scan(line, c"ammo_offset = %d,%d,%d", &[crt::ptr(&mut l.ammo_offset[0]), crt::ptr(&mut l.ammo_offset[1]), crt::ptr(&mut l.ammo_offset[2])]) == 3 {
            l.ammo_offset = l.ammo_offset.map(|v| v.clamp(-AMMO_OFFSET_MAX_MM, AMMO_OFFSET_MAX_MM));
        } else if crt::scan(line, c"ammo_scale = %d", &[crt::ptr(&mut v)]) == 1 {
            l.ammo_scale = v.clamp(AMMO_SCALE_RANGE.0, AMMO_SCALE_RANGE.1);
        } else if crt::scan(line, c"wrist_head_cone = %d", &[crt::ptr(&mut v)]) == 1 {
            l.wrist_head_cone = v.clamp(1, 90);
        } else if crt::scan(line, c"wrist_cone = %d", &[crt::ptr(&mut v)]) == 1 {
            l.wrist_cone = v.clamp(1, 90);
        } else if crt::scan(line, c"desktop_maximized = %d", &[crt::ptr(&mut v)]) == 1 {
            l.desktop_maximized = (v != 0) as i32;
        } else if crt::scan(line, c"desktop_fullscreen = %d", &[crt::ptr(&mut v)]) == 1 {
            l.desktop_fullscreen = (v != 0) as i32;
        } else if let Some(v) = key(line, c"launcher_delay_ms=%d", c"launcher_delay_ms = %d") {
            l.delay_ms = v.clamp(0, 10000);
        } else if let Some(v) = key(line, c"show_launcher=%d", c"show_launcher = %d") {
            l.show = (v != 0) as i32;
        } else if let Some(v) = key(line, c"width=%d", c"width = %d") {
            if v > 0 {
                l.width = v;
            }
        } else if let Some(v) = key(line, c"height=%d", c"height = %d") {
            if v > 0 {
                l.height = v;
            }
        } else if let Some(v) = key(line, c"hmd_type=%d", c"hmd_type = %d") {
            l.hmd_type = v;
        } else if let Some(v) = key(line, c"custom_res=%d", c"custom_res = %d") {
            l.custom_res = (v != 0) as i32;
        } else if let Some(v) = key(line, c"debug=%d", c"debug = %d") {
            l.debug = (v != 0) as i32;
        }
    }
}

/// The file as `SaveLauncherConfig` writes it.
pub fn text(l: &Launcher) -> String {
    let plane = if l.weapon_plane >= 0 { format!("weapon_plane={}\n", l.weapon_plane) } else { String::new() };
    // The windowed outputs' window, once it has been placed.
    let r = l.desktop_rect;
    let desktop = if r != [0; 4] || l.desktop_maximized != 0 || l.desktop_fullscreen != 0 {
        format!(
            "desktop_window_rect={},{},{},{}\ndesktop_maximized={}\ndesktop_fullscreen={}\n",
            r[0], r[1], r[2], r[3], l.desktop_maximized, l.desktop_fullscreen
        )
    } else {
        String::new()
    };
    let mut immersive = if l.immersive_hud != 0 { "immersive_hud=1\n".to_string() } else { String::new() };
    if (l.wrist_cone, l.wrist_head_cone) != (WRIST_CONE_DEFAULT, WRIST_HEAD_CONE_DEFAULT) {
        immersive += &format!("wrist_cone={}\nwrist_head_cone={}\n", l.wrist_cone, l.wrist_head_cone);
    }
    if l.ammo_offset != [0; 3] || l.ammo_scale != 100 {
        let o = l.ammo_offset;
        immersive += &format!("ammo_offset={},{},{}\nammo_scale={}\n", o[0], o[1], o[2], l.ammo_scale);
    }
    format!(
        "width={}\nheight={}\nhmd_type={}\ncustom_res={}\ndebug={}\nshow_launcher={}\nvr_enabled={}\nmonitor_output={}\nmenu_call={}\n{plane}{immersive}{desktop}launcher_delay_ms={}\n",
        l.width, l.height, l.hmd_type, l.custom_res, l.debug, l.show, l.vr_enabled, l.monitor_output, l.menu_call, l.delay_ms
    )
}

/// The C++ half's globals and the file's path.
#[repr(C)]
pub struct Globals {
    pub width: *mut i32,
    pub height: *mut i32,
    pub hmd_type: *mut i32,
    pub debug: *mut i32,
    pub show: *mut i32,
    pub delay_ms: *mut i32,
    /// g_launcherConfigPath (ANSI, filled by InitRuntimePaths).
    pub path: *const c_char,
}
// SAFETY: globals of the C++ half, alive for the process.
unsafe impl Sync for Globals {}
unsafe impl Send for Globals {}

/// The plugin's table, built here (formerly the C++ half's); a test program attaches its own.
#[cfg(feature = "plugin-tables")]
mod plugin {
    use core::ffi::c_char;
    unsafe extern "C" {
        #[link_name = "?g_launcherWidth@@3HA"]
        static mut g_launcherWidth: i32;
        #[link_name = "?g_launcherHeight@@3HA"]
        static mut g_launcherHeight: i32;
        #[link_name = "?g_launcherHmdType@@3HA"]
        static mut g_launcherHmdType: i32;
        #[link_name = "?g_launcherDebug@@3HA"]
        static mut g_launcherDebug: i32;
        #[link_name = "?g_launcherShow@@3HA"]
        static mut g_launcherShow: i32;
        #[link_name = "?g_launcherDelayMs@@3HA"]
        static mut g_launcherDelayMs: i32;
        /// char g_launcherConfigPath[MAX_PATH] (src/Core/VrCore.cpp).
        #[link_name = "?g_launcherConfigPath@@3PADA"]
        static g_launcherConfigPath: [c_char; 260];
    }
    pub(super) static RT: super::Globals = super::Globals {
        width: &raw mut g_launcherWidth,
        height: &raw mut g_launcherHeight,
        hmd_type: &raw mut g_launcherHmdType,
        debug: &raw mut g_launcherDebug,
        show: &raw mut g_launcherShow,
        delay_ms: &raw mut g_launcherDelayMs,
        path: (&raw const g_launcherConfigPath).cast(),
    };
}
#[cfg(feature = "plugin-tables")]
static GLOBALS: AtomicPtr<Globals> = AtomicPtr::new((&raw const plugin::RT).cast_mut());
#[cfg(not(feature = "plugin-tables"))]
static GLOBALS: AtomicPtr<Globals> = AtomicPtr::new(core::ptr::null_mut());

#[no_mangle]
pub extern "C" fn cvr_launcher_attach(globals: *mut Globals) {
    GLOBALS.store(globals, Ordering::Release);
}

pub fn globals() -> Option<&'static Globals> {
    // SAFETY: attached once with a pointer the C++ half keeps for the process.
    unsafe { GLOBALS.load(Ordering::Acquire).as_ref() }
}

/// # Safety
/// The attached globals.
unsafe fn read(g: &Globals) -> Launcher {
    // SAFETY: the C++ half's ints.
    unsafe {
        Launcher {
            width: *g.width,
            height: *g.height,
            hmd_type: *g.hmd_type,
            debug: *g.debug,
            show: *g.show,
            delay_ms: *g.delay_ms,
            custom_res: CUSTOM_RES.load(Ordering::Relaxed),
            vr_enabled: VR_ENABLED.load(Ordering::Relaxed),
            monitor_output: MONITOR_OUTPUT.load(Ordering::Relaxed),
            weapon_plane: PENDING_WEAPON_PLANE.load(Ordering::Relaxed),
            menu_call: MENU_CALL.load(Ordering::Relaxed),
            desktop_rect: core::array::from_fn(|i| crate::desktop_window::RECT_SAVED[i].load(Ordering::Relaxed)),
            desktop_maximized: crate::desktop_window::MAXIMIZED.load(Ordering::Relaxed),
            desktop_fullscreen: crate::desktop_window::FULLSCREEN_SAVED.load(Ordering::Relaxed),
            immersive_hud: IMMERSIVE_HUD.load(Ordering::Relaxed),
            wrist_cone: WRIST_CONE.load(Ordering::Relaxed),
            wrist_head_cone: WRIST_HEAD_CONE.load(Ordering::Relaxed),
            ammo_offset: core::array::from_fn(|i| AMMO_OFFSET[i].load(Ordering::Relaxed)),
            ammo_scale: AMMO_SCALE.load(Ordering::Relaxed),
        }
    }
}
/// # Safety
/// The attached globals.
unsafe fn write(g: &Globals, l: &Launcher) {
    // SAFETY: the C++ half's ints.
    unsafe {
        *g.width = l.width;
        *g.height = l.height;
        *g.hmd_type = l.hmd_type;
        *g.debug = l.debug;
        *g.show = l.show;
        *g.delay_ms = l.delay_ms;
    }
    CUSTOM_RES.store(l.custom_res, Ordering::Relaxed);
    VR_ENABLED.store(l.vr_enabled, Ordering::Relaxed);
    MONITOR_OUTPUT.store(l.monitor_output, Ordering::Relaxed);
    PENDING_WEAPON_PLANE.store(l.weapon_plane, Ordering::Relaxed);
    MENU_CALL.store(l.menu_call, Ordering::Relaxed);
    for (slot, v) in crate::desktop_window::RECT_SAVED.iter().zip(l.desktop_rect) {
        slot.store(v, Ordering::Relaxed);
    }
    crate::desktop_window::MAXIMIZED.store(l.desktop_maximized, Ordering::Relaxed);
    crate::desktop_window::FULLSCREEN_SAVED.store(l.desktop_fullscreen, Ordering::Relaxed);
    IMMERSIVE_HUD.store(l.immersive_hud, Ordering::Relaxed);
    WRIST_CONE.store(l.wrist_cone, Ordering::Relaxed);
    WRIST_HEAD_CONE.store(l.wrist_head_cone, Ordering::Relaxed);
    for (slot, v) in AMMO_OFFSET.iter().zip(l.ammo_offset) {
        slot.store(v, Ordering::Relaxed);
    }
    AMMO_SCALE.store(l.ammo_scale, Ordering::Relaxed);
}

/// LoadLauncherConfig: the defaults, then the file's lines over them (a missing file leaves the defaults).
#[no_mangle]
pub extern "C" fn cvr_launcher_load() {
    let Some(g) = globals() else { return };
    let mut l = DEFAULTS;
    // SAFETY: the attached globals and path; the C runtime's file.
    unsafe {
        write(g, &l);
        let Some(mut file) = crt::File::open_shared(g.path) else {
            return;
        };
        let mut line = [0 as c_char; 128];
        while file.gets(&mut line) {
            parse_line(line.as_ptr(), &mut l);
        }
        write(g, &l);
    }
}

/// SaveLauncherConfig(width, height): the render size the launcher chose (a non-positive one keeps the current), and
/// the file written whole.
#[no_mangle]
pub extern "C" fn cvr_launcher_save(width: i32, height: i32) {
    let Some(g) = globals() else { return };
    // SAFETY: the attached globals and path; the C runtime's file.
    unsafe {
        let mut l = read(g);
        if width > 0 {
            l.width = width;
        }
        if height > 0 {
            l.height = height;
        }
        write(g, &l);
        let Some(mut file) = crt::File::open_shared_mode(g.path, c"w") else {
            return;
        };
        let mut bytes = text(&l).into_bytes();
        bytes.push(0);
        file.puts(CStr::from_bytes_with_nul_unchecked(&bytes));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse(lines: &[&CStr]) -> Launcher {
        let mut l = DEFAULTS;
        for line in lines {
            // SAFETY: C string literals.
            unsafe { parse_line(line.as_ptr(), &mut l) };
        }
        l
    }

    #[test]
    fn the_file_reads_as_sscanf_read_it() {
        let l = parse(&[
            c"width=2064\n",
            c"height = 2232\n",
            c"hmd_type=3\n",
            c"debug=7\n",
            c"show_launcher=0\n",
            c"launcher_delay_ms=25000\n",
        ]);
        assert_eq!(
            l,
            Launcher {
                width: 2064,
                height: 2232,
                hmd_type: 3,
                debug: 1,
                show: 0,
                delay_ms: 10000,
                ..DEFAULTS
            }
        );
        // A non-positive size keeps the one before; a negative delay is none.
        let l = parse(&[c"width=0\n", c"height=-5\n", c"launcher_delay_ms=-1\n"]);
        assert_eq!((l.width, l.height, l.delay_ms), (2048, 2048, 0));
        // The key at the line's start only; "%d" stops at the first non-digit.
        let l = parse(&[c" width=100\n", c"width=1500px\n"]);
        assert_eq!(l.width, 1500);
        // main's keys: the VR/desktop pick, the monitor's eye (a trailing character refuses it), the weapon plane.
        let l = parse(&[c"vr_enabled=0\n", c"monitor_output=2\n", c"weapon_plane = 1\n", c"custom_res=5\n"]);
        assert_eq!((l.vr_enabled, l.monitor_output, l.weapon_plane, l.custom_res), (0, 2, 1, 1));
        let l = parse(&[c"monitor_output=1x\n", c"monitor_output=7\n"]);
        assert_eq!(l.monitor_output, 0);
        let l = parse(&[c"monitor_output = 1  \n"]);
        assert_eq!(l.monitor_output, 1);
        // the VR menu's call: a known one kept, an unknown one automatic
        assert_eq!(parse(&[c"menu_call=3\n"]).menu_call, MENU_CALL_GRIP);
        assert_eq!(parse(&[c"menu_call = 2\n"]).menu_call, MENU_CALL_STICK);
        assert_eq!(parse(&[c"menu_call=9\n"]).menu_call, MENU_CALL_AUTO);
    }

    #[test]
    fn the_file_writes_as_fprintf_wrote_it() {
        let l = Launcher {
            width: 2064,
            height: 2232,
            hmd_type: 2,
            debug: 0,
            show: 1,
            delay_ms: 1000,
            ..DEFAULTS
        };
        assert_eq!(
            text(&l),
            "width=2064\nheight=2232\nhmd_type=2\ncustom_res=0\ndebug=0\nshow_launcher=1\nvr_enabled=1\nmonitor_output=0\nmenu_call=0\nlauncher_delay_ms=1000\n"
        );
        let l = Launcher { weapon_plane: 0, monitor_output: 1, ..l };
        assert!(text(&l).contains("monitor_output=1\nmenu_call=0\nweapon_plane=0\nlauncher_delay_ms"));
        // the windowed outputs' window, once placed, before the delay; read back as written
        let l = Launcher { monitor_output: 4, desktop_rect: [-10, 20, 1280, 720], desktop_maximized: 1, ..l };
        let written = text(&l);
        assert!(written.contains("weapon_plane=0\ndesktop_window_rect=-10,20,1280,720\ndesktop_maximized=1\ndesktop_fullscreen=0\nlauncher_delay_ms"));
        let lines: Vec<std::ffi::CString> = written.lines().map(|s| std::ffi::CString::new(format!("{s}\n")).unwrap()).collect();
        let refs: Vec<&CStr> = lines.iter().map(|c| c.as_c_str()).collect();
        assert_eq!(parse(&refs), l);
    }

    #[test]
    fn the_immersive_hud_switch_reads_and_writes() {
        assert_eq!(parse(&[c"immersive_hud=1\n"]).immersive_hud, 1);
        assert_eq!(parse(&[c"immersive_hud = 4\n"]).immersive_hud, 1);
        assert!(text(&Launcher { immersive_hud: 1, ..DEFAULTS }).contains("menu_call=0\nimmersive_hud=1\nlauncher_delay_ms"));
        assert!(!text(&DEFAULTS).contains("immersive_hud"));
        let l = parse(&[c"wrist_cone=25\n", c"wrist_head_cone = 400\n"]);
        assert_eq!((l.wrist_cone, l.wrist_head_cone), (25, 90));
        assert!(text(&l).contains("wrist_cone=25\nwrist_head_cone=90\n") && !text(&DEFAULTS).contains("wrist_cone"));
        let l = parse(&[c"ammo_offset = 20,-15,400\n", c"ammo_scale=10\n"]);
        assert_eq!((l.ammo_offset, l.ammo_scale), ([20, -15, AMMO_OFFSET_MAX_MM], 25));
        assert!(text(&l).contains("ammo_offset=20,-15,300\nammo_scale=25\n") && !text(&DEFAULTS).contains("ammo_"));
    }

    #[test]
    fn the_windowed_outputs_show_the_same_pictures() {
        assert_eq!((0..6).map(monitor_output_eye).collect::<Vec<_>>(), [0, 1, 2, 0, 1, 2]);
        assert_eq!((0..6).map(monitor_output_windowed).collect::<Vec<_>>(), [false, false, false, true, true, true]);
        assert_eq!(parse(&[c"monitor_output=5\n"]).monitor_output, 5);
        assert_eq!(parse(&[c"monitor_output=6\n"]).monitor_output, 0);
    }
}
