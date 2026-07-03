// Hides the console window since this is a GUI app.
#![windows_subsystem = "windows"]

use windows::core::PCWSTR;
use windows::Win32::Foundation::{COLORREF, HINSTANCE, HWND, LPARAM, LRESULT, POINT, WPARAM, GetLastError, ERROR_ALREADY_EXISTS};
use windows::Win32::Graphics::Gdi::{
    CreateCompatibleDC, CreateDIBSection, CreatePen, DeleteDC, DeleteObject, GetDC, LineTo,
    MoveToEx, ReleaseDC, SelectObject, UpdateWindow, BITMAPINFO, BITMAPINFOHEADER, BI_RGB,
    DIB_RGB_COLORS, HBITMAP, HDC, PS_SOLID,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Threading::CreateMutexW;
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DispatchMessageW, GetCursorPos, GetMessageW,
    GetSystemMetrics, PostQuitMessage, RegisterClassW, SetTimer, SetWindowTextW,
    ShowWindow, TranslateMessage, CS_HREDRAW, CS_VREDRAW, MSG, SM_CXSCREEN, SM_CYSCREEN,
    SW_SHOW, ULW_ALPHA, UpdateLayeredWindow, WM_DESTROY, WM_TIMER, WNDCLASSW, WS_EX_LAYERED,
    WS_EX_TOOLWINDOW, WS_EX_TOPMOST, WS_EX_TRANSPARENT, WS_POPUP,AppendMenuW,
    CreatePopupMenu, DestroyMenu, DestroyWindow, LoadIconW, PostMessageW, BM_SETCHECK,
    SetForegroundWindow, TrackPopupMenu, HMENU, IDI_APPLICATION, MF_STRING, TPM_RIGHTBUTTON,
    WM_APP, WM_COMMAND, WM_RBUTTONUP, BS_PUSHBUTTON, IsWindow, WINDOW_EX_STYLE, WINDOW_STYLE,
    WS_CAPTION, WS_CHILD, WS_OVERLAPPED, WS_SYSMENU, WS_VISIBLE, BM_GETCHECK,
    BS_AUTOCHECKBOX, GetWindowTextW, SendMessageW, WS_EX_CLIENTEDGE, ES_AUTOHSCROLL,
};
use windows::Win32::UI::Shell::{
    Shell_NotifyIconW, NOTIFYICONDATAW, NIM_ADD, NIM_DELETE,
    NIF_TIP, NIF_ICON, NIF_MESSAGE, NIF_INFO, NIIF_INFO,
};
use serde::{Deserialize, Serialize};

// -----------------------------------------------------------------------
// Config-shaped data. This is deliberately a Vec so adding/removing a
// line later (from a config file) does not require touching draw logic.
// -----------------------------------------------------------------------

// Tray icon plumbing. WM_APP is the start of the message-ID range an app
// is free to define its own custom messages in.
const WM_TRAYICON: u32 = WM_APP + 1;
const TRAY_UID: u32 = 1;
const ID_MENU_OPTIONS: usize = 1001;
const ID_MENU_EXIT: usize = 1002;
const ID_BTN_SAVE: usize = 2001;
const ID_BTN_QUIT: usize = 2002;
const ID_BTN_COPY_ALL: usize = 2003;
const BST_CHECKED_VAL: usize = 1;

static mut CONFIG_OK: bool = true;
static mut OPTIONS_HWND: Option<HWND> = None;
static mut APP_STATE: Option<AppState> = None;
static mut ROW_CONTROLS: Option<[LineRowControls; 4]> = None;
static mut MAIN_HWND: Option<HWND> = None;

struct LineRowControls {
    checkbox: HWND,
    width_edit: HWND,
    r_edit: HWND,
    g_edit: HWND,
    b_edit: HWND,
    dist_cursor_edit: HWND,
    dist_edge_edit: HWND,
    alpha_edit: HWND,
}

#[derive(Serialize, Deserialize)]
struct Config {
    lines: Vec<ConfigLine>,
}

struct AppState {
    screen_w: i32,
    screen_h: i32,
    lines: Vec<LineSpec>,
    last_cursor: POINT,
}

#[derive(Clone, Copy, PartialEq)]
enum Edge {
    Top,
    Bottom,
    Left,
    Right,
}

