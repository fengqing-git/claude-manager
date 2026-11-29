//! A small Win32 window for checking cm-hostctl's Windows desktop against real events: a
//! button, a check box, a multi-line edit box, a list, and a free "pad" area that records
//! raw mouse and keyboard input. Every event is appended to the log file named by the first
//! argument, one line each; the window closes itself after two minutes so a failed test
//! never leaves it behind.
//!
//! Run: `probe_app_windows.exe C:\path\probe.log` (Windows only; elsewhere it does nothing).

#[cfg(not(windows))]
fn main() {}

#[cfg(windows)]
fn main() {
    if let Err(error) = probe::run() {
        eprintln!("probe failed: {error}");
        std::process::exit(1);
    }
}

#[cfg(windows)]
#[allow(unsafe_code)]
mod probe {
    use std::fs::{File, OpenOptions};
    use std::io::Write;
    use std::sync::{Mutex, OnceLock};

    use windows::Win32::Foundation::{HINSTANCE, HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
    use windows::Win32::Graphics::Gdi::{
        BeginPaint, COLOR_WINDOW, ClientToScreen, DT_CENTER, DT_SINGLELINE, DT_VCENTER, DrawTextW,
        EndPaint, GetSysColorBrush, PAINTSTRUCT,
    };
    use windows::Win32::System::LibraryLoader::GetModuleHandleW;
    use windows::Win32::UI::HiDpi::{
        DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2, SetProcessDpiAwarenessContext,
    };
    use windows::Win32::UI::Input::KeyboardAndMouse::{
        GetKeyState, ReleaseCapture, SetCapture, SetFocus, VK_CONTROL, VK_LWIN, VK_MENU, VK_SHIFT,
    };
    use windows::Win32::UI::WindowsAndMessaging::{
        BM_GETCHECK, BS_AUTOCHECKBOX, BS_PUSHBUTTON, CS_DBLCLKS, CreateWindowExW, DefWindowProcW,
        DestroyWindow, DispatchMessageW, ES_AUTOVSCROLL, ES_MULTILINE, ES_WANTRETURN, GetMessageW,
        GetWindowTextLengthW, GetWindowTextW, HMENU, IDC_ARROW, LB_ADDSTRING, LB_GETCURSEL,
        LB_GETTEXT, LBS_NOTIFY, LoadCursorW, MSG, PostQuitMessage, RegisterClassExW, SendMessageW,
        SetTimer, TranslateMessage, WINDOW_EX_STYLE, WINDOW_STYLE, WM_CHAR, WM_CLOSE, WM_COMMAND,
        WM_DESTROY, WM_KEYDOWN, WM_LBUTTONDBLCLK, WM_LBUTTONDOWN, WM_LBUTTONUP, WM_MBUTTONDOWN,
        WM_MOUSEHWHEEL, WM_MOUSEMOVE, WM_MOUSEWHEEL, WM_PAINT, WM_RBUTTONDOWN, WM_SYSKEYDOWN,
        WM_TIMER, WNDCLASSEXW, WS_BORDER, WS_CHILD, WS_OVERLAPPEDWINDOW, WS_TABSTOP, WS_VISIBLE,
        WS_VSCROLL,
    };
    use windows::core::{HSTRING, PCWSTR, w};

    const BUTTON_ID: usize = 101;
    const EDIT_ID: usize = 102;
    const LIST_ID: usize = 103;
    const CHECK_ID: usize = 104;
    const BN_CLICKED: u32 = 0;
    const EN_CHANGE: u32 = 0x0300;
    const LBN_SELCHANGE: u32 = 1;
    const MK_LBUTTON: usize = 1;
    const LIFETIME_TIMER: usize = 1;
    const LIFETIME_MS: u32 = 120_000;
    /// Client-area rectangle of the pad, below the controls.
    const PAD: RECT = RECT {
        left: 20,
        top: 240,
        right: 680,
        bottom: 420,
    };

    static LOG: OnceLock<Mutex<File>> = OnceLock::new();

    pub(super) fn run() -> Result<(), Box<dyn std::error::Error>> {
        let path = std::env::args()
            .nth(1)
            .ok_or("usage: probe_app_windows <log file>")?;
        let file = OpenOptions::new().create(true).append(true).open(path)?;
        LOG.set(Mutex::new(file)).map_err(|_| "log already open")?;
        // SAFETY: plain Win32 setup on this thread; every pointer passed lives through its
        // call, and the window procedure below lives for the program.
        unsafe {
            let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
            let instance = HINSTANCE(GetModuleHandleW(None)?.0);
            let class = w!("CmHostctlProbe");
            let description = WNDCLASSEXW {
                cbSize: size_of::<WNDCLASSEXW>() as u32,
                style: CS_DBLCLKS,
                lpfnWndProc: Some(procedure),
                hInstance: instance,
                hCursor: LoadCursorW(None, IDC_ARROW)?,
                hbrBackground: GetSysColorBrush(COLOR_WINDOW),
                lpszClassName: class,
                ..Default::default()
            };
            if RegisterClassExW(&description) == 0 {
                return Err("RegisterClassExW failed".into());
            }
            let window = CreateWindowExW(
                WINDOW_EX_STYLE(0),
                class,
                w!("cm-hostctl probe"),
                WS_OVERLAPPEDWINDOW | WS_VISIBLE,
                100,
                100,
                720,
                480,
                None,
                None,
                Some(instance),
                None,
            )?;
            let child = |class: PCWSTR, text: PCWSTR, style: u32, rect: RECT, id: usize| {
                CreateWindowExW(
                    WINDOW_EX_STYLE(0),
                    class,
                    text,
                    WS_CHILD | WS_VISIBLE | WS_TABSTOP | WINDOW_STYLE(style),
                    rect.left,
                    rect.top,
                    rect.right - rect.left,
                    rect.bottom - rect.top,
                    Some(window),
                    Some(HMENU(std::ptr::without_provenance_mut(id))),
                    Some(instance),
                    None,
                )
            };
            child(
                w!("BUTTON"),
                w!("Press me"),
                BS_PUSHBUTTON as u32,
                rect(20, 20, 180, 60),
                BUTTON_ID,
            )?;
            child(
                w!("BUTTON"),
                w!("Check me"),
                BS_AUTOCHECKBOX as u32,
                rect(200, 25, 400, 55),
                CHECK_ID,
            )?;
            let edit_style =
                (ES_MULTILINE | ES_WANTRETURN | ES_AUTOVSCROLL) as u32 | WS_BORDER.0 | WS_VSCROLL.0;
            child(
                w!("EDIT"),
                PCWSTR::null(),
                edit_style,
                rect(20, 80, 420, 220),
                EDIT_ID,
            )?;
            let list_style = LBS_NOTIFY as u32 | WS_BORDER.0 | WS_VSCROLL.0;
            let list = child(
                w!("LISTBOX"),
                PCWSTR::null(),
                list_style,
                rect(440, 20, 680, 220),
                LIST_ID,
            )?;
            for item in ["Alpha", "Beta", "Gamma", "Delta", "Epsilon"] {
                let text = HSTRING::from(item);
                SendMessageW(
                    list,
                    LB_ADDSTRING,
                    None,
                    Some(LPARAM(text.as_ptr() as isize)),
                );
            }
            SetTimer(Some(window), LIFETIME_TIMER, LIFETIME_MS, None);
            let mut corners = [
                POINT {
                    x: PAD.left,
                    y: PAD.top,
                },
                POINT {
                    x: PAD.right,
                    y: PAD.bottom,
                },
            ];
            for corner in &mut corners {
                let _ = ClientToScreen(window, corner);
            }
            log(&format!(
                "ready hwnd={} pid={} pad={},{},{},{}",
                window.0.addr(),
                std::process::id(),
                corners[0].x,
                corners[0].y,
                corners[1].x,
                corners[1].y
            ));
            let mut message = MSG::default();
            while GetMessageW(&mut message, None, 0, 0).0 > 0 {
                let _ = TranslateMessage(&message);
                DispatchMessageW(&message);
            }
        }
        log("exit");
        Ok(())
    }

    fn rect(left: i32, top: i32, right: i32, bottom: i32) -> RECT {
        RECT {
            left,
            top,
            right,
            bottom,
        }
    }

    fn log(line: &str) {
        if let Some(file) = LOG.get()
            && let Ok(mut file) = file.lock()
        {
            let _ = writeln!(file, "{line}");
            let _ = file.flush();
        }
    }

    unsafe extern "system" fn procedure(
        window: HWND,
        message: u32,
        wparam: WPARAM,
        lparam: LPARAM,
    ) -> LRESULT {
        // SAFETY: called by Windows on the window's thread with valid arguments.
        unsafe {
            match message {
                WM_COMMAND => command(wparam, lparam),
                WM_LBUTTONDOWN => {
                    let _ = SetFocus(Some(window));
                    SetCapture(window);
                    mouse(window, "ldown", wparam, lparam);
                }
                WM_LBUTTONUP => {
                    let _ = ReleaseCapture();
                    mouse(window, "lup", wparam, lparam);
                }
                WM_LBUTTONDBLCLK => mouse(window, "ldouble", wparam, lparam),
                WM_RBUTTONDOWN => mouse(window, "rdown", wparam, lparam),
                WM_MBUTTONDOWN => mouse(window, "mdown", wparam, lparam),
                WM_MOUSEMOVE if wparam.0 & MK_LBUTTON != 0 => mouse(window, "drag", wparam, lparam),
                WM_MOUSEWHEEL => log(&format!("wheel delta={}", (wparam.0 >> 16) as u16 as i16)),
                WM_MOUSEHWHEEL => log(&format!("hwheel delta={}", (wparam.0 >> 16) as u16 as i16)),
                WM_KEYDOWN | WM_SYSKEYDOWN => log(&format!(
                    "key vk={:#04x} ctrl={} shift={} alt={} win={}",
                    wparam.0,
                    is_down(VK_CONTROL.0),
                    is_down(VK_SHIFT.0),
                    is_down(VK_MENU.0),
                    is_down(VK_LWIN.0)
                )),
                WM_CHAR => log(&format!("char {:#06x}", wparam.0)),
                WM_PAINT => {
                    let mut paint = PAINTSTRUCT::default();
                    let dc = BeginPaint(window, &mut paint);
                    let mut text: Vec<u16> = "pad: click, drag, scroll and type here"
                        .encode_utf16()
                        .collect();
                    let mut area = PAD;
                    DrawTextW(
                        dc,
                        &mut text,
                        &mut area,
                        DT_CENTER | DT_VCENTER | DT_SINGLELINE,
                    );
                    let _ = EndPaint(window, &paint);
                }
                WM_TIMER if wparam.0 == LIFETIME_TIMER => {
                    log("lifetime over");
                    let _ = DestroyWindow(window);
                }
                WM_CLOSE => {
                    log("close");
                    let _ = DestroyWindow(window);
                }
                WM_DESTROY => PostQuitMessage(0),
                _ => return DefWindowProcW(window, message, wparam, lparam),
            }
        }
        LRESULT(0)
    }

    /// # Safety
    /// Called from the window procedure with its arguments.
    unsafe fn command(wparam: WPARAM, lparam: LPARAM) {
        let id = wparam.0 & 0xFFFF;
        let code = ((wparam.0 >> 16) & 0xFFFF) as u32;
        let control = HWND(std::ptr::without_provenance_mut(lparam.0 as usize));
        // SAFETY: the control handle comes from the notification and is one of ours.
        unsafe {
            match (id, code) {
                (BUTTON_ID, BN_CLICKED) => log("button clicked"),
                (CHECK_ID, BN_CLICKED) => {
                    let state = SendMessageW(control, BM_GETCHECK, None, None).0;
                    log(&format!("check state={state}"));
                }
                (EDIT_ID, EN_CHANGE) => {
                    let text = window_text(control)
                        .replace('\r', "\\r")
                        .replace('\n', "\\n");
                    log(&format!("edit text={text}"));
                }
                (LIST_ID, LBN_SELCHANGE) => {
                    let index = SendMessageW(control, LB_GETCURSEL, None, None).0;
                    let mut buffer = [0u16; 64];
                    SendMessageW(
                        control,
                        LB_GETTEXT,
                        Some(WPARAM(index as usize)),
                        Some(LPARAM(buffer.as_mut_ptr() as isize)),
                    );
                    let end = buffer.iter().position(|&unit| unit == 0).unwrap_or(0);
                    log(&format!(
                        "list selected={}",
                        String::from_utf16_lossy(&buffer[..end])
                    ));
                }
                _ => {}
            }
        }
    }

    /// # Safety
    /// `control` must be a live window.
    unsafe fn window_text(control: HWND) -> String {
        // SAFETY: the buffer is sized from the reported length plus the terminator.
        unsafe {
            let length = GetWindowTextLengthW(control).max(0) as usize;
            let mut buffer = vec![0u16; length + 1];
            let copied = GetWindowTextW(control, &mut buffer).max(0) as usize;
            String::from_utf16_lossy(&buffer[..copied])
        }
    }

    /// # Safety
    /// Called from the window procedure with its arguments.
    unsafe fn mouse(window: HWND, kind: &str, wparam: WPARAM, lparam: LPARAM) {
        let mut point = POINT {
            x: i32::from((lparam.0 & 0xFFFF) as u16 as i16),
            y: i32::from(((lparam.0 >> 16) & 0xFFFF) as u16 as i16),
        };
        // SAFETY: `point` is a valid in/out pointer for our own window.
        let _ = unsafe { ClientToScreen(window, &mut point) };
        log(&format!(
            "mouse {kind} x={} y={} ctrl={} shift={}",
            point.x,
            point.y,
            u8::from(wparam.0 & 0x8 != 0),
            u8::from(wparam.0 & 0x4 != 0)
        ));
    }

    fn is_down(key: u16) -> u8 {
        // SAFETY: a plain query of this thread's key state.
        u8::from(unsafe { GetKeyState(i32::from(key)) } < 0)
    }
}
