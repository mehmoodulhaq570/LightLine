//! What does it cost to put a finished frame on the screen? Follows Step 0.1
//! of docs/port/PLAN.md, which measured drawing only.
//!
//! LightLine keeps its own backbuffer and redraws only what changed, so each
//! frame here draws nothing: it copies the damaged rectangle from a persistent
//! backbuffer into the window's buffer, then presents that buffer.
//!
//! The cases, each in a 1400x940 and a 2800x1880 window:
//!
//! - `nothing`: the same event loop, no copy and no present. The other cases'
//!   CPU time includes this much;
//! - `caret blink`: 2x19 px;
//! - `keystroke`: one row, 19 px high, the full width;
//! - `scroll`: everything between the tabs and the status bar;
//! - `full window`.
//!
//! Two presenters:
//!
//! - softbuffer (the default). A buffer says how old its contents are: age 0
//!   means unknown, so all of it is copied, and age N means N frames behind,
//!   so the damage of the last N frames is copied;
//! - `--iosurface` (macOS only): see the `iosurface` module.
//!
//! Only the work inside copy and present is timed, not the event loop's waits.
//! The CPU time per frame is the whole process's (getrusage), as the window
//! system's client code may work later or on other threads. `--server-pid`
//! (Linux only) adds the CPU time of the X server, which does the last copy.
//!
//! Usage: present [--iosurface] [--server-pid <pid>]

use softbuffer::{Context, Rect, Surface};
use std::collections::VecDeque;
use std::num::NonZeroU32;
use std::rc::Rc;
use std::time::{Duration, Instant};
use winit::application::ApplicationHandler;
use winit::dpi::PhysicalSize;
use winit::event::{StartCause, WindowEvent};
use winit::event_loop::{ActiveEventLoop, ControlFlow, EventLoop, OwnedDisplayHandle};
use winit::window::{Window, WindowId};

const SIZES: [(u32, u32); 2] = [(1400, 940), (2800, 1880)];
const CASES: [Case; 5] = [
    Case::Nothing,
    Case::Caret,
    Case::Keystroke,
    Case::Scroll,
    Case::Window,
];
/// Frames measured per case, after the ones that aren't.
const FRAMES: usize = 300;
const WARM_UP: usize = 10;
/// About 60 frames a second. Back to back, presents would queue up behind the
/// window system, which is not how an editor paints.
const GAP: Duration = Duration::from_millis(16);
/// For the window to appear before its first frame.
const SETTLE: Duration = Duration::from_millis(500);
/// A run takes about a minute.
const WATCHDOG: Duration = Duration::from_secs(300);

/// The title bar and the tabs, 35 px each, and the status bar.
const CODE_TOP: u32 = 70;
const STATUS_HEIGHT: u32 = 22;
const LINE: u32 = 19;
/// Where the caret and the typed row are.
const ROW_TOP: u32 = CODE_TOP + 20 * LINE;
const CARET_X: u32 = 400;

#[derive(Clone, Copy, PartialEq)]
enum Case {
    Nothing,
    Caret,
    Keystroke,
    Scroll,
    Window,
}

impl Case {
    fn name(self) -> &'static str {
        match self {
            Case::Nothing => "nothing",
            Case::Caret => "caret blink",
            Case::Keystroke => "keystroke",
            Case::Scroll => "scroll",
            Case::Window => "full window",
        }
    }

    fn damage(self, width: u32, height: u32) -> Rect {
        match self {
            Case::Caret => rect(CARET_X, ROW_TOP, 2, LINE),
            Case::Keystroke => rect(0, ROW_TOP, width, LINE),
            Case::Scroll => rect(0, CODE_TOP, width, height - CODE_TOP - STATUS_HEIGHT),
            Case::Nothing | Case::Window => rect(0, 0, width, height),
        }
    }
}

fn rect(x: u32, y: u32, width: u32, height: u32) -> Rect {
    Rect {
        x,
        y,
        width: NonZeroU32::new(width).expect("a width"),
        height: NonZeroU32::new(height).expect("a height"),
    }
}

/// The smallest rectangle around both.
fn union(a: Rect, b: Rect) -> Rect {
    let (x, y) = (a.x.min(b.x), a.y.min(b.y));
    let right = (a.x + a.width.get()).max(b.x + b.width.get());
    let bottom = (a.y + a.height.get()).max(b.y + b.height.get());
    rect(x, y, right - x, bottom - y)
}