impl Edge {
    fn anchor_point(self, cursor: POINT, screen_w: i32, screen_h: i32, offset_from_edge: i32) -> POINT {
        match self {
            Edge::Top => POINT { x: cursor.x, y: offset_from_edge },
            Edge::Bottom => POINT { x: cursor.x, y: screen_h - offset_from_edge },
            Edge::Left => POINT { x: offset_from_edge, y: cursor.y },
            Edge::Right => POINT { x: screen_w - offset_from_edge, y: cursor.y },
        }
    }
}

#[derive(Clone, Copy)]
struct LineSpec {
    anchor: Edge,
    color: (u8, u8, u8),
    width_px: i32,
    enabled: bool,
    offset_from_edge: i32,
    offset_from_cursor: i32,
    alpha: u8,
}

impl LineSpec {
    fn to_config_line(self) -> ConfigLine {
        let (r, g, b) = self.color;
        ConfigLine {
            edge: edge_name(self.anchor).to_string(),
            color: [r, g, b],
            width: self.width_px,
            enabled: self.enabled,
            offset_from_edge: self.offset_from_edge,
            offset_from_cursor: self.offset_from_cursor,
            alpha: self.alpha,
        }
    }
}

#[derive(Serialize, Deserialize)]
struct ConfigLine {
    edge: String,
    color: [u8; 3],
    width: i32,
    enabled: bool,
    offset_from_edge: i32,
    offset_from_cursor: i32,
    alpha: u8,
}

impl ConfigLine {
    fn to_line_spec(&self) -> Option<LineSpec> {
        let anchor = edge_from_name(&self.edge)?;
        Some(LineSpec {
            anchor,
            color: (self.color[0], self.color[1], self.color[2]),
            width_px: self.width,
            enabled: self.enabled,
            offset_from_edge: self.offset_from_edge,
            offset_from_cursor: self.offset_from_cursor,
            alpha: self.alpha,
        })
    }
}

fn edge_row_order() -> [Edge; 4] {
    [Edge::Top, Edge::Right, Edge::Bottom, Edge::Left]
}

fn find_line_index(lines: &[LineSpec], edge: Edge) -> Option<usize> {
    lines.iter().position(|l| l.anchor == edge)
}

fn default_lines() -> Vec<LineSpec> {
    vec![
        LineSpec { anchor: Edge::Top, color: (255, 60, 60), width_px: 2, enabled: true, offset_from_edge: 0, offset_from_cursor: 0, alpha: 255 },
        LineSpec { anchor: Edge::Right, color: (255, 255, 60), width_px: 2, enabled: true, offset_from_edge: 0, offset_from_cursor: 0, alpha: 255 },
        LineSpec { anchor: Edge::Bottom, color: (60, 255, 60), width_px: 2, enabled: true, offset_from_edge: 0, offset_from_cursor: 0, alpha: 255 },
        LineSpec { anchor: Edge::Left, color: (60, 60, 255), width_px: 2, enabled: true, offset_from_edge: 0, offset_from_cursor: 0, alpha: 255 },
    ]
}

