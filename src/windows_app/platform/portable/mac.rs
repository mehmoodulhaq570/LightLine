//! What LightLine asks of macOS beside winit: its menu bar, files opened from
//! Finder, full screen, and the title bar's clicks.
//!
//! winit has an application delegate of its own and wants no other. What it
//! leaves out is added to its class, as a category in Objective-C would.

use super::win::{Message, Win, host, send};
use objc2::rc::Retained;
use objc2::runtime::{AnyClass, AnyObject, Bool, Imp, NSObjectProtocol, Sel};
use objc2::{Encode, MainThreadMarker, MainThreadOnly, define_class, ffi, msg_send, sel};
use objc2_app_kit::{
    NSApplication, NSApplicationDelegateReply, NSEvent, NSEventModifierFlags, NSMenu, NSMenuItem,
    NSWindowDidEnterFullScreenNotification, NSWindowWillExitFullScreenNotification,
};
use objc2_foundation::{
    NSArray, NSDictionary, NSNotification, NSNotificationCenter, NSObject, NSString,
    NSUserDefaults, ns_string,
};
use std::cell::RefCell;
use std::ffi::CString;
use std::path::PathBuf;
use winit::raw_window_handle::{HasWindowHandle, RawWindowHandle};
use winit::window::Window;

/// An item of the menu bar that LightLine carries out itself.
#[derive(Clone, Copy, Debug)]
pub(super) enum Choice {
    About,
    Settings,
    Quit,
}

define_class!(
    // SAFETY: NSObject asks nothing of its subclasses, and this has no `Drop`.
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[name = "LightLineTarget"]
    /// Hears of the menu bar's own items and of full screen.
    struct Target;

    // SAFETY: each takes the one object that a menu item or a notification
    // hands over.
    impl Target {
        #[unsafe(method(lightlineAbout:))]
        fn about(&self, _sender: Option<&AnyObject>) {
            send(Message::Menu(Choice::About));
        }

        #[unsafe(method(lightlineSettings:))]
        fn settings(&self, _sender: Option<&AnyObject>) {
            send(Message::Menu(Choice::Settings));
        }

        #[unsafe(method(lightlineQuit:))]
        fn quit(&self, _sender: Option<&AnyObject>) {
            send(Message::Menu(Choice::Quit));
        }

        #[unsafe(method(lightlineFillsScreen:))]
        fn fills_screen(&self, _notification: &NSNotification) {
            send(Message::FullScreen(true));
        }

        #[unsafe(method(lightlineLeavesFullScreen:))]
        fn leaves_full_screen(&self, _notification: &NSNotification) {
            send(Message::FullScreen(false));
        }
    }

    // SAFETY: it asks for nothing.
    unsafe impl NSObjectProtocol for Target {}
);

thread_local! {
    /// Menu items and notifications don't keep the object they go to.
    static TARGET: RefCell<Option<Retained<Target>>> = const { RefCell::new(None) };
    /// The Edit menu, while it's there.
    static EDIT: RefCell<Option<Retained<NSMenuItem>>> = const { RefCell::new(None) };
}

/// Once the event loop is made and before it runs: the files LightLine is
/// started with come before anything else.
pub(super) fn before_start() {
    let Some(thread) = MainThreadMarker::new() else {
        return;
    };
    let no: &AnyObject = ns_string!("NO");
    let defaults = NSDictionary::from_slices(
        &[
            // A held key repeats, as in every editor, instead of offering
            // accents.
            ns_string!("ApplePressAndHoldEnabled"),
            // The file named on the command line is LightLine's to open, or
            // it would come a second time as if from Finder.
            ns_string!("NSTreatUnknownArgumentsAsOpen"),
        ],
        &[no, no],
    );
    // SAFETY: a dictionary of strings, which may stand for yes and no.
    unsafe { NSUserDefaults::standardUserDefaults().registerDefaults(&defaults) };

    if let Some(delegate) = NSApplication::sharedApplication(thread).delegate() {
        let delegate: &AnyObject = delegate.as_ref();
        // SAFETY: an `Imp` is a function whose arguments are not said; `v@:@@`
        // says them.
        let code = unsafe { std::mem::transmute::<OpenFiles, Imp>(open_files) };
        add_method(
            delegate.class(),
            sel!(application:openFiles:),
            code,
            "v@:@@",
        );
    }
}

