//! THE AMMO HOLOGRAM AS AN IMPLANT OVERLAY (cvr-ffi mechanics::ammo_holo): the hologram's ink -- drawn into its world
//! widget's dedicated texture (cvr-rig menu_surface), its display mesh never shown -- copied into an OpenXR swapchain of
//! its own and submitted as a quad layer over the frame's picture, so nothing in the world, the gun included, ever
//! covers it: in-universe it is V's implant drawing over the eyes.
//!
//! The mechanics publish the quad once a game frame (`publish`): its texture and its frame relative to the game's
//! camera (game axes: X right, Y forward, Z up). At the frame's end (`prepare`, xr_cycle_end.rs) it is placed off the
//! head pose the frame's picture was rendered from (OpenXR axes: X right, Y up, -Z forward), so it stays where the gun
//! is in that picture. A placement older than STALE_MS is not shown (the game paused, the hologram gone).
//!
//! The copy runs on the runtime's queue, as the other quad layers' (vr_panel.rs), every frame while shown: the ink
//! target is rewritten only when the numbers change, and it is read in COMMON through implicit promotion.
#![allow(unsafe_op_in_unsafe_fn)]
use core::ffi::c_void;
use std::sync::Mutex;
use std::time::Instant;

use cvr_gpu::color_blit::Blit;
use openxr_sys as xr;
use windows::core::Interface;
use windows::Win32::Graphics::Direct3D12::*;
use windows::Win32::Graphics::Dxgi::Common::*;
use xr::Handle as _;

extern "system" {
    fn xrEnumerateSwapchainFormats(session: xr::Session, capacity: u32, count: *mut u32, formats: *mut i64) -> xr::Result;
    fn xrCreateSwapchain(session: xr::Session, info: *const xr::SwapchainCreateInfo, swapchain: *mut xr::Swapchain) -> xr::Result;
    fn xrEnumerateSwapchainImages(
        swapchain: xr::Swapchain,
        capacity: u32,
        count: *mut u32,
        images: *mut xr::SwapchainImageBaseHeader,
    ) -> xr::Result;
    fn xrDestroySwapchain(swapchain: xr::Swapchain) -> xr::Result;
    fn xrAcquireSwapchainImage(swapchain: xr::Swapchain, info: *const xr::SwapchainImageAcquireInfo, index: *mut u32) -> xr::Result;
    fn xrWaitSwapchainImage(swapchain: xr::Swapchain, info: *const xr::SwapchainImageWaitInfo) -> xr::Result;
    fn xrReleaseSwapchainImage(swapchain: xr::Swapchain, info: *const xr::SwapchainImageReleaseInfo) -> xr::Result;
}

const R8G8B8A8_UNORM_SRGB: i64 = 29;
/// The swapchain: half the hologram's ink canvas (2580 x 1980), plenty for a quad a hand's width across.
const WIDTH: u32 = 1290;
const HEIGHT: u32 = 990;
/// A placement not refreshed for this long is not shown.
const STALE_MS: u128 = 250;

/// What the mechanics publish once a game frame.
pub struct Placement {
    /// The ink target to show (an extra reference).
    pub source: ID3D12Resource,
    /// The quad's centre and its right and up axes, relative to the game's camera, in the game's axes.
    pub centre: [f32; 3],
    pub right: [f32; 3],
    pub up: [f32; 3],
    /// Its size in metres.
    pub width: f32,
    pub height: f32,
}
// SAFETY: a COM reference and plain numbers; the resource is only read on the GPU.
unsafe impl Send for Placement {}

static PLACEMENT: Mutex<Option<(Placement, Instant)>> = Mutex::new(None);

/// The quad for the next frames, or none (hidden).
pub fn publish(p: Option<Placement>) {
    *PLACEMENT.lock().unwrap_or_else(|e| e.into_inner()) = p.map(|p| (p, Instant::now()));
}