fn render_and_present(hwnd: HWND) {
    let state = unsafe { APP_STATE.as_ref().unwrap() };
    let w = state.screen_w;
    let h = state.screen_h;

    unsafe {
        let screen_dc: HDC = GetDC(None);
        let mem_dc: HDC = CreateCompatibleDC(screen_dc);

        let mut bmi = BITMAPINFO::default();
        bmi.bmiHeader = BITMAPINFOHEADER {
            biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
            biWidth: w,
            biHeight: -h, // negative = top-down DIB, matches screen coords
            biPlanes: 1,
            biBitCount: 32,
            biCompression: BI_RGB.0,
            ..Default::default()
        };

        let mut bits_ptr: *mut core::ffi::c_void = std::ptr::null_mut();
        let bitmap: HBITMAP = CreateDIBSection(
            mem_dc,
            &bmi,
            DIB_RGB_COLORS,
            &mut bits_ptr,
            None,
            0,
        )
        .unwrap();

        let old_bitmap = SelectObject(mem_dc, bitmap);

        // Zero the buffer: fully transparent black background.
        let pixel_count = (w as usize) * (h as usize);
        let buf = std::slice::from_raw_parts_mut(bits_ptr as *mut u32, pixel_count);
        buf.fill(0);

        // Draw each enabled line from its anchor corner to the cursor.
        // Draw each enabled line from its anchor point to the cursor.
        // Alpha is baked in two ways: the pen color is premultiplied
        // (required since UpdateLayeredWindow expects premultiplied
        // alpha), and the alpha byte itself is stamped per-line right
        // after drawing, scoped to that line's own bounding box. This
        // replaces the old single end-of-frame full-buffer stamp, since
        // that approach could only ever write one alpha value (255) for
        // every line at once.
        for line in state.lines.iter().filter(|l| l.enabled) {
            let (r, g, b) = line.color;
            let af = line.alpha as f64 / 255.0;
            let pr = (r as f64 * af).round() as u8;
            let pg = (g as f64 * af).round() as u8;
            let pb = (b as f64 * af).round() as u8;
            let colorref = COLORREF((pb as u32) << 16 | (pg as u32) << 8 | (pr as u32));
            let pen = CreatePen(PS_SOLID, line.width_px, colorref);
            let old_pen = SelectObject(mem_dc, pen);

            let start = line.anchor.anchor_point(state.last_cursor, w, h, line.offset_from_edge);
            let end = end_point(start, state.last_cursor, line.offset_from_cursor);
            let mut old_point = POINT::default();
            MoveToEx(mem_dc, start.x, start.y, Some(&mut old_point));
            LineTo(mem_dc, end.x, end.y);

            SelectObject(mem_dc, old_pen);
            DeleteObject(pen);

            stamp_alpha_region(buf, w, h, start.x, start.y, end.x, end.y, line.width_px, line.alpha);
        }

        let size = windows::Win32::Foundation::SIZE { cx: w, cy: h };
        let src_pos = POINT { x: 0, y: 0 };
        let dst_pos = POINT { x: 0, y: 0 };
        let blend = windows::Win32::Graphics::Gdi::BLENDFUNCTION {
            BlendOp: windows::Win32::Graphics::Gdi::AC_SRC_OVER as u8,
            BlendFlags: 0,
            SourceConstantAlpha: 255,
            AlphaFormat: windows::Win32::Graphics::Gdi::AC_SRC_ALPHA as u8,
        };

        let ulw_result = UpdateLayeredWindow(
            hwnd,
            screen_dc,
            Some(&dst_pos),
            Some(&size),
            mem_dc,
            Some(&src_pos),
            COLORREF(0),
            Some(&blend),
            ULW_ALPHA,
        );
        match ulw_result {
            Ok(_) => eprintln!("UpdateLayeredWindow ok, cursor at {:?}", state.last_cursor),
            Err(e) => eprintln!("UpdateLayeredWindow FAILED: {:?}", e),
        }

        SelectObject(mem_dc, old_bitmap);
        DeleteObject(bitmap);
        DeleteDC(mem_dc);
        ReleaseDC(None, screen_dc);
    }
}

// Sets the alpha byte for pixels this line just drew, limited to a
// bounding box around the line (padded for pen width) instead of
// scanning the whole screen. Only touches pixels with non-zero RGB
// and still-zero alpha, so it will not re-stamp a pixel a previous
// line in this frame already claimed -- at a crossing point, whichever
// line draws first wins the alpha value.
fn stamp_alpha_region(buf: &mut [u32], w: i32, h: i32, x0: i32, y0: i32, x1: i32, y1: i32, pen_width: i32, alpha: u8) {
    let pad = pen_width.max(1) + 1;
    let min_x = (x0.min(x1) - pad).max(0);
    let max_x = (x0.max(x1) + pad).min(w - 1);
    let min_y = (y0.min(y1) - pad).max(0);
    let max_y = (y0.max(y1) + pad).min(h - 1);
    for y in min_y..=max_y {
        for x in min_x..=max_x {
            let idx = (y * w + x) as usize;
            let px = buf[idx];
            if px & 0x00FF_FFFF != 0 && (px >> 24) == 0 {
                buf[idx] = (px & 0x00FF_FFFF) | ((alpha as u32) << 24);
            }
        }
    }
}

fn edge_name(e: Edge) -> &'static str {
    match e {
        Edge::Top => "top",
        Edge::Bottom => "bottom",
        Edge::Left => "left",
        Edge::Right => "right",
    }
}

fn edge_from_name(s: &str) -> Option<Edge> {
    match s {
        "top" => Some(Edge::Top),
        "bottom" => Some(Edge::Bottom),
        "left" => Some(Edge::Left),
        "right" => Some(Edge::Right),
        _ => None,
    }
}

