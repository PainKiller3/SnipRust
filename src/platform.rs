//! Win32 platform glue: DWM window styling, window picking for the overlay,
//! shell helpers, known folders and the generated SnipRust logo.

use std::ffi::c_void;
use std::path::{Path, PathBuf};
use windows::core::{w, BOOL, PCWSTR};
use windows::Win32::Foundation::{HWND, LPARAM, POINT, RECT};
use windows::Win32::Graphics::Dwm::{
    DwmEnableBlurBehindWindow, DwmGetWindowAttribute, DwmSetWindowAttribute, DWM_BLURBEHIND, DWMWA_BORDER_COLOR,
    DWMWA_CLOAKED, DWMWA_EXTENDED_FRAME_BOUNDS, DWMWA_USE_IMMERSIVE_DARK_MODE, DWMWA_WINDOW_CORNER_PREFERENCE,
    DWMWCP_ROUND, DWM_BB_BLURREGION, DWM_BB_ENABLE, DWM_WINDOW_CORNER_PREFERENCE,
};
use windows::Win32::Graphics::Gdi::{CreateRectRgn, DeleteObject};
use windows::Win32::System::Com::CoTaskMemFree;
use windows::Win32::System::Threading::GetCurrentProcessId;
use windows::Win32::UI::Shell::{
    ShellExecuteW, FOLDERID_Pictures, FOLDERID_Videos, KF_FLAG_DEFAULT, SHGetKnownFolderPath,
};
use windows::Win32::UI::WindowsAndMessaging::{
    EnumWindows, GetClassNameW, GetCursorPos, GetWindowLongPtrW, GetWindowRect, GetWindowTextLengthW,
    GetWindowTextW, GetWindowThreadProcessId, IsIconic, IsWindowVisible, IsZoomed, SetForegroundWindow, SetWindowLongPtrW,
    SetWindowPos, ShowWindow, SystemParametersInfoW, GWL_EXSTYLE, HWND_TOP, HWND_TOPMOST, SPI_GETWORKAREA,
    SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE, SWP_NOZORDER, SWP_SHOWWINDOW, SW_HIDE, SW_MAXIMIZE, SW_RESTORE, SW_SHOW,
    SW_SHOWNORMAL, SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS, WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW,
};

/// Find a top-level window by its exact title (used for our own helper windows).
/// Implemented with EnumWindows + GetWindowText rather than FindWindowW:
/// FindWindowW only matches the initial window name and misses windows whose
/// title was applied after creation (which is the case for our editor viewport).
pub fn find_window(title: &str) -> Option<isize> {
    struct Ctx<'a> {
        title: &'a str,
        found: isize,
    }
    unsafe extern "system" fn proc(hwnd: HWND, lparam: LPARAM) -> BOOL {
        let c = &mut *(lparam.0 as *mut Ctx);
        if window_title(hwnd) == c.title {
            c.found = hwnd.0 as isize;
            return BOOL(0);
        }
        BOOL(1)
    }
    let mut c = Ctx { title, found: 0 };
    unsafe {
        let _ = EnumWindows(Some(proc), LPARAM(&mut c as *mut Ctx as isize));
    }
    if c.found != 0 {
        Some(c.found)
    } else {
        None
    }
}

/// One-time setup for a transparent always-on-top helper window (recording
/// frame / control bar / toast). eframe 0.31 strips the transparent flag when
/// the WGL config reports no transparency support (common with NVIDIA drivers),
/// so the window never gets DWM blur-behind and composites as an opaque black
/// rectangle. Applying it here restores per-pixel alpha; combined with
/// `WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW` it also keeps the HUD from stealing
/// focus from the app being recorded. Returns true once the window exists.
pub fn prepare_hud_window(title: &str) -> bool {
    let Some(h) = find_window(title) else { return false };
    let hwnd = HWND(h as *mut c_void);
    unsafe {
        // Same call winit makes for `.with_transparent(true)`: an empty blur
        // region turns the window into a DWM-composited per-pixel-alpha surface.
        let region = CreateRectRgn(0, 0, -1, -1);
        let bb = DWM_BLURBEHIND {
            dwFlags: DWM_BB_ENABLE | DWM_BB_BLURREGION,
            fEnable: true.into(),
            hRgnBlur: region,
            fTransitionOnMaximized: false.into(),
        };
        let _ = DwmEnableBlurBehindWindow(hwnd, &bb);
        let _ = DeleteObject(region.into());

        let ex = GetWindowLongPtrW(hwnd, GWL_EXSTYLE) as u32;
        let add = WS_EX_NOACTIVATE.0 | WS_EX_TOOLWINDOW.0;
        if ex & add != add {
            SetWindowLongPtrW(hwnd, GWL_EXSTYLE, (ex | add) as isize);
        }
        let _ = SetWindowPos(
            hwnd,
            Some(HWND_TOPMOST),
            0,
            0,
            0,
            0,
            SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_SHOWWINDOW,
        );
    }
    true
}