struct Layer {
    swapchain: xr::Swapchain,
    images: Vec<*mut c_void>,
    allocator: Option<ID3D12CommandAllocator>,
    list: Option<ID3D12GraphicsCommandList>,
    fence: Option<ID3D12Fence>,
    /// The texture the copy in flight reads, held until it completes.
    flight: Option<ID3D12Resource>,
    blit: Blit,
    fence_value: u64,
    published: bool,
    failed: bool,
    layer: xr::CompositionLayerQuad,
}
// SAFETY: used on the frame's end thread only, under LAYER's lock.
unsafe impl Send for Layer {}

static LAYER: Mutex<Option<Layer>> = Mutex::new(None);

fn empty_layer() -> xr::CompositionLayerQuad {
    xr::CompositionLayerQuad {
        ty: xr::StructureType::COMPOSITION_LAYER_QUAD,
        next: core::ptr::null(),
        layer_flags: xr::CompositionLayerFlags::EMPTY,
        space: xr::Space::NULL,
        eye_visibility: xr::EyeVisibility::BOTH,
        sub_image: xr::SwapchainSubImage {
            swapchain: xr::Swapchain::NULL,
            image_rect: xr::Rect2Di { offset: xr::Offset2Di { x: 0, y: 0 }, extent: xr::Extent2Di { width: 0, height: 0 } },
            image_array_index: 0,
        },
        pose: xr::Posef {
            orientation: xr::Quaternionf { x: 0.0, y: 0.0, z: 0.0, w: 1.0 },
            position: xr::Vector3f { x: 0.0, y: 0.0, z: 0.0 },
        },
        size: xr::Extent2Df { width: 0.0, height: 0.0 },
    }
}

impl Layer {
    fn new() -> Layer {
        Layer {
            swapchain: xr::Swapchain::NULL,
            images: Vec::new(),
            allocator: None,
            list: None,
            fence: None,
            flight: None,
            blit: Blit::default(),
            fence_value: 0,
            published: false,
            failed: false,
            layer: empty_layer(),
        }
    }
    fn completed(&self) -> u64 {
        // SAFETY: a plain fence query.
        self.fence.as_ref().map_or(0, |f| unsafe { f.GetCompletedValue() })
    }
    /// The swapchain, its images and the copy's allocator, list and fence; false (torn down) when any fails.
    unsafe fn create(&mut self, session: xr::Session, device: &ID3D12Device) -> bool {
        let mut count = 0u32;
        if xrEnumerateSwapchainFormats(session, 0, &mut count, core::ptr::null_mut()).into_raw() < 0 {
            return false;
        }
        let mut formats = vec![0i64; count as usize];
        if xrEnumerateSwapchainFormats(session, count, &mut count, formats.as_mut_ptr()).into_raw() < 0
            || !formats.contains(&R8G8B8A8_UNORM_SRGB)
        {
            return false;
        }
        let info = xr::SwapchainCreateInfo {
            ty: xr::StructureType::SWAPCHAIN_CREATE_INFO,
            next: core::ptr::null(),
            create_flags: xr::SwapchainCreateFlags::EMPTY,
            usage_flags: xr::SwapchainUsageFlags::COLOR_ATTACHMENT | xr::SwapchainUsageFlags::SAMPLED,
            format: R8G8B8A8_UNORM_SRGB,
            sample_count: 1,
            width: WIDTH,
            height: HEIGHT,
            face_count: 1,
            array_size: 1,
            mip_count: 1,
        };
        if xrCreateSwapchain(session, &info, &mut self.swapchain).into_raw() < 0 {
            self.swapchain = xr::Swapchain::NULL;
            return false;
        }
        if xrEnumerateSwapchainImages(self.swapchain, 0, &mut count, core::ptr::null_mut()).into_raw() < 0 || count == 0 {
            self.shutdown();
            return false;
        }
        let mut images: Vec<xr::SwapchainImageD3D12KHR> = (0..count)
            .map(|_| xr::SwapchainImageD3D12KHR {
                ty: xr::StructureType::SWAPCHAIN_IMAGE_D3D12_KHR,
                next: core::ptr::null_mut(),
                texture: core::ptr::null_mut(),
            })
            .collect();
        let ok = xrEnumerateSwapchainImages(self.swapchain, count, &mut count, images.as_mut_ptr().cast()).into_raw() >= 0
            && {
                self.allocator = device.CreateCommandAllocator(D3D12_COMMAND_LIST_TYPE_DIRECT).ok();
                self.allocator.is_some()
            }
            && {
                let allocator = self.allocator.as_ref().expect("made above");
                self.list = device.CreateCommandList(0, D3D12_COMMAND_LIST_TYPE_DIRECT, allocator, None::<&ID3D12PipelineState>).ok();
                self.list.is_some()
            }
            && {
                self.fence = device.CreateFence(0, D3D12_FENCE_FLAG_NONE).ok();
                self.fence.is_some()
            };
        self.images = images.iter().map(|i| i.texture).collect();
        if !ok {
            self.shutdown();
            return false;
        }
        let _ = self.list.as_ref().expect("made above").Close();
        true
    }