/// The backbuffer: LightLine's own copy of the window, always up to date.
struct Backbuffer {
    pixels: Vec<u32>,
    width: u32,
    height: u32,
    /// The damage of the latest frames, newest first.
    history: VecDeque<Rect>,
}

impl Backbuffer {
    /// Bars, rows and "words", so a screenshot shows whether the window has
    /// the right pixels the right way up.
    fn new(width: u32, height: u32, alpha: u32) -> Self {
        let mut pixels = Vec::with_capacity(width as usize * height as usize);
        for y in 0..height {
            for x in 0..width {
                let row = y.saturating_sub(CODE_TOP) / LINE;
                let word = (x / 9).wrapping_mul(2654435761).wrapping_add(row * 97) >> 5;
                let color = if y < CODE_TOP {
                    0x313244
                } else if y >= height - STATUS_HEIGHT {
                    0x89b4fa
                } else if y % LINE > 4 && y % LINE < 14 && x > 56 && word % 3 == 0 {
                    0xcdd6f4
                } else {
                    0x1e1e2e
                };
                pixels.push(color | alpha);
            }
        }
        Self {
            pixels,
            width,
            height,
            history: VecDeque::new(),
        }
    }

    fn damaged(&mut self, damage: Rect) {
        self.history.push_front(damage);
        self.history.truncate(8);
    }

    /// Brings `target`, a buffer last presented `age` frames ago (0: never, or
    /// its contents are unknown), up to date. Returns the pixels copied.
    fn copy_to(&self, target: &mut [u32], stride: usize, age: usize) -> usize {
        let stale = if age == 0 || age > self.history.len() {
            rect(0, 0, self.width, self.height)
        } else {
            self.history
                .iter()
                .take(age)
                .copied()
                .reduce(union)
                .expect("the damage of at least one frame")
        };
        let (left, wide) = (stale.x as usize, stale.width.get() as usize);
        let (top, high) = (stale.y as usize, stale.height.get() as usize);
        for y in top..top + high {
            let from = y * self.width as usize + left;
            let to = y * stride + left;
            target[to..to + wide].copy_from_slice(&self.pixels[from..from + wide]);
        }
        wide * high
    }
}

/// One presented frame; times in µs.
struct Frame {
    copy: f64,
    present: f64,
    copied: usize,
}

impl Frame {
    fn new(start: Instant, copied_at: Instant, copied: usize) -> Self {
        Self {
            copy: (copied_at - start).as_secs_f64() * 1e6,
            present: copied_at.elapsed().as_secs_f64() * 1e6,
            copied,
        }
    }
}

enum Presenter {
    Softbuffer(Surface<OwnedDisplayHandle, Rc<Window>>),
    #[cfg(target_os = "macos")]
    IoSurface(iosurface::Chain),
}

struct Screen {
    presenter: Presenter,
    backbuffer: Backbuffer,
    window: Rc<Window>,
}

impl Screen {
    fn open(event_loop: &ActiveEventLoop, (width, height): (u32, u32), iosurface: bool) -> Self {
        // No title bar: macOS keeps a window with one inside the screen.
        let attributes = Window::default_attributes()
            .with_title("PortPresent")
            .with_decorations(false)
            .with_inner_size(PhysicalSize::new(width, height));
        let window = Rc::new(
            event_loop
                .create_window(attributes)
                .expect("create the window"),
        );
        // softbuffer wants the high byte 0; an IOSurface has alpha there.
        let alpha = if iosurface { 0xff00_0000 } else { 0 };
        Self {
            presenter: Self::presenter(event_loop, &window, width, height, iosurface),
            backbuffer: Backbuffer::new(width, height, alpha),
            window,
        }
    }

    fn presenter(
        event_loop: &ActiveEventLoop,
        window: &Rc<Window>,
        width: u32,
        height: u32,
        iosurface: bool,
    ) -> Presenter {
        #[cfg(target_os = "macos")]
        if iosurface {
            return Presenter::IoSurface(iosurface::Chain::new(window, width, height));
        }
        assert!(!iosurface, "--iosurface is for macOS");
        let context = Context::new(event_loop.owned_display_handle()).expect("connect softbuffer");
        let mut surface = Surface::new(&context, window.clone()).expect("create the surface");
        // The size asked for, even if the window got another one.
        let size = rect(0, 0, width, height);
        surface
            .resize(size.width, size.height)
            .expect("size the surface");
        Presenter::Softbuffer(surface)
    }

