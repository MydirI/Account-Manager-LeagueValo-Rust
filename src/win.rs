//! Thin Win32 helpers: processes, windows, screen capture, keyboard / mouse.

use image::GrayImage;
use std::mem::size_of;
use windows::Win32::Foundation::{CloseHandle, BOOL, HWND, LPARAM, RECT};
use windows::Win32::Graphics::Gdi::{
    BitBlt, CreateCompatibleBitmap, CreateCompatibleDC, DeleteDC, DeleteObject, GetDC, GetDIBits,
    GetWindowDC, ReleaseDC, SelectObject, BITMAPINFO, BITMAPINFOHEADER, BI_RGB, DIB_RGB_COLORS,
    HBITMAP, HDC, SRCCOPY,
};
use windows::Win32::Storage::Xps::{PrintWindow, PRINT_WINDOW_FLAGS};
use windows::Win32::System::Diagnostics::ToolHelp::{
    CreateToolhelp32Snapshot, Process32FirstW, Process32NextW, PROCESSENTRY32W, TH32CS_SNAPPROCESS,
};
use windows::Win32::System::Threading::{
    AttachThreadInput, GetCurrentThreadId, OpenProcess, TerminateProcess, PROCESS_TERMINATE,
};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    SendInput, INPUT, INPUT_0, INPUT_KEYBOARD, INPUT_MOUSE, KEYBDINPUT, KEYBD_EVENT_FLAGS,
    KEYEVENTF_KEYUP, KEYEVENTF_UNICODE, MOUSEEVENTF_LEFTDOWN, MOUSEEVENTF_LEFTUP, MOUSEINPUT, VIRTUAL_KEY, VK_CONTROL,
    VK_MENU,
};
use windows::Win32::UI::WindowsAndMessaging::{
    BringWindowToTop, EnumWindows, GetForegroundWindow, GetWindowRect,
    GetWindowTextW, GetWindowThreadProcessId, IsIconic, IsWindowVisible, SetCursorPos,
    SetForegroundWindow, ShowWindow, SW_RESTORE,
};

/// PW_RENDERFULLCONTENT: also works for GPU-rendered (Chromium/Electron) windows.
const PW_RENDERFULLCONTENT: PRINT_WINDOW_FLAGS = PRINT_WINDOW_FLAGS(2);

pub use windows::Win32::UI::Input::KeyboardAndMouse::{VK_RETURN, VK_TAB};
pub const VK_A: VIRTUAL_KEY = VIRTUAL_KEY(0x41);

// ---------- drives ----------

/// Is `path` (absolute, with a drive letter) on a USB stick / SD card?
pub fn on_removable_drive(path: &std::path::Path) -> bool {
    use std::path::{Component, Prefix};
    const DRIVE_REMOVABLE: u32 = 2;
    let Some(Component::Prefix(prefix)) = path.components().next() else { return false };
    let (Prefix::Disk(letter) | Prefix::VerbatimDisk(letter)) = prefix.kind() else { return false };
    let root = windows::core::HSTRING::from(format!("{}:\\", letter as char));
    unsafe { windows::Win32::Storage::FileSystem::GetDriveTypeW(&root) == DRIVE_REMOVABLE }
}

// ---------- processes ----------

/// (pid, exe name) of every running process.
fn processes() -> Vec<(u32, String)> {
    let mut out = Vec::new();
    unsafe {
        let Ok(snap) = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) else {
            return out;
        };
        let mut entry = PROCESSENTRY32W { dwSize: size_of::<PROCESSENTRY32W>() as u32, ..Default::default() };
        if Process32FirstW(snap, &mut entry).is_ok() {
            loop {
                let len = entry.szExeFile.iter().position(|&c| c == 0).unwrap_or(entry.szExeFile.len());
                out.push((entry.th32ProcessID, String::from_utf16_lossy(&entry.szExeFile[..len])));
                if Process32NextW(snap, &mut entry).is_err() {
                    break;
                }
            }
        }
        let _ = CloseHandle(snap);
    }
    out
}

pub fn process_running(exe_name: &str) -> bool {
    processes().iter().any(|(_, name)| name.eq_ignore_ascii_case(exe_name))
}

/// Terminate every process whose exe name is in `names`.
/// Returns (killed, found but could not be killed).
pub fn kill_processes(names: &[&str]) -> (usize, usize) {
    let (mut killed, mut failed) = (0, 0);
    for (pid, name) in processes() {
        if !names.iter().any(|n| n.eq_ignore_ascii_case(&name)) {
            continue;
        }
        let ok = unsafe {
            match OpenProcess(PROCESS_TERMINATE, false, pid) {
                Ok(h) => {
                    let ok = TerminateProcess(h, 1).is_ok();
                    let _ = CloseHandle(h);
                    ok
                }
                Err(_) => false,
            }
        };
        if ok { killed += 1 } else { failed += 1 }
    }
    (killed, failed)
}