/// Saved placement of a window parked off-screen.
#[derive(Clone, Copy, Debug)]
pub struct ParkedWindow {
    pub x: i32,
    pub y: i32,
    pub w: i32,
    pub h: i32,
    pub maximized: bool,
}

/// Move one of our windows far off-screen while keeping it *visible* to the
/// compositor. We deliberately avoid `ViewportCommand::Visible(false)` for the
/// main window: eframe stops pumping `update` when every viewport is hidden,
/// which would stall the countdown / capture sequence.
pub fn park_window(title: &str) -> Option<ParkedWindow> {
    let hwnd = HWND(find_window(title)? as *mut c_void);
    unsafe {
        if IsIconic(hwnd).as_bool() {
            let _ = ShowWindow(hwnd, SW_RESTORE);
        }
        let maximized = IsZoomed(hwnd).as_bool();
        if maximized {
            let _ = ShowWindow(hwnd, SW_RESTORE);
        }
        let mut r = RECT::default();
        let _ = GetWindowRect(hwnd, &mut r);
        let info = ParkedWindow { x: r.left, y: r.top, w: r.right - r.left, h: r.bottom - r.top, maximized };
        let _ = SetWindowPos(hwnd, None, -32000, -32000, 0, 0, SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE);
        Some(info)
    }
}

/// Put a parked window back where it was and bring it to the foreground.
pub fn unpark_window(title: &str, info: Option<ParkedWindow>) {
    let Some(h) = find_window(title) else { return };
    let hwnd = HWND(h as *mut c_void);
    unsafe {
        if let Some(p) = info {
            let _ = SetWindowPos(hwnd, Some(HWND_TOP), p.x, p.y, p.w, p.h, SWP_NOACTIVATE);
            if p.maximized {
                let _ = ShowWindow(hwnd, SW_MAXIMIZE);
            } else {
                let _ = ShowWindow(hwnd, SW_SHOW);
            }
        } else {
            let _ = ShowWindow(hwnd, SW_SHOW);
        }
        let _ = SetForegroundWindow(hwnd);
    }
}

/// Hide a top-level window of ours immediately (synchronously), if it exists.
/// Returns `true` when a window was found and hidden. Used to make sure the
/// countdown pill is gone from the composited screen before grabbing pixels.
pub fn hide_window(title: &str) -> bool {
    let Some(h) = find_window(title) else { return false };
    let hwnd = HWND(h as *mut c_void);
    unsafe {
        let _ = ShowWindow(hwnd, SW_HIDE);
    }
    true
}

/// Bring one of our top-level windows to the foreground (showing it if needed).
/// Returns `true` when the window exists.
pub fn focus_window(title: &str) -> bool {
    let Some(h) = find_window(title) else { return false };
    let hwnd = HWND(h as *mut c_void);
    unsafe {
        if IsIconic(hwnd).as_bool() {
            let _ = ShowWindow(hwnd, SW_RESTORE);
        }
        let _ = SetForegroundWindow(hwnd);
    }
    true
}

/// Center a normal window inside the primary monitor work area (above the
/// taskbar) without changing its size. Keeps the editor's bottom palette and
/// the home status strip on-screen.
pub fn center_in_work_area(title: &str) {
    let Some(h) = find_window(title) else { return };
    let hwnd = HWND(h as *mut c_void);
    unsafe {
        let mut work = RECT::default();
        if SystemParametersInfoW(
            SPI_GETWORKAREA,
            0,
            Some(&mut work as *mut _ as *mut c_void),
            SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0),
        )
        .is_err()
        {
            return;
        }
        let mut r = RECT::default();
        if GetWindowRect(hwnd, &mut r).is_err() {
            return;
        }
        if IsZoomed(hwnd).as_bool() {
            return;
        }
        let w = r.right - r.left;
        let hgt = r.bottom - r.top;
        let x = work.left + ((work.right - work.left - w) / 2).max(0);
        let y = work.top + ((work.bottom - work.top - hgt) / 2).max(0);
        if IsIconic(hwnd).as_bool() {
            let _ = ShowWindow(hwnd, SW_RESTORE);
        }
        let _ = SetWindowPos(hwnd, None, x, y, 0, 0, SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE);
    }
}

