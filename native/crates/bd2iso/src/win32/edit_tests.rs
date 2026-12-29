//! Opt-in desktop check for the drawing path used by a real EDIT during a drag.
use super::*;
use crate::ui;
use std::cell::Cell;

const WM_CTLCOLOREDIT: u32 = 0x0133;
const OBJ_MEMDC: u32 = 10;

#[link(name = "gdi32")]
unsafe extern "system" {
    fn GetObjectType(object: H) -> u32;
}

thread_local! {
    static PAINTS: Cell<(usize, usize)> = const { Cell::new((0, 0)) };
}

unsafe extern "system" fn observe(h: H, m: u32, w: usize, l: isize, id: usize, _: usize) -> H {
    // SAFETY: WM_CTLCOLOREDIT borrows the edit control's drawing context.
    unsafe {
        if m == WM_CTLCOLOREDIT {
            let (buffered, direct) = PAINTS.get();
            PAINTS.set(if GetObjectType(w as H) == OBJ_MEMDC {
                (buffered + 1, direct)
            } else {
                (buffered, direct + 1)
            });
        }
        if m == WM_NCDESTROY {
            RemoveWindowSubclass(h, observe, id);
        }
        DefSubclassProc(h, m, w, l)
    }
}

#[test]
#[ignore = "opens a window and briefly captures the mouse on an interactive Windows desktop"]
fn drag_selection_buffers_drawing_and_preserves_native_editing() {
    let window = ui::build();
    window.show(ui::FILE);
    // SAFETY: All messages are synchronous and target our own controls on this thread.
    unsafe {
        assert_ne!(SetWindowSubclass(window.h, observe, 1, 0), 0);
        for id in [ui::FILE, ui::LABEL_BOX, ui::DIR] {
            let edit = window.item(id);
            let name = "Northern Lights 北极光 - Extended Edition.iso";
            window.set(id, name);
            SetFocus(edit);
            let mut rect = Rect::default();
            assert_ne!(GetClientRect(edit, &mut rect), 0);
            let point = |x: i32| ((rect.bottom as isize / 2) << 16) | x as isize;

            SendMessageW(edit, 0x201, 1, point(1)); // WM_LBUTTONDOWN
            // Start with an existing selection, then extend and shrink it.
            SendMessageW(edit, 0x200, 1, point(rect.right / 6));
            PAINTS.set((0, 0));
            for x in [rect.right / 4, rect.right / 2, rect.right / 3] {
                SendMessageW(edit, 0x200, 1, point(x)); // WM_MOUSEMOVE
            }
            let (buffered, direct) = PAINTS.get();
            SendMessageW(edit, 0x202, 0, point(rect.right / 3)); // WM_LBUTTONUP
            assert!(buffered > 0);
            assert_eq!(direct, 0);
            assert!(!window.changed(id));
            let selection = SendMessageW(edit, 0xb0, 0, 0) as u32; // EM_GETSEL
            assert_eq!(selection & 0xffff, 0);
            let end = (selection >> 16) as usize;
            assert!((1..name.chars().count()).contains(&end));
            SendMessageW(edit, 0x102, 'X' as usize, 0); // WM_CHAR
            assert_eq!(
                window.get(id),
                format!("X{}", name.chars().skip(end).collect::<String>())
            );
            assert_ne!(SendMessageW(edit, 0x304, 0, 0), 0); // WM_UNDO
            assert_eq!(window.get(id), name);
        }
    }
}
