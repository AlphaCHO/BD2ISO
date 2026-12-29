//! Small Win32 UI boundary. The GUI owns these handles on its message thread.
//! No window procedure borrows the app. Notifications are queued for dispatch
//! outside the Win32 callback so nested dialog or edit messages are safe.
use std::{
    ffi::OsString,
    os::windows::ffi::OsStringExt,
    path::{Path, PathBuf},
    ptr::{null, null_mut},
};
mod edit;
#[cfg(test)]
mod edit_tests;
mod title_picker;
type H = isize;
type Ptr = *const u16;
type Subclass = unsafe extern "system" fn(H, u32, usize, isize, usize, usize) -> isize;
const WM_NCDESTROY: u32 = 0x0082;
const WM_PRINTCLIENT: u32 = 0x0318;
const EVENT: u32 = 0x8001;
const DROP: u32 = 0x8002;
const EXIT: u32 = 0x8003;
const BG: u32 = 0xfffbf7;
const BLUE: u32 = 0xbd500d;
const INK: u32 = 0x382514;
const HINT: u32 = 0x796351;
const WHITE: u32 = 0xffffff;
pub const BODY: usize = 0;
pub const HEAD: usize = 1;
pub const LABEL: usize = 2;
pub const NOTE: usize = 3;
pub const MAIN: usize = 900;
#[repr(C)]
#[derive(Default)]
struct Rect {
    left: i32,
    top: i32,
    right: i32,
    bottom: i32,
}
#[repr(C)]
#[derive(Default)]
struct Msg {
    hwnd: H,
    msg: u32,
    w: usize,
    l: isize,
    time: u32,
    x: i32,
    y: i32,
    private: u32,
}
#[repr(C)]
struct Class {
    style: u32,
    proc: unsafe extern "system" fn(H, u32, usize, isize) -> isize,
    cls: i32,
    win: i32,
    module: H,
    icon: H,
    cursor: H,
    brush: H,
    menu: Ptr,
    name: Ptr,
}
#[repr(C)]
struct DrawItem {
    kind: u32,
    id: u32,
    item: u32,
    action: u32,
    state: u32,
    hwnd: H,
    dc: H,
    rect: Rect,
    data: usize,
}
#[link(name = "kernel32")]
unsafe extern "system" {
    fn GetModuleHandleW(name: Ptr) -> H;
}
#[link(name = "user32")]
unsafe extern "system" {
    fn GetDpiForSystem() -> u32;
    fn SystemParametersInfoW(action: u32, val: u32, dest: *mut std::ffi::c_void, flags: u32)
    -> i32;
    fn RegisterClassW(c: *const Class) -> u16;
    fn LoadCursorW(inst: H, id: Ptr) -> H;
    fn LoadIconW(inst: H, id: Ptr) -> H;
    fn CreateWindowExW(
        ex: u32,
        class: Ptr,
        name: Ptr,
        flags: u32,
        x: i32,
        y: i32,
        w: i32,
        h: i32,
        parent: H,
        menu: H,
        module: H,
        param: H,
    ) -> H;
    fn GetMessageW(msg: *mut Msg, h: H, lo: u32, hi: u32) -> i32;
    fn IsDialogMessageW(h: H, msg: *mut Msg) -> i32;
    fn TranslateMessage(m: *const Msg) -> i32;
    fn DispatchMessageW(m: *const Msg) -> H;
    fn DefWindowProcW(h: H, msg: u32, w: usize, l: isize) -> H;
    fn PostMessageW(h: H, m: u32, w: usize, l: isize) -> i32;
    fn PostQuitMessage(code: i32);
    fn SetTimer(h: H, id: usize, ms: u32, proc: H) -> usize;
    fn AdjustWindowRectEx(r: *mut Rect, style: u32, menu: i32, ex: u32) -> i32;
    fn DestroyWindow(h: H) -> i32;
    fn ShowWindow(h: H, how: i32) -> i32;
    fn SetFocus(h: H) -> H;
    fn GetClientRect(h: H, rect: *mut Rect) -> i32;
    fn GetDC(h: H) -> H;
    fn ReleaseDC(h: H, dc: H) -> i32;
    fn GetDlgItem(parent: H, id: i32) -> H;
    fn GetDlgCtrlID(h: H) -> i32;
    fn SendMessageW(h: H, m: u32, w: usize, l: isize) -> isize;
    fn EnableWindow(h: H, enable: i32) -> i32;
    fn GetWindowTextLengthW(h: H) -> i32;
    fn GetWindowTextW(h: H, s: *mut u16, len: i32) -> i32;
    fn SetWindowTextW(h: H, s: Ptr) -> i32;
    fn MessageBoxW(h: H, text: Ptr, title: Ptr, kind: u32) -> i32;
    fn FillRect(dc: H, r: *const Rect, b: H) -> i32;
    fn DrawTextW(dc: H, s: Ptr, n: i32, r: *mut Rect, fmt: u32) -> i32;
    fn DrawFocusRect(dc: H, rect: *const Rect) -> i32;
}
#[link(name = "gdi32")]
unsafe extern "system" {
    fn CreateSolidBrush(c: u32) -> H;
    fn CreateFontW(
        height: i32,
        width: i32,
        esc: i32,
        rot: i32,
        weight: i32,
        it: u32,
        ul: u32,
        st: u32,
        cs: u32,
        out: u32,
        clip: u32,
        quality: u32,
        pitch: u32,
        name: Ptr,
    ) -> H;
    fn DeleteObject(h: H) -> i32;
    fn GetStockObject(i: i32) -> H;
    fn SetDCBrushColor(h: H, c: u32) -> u32;
    fn SetTextColor(dc: H, c: u32) -> u32;
    fn SetBkColor(dc: H, c: u32) -> u32;
    fn SetBkMode(dc: H, i: i32) -> i32;
}
#[link(name = "shell32")]
unsafe extern "system" {
    fn DragAcceptFiles(h: H, enabled: i32);
    fn DragFinish(h: H);
    fn DragQueryFileW(h: H, n: u32, s: *mut u16, len: u32) -> u32;
    fn ShellExecuteW(h: H, op: Ptr, file: Ptr, args: Ptr, dir: Ptr, show: i32) -> H;
    fn SHCreateItemFromParsingName(p: Ptr, bind: H, iid: *const Guid, item: *mut H) -> i32;
}
#[link(name = "ole32")]
unsafe extern "system" {
    fn CoInitializeEx(p: H, flags: u32) -> i32;
    fn CoUninitialize();
    fn CoCreateInstance(
        clsid: *const Guid,
        outer: H,
        ctx: u32,
        iid: *const Guid,
        object: *mut H,
    ) -> i32;
    fn CoTaskMemFree(p: *mut u16);
}
#[link(name = "comctl32")]
unsafe extern "system" {
    fn InitCommonControlsEx(p: *const [u32; 2]) -> i32;
    fn SetWindowSubclass(hwnd: H, proc: Subclass, id: usize, data: usize) -> i32;
    fn RemoveWindowSubclass(hwnd: H, proc: Subclass, id: usize) -> i32;
    fn DefSubclassProc(hwnd: H, msg: u32, w: usize, l: isize) -> isize;
}
#[link(name = "uxtheme")]
unsafe extern "system" {
    fn BufferedPaintInit() -> i32;
    fn BufferedPaintUnInit() -> i32;
}

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain([0]).collect()
}
fn text(h: H) -> String {
    unsafe {
        let n = GetWindowTextLengthW(h).max(0) + 1;
        let mut s = vec![0u16; n as usize];
        let used = GetWindowTextW(h, s.as_mut_ptr(), n);
        String::from_utf16_lossy(&s[..used as usize])
    }
}
unsafe extern "system" fn window_proc(h: H, m: u32, w: usize, l: isize) -> isize {
    // SAFETY: WM_DRAWITEM data and DC handles are borrowed only for the callback.
    unsafe {
        match m {
            0x111 => {
                PostMessageW(h, EVENT, w, 0);
                0
            }
            0x233 => {
                PostMessageW(h, DROP, w, 0);
                0
            }
            0x10 => {
                PostMessageW(h, EXIT, 0, 0);
                0
            }
            2 => {
                PostQuitMessage(0);
                0
            }
            0x138 => {
                let id = GetDlgCtrlID(l);
                let dc = w as H;
                SetBkColor(dc, BG);
                SetDCBrushColor(dc, BG);
                SetTextColor(
                    dc,
                    match id {
                        100..=109 => BLUE,
                        110..=129 => HINT,
                        _ => INK,
                    },
                );
                GetStockObject(18)
            }
            0x2b if w == MAIN && l != 0 => {
                let d = &mut *(l as *mut DrawItem);
                let fg = if d.state & 4 != 0 {
                    0xe8dfd5
                } else if d.state & 1 != 0 {
                    0x853a0a
                } else {
                    BLUE
                };
                SetDCBrushColor(d.dc, fg);
                FillRect(d.dc, &d.rect, GetStockObject(18));
                SetBkMode(d.dc, 1);
                SetTextColor(d.dc, if d.state & 4 == 0 { WHITE } else { 0x80674e });
                DrawTextW(d.dc, wide(&text(d.hwnd)).as_ptr(), -1, &mut d.rect, 0x25);
                if d.state & 0x10 != 0 {
                    DrawFocusRect(d.dc, &d.rect);
                }
                1
            }
            _ => DefWindowProcW(h, m, w, l),
        }
    }
}
pub enum Event {
    Command(usize, usize),
    Dropped(PathBuf),
    Tick,
    Close,
}
pub struct Window {
    h: H,
    module: H,
    fonts: [H; 4],
    scale: f32,
    brush: H,
    buffered_paint: bool,
}
impl Window {
    pub fn new(width: i32, height: i32) -> Self {
        unsafe {
            let _ = CoInitializeEx(0, 2);
            InitCommonControlsEx(&[8, 0x4020]);
            let module = GetModuleHandleW(null());
            let name = wide("BD2ISO.Native");
            let brush = CreateSolidBrush(BG);
            let class = Class {
                style: 3,
                proc: window_proc,
                cls: 0,
                win: 0,
                module,
                icon: LoadIconW(module, 1 as Ptr),
                cursor: LoadCursorW(0, 32512 as Ptr),
                brush,
                menu: null(),
                name: name.as_ptr(),
            };
            assert_ne!(RegisterClassW(&class), 0);
            let mut area = Rect::default();
            SystemParametersInfoW(48, 0, (&raw mut area).cast(), 0);
            let sw = area.right - area.left;
            let sh = area.bottom - area.top;
            let scale = (GetDpiForSystem() as f32 / 96.)
                .min((sh - 60) as f32 / height as f32)
                .min((sw - 30) as f32 / width as f32)
                .max(0.65);
            let px = |v: i32| (scale * v as f32).round() as i32;
            let style = 0x02ca0000;
            let mut rect = Rect {
                right: px(width),
                bottom: px(height),
                ..Default::default()
            };
            AdjustWindowRectEx(&mut rect, style, 0, 0);
            let (w, h) = (rect.right - rect.left, rect.bottom - rect.top);
            let h = CreateWindowExW(
                0,
                name.as_ptr(),
                wide("BD2ISO").as_ptr(),
                style,
                area.left + (sw - w) / 2,
                area.top + (sh - h) / 2,
                w,
                h,
                0,
                0,
                module,
                0,
            );
            assert_ne!(h, 0);
            let font = |size, weight| {
                CreateFontW(
                    -px(size),
                    0,
                    0,
                    0,
                    weight,
                    0,
                    0,
                    0,
                    1,
                    0,
                    0,
                    5,
                    0,
                    wide("Segoe UI").as_ptr(),
                )
            };
            let fonts = [font(16, 400), font(27, 650), font(15, 600), font(14, 400)];
            DragAcceptFiles(h, 1);
            SetTimer(h, 1, 100, 0);
            Self {
                h,
                module,
                fonts,
                scale,
                brush,
                buffered_paint: BufferedPaintInit() >= 0,
            }
        }
    }
    fn item(&self, id: usize) -> H {
        unsafe { GetDlgItem(self.h, id as i32) }
    }
    pub fn show(&self, focus: usize) {
        unsafe {
            ShowWindow(self.h, 5);
            SetFocus(self.item(focus));
        }
    }
    pub fn control(
        &self,
        id: usize,
        kind: &str,
        s: &str,
        [x, y, w, h]: [i32; 4],
        font: usize,
        style: u32,
    ) {
        let px = |n: i32| (n as f32 * self.scale).round() as i32;
        let edge = if kind == "EDIT" { 0x200 } else { 0 };
        unsafe {
            let item = CreateWindowExW(
                edge,
                wide(kind).as_ptr(),
                wide(s).as_ptr(),
                0x50000000 | style,
                px(x),
                px(y),
                px(w),
                px(h),
                self.h,
                id as H,
                self.module,
                0,
            );
            assert_ne!(item, 0);
            SendMessageW(item, 0x30, self.fonts[font] as usize, 1);
            if kind == "EDIT" {
                SendMessageW(item, 0xd3, 3, px(6) as H * 0x10001);
                if self.buffered_paint {
                    SetWindowSubclass(item, edit::drag_selection, id, 0);
                }
            }
        }
    }
    pub fn set(&self, id: usize, s: &str) {
        unsafe {
            SetWindowTextW(self.item(id), wide(s).as_ptr());
        }
    }
    pub fn get(&self, id: usize) -> String {
        text(self.item(id))
    }
    pub fn enable(&self, id: usize, enable: bool) {
        unsafe {
            EnableWindow(self.item(id), enable as i32);
        }
    }
    pub fn changed(&self, id: usize) -> bool {
        unsafe { SendMessageW(self.item(id), 0xb8, 0, 0) != 0 }
    }
    pub fn progress(&self, id: usize, v: usize) {
        unsafe {
            SendMessageW(self.item(id), 0x402, v.min(100), 0);
        }
    }
    pub fn select(&self, id: usize) -> usize {
        unsafe { SendMessageW(self.item(id), 0x147, 0, 0) as usize }
    }
    pub fn choices(&self, id: usize, values: &[String], selected: usize) {
        unsafe {
            let handle = self.item(id);
            SendMessageW(handle, 0x14b, 0, 0);
            for value in values {
                SendMessageW(handle, 0x143, 0, wide(value).as_ptr() as H);
            }
            SendMessageW(handle, 0x14e, selected, 0);
        }
    }
    pub fn message(&self, s: &str) {
        unsafe {
            MessageBoxW(self.h, wide(s).as_ptr(), wide("BD2ISO").as_ptr(), 0x40);
        }
    }
    pub fn confirm(&self, s: &str) -> bool {
        unsafe { MessageBoxW(self.h, wide(s).as_ptr(), wide("BD2ISO").as_ptr(), 0x124) == 6 }
    }
    pub fn open(&self, path: &Path) {
        unsafe {
            if ShellExecuteW(
                self.h,
                wide("open").as_ptr(),
                wide(&path.to_string_lossy()).as_ptr(),
                null(),
                null(),
                1,
            ) <= 32
            {
                self.message(&path.display().to_string());
            }
        }
    }
    pub fn next(&self) -> Option<Event> {
        unsafe {
            let mut msg = Msg::default();
            while GetMessageW(&mut msg, 0, 0, 0) > 0 {
                if msg.hwnd == self.h {
                    match msg.msg {
                        EVENT => return Some(Event::Command(msg.w & 0xffff, msg.w >> 16)),
                        DROP => {
                            let handle = msg.w as H;
                            let n = DragQueryFileW(handle, 0, null_mut(), 0);
                            let mut buf = vec![0u16; n as usize + 1];
                            DragQueryFileW(handle, 0, buf.as_mut_ptr(), n + 1);
                            DragFinish(handle);
                            return Some(Event::Dropped(
                                OsString::from_wide(&buf[..n as usize]).into(),
                            ));
                        }
                        0x113 => return Some(Event::Tick),
                        EXIT => return Some(Event::Close),
                        _ => {}
                    }
                }
                if IsDialogMessageW(self.h, &mut msg) == 0 {
                    TranslateMessage(&msg);
                    DispatchMessageW(&msg);
                }
            }
            None
        }
    }
}
impl Drop for Window {
    fn drop(&mut self) {
        unsafe {
            DestroyWindow(self.h);
            if self.buffered_paint {
                BufferedPaintUnInit();
            }
            for f in self.fonts {
                DeleteObject(f);
            }
            DeleteObject(self.brush);
            CoUninitialize();
        }
    }
}