    /// The source copied (resampled) into the next swapchain image, on `queue` under the image submission mutex.
    unsafe fn copy(&mut self, source: &ID3D12Resource, device: &ID3D12Device, queue: &ID3D12CommandQueue) {
        let acquire = xr::SwapchainImageAcquireInfo { ty: xr::StructureType::SWAPCHAIN_IMAGE_ACQUIRE_INFO, next: core::ptr::null() };
        let mut index = 0u32;
        if xrAcquireSwapchainImage(self.swapchain, &acquire, &mut index).into_raw() < 0 {
            return;
        }
        let wait = xr::SwapchainImageWaitInfo {
            ty: xr::StructureType::SWAPCHAIN_IMAGE_WAIT_INFO,
            next: core::ptr::null(),
            timeout: xr::Duration::from_nanos(5_000_000),
        };
        let waited = xrWaitSwapchainImage(self.swapchain, &wait) == xr::Result::SUCCESS;
        let (Some(allocator), Some(list), Some(fence)) = (self.allocator.clone(), self.list.clone(), self.fence.clone()) else {
            return;
        };
        let target = self.images.get(index as usize).copied().unwrap_or(core::ptr::null_mut());
        let recorded = waited
            && allocator.Reset().is_ok()
            && list.Reset(&allocator, None::<&ID3D12PipelineState>).is_ok()
            && self.blit.ensure(device, DXGI_FORMAT_R8G8B8A8_UNORM_SRGB, WIDTH, HEIGHT)
            && match ID3D12Resource::from_raw_borrowed(&target) {
                Some(dst) => self.blit.record_overlay(&list, source, dst, 4, false, [0.0; 2], [0.0; 2], None, 0, 0, 0, 0.0),
                None => false,
            }
            && list.Close().is_ok();
        if recorded {
            crate::vr_panel::with_submission_lock(|| {
                queue.ExecuteCommandLists(&[Some(list.cast::<ID3D12CommandList>().expect("a command list"))]);
                self.flight = Some(source.clone());
                self.fence_value += 1;
                if queue.Signal(&fence, self.fence_value).is_ok() {
                    self.published = true;
                }
            });
        }
        let release = xr::SwapchainImageReleaseInfo { ty: xr::StructureType::SWAPCHAIN_IMAGE_RELEASE_INFO, next: core::ptr::null() };
        if xrReleaseSwapchainImage(self.swapchain, &release).into_raw() < 0 {
            self.published = false;
        }
    }

    /// The swapchain and the copy's objects let go once the last copy completed.
    unsafe fn shutdown(&mut self) {
        if self.fence.is_some() && self.completed() < self.fence_value {
            return;
        }
        if self.swapchain != xr::Swapchain::NULL {
            xrDestroySwapchain(self.swapchain);
        }
        self.blit.shutdown();
        *self = Layer::new();
    }
}

