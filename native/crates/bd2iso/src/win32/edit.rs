//! A single-line EDIT paints directly during a drag, outside WM_PAINT.
//! Let it handle selection and scrolling, then present its finished client area once.
use super::{
    DefSubclassProc, GetClientRect, GetDC, H, Rect, ReleaseDC, RemoveWindowSubclass, SendMessageW,
    WM_NCDESTROY, WM_PRINTCLIENT,
};

const WM_MOUSEMOVE: u32 = 0x0200;
const WM_SETREDRAW: u32 = 0x000b;
const MK_LBUTTON: usize = 1;
const PRF_CLIENT: isize = 4;
const PRF_ERASEBKGND: isize = 8;
const BPBF_COMPATIBLEBITMAP: i32 = 0;

#[link(name = "user32")]
unsafe extern "system" {
    fn GetCapture() -> H;
    fn IsWindowVisible(hwnd: H) -> i32;
    fn HideCaret(hwnd: H) -> i32;
    fn ShowCaret(hwnd: H) -> i32;
    fn InvalidateRect(hwnd: H, rect: *const Rect, erase: i32) -> i32;
}
#[link(name = "uxtheme")]
unsafe extern "system" {
    fn BeginBufferedPaint(dc: H, rect: *const Rect, format: i32, params: H, buffer_dc: *mut H)
    -> H;
    fn EndBufferedPaint(buffer: H, update: i32) -> i32;
}

pub(super) unsafe extern "system" fn drag_selection(
    h: H,
    m: u32,
    w: usize,
    l: isize,
    id: usize,
    _: usize,
) -> isize {
    // SAFETY: The subclass runs on the control's thread. No DC or buffer
    // survives the callback, including when buffered painting is unavailable.
    unsafe {
        if m == WM_NCDESTROY {
            RemoveWindowSubclass(h, drag_selection, id);
        }
        if m != WM_MOUSEMOVE || w & MK_LBUTTON == 0 || GetCapture() != h || IsWindowVisible(h) == 0
        {
            return DefSubclassProc(h, m, w, l);
        }
        let mut rect = Rect::default();
        if GetClientRect(h, &mut rect) == 0 {
            return DefSubclassProc(h, m, w, l);
        }
        let dc = GetDC(h);
        if dc == 0 {
            return DefSubclassProc(h, m, w, l);
        }
        let mut back = 0;
        let buffer = BeginBufferedPaint(dc, &rect, BPBF_COMPATIBLEBITMAP, 0, &mut back);
        if buffer == 0 {
            ReleaseDC(h, dc);
            return DefSubclassProc(h, m, w, l);
        }

        // Suppress only this move's intermediate draws. Restore normal painting
        // before asking the native control to render its updated selection.
        SendMessageW(h, WM_SETREDRAW, 0, 0);
        let result = DefSubclassProc(h, m, w, l);
        SendMessageW(h, WM_SETREDRAW, 1, 0);
        SendMessageW(
            h,
            WM_PRINTCLIENT,
            back as usize,
            PRF_CLIENT | PRF_ERASEBKGND,
        );
        let hidden = HideCaret(h) != 0;
        let status = EndBufferedPaint(buffer, 1);
        if hidden {
            ShowCaret(h);
        }
        ReleaseDC(h, dc);
        if status < 0 {
            InvalidateRect(h, &rect, 1);
        }
        result
    }
}
