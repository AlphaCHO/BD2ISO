use crate::{i18n::tr, win32::*};
pub const SOURCE: usize = 20;
pub const BROWSE: usize = 21;
pub const DETAILS: usize = 22;
pub const TITLE: usize = 23;
pub const LABEL_BOX: usize = 24;
pub const FILE: usize = 25;
pub const RESET_LABEL: usize = 26;
pub const RESET_FILE: usize = 27;
pub const DIR: usize = 28;
pub const PICK_DIR: usize = 29;
pub const COMPARE: usize = 30;
pub const LOG: usize = 31;
pub const OPEN: usize = 32;
pub const BAR: usize = 33;
pub const SOURCE_NOTE: usize = 110;
pub const XML: usize = 111;
pub const DEST: usize = 112;
pub const INFO: usize = 113;
pub const STATUS: usize = 101;
pub const CANCEL: usize = 34;
pub const INPUTS: [usize; 8] = [
    BROWSE,
    TITLE,
    LABEL_BOX,
    FILE,
    DIR,
    PICK_DIR,
    RESET_LABEL,
    RESET_FILE,
];
pub fn build() -> Window {
    let ui = Window::new(758, 582);
    let caption = |id, k, x, y, w, f| ui.control(id, "STATIC", k, [x, y, w, 22], f, 0x4080);
    let button = |id, k, x, y, w| ui.control(id, "BUTTON", tr(k), [x, y, w, 32], LABEL, 0x10000);
    let field = |id, x, y, w| ui.control(id, "EDIT", "", [x, y, w, 30], BODY, 0x10080);
    ui.control(200, "STATIC", tr("header"), [30, 17, 407, 40], HEAD, 0);
    ui.control(100, "STATIC", tr("format"), [445, 29, 282, 24], LABEL, 2);
    caption(201, tr("source"), 30, 75, 145, LABEL);
    ui.control(
        SOURCE,
        "STATIC",
        tr("drop"),
        [166, 74, 454, 24],
        BODY,
        0x8080,
    );
    button(BROWSE, "browse", 630, 68, 98);
    caption(SOURCE_NOTE, "", 166, 109, 454, NOTE);
    button(DETAILS, "details", 604, 105, 124);
    caption(202, tr("title"), 30, 159, 130, LABEL);
    ui.control(TITLE, "COMBOBOX", "", [166, 156, 562, 252], BODY, 0x210203);
    ui.style_title_picker(TITLE);
    // This disabled placeholder is replaced in full by App::load.
    ui.choices(TITLE, &[tr("no_disc").to_owned()], 0);
    caption(XML, "", 166, 192, 562, NOTE);
    ui.control(210, "STATIC", "", [30, 223, 698, 1], BODY, 0x10);
    caption(203, tr("label"), 30, 249, 130, LABEL);
    field(LABEL_BOX, 166, 243, 421);
    button(RESET_LABEL, "restore", 595, 242, 133);
    caption(204, tr("filename"), 30, 294, 130, LABEL);
    field(FILE, 166, 288, 421);
    button(RESET_FILE, "restore", 595, 287, 133);
    caption(205, tr("output"), 30, 339, 130, LABEL);
    field(DIR, 166, 333, 454);
    button(PICK_DIR, "browse", 630, 332, 98);
    caption(206, tr("destination"), 30, 380, 130, LABEL);
    ui.control(DEST, "STATIC", "", [166, 380, 562, 22], NOTE, 0x8080);
    ui.control(211, "STATIC", "", [30, 414, 698, 1], BODY, 0x10);
    caption(STATUS, tr("idle"), 30, 433, 698, LABEL);
    ui.control(BAR, "msctls_progress32", "", [30, 465, 698, 10], BODY, 0);
    caption(INFO, "", 30, 486, 698, NOTE);
    button(LOG, "viewlog", 30, 524, 91);
    button(OPEN, "open", 128, 524, 162);
    button(COMPARE, "compare", 297, 524, 144);
    button(CANCEL, "cancel", 448, 524, 103);
    ui.control(
        MAIN,
        "BUTTON",
        tr("create"),
        [560, 521, 168, 38],
        LABEL,
        0x1000b,
    );
    ui
}