    fn present(&mut self, damage: Rect) -> Frame {
        self.backbuffer.damaged(damage);
        match &mut self.presenter {
            Presenter::Softbuffer(surface) => {
                let start = Instant::now();
                let mut buffer = surface.buffer_mut().expect("get a buffer");
                let age = buffer.age() as usize;
                let stride = self.backbuffer.width as usize;
                let copied = self.backbuffer.copy_to(&mut buffer, stride, age);
                let copied_at = Instant::now();
                self.window.pre_present_notify();
                buffer
                    .present_with_damage(&[damage])
                    .expect("present the buffer");
                // Core Animation hands the image over when the outermost
                // transaction ends, which may be after present returns.
                #[cfg(target_os = "macos")]
                objc2_quartz_core::CATransaction::flush();
                Frame::new(start, copied_at, copied)
            }
            #[cfg(target_os = "macos")]
            Presenter::IoSurface(chain) => chain.present(&self.backbuffer, &self.window),
        }
    }

    /// What to know when reading this window's numbers.
    fn note(&mut self) -> String {
        let real = self.window.inner_size();
        let mut note = format!(
            "{}x{} buffer: the window is {}x{} px, scale {}",
            self.backbuffer.width,
            self.backbuffer.height,
            real.width,
            real.height,
            self.window.scale_factor()
        );
        match &mut self.presenter {
            Presenter::Softbuffer(surface) => {
                let age = surface.buffer_mut().map(|buffer| buffer.age());
                note.push_str(&format!(", buffer age {}", age.expect("get a buffer")));
                note.push_str(match surface.fetch() {
                    Ok(shown)
                        if shown.len() == self.backbuffer.pixels.len()
                            && shown
                                .iter()
                                .zip(&self.backbuffer.pixels)
                                .all(|(a, b)| a & 0xff_ffff == *b) =>
                    {
                        ", the window shows the backbuffer"
                    }
                    Ok(_) => ", **the window doesn't show the backbuffer**",
                    Err(_) => ", what the window shows can't be read back here",
                });
            }
            #[cfg(target_os = "macos")]
            Presenter::IoSurface(chain) => note.push_str(&chain.note()),
        }
        note
    }
}

/// The best simple way past softbuffer's whole-window hand-over on macOS.
///
/// softbuffer sets a layer's contents to a new CGImage each frame, all of which
/// Core Animation has to get to the window server. An IOSurface is memory
/// both processes can see, and a CALayer takes one as its contents, so only a
/// reference is handed over. Core Animation ignores contents that are the same
/// object as before, so surfaces take turns; one that comes back is a few
/// frames old and needs only the damage since then.
///
/// Weighed and not taken: a layer per tile, each with a CGImage (hands over
/// less, but still copies, and scrolling touches every tile), and Metal (a
/// device, a queue and a shader or blit pass for the same shared memory).
#[cfg(target_os = "macos")]
mod iosurface {
    use super::{Backbuffer, Frame};
    use objc2::msg_send;
    use objc2::rc::Retained;
    use objc2::runtime::{AnyObject, Bool};
    use objc2_core_foundation::{CFDictionary, CFNumber, CFRetained, CFString, CGPoint};
    use objc2_io_surface::{
        IOSurfaceLockOptions, IOSurfaceRef, kIOSurfaceBytesPerElement, kIOSurfaceHeight,
        kIOSurfacePixelFormat, kIOSurfaceWidth,
    };
    use objc2_quartz_core::{CALayer, CATransaction, kCAGravityTopLeft};
    use std::time::Instant;
    use winit::raw_window_handle::{HasWindowHandle, RawWindowHandle};
    use winit::window::Window;

    const MOST_SURFACES: usize = 4;

    struct Slot {
        surface: CFRetained<IOSurfaceRef>,
        /// The number of the frame it last showed; 0 for none yet.
        presented: usize,
    }

    pub struct Chain {
        layer: Retained<CALayer>,
        slots: Vec<Slot>,
        /// Frames presented so far.
        frame: usize,
        /// Frames for which every surface was still in use.
        busy: usize,
        width: u32,
        height: u32,
    }