fn copy_row_one_to_all() {
    unsafe {
        if let Some(rows) = ROW_CONTROLS.as_ref() {
            let source = &rows[0];
            let enabled = is_checked(source.checkbox);
            let width = get_edit_text(source.width_edit);
            let r = get_edit_text(source.r_edit);
            let g = get_edit_text(source.g_edit);
            let b = get_edit_text(source.b_edit);
            let alpha = get_edit_text(source.alpha_edit);
            let dist_cursor = get_edit_text(source.dist_cursor_edit);
            let dist_edge = get_edit_text(source.dist_edge_edit);

            for row in rows.iter().skip(1) {
                set_checked(row.checkbox, enabled);
                let _ = SetWindowTextW(row.width_edit, PCWSTR(to_wide(&width).as_ptr()));
                let _ = SetWindowTextW(row.r_edit, PCWSTR(to_wide(&r).as_ptr()));
                let _ = SetWindowTextW(row.g_edit, PCWSTR(to_wide(&g).as_ptr()));
                let _ = SetWindowTextW(row.b_edit, PCWSTR(to_wide(&b).as_ptr()));
                let _ = SetWindowTextW(row.alpha_edit, PCWSTR(to_wide(&alpha).as_ptr()));
                let _ = SetWindowTextW(row.dist_cursor_edit, PCWSTR(to_wide(&dist_cursor).as_ptr()));
                let _ = SetWindowTextW(row.dist_edge_edit, PCWSTR(to_wide(&dist_edge).as_ptr()));
            }
        }
    }
}

fn save_config() {
    unsafe {
        let state = APP_STATE.as_ref().unwrap();
        let config = Config {
            lines: state.lines.iter().map(|l| l.to_config_line()).collect(),
        };

        let json = match serde_json::to_string_pretty(&config) {
            Ok(j) => j,
            Err(e) => {
                eprintln!("failed to serialize config: {:?}", e);
                return;
            }
        };

        if let Ok(exe_path) = std::env::current_exe() {
            if let Some(dir) = exe_path.parent() {
                let config_path = dir.join("config.json");
                match std::fs::write(&config_path, json) {
                    Ok(_) => eprintln!("config saved to {:?}", config_path),
                    Err(e) => eprintln!("failed to save config: {:?}", e),
                }
            }
        }
    }
}

fn load_config() -> Option<Vec<LineSpec>> {
    let exe_path = std::env::current_exe().ok()?;
    let dir = exe_path.parent()?;
    let config_path = dir.join("config.json");

    let text = std::fs::read_to_string(&config_path).ok()?;
    let config: Config = match serde_json::from_str(&text) {
        Ok(c) => c,
        Err(e) => {
            eprintln!("failed to parse config.json: {:?}", e);
            return None;
        }
    };

    let lines: Vec<LineSpec> = config
        .lines
        .iter()
        .filter_map(|cl| cl.to_line_spec())
        .collect();

    if lines.is_empty() {
        eprintln!("config.json had no valid lines, falling back to defaults");
        None
    } else {
        Some(lines)
    }
}