/// Apply the Win11 dark / rounded / border styling to a top-level window by title.
pub fn style_by_title(title: &str) {
    if let Some(h) = find_window(title) {
        style_main_window(h);
    }
}

pub fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

fn known_folder(folder: &windows::core::GUID) -> Option<PathBuf> {
    unsafe {
        let p = SHGetKnownFolderPath(folder, KF_FLAG_DEFAULT, None).ok()?;
        let s = p.to_string().ok();
        CoTaskMemFree(Some(p.0 as *const c_void));
        s.map(PathBuf::from)
    }
}

pub fn known_folder_pictures() -> Option<PathBuf> {
    known_folder(&FOLDERID_Pictures)
}
pub fn known_folder_videos() -> Option<PathBuf> {
    known_folder(&FOLDERID_Videos)
}

/// Win11 rounded corners + dark border for our undecorated main/editor windows.
pub fn style_main_window(hwnd_raw: isize) {
    let hwnd = HWND(hwnd_raw as *mut c_void);
    unsafe {
        let pref: DWM_WINDOW_CORNER_PREFERENCE = DWMWCP_ROUND;
        let _ = DwmSetWindowAttribute(
            hwnd,
            DWMWA_WINDOW_CORNER_PREFERENCE,
            &pref as *const _ as *const c_void,
            std::mem::size_of::<DWM_WINDOW_CORNER_PREFERENCE>() as u32,
        );
        let dark: u32 = 1;
        let _ = DwmSetWindowAttribute(hwnd, DWMWA_USE_IMMERSIVE_DARK_MODE, &dark as *const _ as *const c_void, 4);
        // Subtle neutral border (COLORREF = 0x00bbggrr).
        let border: u32 = 0x0036_3638;
        let _ = DwmSetWindowAttribute(hwnd, DWMWA_BORDER_COLOR, &border as *const _ as *const c_void, 4);
    }
}

pub fn cursor_pos() -> (i32, i32) {
    let mut p = POINT::default();
    unsafe {
        let _ = GetCursorPos(&mut p);
    }
    (p.x, p.y)
}

#[derive(Clone, Debug)]
pub struct WindowHit {
    pub x: i32,
    pub y: i32,
    pub w: i32,
    pub h: i32,
    pub title: String,
}

struct Search {
    px: i32,
    py: i32,
    pid: u32,
    found: Option<WindowHit>,
}

fn class_name(hwnd: HWND) -> String {
    let mut buf = [0u16; 256];
    let n = unsafe { GetClassNameW(hwnd, &mut buf) };
    String::from_utf16_lossy(&buf[..n.max(0) as usize])
}

fn window_title(hwnd: HWND) -> String {
    unsafe {
        let len = GetWindowTextLengthW(hwnd);
        if len <= 0 {
            return String::new();
        }
        let mut buf = vec![0u16; len as usize + 1];
        let n = GetWindowTextW(hwnd, &mut buf);
        String::from_utf16_lossy(&buf[..n.max(0) as usize])
    }
}

fn window_bounds(hwnd: HWND) -> Option<RECT> {
    unsafe {
        let mut r = RECT::default();
        if DwmGetWindowAttribute(
            hwnd,
            DWMWA_EXTENDED_FRAME_BOUNDS,
            &mut r as *mut _ as *mut c_void,
            std::mem::size_of::<RECT>() as u32,
        )
        .is_ok()
        {
            return Some(r);
        }
        let _ = GetWindowRect(hwnd, &mut r);
        Some(r)
    }
}

fn probe(hwnd: HWND, px: i32, py: i32, own_pid: u32) -> Option<WindowHit> {
    unsafe {
        if !IsWindowVisible(hwnd).as_bool() || IsIconic(hwnd).as_bool() {
            return None;
        }
        let mut pid: u32 = 0;
        GetWindowThreadProcessId(hwnd, Some(&mut pid));
        if pid == own_pid || pid == 0 {
            return None;
        }
        let ex = GetWindowLongPtrW(hwnd, GWL_EXSTYLE) as u32;
        if ex & WS_EX_TOOLWINDOW.0 != 0 || ex & WS_EX_NOACTIVATE.0 != 0 {
            return None;
        }
        let cls = class_name(hwnd);
        const SKIP: &[&str] = &[
            "Progman",
            "WorkerW",
            "Shell_TrayWnd",
            "Shell_SecondaryTrayWnd",
            "Windows.UI.Core.CoreWindow",
            "MultitaskingViewFrame",
            "XamlExplorerHostIslandWindow",
            "ForegroundStaging",
            "SysShadow",
            "TaskListThumbnailWnd",
        ];
        if SKIP.iter().any(|s| s.eq_ignore_ascii_case(&cls)) {
            return None;
        }
        let mut cloaked: u32 = 0;
        if DwmGetWindowAttribute(
            hwnd,
            DWMWA_CLOAKED,
            &mut cloaked as *mut _ as *mut c_void,
            std::mem::size_of::<u32>() as u32,
        )
        .is_ok()
            && cloaked != 0
        {
            return None;
        }
        let r = window_bounds(hwnd)?;
        let w = r.right - r.left;
        let h = r.bottom - r.top;
        if w < 48 || h < 32 {
            return None;
        }
        if px < r.left || px >= r.right || py < r.top || py >= r.bottom {
            return None;
        }
        // Ignore fully transparent click-through helper windows.
        if ex & 0x0008_0000 != 0 && ex & 0x0000_0020 != 0 {
            return None;
        }
        Some(WindowHit { x: r.left, y: r.top, w, h, title: window_title(hwnd) })
    }
}

