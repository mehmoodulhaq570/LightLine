//! UI Automation for screen readers (issue #173), through AccessKit.
//!
//! Nothing here runs for people who don't use a screen reader. Starting the
//! adapter loads UIAutomationCore (about 3 ms and 7 threads), so it starts
//! only when Windows says a screen reader is on (at launch, or later through
//! `WM_SETTINGCHANGE`), or when another UIA client (Voice Access, Inspect)
//! first asks: that first request gets `DefWindowProc`'s answer and the
//! adapter starts from a posted message, so the next request gets the tree.
//! The tree itself is built only when something asks for it. Step 0 exposes
//! only the window; the editor's text comes in later steps.
//!
//! The adapter lives outside `App` because answering `WM_GETOBJECT` can make
//! UIA send a nested `WM_GETOBJECT`; the reply is finished after every borrow
//! here is released.

use super::sys::*;
use crate::windows_app::*;
use accesskit::{
    ActionHandler, ActionRequest, ActivationHandler, Node, NodeId, Role, TreeId, TreeInfo,
    TreeUpdate,
};
use accesskit_windows::Adapter;

const WINDOW: NodeId = NodeId(0);

/// Posted to start the adapter outside `WM_GETOBJECT`.
pub(in crate::windows_app) const ACCESSIBILITY_START_MESSAGE: u32 = WM_APP + 13;

/// `WM_GETOBJECT`'s object id for a UIA request (`UiaRootObjectId`).
const UIA_ROOT_OBJECT_ID: i32 = -25;

thread_local! {
    static ADAPTER: RefCell<Option<Adapter>> = const { RefCell::new(None) };
}

/// Readers' actions (focus, click...) arrive here. Step 0 exposes nothing
/// that takes an action.
struct Actions;

impl ActionHandler for Actions {
    fn do_action(&mut self, _request: ActionRequest) {}
}

/// Builds the first tree when a screen reader first asks.
struct FirstTree;

impl ActivationHandler for FirstTree {
    fn request_initial_tree(&mut self) -> Option<TreeUpdate> {
        Some(full_tree())
    }
}

fn full_tree() -> TreeUpdate {
    // No label: UIA then names the window from its title bar text
    // ("file — LightLine IDE"), which `update_title` keeps current.
    let window = Node::new(Role::Window);
    TreeUpdate {
        nodes: vec![(WINDOW, window)],
        tree: Some(TreeInfo::new(WINDOW)),
        tree_id: TreeId::ROOT,
        focus: WINDOW,
    }
}

/// Whether Windows' screen reader flag is on (Narrator, NVDA and JAWS set it).
pub(in crate::windows_app) fn screen_reader_on() -> bool {
    let mut on: i32 = 0;
    let read =
        unsafe { SystemParametersInfoW(SPI_GETSCREENREADER, 0, (&mut on as *mut i32).cast(), 0) };
    read != 0 && on != 0
}

/// Starts the adapter if it isn't running. AccessKit must not be set up
/// inside `WM_GETOBJECT` itself: callers are the window's creation,
/// `WM_SETTINGCHANGE` and `ACCESSIBILITY_START_MESSAGE`.
pub(in crate::windows_app) fn start(hwnd: Win, focused: bool) {
    ADAPTER.with(|slot| {
        let Ok(mut slot) = slot.try_borrow_mut() else {
            return;
        };
        if slot.is_none() {
            *slot = Some(Adapter::new(
                accesskit_windows::HWND(hwnd.0),
                focused,
                Actions,
            ));
        }
    });
}

/// Answers `WM_GETOBJECT`, or `None` to let `DefWindowProc` answer.
pub(in crate::windows_app) fn get_object(
    hwnd: Win,
    wparam: WPARAM,
    lparam: LPARAM,
) -> Option<LRESULT> {
    let reply = ADAPTER.with(|slot| {
        let mut slot = slot.try_borrow_mut().ok()?;
        let Some(adapter) = slot.as_mut() else {
            if lparam as i32 == UIA_ROOT_OBJECT_ID {
                hwnd.waker().wake_with(ACCESSIBILITY_START_MESSAGE, 0);
            }
            return None;
        };
        adapter.handle_wm_getobject(
            accesskit_windows::WPARAM(wparam),
            accesskit_windows::LPARAM(lparam),
            &mut FirstTree,
        )
    })?;
    // Outside the borrow: this call can send WM_GETOBJECT again.
    let result: accesskit_windows::LRESULT = reply.into();
    Some(result.0)
}

/// Keeps the reader's idea of whether the window has focus current.
pub(in crate::windows_app) fn focus_changed(focused: bool) {
    let events = ADAPTER.with(|slot| {
        let mut slot = slot.try_borrow_mut().ok()?;
        slot.as_mut()?.update_window_focus_state(focused)
    });
    if let Some(events) = events {
        events.raise();
    }
}