fn open_options_window(hinstance: HINSTANCE) {
    unsafe {
        if let Some(h) = OPTIONS_HWND {
            if IsWindow(h).as_bool() {
                let _ = SetForegroundWindow(h);
                return;
            }
        }

        let class_name = to_wide("CursorHelperOptions");
        let wc = WNDCLASSW {
            style: CS_HREDRAW | CS_VREDRAW,
            lpfnWndProc: Some(options_wndproc),
            hInstance: hinstance.into(),
            lpszClassName: PCWSTR(class_name.as_ptr()),
            ..Default::default()
        };
        let _ = RegisterClassW(&wc);

        let hwnd = CreateWindowExW(
            WINDOW_EX_STYLE(0),
            PCWSTR(class_name.as_ptr()),
            PCWSTR(to_wide("Cursor Helper - Options").as_ptr()),
            WS_OVERLAPPED | WS_CAPTION | WS_SYSMENU,
            100, 100, 435, 260,
            None, None, hinstance, None,
        ).unwrap();

        // Column headers.
        let headers = ["Line", "On", "Width", "R", "G", "B", "A", "D-Cur", "D-Edge"];
        let header_x = [10, 65, 90, 135, 175, 215, 255, 295, 355];
        for (i, h) in headers.iter().enumerate() {
            create_label(hwnd, hinstance, h, header_x[i], 10, 55, 18);
        }

        let state = APP_STATE.as_ref().unwrap();
        let row_names = ["Top", "Right", "Bottom", "Left"];
        let mut rows: Vec<LineRowControls> = Vec::with_capacity(4);

        for (i, edge) in edge_row_order().iter().enumerate() {
            let y = 35 + (i as i32) * 28;
            let line = find_line_index(&state.lines, *edge)
                .map(|idx| state.lines[idx])
                .unwrap_or(default_lines()[i]);

            create_label(hwnd, hinstance, row_names[i], 10, y, 55, 20);
            let checkbox = create_checkbox(hwnd, hinstance, line.enabled, 65, y, 20, 20);
            let width_edit = create_edit(hwnd, hinstance, &line.width_px.to_string(), 90, y, 40, 22);
            let r_edit = create_edit(hwnd, hinstance, &line.color.0.to_string(), 135, y, 35, 22);
            let g_edit = create_edit(hwnd, hinstance, &line.color.1.to_string(), 175, y, 35, 22);
            let b_edit = create_edit(hwnd, hinstance, &line.color.2.to_string(), 215, y, 35, 22);
            let alpha_edit = create_edit(hwnd, hinstance, &line.alpha.to_string(), 255, y, 35, 22);
            let dist_cursor_edit = create_edit(hwnd, hinstance, &line.offset_from_cursor.to_string(), 295, y, 55, 22);
            let dist_edge_edit = create_edit(hwnd, hinstance, &line.offset_from_edge.to_string(), 355, y, 55, 22);

            rows.push(LineRowControls {
                checkbox, width_edit, r_edit, g_edit, b_edit, alpha_edit, dist_cursor_edit, dist_edge_edit,
            });
        }
        ROW_CONTROLS = Some(rows.try_into().unwrap_or_else(|_| panic!("expected 4 rows")));

        if !CONFIG_OK {
            create_label(
                hwnd,
                hinstance,
                "Missing or corrupt config file. Will be created on save.",
                10, 145, 400, 18,
            );
        }

        let _btn_copy_all = CreateWindowExW(
            WINDOW_EX_STYLE(0),
            PCWSTR(to_wide("BUTTON").as_ptr()),
            PCWSTR(to_wide("Copy Row 1 to All").as_ptr()),
            WINDOW_STYLE((WS_CHILD.0 | WS_VISIBLE.0) | (BS_PUSHBUTTON as u32)),
            20, 170, 130, 30,
            hwnd,
            HMENU(ID_BTN_COPY_ALL as *mut core::ffi::c_void),
            hinstance,
            None,
        ).unwrap();

        let _btn = CreateWindowExW(
            WINDOW_EX_STYLE(0),
            PCWSTR(to_wide("BUTTON").as_ptr()),
            PCWSTR(to_wide("Save and Update").as_ptr()),
            WINDOW_STYLE((WS_CHILD.0 | WS_VISIBLE.0) | (BS_PUSHBUTTON as u32)),
            165, 170, 120, 30,
            hwnd,
            HMENU(ID_BTN_SAVE as *mut core::ffi::c_void),
            hinstance,
            None,
        ).unwrap();

        let _btn_quit = CreateWindowExW(
            WINDOW_EX_STYLE(0),
            PCWSTR(to_wide("BUTTON").as_ptr()),
            PCWSTR(to_wide("Quit").as_ptr()),
            WINDOW_STYLE((WS_CHILD.0 | WS_VISIBLE.0) | (BS_PUSHBUTTON as u32)),
            320, 170, 80, 30,
            hwnd,
            HMENU(ID_BTN_QUIT as *mut core::ffi::c_void),
            hinstance,
            None,
        ).unwrap();

        let _ = ShowWindow(hwnd, SW_SHOW);
        OPTIONS_HWND = Some(hwnd);
    }
}

fn create_label(parent: HWND, hinstance: HINSTANCE, text: &str, x: i32, y: i32, w: i32, h: i32) {
    unsafe {
        let _ = CreateWindowExW(
            WINDOW_EX_STYLE(0),
            PCWSTR(to_wide("STATIC").as_ptr()),
            PCWSTR(to_wide(text).as_ptr()),
            WINDOW_STYLE(WS_CHILD.0 | WS_VISIBLE.0),
            x, y, w, h,
            parent, None, hinstance, None,
        );
    }
}

