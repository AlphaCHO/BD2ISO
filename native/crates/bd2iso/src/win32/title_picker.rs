//! Keep native list, keyboard navigation and focus handling. Only strengthen
//! the closed field, including its otherwise faint disabled state.
use super::{
    BLUE, DrawTextW, FillRect, GetStockObject, H, HINT, INK, Rect, SendMessageW, SetBkMode,
    SetDCBrushColor, SetTextColor, WHITE, Window, text, wide,
};

type Subclass = unsafe extern "system" fn(H, u32, usize, isize, usize, usize) -> isize;
const WM_PAINT: u32 = 0x000f;
const WM_NCDESTROY: u32 = 0x0082;
const WM_PRINTCLIENT: u32 = 0x0318;
const WM_PRINT: u32 = 0x0317;
const FRAME: u32 = 0x97816b; // COLORREF for #6b8197

#[link(name = "comctl32")]
unsafe extern "system" {
    fn SetWindowSubclass(hwnd: H, proc: Subclass, id: usize, data: usize) -> i32;
    fn RemoveWindowSubclass(hwnd: H, proc: Subclass, id: usize) -> i32;
    fn DefSubclassProc(hwnd: H, msg: u32, w: usize, l: isize) -> isize;
}
#[repr(C)]
struct HighContrast {
    size: u32,
    flags: u32,
    scheme: *mut u16,
}
#[link(name = "user32")]
unsafe extern "system" {
    fn GetClientRect(h: H, rect: *mut Rect) -> i32;
    fn GetDC(h: H) -> H;
    fn ReleaseDC(h: H, dc: H) -> i32;
    fn GetFocus() -> H;
    fn IsWindowEnabled(h: H) -> i32;
    fn FrameRect(dc: H, r: *const Rect, brush: H) -> i32;
}
#[link(name = "gdi32")]
unsafe extern "system" {
    fn SaveDC(dc: H) -> i32;
    fn RestoreDC(dc: H, state: i32) -> i32;
    fn SelectObject(dc: H, object: H) -> H;
}

impl Window {
    pub fn style_title_picker(&self, id: usize) {
        // SAFETY: installed on the owning thread with no borrowed Rust state.
        unsafe {
            SetWindowSubclass(self.item(id), picker, id, 0);
        }
    }
}

unsafe extern "system" fn picker(h: H, m: u32, w: usize, l: isize, id: usize, _: usize) -> isize {
    // SAFETY: native painting and event handling run first. A print DC belongs
    // to the caller. Only a display DC obtained below needs ReleaseDC.
    unsafe {
        if m == WM_NCDESTROY {
            RemoveWindowSubclass(h, picker, id);
        }
        let result = DefSubclassProc(h, m, w, l);
        if matches!(m, WM_PAINT | WM_PRINTCLIENT | WM_PRINT) {
            let dc = if m == WM_PAINT { GetDC(h) } else { w as H };
            if dc != 0 {
                let saved = SaveDC(dc);
                if saved != 0 {
                    paint(h, dc);
                    RestoreDC(dc, saved);
                }
                if m == WM_PAINT {
                    ReleaseDC(h, dc);
                }
            }
        }
        result
    }
}

unsafe fn paint(h: H, dc: H) {
    // SAFETY: the subclass owns a temporary DC state and a live combo handle.
    unsafe {
        let size = size_of::<HighContrast>() as u32;
        let mut contrast = HighContrast {
            size,
            flags: 0,
            scheme: std::ptr::null_mut(),
        };
        if super::SystemParametersInfoW(0x42, size, (&raw mut contrast).cast(), 0) != 0
            && contrast.flags & 1 != 0
        {
            return; // Respect the user's high-contrast palette.
        }
        let mut r = Rect::default();
        if GetClientRect(h, &mut r) == 0 || r.bottom < 8 {
            return;
        }
        let enabled = IsWindowEnabled(h) != 0;
        let focused = GetFocus() == h;
        let brush = GetStockObject(18); // DC_BRUSH
        let unit = (r.bottom / 24).max(1);
        // Inset both the cue and real titles equally. Reserve space for the
        // chevron so even long names end with an ellipsis before the button.
        let pad = r.bottom / 4;
        let mut label = Rect {
            left: pad,
            right: r.right - r.bottom - pad,
            top: 0,
            bottom: r.bottom,
        };
        SetDCBrushColor(dc, WHITE);
        FillRect(dc, &r, brush);
        SelectObject(dc, SendMessageW(h, 0x31, 0, 0)); // WM_GETFONT
        SetTextColor(dc, if enabled { INK } else { HINT });
        SetBkMode(dc, 1);
        DrawTextW(dc, wide(&text(h)).as_ptr(), -1, &mut label, 0x8824);
        SetDCBrushColor(dc, if enabled { INK } else { HINT });
        let cx = r.right - r.bottom / 2;
        let cy = r.bottom / 2;
        let half = (r.bottom / 5).max(2);
        for dx in -half..=half {
            let y = cy + half / 2 - dx.abs();
            let stroke = Rect {
                left: cx + dx,
                right: cx + dx + 1,
                top: y - unit,
                bottom: y + unit,
            };
            FillRect(dc, &stroke, brush);
        }
        SetDCBrushColor(dc, if focused { BLUE } else { FRAME });
        for _ in 0..unit + i32::from(focused) {
            FrameRect(dc, &r, brush);
            r.left += 1;
            r.right -= 1;
            r.top += 1;
            r.bottom -= 1;
        }
    }
}
