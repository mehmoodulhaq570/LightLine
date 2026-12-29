//! Rectangles, points and sizes in whole pixels, as all of LightLine's
//! layout uses them. They are laid out in memory exactly as Windows' own
//! (RECT, POINT, SIZE), so the Windows code hands them over as they are.

/// From `left`, `top` up to but not including `right`, `bottom`.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Rect {
    pub left: i32,
    pub top: i32,
    pub right: i32,
    pub bottom: i32,
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Point {
    pub x: i32,
    pub y: i32,
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Size {
    pub cx: i32,
    pub cy: i32,
}

/// Pointers for Win32 calls, sound because the layouts are the same.
#[cfg(windows)]
mod win32 {
    use super::{Point, Rect, Size};
    use std::mem::{align_of, offset_of, size_of};
    use windows_sys::Win32::Foundation::{POINT, RECT, SIZE};

    macro_rules! same_layout {
        ($ours:ty, $theirs:ty, $($field:ident),+) => {
            const _: () = {
                assert!(size_of::<$ours>() == size_of::<$theirs>());
                assert!(align_of::<$ours>() == align_of::<$theirs>());
                $(assert!(offset_of!($ours, $field) == offset_of!($theirs, $field));)+
            };

            impl $ours {
                #[inline]
                pub fn win32(&self) -> *const $theirs {
                    (&raw const *self).cast()
                }

                #[inline]
                pub fn win32_mut(&mut self) -> *mut $theirs {
                    (&raw mut *self).cast()
                }
            }
        };
    }

    same_layout!(Rect, RECT, left, top, right, bottom);
    same_layout!(Point, POINT, x, y);
    same_layout!(Size, SIZE, cx, cy);

    impl From<RECT> for Rect {
        fn from(rect: RECT) -> Self {
            Self {
                left: rect.left,
                top: rect.top,
                right: rect.right,
                bottom: rect.bottom,
            }
        }
    }
}