fn create_edit(parent: HWND, hinstance: HINSTANCE, text: &str, x: i32, y: i32, w: i32, h: i32) -> HWND {
    unsafe {
        CreateWindowExW(
            WINDOW_EX_STYLE(WS_EX_CLIENTEDGE.0),
            PCWSTR(to_wide("EDIT").as_ptr()),
            PCWSTR(to_wide(text).as_ptr()),
            WINDOW_STYLE((WS_CHILD.0 | WS_VISIBLE.0) | (ES_AUTOHSCROLL as u32)),
            x, y, w, h,
            parent, None, hinstance, None,
        ).unwrap()
    }
}

fn create_checkbox(parent: HWND, hinstance: HINSTANCE, checked: bool, x: i32, y: i32, w: i32, h: i32) -> HWND {
    unsafe {
        let hwnd = CreateWindowExW(
            WINDOW_EX_STYLE(0),
            PCWSTR(to_wide("BUTTON").as_ptr()),
            PCWSTR(to_wide("").as_ptr()),
            WINDOW_STYLE((WS_CHILD.0 | WS_VISIBLE.0) | (BS_AUTOCHECKBOX as u32)),
            x, y, w, h,
            parent, None, hinstance, None,
        ).unwrap();
        if checked {
            let _ = SendMessageW(hwnd, BM_GETCHECK, WPARAM(0), LPARAM(0));
            let _ = windows::Win32::UI::WindowsAndMessaging::SendMessageW(
                hwnd, windows::Win32::UI::WindowsAndMessaging::BM_SETCHECK,
                WPARAM(BST_CHECKED_VAL), LPARAM(0),
            );
        }
        hwnd
    }
}

fn get_edit_text(hwnd: HWND) -> String {
    unsafe {
        let mut buf = [0u16; 32];
        let len = GetWindowTextW(hwnd, &mut buf);
        String::from_utf16_lossy(&buf[..len.max(0) as usize])
    }
}

fn get_edit_i32(hwnd: HWND, default: i32) -> i32 {
    get_edit_text(hwnd).trim().parse::<i32>().unwrap_or(default)
}

fn get_edit_u8(hwnd: HWND, default: u8) -> u8 {
    get_edit_text(hwnd).trim().parse::<i32>().ok()
        .map(|v| v.clamp(0, 255) as u8)
        .unwrap_or(default)
}

fn is_checked(hwnd: HWND) -> bool {
    unsafe { SendMessageW(hwnd, BM_GETCHECK, WPARAM(0), LPARAM(0)).0 == BST_CHECKED_VAL as isize }
}

fn set_checked(hwnd: HWND, checked: bool) {
    unsafe {
        let val = if checked { BST_CHECKED_VAL } else { 0 };
        let _ = SendMessageW(hwnd, BM_SETCHECK, WPARAM(val), LPARAM(0));
    }
}

fn to_wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

fn to_tip(s: &str) -> [u16; 128] {
    let mut buf = [0u16; 128];
    for (i, c) in s.encode_utf16().take(127).enumerate() {
        buf[i] = c;
    }
    buf
}

fn to_info(s: &str) -> [u16; 256] {
    let mut buf = [0u16; 256];
    for (i, c) in s.encode_utf16().take(255).enumerate() {
        buf[i] = c;
    }
    buf
}

fn to_info_title(s: &str) -> [u16; 64] {
    let mut buf = [0u16; 64];
    for (i, c) in s.encode_utf16().take(63).enumerate() {
        buf[i] = c;
    }
    buf
}

// Shortens the line so it stops offset_from_cursor px before the cursor,
// instead of touching it exactly. Collapses to a single point if the
// offset is longer than the line itself, rather than going negative.
fn end_point(start: POINT, cursor: POINT, offset_from_cursor: i32) -> POINT {
    let dx = (cursor.x - start.x) as f64;
    let dy = (cursor.y - start.y) as f64;
    let len = (dx * dx + dy * dy).sqrt();
    if len <= offset_from_cursor as f64 || len == 0.0 {
        return start;
    }
    let ratio = (len - offset_from_cursor as f64) / len;
    POINT {
        x: start.x + (dx * ratio).round() as i32,
        y: start.y + (dy * ratio).round() as i32,
    }
}