    impl Chain {
        pub fn new(window: &Window, width: u32, height: u32) -> Self {
            let handle = window.window_handle().expect("the window's handle");
            let RawWindowHandle::AppKit(handle) = handle.as_raw() else {
                panic!("not an AppKit window");
            };
            // SAFETY: winit hands out a live NSView, and this is its thread.
            let root: Option<Retained<CALayer>> = unsafe {
                let view: &AnyObject = handle.ns_view.cast().as_ref();
                let _: () = msg_send![view, setWantsLayer: Bool::YES];
                msg_send![view, layer]
            };
            let root = root.expect("a layer-backed view");
            // A layer of its own, set up like softbuffer's. This window is
            // never resized, so nothing keeps the two layers in step.
            let layer = CALayer::new();
            layer.setAnchorPoint(CGPoint::new(0.0, 0.0));
            layer.setGeometryFlipped(true);
            // SAFETY: a constant string of QuartzCore's.
            layer.setContentsGravity(unsafe { kCAGravityTopLeft });
            layer.setContentsScale(window.scale_factor());
            layer.setFrame(root.bounds());
            layer.setOpaque(true);
            root.addSublayer(&layer);
            Self {
                layer,
                slots: Vec::new(),
                frame: 0,
                busy: 0,
                width,
                height,
            }
        }

        /// The surface to fill next: the freshest that nobody shows, or a new
        /// one. Never the one presented last, which the window server may not
        /// have taken yet.
        fn next(&mut self) -> usize {
            let last = self.frame;
            let others = || (0..self.slots.len()).filter(|&i| self.slots[i].presented != last);
            let free = others()
                .filter(|&i| !self.slots[i].surface.is_in_use())
                .max_by_key(|&i| self.slots[i].presented);
            if let Some(free) = free {
                return free;
            }
            if self.slots.len() < MOST_SURFACES {
                self.slots.push(Slot {
                    surface: new_surface(self.width, self.height),
                    presented: 0,
                });
                return self.slots.len() - 1;
            }
            // Writing to a surface on show can tear, but never waits.
            let oldest = others().min_by_key(|&i| self.slots[i].presented);
            self.busy += 1;
            oldest.expect("more than one surface")
        }

        pub fn present(&mut self, backbuffer: &Backbuffer, window: &Window) -> Frame {
            let start = Instant::now();
            let index = self.next();
            self.frame += 1;
            let slot = &mut self.slots[index];
            let age = match slot.presented {
                0 => 0,
                presented => self.frame - presented,
            };
            slot.presented = self.frame;
            let surface = &slot.surface;
            let stride = surface.bytes_per_row() / 4;
            // SAFETY: the surface is locked while the slice is used, and it
            // has `height` rows of `stride` 4-byte pixels.
            let copied = unsafe {
                let options = IOSurfaceLockOptions::empty();
                assert_eq!(surface.lock(options, std::ptr::null_mut()), 0, "lock");
                let target = std::slice::from_raw_parts_mut(
                    surface.base_address().as_ptr().cast::<u32>(),
                    stride * self.height as usize,
                );
                let copied = backbuffer.copy_to(target, stride, age);
                assert_eq!(surface.unlock(options, std::ptr::null_mut()), 0, "unlock");
                copied
            };
            let copied_at = Instant::now();
            window.pre_present_notify();
            CATransaction::begin();
            // Without this, new contents fade in.
            CATransaction::setDisableActions(true);
            let contents: &IOSurfaceRef = surface;
            // SAFETY: an IOSurface is valid as a layer's contents.
            unsafe { self.layer.setContents(Some(contents.as_ref())) };
            CATransaction::commit();
            CATransaction::flush();
            Frame::new(start, copied_at, copied)
        }

        pub fn note(&self) -> String {
            format!(
                ", {} surfaces, all in use for {} of {} frames",
                self.slots.len(),
                self.busy,
                self.frame
            )
        }
    }

    fn new_surface(width: u32, height: u32) -> CFRetained<IOSurfaceRef> {
        let number = |value: u32| CFNumber::new_i32(value as i32);
        // SAFETY: constant strings of IOSurface's.
        let keys: [&CFString; 4] = unsafe {
            [
                kIOSurfaceWidth,
                kIOSurfaceHeight,
                kIOSurfaceBytesPerElement,
                kIOSurfacePixelFormat,
            ]
        };
        // 'BGRA' is 0xAARRGGBB in a little-endian u32.
        let values = [
            number(width),
            number(height),
            number(4),
            number(u32::from_be_bytes(*b"BGRA")),
        ];
        let values = [&*values[0], &*values[1], &*values[2], &*values[3]];
        let properties = CFDictionary::from_slices(&keys, &values);
        // SAFETY: each key has a value of its type.
        unsafe { IOSurfaceRef::new(properties.as_opaque()) }.expect("create an IOSurface")
    }
}

