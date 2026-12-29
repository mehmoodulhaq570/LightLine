//! The window's buffers on macOS: IOSurfaces, memory that the window server
//! reads as it is. softbuffer hands it a new picture of the whole window for
//! every frame, which costs milliseconds for a blink of the caret; here only
//! what changed is copied.

use super::damage::Damage;
use super::present::Layers;
use lightline::geometry::Rect;
use objc2::msg_send;
use objc2::rc::Retained;
use objc2::runtime::{AnyObject, Bool};
use objc2_core_foundation::{CFDictionary, CFNumber, CFRetained, CFString, CGPoint};
use objc2_io_surface::{
    IOSurfaceLockOptions, IOSurfaceRef, kIOSurfaceBytesPerElement, kIOSurfaceHeight,
    kIOSurfacePixelFormat, kIOSurfaceWidth,
};
use objc2_quartz_core::{CALayer, CATransaction, kCAGravityTopLeft};
use std::rc::Rc;
use winit::raw_window_handle::{HasWindowHandle, RawWindowHandle};
use winit::window::Window;

/// One on show, one on its way there, one to draw in, and one to spare.
const MOST: usize = 4;

struct Buffer {
    surface: CFRetained<IOSurfaceRef>,
    /// The number of the frame it last showed; 0 for none yet.
    frame: usize,
    /// What changed since.
    missing: Damage,
}

pub(super) struct Screen {
    window: Rc<Window>,
    /// The view's own layer, and ours in it.
    root: Retained<CALayer>,
    layer: Retained<CALayer>,
    buffers: Vec<Buffer>,
    size: (i32, i32),
    /// Frames shown so far.
    frame: usize,
}

impl Screen {
    pub(super) fn new(window: &Rc<Window>) -> Option<Self> {
        let RawWindowHandle::AppKit(handle) = window.window_handle().ok()?.as_raw() else {
            return None;
        };
        // SAFETY: winit hands out a live NSView, and this is its thread.
        let root: Option<Retained<CALayer>> = unsafe {
            let view: &AnyObject = handle.ns_view.cast().as_ref();
            let _: () = msg_send![view, setWantsLayer: Bool::YES];
            msg_send![view, layer]
        };
        let root = root?;
        // A layer of its own: AppKit manages the view's.
        let layer = CALayer::new();
        layer.setAnchorPoint(CGPoint::new(0.0, 0.0));
        layer.setGeometryFlipped(true);
        // While the window is resized a frame can have the size before.
        // SAFETY: a constant string of QuartzCore's.
        layer.setContentsGravity(unsafe { kCAGravityTopLeft });
        layer.setOpaque(true);
        root.addSublayer(&layer);
        Some(Self {
            window: window.clone(),
            root,
            layer,
            buffers: Vec::new(),
            size: (0, 0),
            frame: 0,
        })
    }

    /// Which buffer to fill next: the freshest that isn't shown, or a new
    /// one. Never the last one, which the window server may not have taken
    /// yet.
    fn next(&mut self, whole: Rect) -> Option<usize> {
        let last = self.frame;
        let others = || (0..self.buffers.len()).filter(|&at| self.buffers[at].frame != last);
        let free = others()
            .filter(|&at| !self.buffers[at].surface.is_in_use())
            .max_by_key(|&at| self.buffers[at].frame);
        if free.is_some() {
            return free;
        }
        if self.buffers.len() < MOST {
            let mut missing = Damage::default();
            missing.add(whole, whole);
            self.buffers.push(Buffer {
                surface: new_surface(self.size)?,
                frame: 0,
                missing,
            });
            return Some(self.buffers.len() - 1);
        }
        // Drawing in one that is on show can tear, but never waits.
        others().min_by_key(|&at| self.buffers[at].frame)
    }

    /// Shows `changed` of `layers`, in a window `whole` in size. None when
    /// there is no memory to do it in.
    pub(super) fn show(&mut self, layers: &Layers, whole: Rect, changed: Damage) -> Option<()> {
        if whole.right <= 0 || whole.bottom <= 0 {
            return Some(());
        }
        if self.size != (whole.right, whole.bottom) {
            self.size = (whole.right, whole.bottom);
            self.buffers.clear();
        }
        for buffer in &mut self.buffers {
            for rect in changed.rects() {
                buffer.missing.add(*rect, whole);
            }
        }
        let at = self.next(whole)?;
        let missing = std::mem::take(&mut self.buffers[at].missing);
        let surface = &self.buffers[at].surface;
        let stride = surface.bytes_per_row() / 4;
        let options = IOSurfaceLockOptions::empty();
        // SAFETY: the surface is locked while the slice is in use, and has
        // `whole.bottom` rows of `stride` pixels of 4 bytes.
        unsafe {
            if surface.lock(options, std::ptr::null_mut()) != 0 {
                return None;
            }
            let target = std::slice::from_raw_parts_mut(
                surface.base_address().as_ptr().cast::<u32>(),
                stride * whole.bottom as usize,
            );
            for rect in missing.rects() {
                layers.copy_to(*rect, target, stride, whole);
            }
            surface.unlock(options, std::ptr::null_mut());
        }
        self.frame += 1;
        self.buffers[at].frame = self.frame;
        CATransaction::begin();
        // Without this a new frame fades in.
        CATransaction::setDisableActions(true);
        // Nothing else keeps the two layers in step.
        let (bounds, scale) = (self.root.bounds(), self.window.scale_factor());
        if self.layer.bounds() != bounds {
            self.layer.setBounds(bounds);
        }
        if self.layer.contentsScale() != scale {
            self.layer.setContentsScale(scale);
        }
        let contents: &IOSurfaceRef = &self.buffers[at].surface;
        // SAFETY: an IOSurface is valid as a layer's contents.
        unsafe { self.layer.setContents(Some(contents.as_ref())) };
        CATransaction::commit();
        Some(())
    }
}

impl Drop for Screen {
    fn drop(&mut self) {
        self.layer.removeFromSuperlayer();
    }
}

fn new_surface((width, height): (i32, i32)) -> Option<CFRetained<IOSurfaceRef>> {
    // SAFETY: constant strings of IOSurface's.
    let keys: [&CFString; 4] = unsafe {
        [
            kIOSurfaceWidth,
            kIOSurfaceHeight,
            kIOSurfaceBytesPerElement,
            kIOSurfacePixelFormat,
        ]
    };
    // 'BGRA' is 0xAARRGGBB in a little-endian u32. The layer is opaque, so
    // nobody looks at the alpha, which LightLine leaves at 0.
    let format = i32::from_be_bytes(*b"BGRA");
    let values = [width, height, 4, format].map(CFNumber::new_i32);
    let values = [&*values[0], &*values[1], &*values[2], &*values[3]];
    let properties = CFDictionary::from_slices(&keys, &values);
    // SAFETY: each key has a value of its type.
    unsafe { IOSurfaceRef::new(properties.as_opaque()) }
}