extern "system" fn options_wndproc(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    match msg {
        WM_COMMAND => {
            let id = (wparam.0 & 0xFFFF) as usize;
            unsafe {
                if id == ID_BTN_SAVE {
                    if let Some(rows) = ROW_CONTROLS.as_ref() {
                        let state = APP_STATE.as_mut().unwrap();
                        for (i, edge) in edge_row_order().iter().enumerate() {
                            if let Some(idx) = find_line_index(&state.lines, *edge) {
                                let row = &rows[i];
                                let current = state.lines[idx];
                                state.lines[idx] = LineSpec {
                                    anchor: current.anchor,
                                    enabled: is_checked(row.checkbox),
                                    width_px: get_edit_i32(row.width_edit, current.width_px),
                                    color: (
                                        get_edit_u8(row.r_edit, current.color.0),
                                        get_edit_u8(row.g_edit, current.color.1),
                                        get_edit_u8(row.b_edit, current.color.2),
                                    ),
                                    alpha: get_edit_u8(row.alpha_edit, current.alpha),
                                    offset_from_cursor: get_edit_i32(row.dist_cursor_edit, current.offset_from_cursor),
                                    offset_from_edge: get_edit_i32(row.dist_edge_edit, current.offset_from_edge),
                                };
                            }
                        }
                    }
                    save_config();
                        if let Some(main_hwnd) = MAIN_HWND {
                            render_and_present(main_hwnd);
                        }
                }
            
                if id == ID_BTN_QUIT {
                    if let Some(main_hwnd) = MAIN_HWND {
                        let _ = DestroyWindow(main_hwnd);
                    }
                }
                if id == ID_BTN_COPY_ALL {
                    copy_row_one_to_all();
                }
                
            }
            LRESULT(0)
        }
        WM_DESTROY => {
            unsafe { OPTIONS_HWND = None };
            LRESULT(0)
        }
        _ => unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) },
    }
}

extern "system" fn wndproc(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    match msg {
        WM_TIMER => {
            let mut pt = POINT::default();
            unsafe {
                let _ = GetCursorPos(&mut pt);
                let state = APP_STATE.as_mut().unwrap();
                if state.last_cursor != pt {
                    eprintln!("timer tick, cursor moved to {:?}", pt);
                    state.last_cursor = pt;
                    render_and_present(hwnd);
                } else {
                    eprintln!("timer tick, no movement");
                }
            }
            LRESULT(0)
        }
        WM_DESTROY => {
            unsafe {
                let nid = NOTIFYICONDATAW {
                    cbSize: std::mem::size_of::<NOTIFYICONDATAW>() as u32,
                    hWnd: hwnd,
                    uID: TRAY_UID,
                    ..Default::default()
                };
                let _ = Shell_NotifyIconW(NIM_DELETE, &nid);
                PostQuitMessage(0);
            }
            LRESULT(0)
        }
        msg if msg == WM_TRAYICON => {
            if lparam.0 as u32 == WM_RBUTTONUP {
                unsafe {
                    let mut pt = POINT::default();
                    let _ = GetCursorPos(&mut pt);

                    let hmenu = CreatePopupMenu().unwrap();
                    let _ = AppendMenuW(hmenu, MF_STRING, ID_MENU_OPTIONS, PCWSTR(to_wide("Options").as_ptr()));
                    let _ = AppendMenuW(hmenu, MF_STRING, ID_MENU_EXIT, PCWSTR(to_wide("Exit").as_ptr()));

                    let _ = SetForegroundWindow(hwnd);
                    let _ = TrackPopupMenu(hmenu, TPM_RIGHTBUTTON, pt.x, pt.y, 0, hwnd, None);
                    // Required per MSDN: forces the menu to close correctly if the
                    // user clicks away instead of choosing an item.
                    let _ = PostMessageW(hwnd, 0, WPARAM(0), LPARAM(0));
                    let _ = DestroyMenu(hmenu);
                }
            }
            LRESULT(0)
        }
        WM_COMMAND => {
            let id = (wparam.0 & 0xFFFF) as usize;
            match id {
                ID_MENU_EXIT => unsafe {
                    let _ = DestroyWindow(hwnd);
                },
                ID_MENU_OPTIONS => unsafe {
                    let hinstance = GetModuleHandleW(None).unwrap();
                    open_options_window(hinstance.into());
                },
                _ => {}
            }
            LRESULT(0)
        }
        _ => unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) },
    }
}