/// CPU time used so far, in µs.
#[derive(Clone, Copy, Default)]
struct Cpu {
    process: Option<f64>,
    server: Option<f64>,
}

impl Cpu {
    fn now(server: Option<u32>) -> Self {
        Self {
            process: process_cpu(),
            server: server.and_then(server_cpu),
        }
    }
}

#[cfg(unix)]
fn process_cpu() -> Option<f64> {
    let mut usage = std::mem::MaybeUninit::<libc::rusage>::uninit();
    // SAFETY: getrusage fills the struct in when it returns 0.
    let usage = unsafe {
        if libc::getrusage(libc::RUSAGE_SELF, usage.as_mut_ptr()) != 0 {
            return None;
        }
        usage.assume_init()
    };
    let micros = |time: libc::timeval| time.tv_sec as f64 * 1e6 + time.tv_usec as f64;
    Some(micros(usage.ru_utime) + micros(usage.ru_stime))
}

#[cfg(not(unix))]
fn process_cpu() -> Option<f64> {
    None
}

/// The first number in a thread's schedstat is its time on the CPU, in ns.
fn server_cpu(pid: u32) -> Option<f64> {
    let mut nanos = 0.0;
    for thread in std::fs::read_dir(format!("/proc/{pid}/task")).ok()? {
        let stat = std::fs::read_to_string(thread.ok()?.path().join("schedstat")).ok()?;
        nanos += stat.split_whitespace().next()?.parse::<f64>().ok()?;
    }
    Some(nanos / 1e3)
}

struct App {
    iosurface: bool,
    server: Option<u32>,
    screen: Option<Screen>,
    /// Which of SIZES and CASES, and how many of the case's frames are done.
    size: usize,
    case: usize,
    frame: usize,
    /// When the next frame starts; None while waiting for its redraw.
    due: Option<Instant>,
    samples: Vec<Frame>,
    before: Cpu,
    rows: Vec<String>,
    notes: Vec<String>,
    occluded: bool,
}

impl App {
    fn open(&mut self, event_loop: &ActiveEventLoop) {
        self.screen = Some(Screen::open(event_loop, SIZES[self.size], self.iosurface));
        self.due = Some(Instant::now() + SETTLE);
    }

    /// The pause after a frame is over: ask for the next one, or go on to the
    /// next case, window or the end.
    fn step(&mut self, event_loop: &ActiveEventLoop) {
        if self.frame == WARM_UP + FRAMES {
            self.finish_case();
            self.frame = 0;
            self.case += 1;
            if self.case == CASES.len() {
                self.case = 0;
                self.size += 1;
                // The old window goes first, so the two never overlap.
                if let Some(mut screen) = self.screen.take() {
                    self.notes.push(screen.note());
                }
                if self.size == SIZES.len() {
                    event_loop.exit();
                } else {
                    self.open(event_loop);
                }
                return;
            }
        }
        if self.frame == WARM_UP {
            self.samples.clear();
            self.before = Cpu::now(self.server);
        }
        if let Some(screen) = &self.screen {
            screen.window.request_redraw();
        }
    }

    fn redraw(&mut self) {
        // The system can still ask after the last window's last frame.
        let Some(screen) = &mut self.screen else {
            return;
        };
        let (width, height) = SIZES[self.size];
        let case = CASES[self.case];
        if case != Case::Nothing {
            // Each case starts from a window that is wholly up to date.
            let shape = if self.frame == 0 { Case::Window } else { case };
            self.samples
                .push(screen.present(shape.damage(width, height)));
        }
        self.frame += 1;
        self.due = Some(Instant::now() + GAP);
    }

    fn finish_case(&mut self) {
        let after = Cpu::now(self.server);
        let per_frame = |before: Option<f64>, after: Option<f64>| match (before, after) {
            (Some(before), Some(after)) => micros((after - before) / FRAMES as f64),
            _ => "–".to_owned(),
        };
        let spread = |part: fn(&Frame) -> f64| {
            let mut times: Vec<f64> = self.samples.iter().map(part).collect();
            if times.is_empty() {
                return "–".to_owned();
            }
            times.sort_by(f64::total_cmp);
            format!(
                "{} / {}",
                micros(times[times.len() / 2]),
                micros(times[times.len() * 95 / 100])
            )
        };
        let copied: usize = self.samples.iter().map(|frame| frame.copied * 4).sum();
        let (width, height) = SIZES[self.size];
        let case = CASES[self.case].name();
        self.rows.push(format!(
            "| {width}x{height} | {case} | {:.1} KB | {} | {} | {} | {} | {} |",
            copied as f64 / 1024.0 / FRAMES as f64,
            spread(|frame| frame.copy),
            spread(|frame| frame.present),
            spread(|frame| frame.copy + frame.present),
            per_frame(self.before.process, after.process),
            per_frame(self.before.server, after.server),
        ));
        eprintln!("done: {width}x{height}, {case}");
    }