#[repr(C)]
struct Guid(u32, u16, u16, [u8; 8]);
const PICK: Guid = Guid(
    0xdc1c5a9c,
    0xe88a,
    0x4dde,
    [0xa5, 0xa1, 0x60, 0xf8, 0x2a, 0x20, 0xae, 0xf7],
);
const DIALOG: Guid = Guid(
    0xd57c7288,
    0xd4ad,
    0x4768,
    [0xbe, 0x02, 0x9d, 0x96, 0x95, 0x32, 0xd9, 0x60],
);
const ITEM: Guid = Guid(
    0x43826d1e,
    0xe718,
    0x42ee,
    [0xbc, 0x55, 0xa1, 0xe2, 0x61, 0xc3, 0x7b, 0xfe],
);
struct Com(H);
impl Com {
    // Only used with the declared Win32 COM interface and its exact vtable slot.
    unsafe fn slot<T: Copy>(&self, n: usize) -> T {
        unsafe { *(*(self.0 as *const *const T)).add(n) }
    }
}
impl Drop for Com {
    fn drop(&mut self) {
        unsafe {
            self.slot::<unsafe extern "system" fn(H) -> u32>(2)(self.0);
        }
    }
}
impl Window {
    pub fn browse(&self, path: &Path) -> Option<PathBuf> {
        type Set = unsafe extern "system" fn(H, u32) -> i32;
        type With = unsafe extern "system" fn(H, H) -> i32;
        type Get = unsafe extern "system" fn(H, *mut H) -> i32;
        type Name = unsafe extern "system" fn(H, u32, *mut *mut u16) -> i32;
        unsafe {
            let mut raw = 0;
            if CoCreateInstance(&PICK, 0, 1, &DIALOG, &mut raw) < 0 {
                return None;
            }
            let d = Com(raw);
            if d.slot::<Set>(9)(d.0, 0x20 | 0x40 | 0x800 | 0x2000000) < 0 {
                return None;
            }
            let mut item = 0;
            if path.is_dir()
                && SHCreateItemFromParsingName(
                    wide(&path.to_string_lossy()).as_ptr(),
                    0,
                    &ITEM,
                    &mut item,
                ) >= 0
            {
                let initial = Com(item);
                d.slot::<With>(12)(d.0, initial.0);
            }
            if d.slot::<With>(3)(d.0, self.h) < 0 || d.slot::<Get>(20)(d.0, &mut item) < 0 {
                return None;
            }
            let selected = Com(item);
            let mut name = null_mut();
            if selected.slot::<Name>(5)(item, 0x80058000, &mut name) < 0 {
                return None;
            }
            let mut n = 0;
            while *name.add(n) != 0 {
                n += 1
            }
            let path = OsString::from_wide(std::slice::from_raw_parts(name, n));
            CoTaskMemFree(name);
            Some(path.into())
        }
    }
}