// ---------- windows ----------

/// The visible top-level window titled `title` (exact match preferred, else
/// "contains"). When several match (e.g. a loading screen and the main
/// window), the largest one wins. Hidden windows are ignored.
pub fn find_window(title: &str) -> Option<HWND> {
    struct Search {
        needle: String,
        // (exact title?, area, hwnd)
        best: Option<(bool, i64, HWND)>,
    }
    unsafe extern "system" fn cb(hwnd: HWND, lparam: LPARAM) -> BOOL {
        let search = &mut *(lparam.0 as *mut Search);
        if !IsWindowVisible(hwnd).as_bool() {
            return BOOL(1);
        }
        let mut buf = [0u16; 256];
        let n = GetWindowTextW(hwnd, &mut buf);
        if n <= 0 {
            return BOOL(1);
        }
        let text = String::from_utf16_lossy(&buf[..n as usize]).to_lowercase();
        let exact = text == search.needle;
        if !exact && !text.contains(&search.needle) {
            return BOOL(1);
        }
        let mut r = RECT::default();
        let area = if GetWindowRect(hwnd, &mut r).is_ok() {
            (r.right - r.left) as i64 * (r.bottom - r.top) as i64
        } else {
            0
        };
        let candidate = (exact, area, hwnd);
        let better = match search.best {
            None => true,
            Some((e, a, _)) => (exact, area) > (e, a),
        };
        if better {
            search.best = Some(candidate);
        }
        BOOL(1)
    }
    let mut search = Search { needle: title.to_lowercase(), best: None };
    unsafe {
        let _ = EnumWindows(Some(cb), LPARAM(&mut search as *mut Search as isize));
    }
    search.best.map(|(_, _, h)| h)
}

/// (left, top, right, bottom) in physical screen pixels.
pub fn window_rect(hwnd: HWND) -> Option<(i32, i32, i32, i32)> {
    let mut r = RECT::default();
    unsafe { GetWindowRect(hwnd, &mut r).ok()? };
    Some((r.left, r.top, r.right, r.bottom))
}

pub fn is_foreground(hwnd: HWND) -> bool {
    unsafe { GetForegroundWindow() == hwnd }
}

/// Bring the window to the front. Returns true only if it really is the
/// foreground window afterwards (Windows can refuse, e.g. over a full-screen game).
pub fn activate(hwnd: HWND) -> bool {
    unsafe {
        if IsIconic(hwnd).as_bool() {
            let _ = ShowWindow(hwnd, SW_RESTORE);
        }
        if is_foreground(hwnd) {
            return true;
        }
        // Windows only lets a process take the foreground in some cases:
        // an Alt tap + borrowing the current foreground thread's input state
        // are the usual ways around it.
        key_tap(VK_MENU);
        let fg = GetForegroundWindow();
        let fg_thread = GetWindowThreadProcessId(fg, None);
        let me = GetCurrentThreadId();
        let attached = fg_thread != 0 && fg_thread != me && AttachThreadInput(me, fg_thread, true).as_bool();
        let _ = BringWindowToTop(hwnd);
        let _ = SetForegroundWindow(hwnd);
        if attached {
            let _ = AttachThreadInput(me, fg_thread, false);
        }
        std::thread::sleep(std::time::Duration::from_millis(100));
        is_foreground(hwnd)
    }
}

// ---------- capture ----------

/// Read a 32-bit bitmap back as a grayscale image.
unsafe fn bitmap_to_gray(dc: HDC, bmp: HBITMAP, width: i32, height: i32) -> Option<GrayImage> {
    let mut info = BITMAPINFO {
        bmiHeader: BITMAPINFOHEADER {
            biSize: size_of::<BITMAPINFOHEADER>() as u32,
            biWidth: width,
            biHeight: -height, // top-down
            biPlanes: 1,
            biBitCount: 32,
            biCompression: BI_RGB.0,
            ..Default::default()
        },
        ..Default::default()
    };
    let mut bgra = vec![0u8; (width * height * 4) as usize];
    let lines = GetDIBits(dc, bmp, 0, height as u32, Some(bgra.as_mut_ptr() as *mut _), &mut info, DIB_RGB_COLORS);
    if lines == 0 {
        return None;
    }
    let gray: Vec<u8> = bgra
        .chunks_exact(4)
        .map(|p| ((p[2] as u32 * 299 + p[1] as u32 * 587 + p[0] as u32 * 114) / 1000) as u8)
        .collect();
    GrayImage::from_raw(width as u32, height as u32, gray)
}