unsafe extern "system" fn enum_proc(hwnd: HWND, lparam: LPARAM) -> BOOL {
    let s = &mut *(lparam.0 as *mut Search);
    if let Some(hit) = probe(hwnd, s.px, s.py, s.pid) {
        s.found = Some(hit);
        return BOOL(0); // stop enumeration
    }
    BOOL(1)
}

/// Top-most visible top-level application window under a physical screen point.
/// Our own windows (the overlay) are skipped, so this peeks underneath them.
pub fn window_under_point(px: i32, py: i32) -> Option<WindowHit> {
    let mut s = Search { px, py, pid: unsafe { GetCurrentProcessId() }, found: None };
    unsafe {
        let _ = EnumWindows(Some(enum_proc), LPARAM(&mut s as *mut Search as isize));
    }
    s.found
}

/// Open a file or folder with the user's default handler.
pub fn open_path(path: &Path) {
    let w = wide(&path.to_string_lossy());
    unsafe {
        let _ = ShellExecuteW(None, w!("open"), PCWSTR(w.as_ptr()), PCWSTR::null(), PCWSTR::null(), SW_SHOWNORMAL);
    }
}

pub fn reveal_in_folder(path: &Path) {
    let arg = format!("/select,\"{}\"", path.to_string_lossy());
    let exe = wide("explorer.exe");
    let args = wide(&arg);
    unsafe {
        let _ = ShellExecuteW(None, w!("open"), PCWSTR(exe.as_ptr()), PCWSTR(args.as_ptr()), PCWSTR::null(), SW_SHOWNORMAL);
    }
}

// ---------------------------------------------------------------------------
// Generated logo (app icon, tray icon)
// ---------------------------------------------------------------------------

fn sd_round_rect(x: f32, y: f32, hx: f32, hy: f32, r: f32) -> f32 {
    let qx = x.abs() - hx + r;
    let qy = y.abs() - hy + r;
    qx.max(0.0).hypot(qy.max(0.0)) + qx.max(qy).min(0.0) - r
}

fn sd_segment(px: f32, py: f32, ax: f32, ay: f32, bx: f32, by: f32) -> f32 {
    let pax = px - ax;
    let pay = py - ay;
    let bax = bx - ax;
    let bay = by - ay;
    let h = ((pax * bax + pay * bay) / (bax * bax + bay * bay)).clamp(0.0, 1.0);
    (pax - bax * h).hypot(pay - bay * h)
}

/// Signed distance to the scissors mark in 24x24 viewBox units.
fn sd_scissors(u: f32, v: f32) -> f32 {
    let stroke = 1.55; // half thickness
    let ring = |cx: f32, cy: f32, r: f32| ((u - cx).hypot(v - cy) - r).abs() - stroke;
    let seg = |ax: f32, ay: f32, bx: f32, by: f32| sd_segment(u, v, ax, ay, bx, by) - stroke;
    let d1 = ring(6.0, 6.0, 2.45);
    let d2 = ring(6.0, 18.0, 2.45);
    let d3 = seg(8.2, 7.7, 12.0, 11.5);
    let d4 = seg(20.5, 3.5, 8.2, 16.3);
    let d5 = seg(8.2, 16.3, 12.0, 11.5);
    let d6 = seg(14.6, 14.1, 20.5, 20.0);
    d1.min(d2).min(d3).min(d4).min(d5).min(d6)
}