    fn report(&self) -> String {
        let presenter = if self.iosurface {
            "a CALayer with IOSurfaces"
        } else {
            "softbuffer"
        };
        let mut out = format!(
            "### Presenting with {presenter} on {} {}\n\n",
            std::env::consts::OS,
            std::env::consts::ARCH
        );
        out.push_str(&format!(
            "- {FRAMES} frames per case, one every {} ms or so\n",
            GAP.as_millis()
        ));
        for note in &self.notes {
            out.push_str(&format!("- {note}\n"));
        }
        if self.occluded {
            out.push_str("- The system said the window was covered during the run\n");
        }
        out.push_str(
            "\nTimes are median / 95th percentile. The CPU columns are per frame, \
             with the event loop's own share (the \"nothing\" rows) included.\n\n\
             | Buffer | Case | Copied | Copy | Present | Both | Process CPU | X server CPU |\n\
             | --- | --- | ---: | ---: | ---: | ---: | ---: | ---: |\n",
        );
        for row in &self.rows {
            out.push_str(&format!("{row}\n"));
        }
        out
    }
}

fn micros(time: f64) -> String {
    if time >= 1000.0 {
        format!("{:.2} ms", time / 1000.0)
    } else {
        format!("{time:.0} µs")
    }
}

impl ApplicationHandler for App {
    fn resumed(&mut self, event_loop: &ActiveEventLoop) {
        if self.screen.is_none() {
            self.open(event_loop);
        }
    }

    fn new_events(&mut self, event_loop: &ActiveEventLoop, _: StartCause) {
        if self.due.is_some_and(|due| Instant::now() >= due) {
            self.due = None;
            self.step(event_loop);
        }
    }

    fn window_event(&mut self, event_loop: &ActiveEventLoop, _: WindowId, event: WindowEvent) {
        match event {
            // With a frame due later, this redraw is the system's, not ours.
            WindowEvent::RedrawRequested if self.due.is_none() => self.redraw(),
            WindowEvent::Occluded(true) => self.occluded = true,
            WindowEvent::CloseRequested => event_loop.exit(),
            _ => {}
        }
    }

    fn about_to_wait(&mut self, event_loop: &ActiveEventLoop) {
        event_loop.set_control_flow(match self.due {
            Some(due) => ControlFlow::WaitUntil(due),
            None => ControlFlow::Wait,
        });
    }
}

fn main() {
    let mut iosurface = false;
    let mut server = None;
    let mut args = std::env::args().skip(1);
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--iosurface" => iosurface = true,
            "--server-pid" => server = args.next().and_then(|pid| pid.parse().ok()),
            _ => panic!("usage: present [--iosurface] [--server-pid <pid>]"),
        }
    }

    // Abort, not exit: nothing the main thread is stuck in can hold it up.
    std::thread::spawn(|| {
        std::thread::sleep(WATCHDOG);
        eprintln!("Still running after {} s: stopped.", WATCHDOG.as_secs());
        std::process::abort();
    });

    let event_loop = EventLoop::new().expect("create the event loop");
    let mut app = App {
        iosurface,
        server,
        screen: None,
        size: 0,
        case: 0,
        frame: 0,
        due: None,
        samples: Vec::new(),
        before: Cpu::default(),
        rows: Vec::new(),
        notes: Vec::new(),
        occluded: false,
    };
    event_loop.run_app(&mut app).expect("run the event loop");
    let out = app.report();
    print!("{out}");
    if let Ok(summary) = std::env::var("GITHUB_STEP_SUMMARY") {
        use std::io::Write;
        if let Ok(mut file) = std::fs::OpenOptions::new().append(true).open(summary) {
            let _ = writeln!(file, "{out}");
        }
    }
    let expected = SIZES.len() * CASES.len();
    assert_eq!(app.rows.len(), expected, "the run ended early");
}