// ---- placement -----------------------------------------------------------------------------------------------------
type V3 = [f32; 3];
fn cross(a: V3, b: V3) -> V3 {
    [a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]]
}
fn norm(v: V3) -> V3 {
    let l = (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt();
    if l > 1e-6 { [v[0] / l, v[1] / l, v[2] / l] } else { [0.0, 0.0, 1.0] }
}
/// A vector in the game's camera axes (X right, Y forward, Z up) in OpenXR's view axes (X right, Y up, -Z forward).
pub fn game_to_xr(v: V3) -> V3 {
    [v[0], v[2], -v[1]]
}
fn rotate(q: &xr::Quaternionf, v: V3) -> V3 {
    let u = [q.x, q.y, q.z];
    let t = cross(u, v).map(|c| 2.0 * c);
    let ut = cross(u, t);
    [v[0] + q.w * t[0] + ut[0], v[1] + q.w * t[1] + ut[1], v[2] + q.w * t[2] + ut[2]]
}
/// The rotation whose columns are X, Y, Z (orthonormal, right-handed).
fn quat_from_basis(x: V3, y: V3, z: V3) -> xr::Quaternionf {
    let (m00, m01, m02) = (x[0], y[0], z[0]);
    let (m10, m11, m12) = (x[1], y[1], z[1]);
    let (m20, m21, m22) = (x[2], y[2], z[2]);
    let tr = m00 + m11 + m22;
    let (qx, qy, qz, qw) = if tr > 0.0 {
        let s = (tr + 1.0).sqrt() * 2.0;
        ((m21 - m12) / s, (m02 - m20) / s, (m10 - m01) / s, 0.25 * s)
    } else if m00 > m11 && m00 > m22 {
        let s = (1.0 + m00 - m11 - m22).sqrt() * 2.0;
        (0.25 * s, (m01 + m10) / s, (m02 + m20) / s, (m21 - m12) / s)
    } else if m11 > m22 {
        let s = (1.0 + m11 - m00 - m22).sqrt() * 2.0;
        ((m01 + m10) / s, 0.25 * s, (m12 + m21) / s, (m02 - m20) / s)
    } else {
        let s = (1.0 + m22 - m00 - m11).sqrt() * 2.0;
        ((m02 + m20) / s, (m12 + m21) / s, 0.25 * s, (m10 - m01) / s)
    };
    xr::Quaternionf { x: qx, y: qy, z: qz, w: qw }
}
/// The quad's pose in the layer's space: its camera-relative frame placed off `head` (the pose the frame's picture was
/// rendered from), facing back along +Z as an OpenXR quad does.
pub fn pose(p: &Placement, head: &xr::Posef) -> xr::Posef {
    let c = rotate(&head.orientation, game_to_xr(p.centre));
    let r = norm(rotate(&head.orientation, game_to_xr(p.right)));
    let u = norm(rotate(&head.orientation, game_to_xr(p.up)));
    let n = norm(cross(r, u));
    let u = cross(n, r);
    xr::Posef {
        orientation: quat_from_basis(r, u, n),
        position: xr::Vector3f { x: head.position.x + c[0], y: head.position.y + c[1], z: head.position.z + c[2] },
    }
}

/// The hologram's quad layer for this frame, or none (nothing published lately, or no swapchain).
///
/// # Safety
/// The session, its space, device and queue, on the frame's end thread.
pub unsafe fn prepare(
    session: xr::Session,
    space: xr::Space,
    device: Option<&ID3D12Device>,
    queue: Option<&ID3D12CommandQueue>,
    head: &xr::Posef,
) -> *const xr::CompositionLayerBaseHeader {
    let shown = {
        let p = PLACEMENT.lock().unwrap_or_else(|e| e.into_inner());
        p.as_ref().filter(|(_, at)| at.elapsed().as_millis() < STALE_MS).map(|(p, _)| (p.source.clone(), pose(p, head), p.width, p.height))
    };
    let mut guard = LAYER.lock().unwrap_or_else(|e| e.into_inner());
    let Some((source, pose, width, height)) = shown else {
        if let Some(l) = guard.as_mut() {
            l.shutdown();
            if l.swapchain == xr::Swapchain::NULL && l.fence.is_none() {
                *guard = None;
            }
        }
        return core::ptr::null();
    };
    let (Some(device), Some(queue)) = (device, queue) else { return core::ptr::null() };
    let l = guard.get_or_insert_with(Layer::new);
    if l.failed {
        return core::ptr::null();
    }
    if l.swapchain == xr::Swapchain::NULL && !l.create(session, device) {
        l.failed = true;
        cvr_host::log::write("[ammo-overlay] no swapchain: the hologram stays hidden\n");
        return core::ptr::null();
    }
    if l.completed() >= l.fence_value {
        l.flight = None;
        l.copy(&source, device, queue);
    }
    if !l.published {
        return core::ptr::null();
    }
    let layer = &mut l.layer;
    layer.space = space;
    layer.eye_visibility = xr::EyeVisibility::BOTH;
    layer.layer_flags = xr::CompositionLayerFlags::BLEND_TEXTURE_SOURCE_ALPHA;
    layer.sub_image = xr::SwapchainSubImage {
        swapchain: l.swapchain,
        image_rect: xr::Rect2Di {
            offset: xr::Offset2Di { x: 0, y: 0 },
            extent: xr::Extent2Di { width: WIDTH as i32, height: HEIGHT as i32 },
        },
        image_array_index: 0,
    };
    layer.pose = pose;
    layer.size = xr::Extent2Df { width, height };
    (&l.layer as *const xr::CompositionLayerQuad).cast()
}

/// The session's end: the swapchain let go (once its last copy completed) and nothing shown.
///
/// # Safety
/// On the frame's end thread, before the session is destroyed.
pub unsafe fn shutdown() {
    publish(None);
    if let Some(l) = LAYER.lock().unwrap_or_else(|e| e.into_inner()).as_mut() {
        l.shutdown();
        l.failed = false;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_quad_ahead_of_the_camera_is_ahead_of_the_head() {
        // the game->xr mapping is a proper rotation: right x up stays the face
        assert_eq!(game_to_xr([0.0, 1.0, 0.0]), [0.0, 0.0, -1.0]);
        assert_eq!(cross(game_to_xr([1.0, 0.0, 0.0]), game_to_xr([0.0, 1.0, 0.0])), game_to_xr([0.0, 0.0, 1.0]));
        // the head turned 90 degrees left (about +Y): its forward (-Z) is -X, its left (-X) is +Z
        let s = core::f32::consts::FRAC_1_SQRT_2;
        let head = xr::Posef {
            orientation: xr::Quaternionf { x: 0.0, y: s, z: 0.0, w: s },
            position: xr::Vector3f { x: 1.0, y: 1.6, z: 2.0 },
        };
        // a quad 0.5 m ahead of the camera and 0.1 m left of it, facing back at it (right +X, up +Z, game axes)
        let centre = rotate(&head.orientation, game_to_xr([-0.1, 0.5, 0.0]));
        assert!((centre[0] + 0.5).abs() < 1e-5 && (centre[2] - 0.1).abs() < 1e-5 && centre[1].abs() < 1e-5);
        // the quad's face (+Z of its pose) points back at the head (along the camera's axis: 11 degrees off the line to
        // the head for a quad 0.1 m to the side at 0.5 m)
        let rotation = quat_from_basis(
            norm(rotate(&head.orientation, game_to_xr([1.0, 0.0, 0.0]))),
            norm(rotate(&head.orientation, game_to_xr([0.0, 0.0, 1.0]))),
            norm(cross(rotate(&head.orientation, game_to_xr([1.0, 0.0, 0.0])), rotate(&head.orientation, game_to_xr([0.0, 0.0, 1.0])))),
        );
        let face = rotate(&rotation, [0.0, 0.0, 1.0]);
        let back = norm([-centre[0], -centre[1], -centre[2]]);
        assert!(face[0] * back[0] + face[1] * back[1] + face[2] * back[2] > 0.95);
    }
}