type OpenFiles = unsafe extern "C-unwind" fn(&AnyObject, Sel, &NSApplication, &NSArray<NSString>);

/// `application:openFiles:`, for what is opened with LightLine in Finder or
/// dropped on its icon.
unsafe extern "C-unwind" fn open_files(
    _delegate: &AnyObject,
    _method: Sel,
    app: &NSApplication,
    files: &NSArray<NSString>,
) {
    let paths = files.iter().map(|file| PathBuf::from(file.to_string()));
    send(Message::Open(paths.collect()));
    app.replyToOpenOrPrint(NSApplicationDelegateReply::Success);
}

/// Before `window` is first shown: LightLine's title bar gets its clicks.
/// macOS would move the window with every drag there, a view that doesn't call
/// itself opaque being no more than background to it. `drag_window` moves it.
pub(super) fn take_title_clicks(window: &Window) {
    let Ok(handle) = window.window_handle() else {
        return;
    };
    let RawWindowHandle::AppKit(handle) = handle.as_raw() else {
        return;
    };
    // SAFETY: the window's view, which lives as long as the window.
    let view: &AnyObject = unsafe { handle.ns_view.cast().as_ref() };
    // SAFETY: as in `before_start`.
    let code = unsafe { std::mem::transmute::<Answers, Imp>(answers_no) };
    let types = format!("{}@:", Bool::ENCODING);
    add_method(view.class(), sel!(mouseDownCanMoveWindow), code, &types);
}

type Answers = unsafe extern "C-unwind" fn(&AnyObject, Sel) -> Bool;

unsafe extern "C-unwind" fn answers_no(_object: &AnyObject, _method: Sel) -> Bool {
    Bool::NO
}

/// Gives `class` a method, unless it has it by itself.
fn add_method(class: &AnyClass, method: Sel, code: Imp, types: &str) {
    let class: *const AnyClass = class;
    if let Ok(types) = CString::new(types) {
        // SAFETY: a class takes methods at any time, and `code` is what
        // `types` says.
        unsafe { ffi::class_addMethod(class.cast_mut(), method, code, types.as_ptr()) };
    }
}

/// The menu bar, and word of full screen. After the first paint: nothing of
/// it is needed before.
///
/// LightLine's menus are in its title bar. Here is what a Mac has nowhere
/// else: the application's own menu and the window's.
pub(super) fn after_first_paint() {
    let Some(thread) = MainThreadMarker::new() else {
        return;
    };
    let target: Retained<Target> = {
        let target = Target::alloc(thread).set_ivars(());
        // SAFETY: NSObject's `init`.
        unsafe { msg_send![super(target), init] }
    };
    let command = NSEventModifierFlags::Command;
    let own = |title: &str, action: Sel, key: &str| {
        let item = item(thread, title, action, key, command);
        // SAFETY: it has a method for each action it's given here.
        unsafe { item.setTarget(Some(&target)) };
        item
    };
    let line = || NSMenuItem::separatorItem(thread);
    let bar = NSMenu::new(thread);
    let program = [
        own("About LightLine", sel!(lightlineAbout:), ""),
        line(),
        own("Settings\u{2026}", sel!(lightlineSettings:), ","),
        line(),
        item(thread, "Hide LightLine", sel!(hide:), "h", command),
        item(
            thread,
            "Hide Others",
            sel!(hideOtherApplications:),
            "h",
            command | NSEventModifierFlags::Option,
        ),
        item(
            thread,
            "Show All",
            sel!(unhideAllApplications:),
            "",
            command,
        ),
        line(),
        // Not `terminate:`, which wouldn't ask "Save changes?".
        own("Quit LightLine", sel!(lightlineQuit:), "q"),
    ];
    bar.addItem(&menu(thread, "LightLine", &program));
    let window = menu(
        thread,
        "Window",
        &[
            item(thread, "Minimize", sel!(performMiniaturize:), "m", command),
            item(thread, "Zoom", sel!(performZoom:), "", command),
            item(
                thread,
                "Enter Full Screen",
                sel!(toggleFullScreen:),
                "f",
                command | NSEventModifierFlags::Control,
            ),
        ],
    );
    bar.addItem(&window);
    let app = NSApplication::sharedApplication(thread);
    app.setMainMenu(Some(&bar));
    app.setWindowsMenu(window.submenu().as_deref());

    let center = NSNotificationCenter::defaultCenter();
    // SAFETY: the names are AppKit's, and the methods take a notification.
    unsafe {
        center.addObserver_selector_name_object(
            &target,
            sel!(lightlineFillsScreen:),
            Some(NSWindowDidEnterFullScreenNotification),
            None,
        );
        center.addObserver_selector_name_object(
            &target,
            sel!(lightlineLeavesFullScreen:),
            Some(NSWindowWillExitFullScreenNotification),
            None,
        );
    }
    TARGET.set(Some(target));
}