fn main() {
    unsafe {
        // --- NEW: Single Instance Check ---
        let mutex_name = to_wide("CursorHelper_SingleInstance_Mutex");
        let _mutex = CreateMutexW(None, false, PCWSTR(mutex_name.as_ptr()));
        
        if GetLastError() == ERROR_ALREADY_EXISTS {
            let hinstance = GetModuleHandleW(None).unwrap();
            
            // Create a dummy invisible window just to host the temporary tray icon
            let dummy_hwnd = CreateWindowExW(
                WINDOW_EX_STYLE(0),
                PCWSTR(to_wide("STATIC").as_ptr()), // Built-in class, no need to register
                PCWSTR(to_wide("").as_ptr()),
                WINDOW_STYLE(0),
                0, 0, 0, 0,
                HWND::default(), None, hinstance, None,
            ).unwrap();

            let hicon = LoadIconW(None, IDI_APPLICATION).unwrap();
            let nid = NOTIFYICONDATAW {
                cbSize: std::mem::size_of::<NOTIFYICONDATAW>() as u32,
                hWnd: dummy_hwnd,
                uID: TRAY_UID,
                // NIF_INFO is the flag that triggers the balloon popup
                uFlags: NIF_ICON | NIF_INFO | NIF_TIP,
                hIcon: hicon,
                szTip: to_tip("Cursor Helper"),
                szInfo: to_info("An instance of Cursor Helper is already running. Exiting in 3s..."),
                szInfoTitle: to_info_title("Already Running"),
                dwInfoFlags: NIIF_INFO,
                ..Default::default()
            };
            
            // Add the icon (this immediately triggers the balloon)
            let _ = Shell_NotifyIconW(NIM_ADD, &nid);
            
            // Wait 3 seconds to let the user read it
            std::thread::sleep(std::time::Duration::from_secs(3));
            
            // Clean up the tray icon and quit
            let _ = Shell_NotifyIconW(NIM_DELETE, &nid);
            return;
        }

        let hinstance = GetModuleHandleW(None).unwrap();
        let class_name = to_wide("CursorHelperOverlay");

        let wc = WNDCLASSW {
            style: CS_HREDRAW | CS_VREDRAW,
            lpfnWndProc: Some(wndproc),
            hInstance: hinstance.into(),
            lpszClassName: PCWSTR(class_name.as_ptr()),
            ..Default::default()
        };
        RegisterClassW(&wc);

        let screen_w = GetSystemMetrics(SM_CXSCREEN);
        let screen_h = GetSystemMetrics(SM_CYSCREEN);

        let loaded_config = load_config();
        CONFIG_OK = loaded_config.is_some();

        APP_STATE = Some(AppState {
            screen_w,
            screen_h,
            lines: loaded_config.unwrap_or_else(default_lines),
            last_cursor: POINT { x: -1, y: -1 },
        });

        let hwnd = CreateWindowExW(
            WS_EX_LAYERED | WS_EX_TRANSPARENT | WS_EX_TOPMOST | WS_EX_TOOLWINDOW,
            PCWSTR(class_name.as_ptr()),
            PCWSTR(to_wide("Cursor Helper").as_ptr()),
            WS_POPUP,
            0,
            0,
            screen_w,
            screen_h,
            None,
            None,
            hinstance,
            None,
        )
        .unwrap();
        
        MAIN_HWND = Some(hwnd);

        eprintln!("window created: {:?}, screen {}x{}", hwnd, screen_w, screen_h);

        let hicon = LoadIconW(None, IDI_APPLICATION).unwrap();
        let nid = NOTIFYICONDATAW {
            cbSize: std::mem::size_of::<NOTIFYICONDATAW>() as u32,
            hWnd: hwnd,
            uID: TRAY_UID,
            uFlags: NIF_ICON | NIF_MESSAGE | NIF_TIP,
            uCallbackMessage: WM_TRAYICON,
            hIcon: hicon,
            szTip: to_tip("Cursor Helper"),
            ..Default::default()
        };
        let _ = Shell_NotifyIconW(NIM_ADD, &nid);

        let _ = ShowWindow(hwnd, SW_SHOW);
        let _ = UpdateWindow(hwnd);

        // 16 ms poll ~ 60 Hz. TODO: replace with a WH_MOUSE_LL hook to
        // drop idle CPU to effectively zero instead of polling.
        SetTimer(hwnd, 1, 16, None);

        let mut msg = MSG::default();
        while GetMessageW(&mut msg, None, 0, 0).as_bool() {
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
    }
}