/// Grayscale image of a window's own content, even when other windows
/// (a game, this app...) are covering it. Coordinates are relative to the
/// window's top-left corner (as given by `window_rect`).
pub fn capture_window_gray(hwnd: HWND) -> Option<GrayImage> {
    let (l, t, r, b) = window_rect(hwnd)?;
    let (width, height) = (r - l, b - t);
    if width <= 0 || height <= 0 {
        return None;
    }
    let printed = unsafe {
        let wdc = GetWindowDC(hwnd);
        let mem = CreateCompatibleDC(wdc);
        let bmp = CreateCompatibleBitmap(wdc, width, height);
        let old = SelectObject(mem, bmp);
        let ok = PrintWindow(hwnd, mem, PW_RENDERFULLCONTENT).as_bool();
        // GetDIBits needs the bitmap deselected from its DC
        SelectObject(mem, old);
        let img = if ok { bitmap_to_gray(mem, bmp, width, height) } else { None };
        let _ = DeleteObject(bmp);
        let _ = DeleteDC(mem);
        ReleaseDC(hwnd, wdc);
        img
    };
    // an all-black result means the window could not render itself: use the screen instead
    match printed {
        Some(img) if img.pixels().any(|p| p[0] > 8) => Some(img),
        _ => capture_screen_gray(l, t, width, height),
    }
}

/// Grayscale capture of a screen rectangle (works on any monitor).
pub fn capture_screen_gray(left: i32, top: i32, width: i32, height: i32) -> Option<GrayImage> {
    if width <= 0 || height <= 0 {
        return None;
    }
    unsafe {
        let screen = GetDC(HWND::default());
        let mem = CreateCompatibleDC(screen);
        let bmp = CreateCompatibleBitmap(screen, width, height);
        let old = SelectObject(mem, bmp);
        let ok = BitBlt(mem, 0, 0, width, height, screen, left, top, SRCCOPY).is_ok();
        SelectObject(mem, old);
        let img = if ok { bitmap_to_gray(mem, bmp, width, height) } else { None };
        let _ = DeleteObject(bmp);
        let _ = DeleteDC(mem);
        ReleaseDC(HWND::default(), screen);
        img
    }
}

// ---------- input ----------

fn key_input(vk: VIRTUAL_KEY, up: bool) -> INPUT {
    INPUT {
        r#type: INPUT_KEYBOARD,
        Anonymous: INPUT_0 {
            ki: KEYBDINPUT {
                wVk: vk,
                wScan: 0,
                dwFlags: if up { KEYEVENTF_KEYUP } else { KEYBD_EVENT_FLAGS(0) },
                time: 0,
                dwExtraInfo: 0,
            },
        },
    }
}

pub fn key_tap(vk: VIRTUAL_KEY) {
    unsafe {
        SendInput(&[key_input(vk, false), key_input(vk, true)], size_of::<INPUT>() as i32);
    }
}

/// Ctrl + key (e.g. Ctrl+A, Ctrl+V).
pub fn ctrl(vk: VIRTUAL_KEY) {
    unsafe {
        SendInput(
            &[
                key_input(VK_CONTROL, false),
                key_input(vk, false),
                key_input(vk, true),
                key_input(VK_CONTROL, true),
            ],
            size_of::<INPUT>() as i32,
        );
    }
}

/// Type text as Unicode key events (no clipboard, any character).
/// Sent in small chunks so the receiving app never drops characters.
pub fn type_text(text: &str) {
    let units: Vec<u16> = text.encode_utf16().collect();
    for chunk in units.chunks(16) {
        let mut inputs = Vec::with_capacity(chunk.len() * 2);
        for &unit in chunk {
            for up in [false, true] {
                inputs.push(INPUT {
                    r#type: INPUT_KEYBOARD,
                    Anonymous: INPUT_0 {
                        ki: KEYBDINPUT {
                            wVk: VIRTUAL_KEY(0),
                            wScan: unit,
                            dwFlags: if up { KEYEVENTF_UNICODE | KEYEVENTF_KEYUP } else { KEYEVENTF_UNICODE },
                            time: 0,
                            dwExtraInfo: 0,
                        },
                    },
                });
            }
        }
        unsafe {
            SendInput(&inputs, size_of::<INPUT>() as i32);
        }
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
}

pub fn click(x: i32, y: i32) {
    let mouse = |flags| INPUT {
        r#type: INPUT_MOUSE,
        Anonymous: INPUT_0 {
            mi: MOUSEINPUT { dx: 0, dy: 0, mouseData: 0, dwFlags: flags, time: 0, dwExtraInfo: 0 },
        },
    };
    unsafe {
        let _ = SetCursorPos(x, y);
        std::thread::sleep(std::time::Duration::from_millis(30));
        SendInput(&[mouse(MOUSEEVENTF_LEFTDOWN), mouse(MOUSEEVENTF_LEFTUP)], size_of::<INPUT>() as i32);
    }
}