fn item(
    thread: MainThreadMarker,
    title: &str,
    action: Sel,
    key: &str,
    held: NSEventModifierFlags,
) -> Retained<NSMenuItem> {
    // SAFETY: `action` takes the item that sends it, as every action does.
    let item = unsafe {
        NSMenuItem::initWithTitle_action_keyEquivalent(
            NSMenuItem::alloc(thread),
            &NSString::from_str(title),
            Some(action),
            &NSString::from_str(key),
        )
    };
    item.setKeyEquivalentModifierMask(held);
    item
}

/// A menu of the menu bar: the item that opens it.
fn menu(
    thread: MainThreadMarker,
    title: &str,
    items: &[Retained<NSMenuItem>],
) -> Retained<NSMenuItem> {
    let title = NSString::from_str(title);
    let menu = NSMenu::initWithTitle(NSMenu::alloc(thread), &title);
    for item in items {
        menu.addItem(item);
    }
    let opens = NSMenuItem::new(thread);
    opens.setTitle(&title);
    opens.setSubmenu(Some(&menu));
    opens
}

/// Puts an Edit menu into the menu bar, or takes it out. It's there only while
/// one of the system's file dialogs is, whose text fields get Command+C,
/// Command+V and the like from a menu and nowhere else. In LightLine's window
/// they are keys like all others, in order with the text typed.
pub(super) fn edit_menu(shown: bool) {
    let Some(thread) = MainThreadMarker::new() else {
        return;
    };
    let Some(bar) = NSApplication::sharedApplication(thread).mainMenu() else {
        return;
    };
    EDIT.with_borrow_mut(|edit| {
        if let Some(edit) = edit.take() {
            bar.removeItem(&edit);
        }
        if !shown {
            return;
        }
        let command = NSEventModifierFlags::Command;
        let redo = command | NSEventModifierFlags::Shift;
        let items = [
            item(thread, "Undo", sel!(undo:), "z", command),
            item(thread, "Redo", sel!(redo:), "z", redo),
            NSMenuItem::separatorItem(thread),
            item(thread, "Cut", sel!(cut:), "x", command),
            item(thread, "Copy", sel!(copy:), "c", command),
            item(thread, "Paste", sel!(paste:), "v", command),
            item(thread, "Select All", sel!(selectAll:), "a", command),
        ];
        let menu = menu(thread, "Edit", &items);
        bar.insertItem_atIndex(&menu, 1);
        *edit = Some(menu);
    });
}

/// The title bar was double-clicked: what the user has chosen for that in
/// System Settings.
pub(super) fn title_double_clicked(win: Win) {
    let chosen = NSUserDefaults::standardUserDefaults()
        .stringForKey(ns_string!("AppleActionOnDoubleClick"))
        .map(|action| action.to_string());
    match chosen.as_deref() {
        Some("Minimize") => {
            host(|host| host.window.set_minimized(true));
        }
        Some("None") => {}
        _ => win.toggle_maximized(),
    }
}

/// How long a double click may take, in milliseconds.
pub(super) fn double_click_ms() -> u32 {
    (NSEvent::doubleClickInterval() * 1000.0) as u32
}