/// RGBA (straight) logo at the given pixel size: rounded blue tile with the
/// dark scissors glyph from the mockup brand badge.
pub fn logo_rgba(size: u32) -> Vec<u8> {
    let n = size as usize;
    let mut out = vec![0u8; n * n * 4];
    let ss = 3;
    let inv = 1.0 / (ss * ss) as f32;
    for y in 0..n {
        for x in 0..n {
            let mut acc = [0.0f32; 4];
            for sy in 0..ss {
                for sx in 0..ss {
                    let nx = ((x as f32 + (sx as f32 + 0.5) / ss as f32) / n as f32) * 2.0 - 1.0;
                    let ny = ((y as f32 + (sy as f32 + 0.5) / ss as f32) / n as f32) * 2.0 - 1.0;
                    // Slight inset so the tile has breathing room in the tray.
                    let sd = sd_round_rect(nx, ny, 0.90, 0.90, 0.27);
                    let cov = (0.5 - sd * n as f32 * 0.5).clamp(0.0, 1.0);
                    if cov <= 0.0 {
                        continue;
                    }
                    let t = ((nx + ny + 2.0) / 4.0).clamp(0.0, 1.0);
                    let bg = [
                        0x63 as f32 + (0x2f as f32 - 0x63 as f32) * t,
                        0xcf as f32 + (0x8f as f32 - 0xcf as f32) * t,
                        0xff as f32 + (0xe6 as f32 - 0xff as f32) * t,
                    ];
                    // glyph occupies ~62% of the tile (like the 15px icon inside the 24px badge)
                    let gs = 0.66;
                    let u = nx / gs * 12.0 + 12.0;
                    let v = ny / gs * 12.0 + 12.0;
                    let d = sd_scissors(u, v) * gs; // back to normalized units
                    let icov = ((0.5 - d * n as f32 * 0.5) / 1.5).clamp(0.0, 1.0);
                    let r = bg[0] + (0x06 as f32 - bg[0]) * icov;
                    let g = bg[1] + (0x23 as f32 - bg[1]) * icov;
                    let b = bg[2] + (0x34 as f32 - bg[2]) * icov;
                    acc[0] += r * cov;
                    acc[1] += g * cov;
                    acc[2] += b * cov;
                    acc[3] += cov;
                }
            }
            let i = (y * n + x) * 4;
            let a = acc[3] * inv;
            if a > 0.0001 {
                out[i] = (acc[0] * inv / a).clamp(0.0, 255.0) as u8;
                out[i + 1] = (acc[1] * inv / a).clamp(0.0, 255.0) as u8;
                out[i + 2] = (acc[2] * inv / a).clamp(0.0, 255.0) as u8;
                out[i + 3] = (a.clamp(0.0, 1.0) * 255.0) as u8;
            }
        }
    }
    out
}

#[cfg(test)]
mod icon_export {
    use super::logo_rgba;

    /// Regenerates `assets/sniprust.ico` from the procedurally drawn app logo.
    /// Used for the executable icon (build.rs), shortcuts and the installer.
    ///
    /// Run with: `cargo test dump_logo_ico -- --ignored --nocapture`
    #[test]
    #[ignore = "regenerates assets/sniprust.ico"]
    fn dump_logo_ico() {
        const SIZES: [u32; 7] = [16, 24, 32, 48, 64, 128, 256];
        let mut pngs: Vec<(u32, Vec<u8>)> = Vec::new();
        for s in SIZES {
            let img = image::RgbaImage::from_raw(s, s, logo_rgba(s)).expect("icon buffer size");
            let mut buf = std::io::Cursor::new(Vec::new());
            image::DynamicImage::ImageRgba8(img)
                .write_to(&mut buf, image::ImageFormat::Png)
                .expect("PNG encode");
            pngs.push((s, buf.into_inner()));
        }
        // ICO container with PNG-compressed entries (supported since Vista).
        let mut out: Vec<u8> = Vec::new();
        out.extend_from_slice(&0u16.to_le_bytes()); // reserved
        out.extend_from_slice(&1u16.to_le_bytes()); // type: icon
        out.extend_from_slice(&(pngs.len() as u16).to_le_bytes());
        let mut offset = 6 + 16 * pngs.len() as u32;
        for (s, data) in &pngs {
            let dim = if *s >= 256 { 0u8 } else { *s as u8 };
            out.extend_from_slice(&[dim, dim, 0, 0]);
            out.extend_from_slice(&1u16.to_le_bytes()); // colour planes
            out.extend_from_slice(&32u16.to_le_bytes()); // bits per pixel
            out.extend_from_slice(&(data.len() as u32).to_le_bytes());
            out.extend_from_slice(&offset.to_le_bytes());
            offset += data.len() as u32;
        }
        for (_, data) in &pngs {
            out.extend_from_slice(data);
        }
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("assets")
            .join("sniprust.ico");
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(&path, &out).unwrap();
        eprintln!("wrote {} ({} bytes)", path.display(), out.len());
    }
}
