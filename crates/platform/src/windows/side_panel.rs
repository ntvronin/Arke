// Copyright (C) 2026 Koimsurai
// SPDX-License-Identifier: AGPL-3.0-only
// Additional terms under section 7 of the license: see NOTICE.

//! The window of the sidebar on its own (`side_panel.rs` in the app): over the other windows and
//! not on the taskbar, held at the left or right edge of a screen, where Windows keeps the other
//! windows off it as it does for the taskbar (an "appbar"), or anywhere.
//!
//! Dragged by its top it goes where it is let go: at an edge it stays there, elsewhere it floats.
//! What the user did to it is told to the app, which keeps it; the places are in screen pixels.

use std::cell::Cell;
use std::ffi::c_void;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, PoisonError};

use image::RgbImage;
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, RECT, TRUE, WPARAM};
use windows::Win32::Graphics::Dwm::{
    DWMWA_BORDER_COLOR, DWMWA_COLOR_NONE, DWMWA_EXTENDED_FRAME_BOUNDS,
    DWMWA_WINDOW_CORNER_PREFERENCE, DWMWCP_DONOTROUND, DWMWCP_ROUND, DwmGetWindowAttribute,
    DwmSetWindowAttribute,
};
use windows::Win32::Graphics::Gdi::{
    GetMonitorInfoW, MONITOR_DEFAULTTONEAREST, MONITOR_DEFAULTTONULL, MONITORINFO, MonitorFromPoint,
};
use windows::Win32::System::Com::{
    CLSCTX_ALL, COINIT_MULTITHREADED, CoCreateInstance, CoInitializeEx, CoTaskMemFree,
    CoUninitialize,
};
use windows::Win32::System::Threading::GetCurrentThreadId;
use windows::Win32::UI::Controls::{
    SetWindowTheme, TOOLTIPS_CLASSW, TTF_ABSOLUTE, TTF_TRACK, TTM_ADDTOOLW, TTM_SETMAXTIPWIDTH,
    TTM_TRACKACTIVATE, TTM_TRACKPOSITION, TTM_UPDATETIPTEXTW, TTS_ALWAYSTIP, TTS_NOPREFIX,
    TTTOOLINFOW, WM_MOUSELEAVE,
};
use windows::Win32::UI::HiDpi::{GetDpiForWindow, GetSystemMetricsForDpi};
use windows::Win32::UI::Shell::{
    ABE_LEFT, ABE_RIGHT, ABM_NEW, ABM_QUERYPOS, ABM_REMOVE, ABM_SETPOS, ABN_FULLSCREENAPP,
    ABN_POSCHANGED, APPBARDATA, DefSubclassProc, DesktopWallpaper, IDesktopWallpaper,
    RemoveWindowSubclass, SHAppBarMessage, SetWindowSubclass,
};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, EnumThreadWindows, GW_OWNER, GWL_EXSTYLE, GWL_STYLE, GetCursorPos, GetWindow,
    GetWindowLongPtrW, GetWindowRect, HTBOTTOM, HTBOTTOMLEFT, HTBOTTOMRIGHT, HTCAPTION, HTCLIENT,
    HTLEFT, HTRIGHT, HTTOP, HTTOPLEFT, HTTOPRIGHT, HWND_BOTTOM, HWND_TOPMOST, IsWindowVisible,
    IsZoomed, RegisterWindowMessageW, SM_CXFRAME, SM_CXPADDEDBORDER, SPI_SETDESKWALLPAPER, SW_HIDE,
    SW_SHOWNOACTIVATE, SWP_FRAMECHANGED, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE, SWP_NOZORDER,
    SendMessageW, SetWindowLongPtrW, SetWindowPos, ShowWindow, WINDOW_STYLE, WM_APP,
    WM_DISPLAYCHANGE, WM_ENTERSIZEMOVE, WM_EXITSIZEMOVE, WM_MOVING, WM_NCDESTROY, WM_NCHITTEST,
    WM_SETTINGCHANGE, WM_SIZING, WS_EX_APPWINDOW, WS_EX_TOOLWINDOW, WS_EX_TOPMOST, WS_MAXIMIZEBOX,
    WS_MINIMIZEBOX, WS_POPUP,
};
use windows::core::{BOOL, PCWSTR, PWSTR, w};

use crate::types::WindowRef;

/// Where the panel is held.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Hold {
    /// At the left edge of a screen.
    Left,
    /// At the right edge.
    Right,
    /// Anywhere.
    Free,
}

/// The panel's place in screen pixels: left, top, right, bottom of what is seen of it.
pub type Place = (i32, i32, i32, i32);

/// What became of the panel.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Event {
    /// The user let it go here, at an edge or not.
    Moved(Hold, Place),
    /// The user made it this size.
    Sized(Place),
    /// The screens or the taskbar changed: it has to be placed again.
    Rearranged,
    /// The desktop picture may be another.
    Picture,
}

type Tell = Box<dyn Fn(Event) + Send>;
static TELL: Mutex<Option<Tell>> = Mutex::new(None);

/// The message Windows tells an appbar things with.
const NOTE: u32 = WM_APP + 0x3A7;
const SUBCLASS: usize = 0xA4CE;
/// How near an edge (at 100%) the pointer lets it go for it to stay there.
const NEAR: i32 = 28;

thread_local! {
    /// The edge it holds, which Windows keeps free for it.
    static HELD: Cell<Hold> = const { Cell::new(Hold::Free) };
    static LISTED: Cell<bool> = const { Cell::new(false) };
    /// While the user drags it: whether by an edge, or as a whole.
    static DRAG: Cell<Option<bool>> = const { Cell::new(None) };
    /// The place it was put last. Asking for the same again tells Windows nothing.
    static PUT: Cell<Option<(Hold, Place)>> = const { Cell::new(None) };
    /// How much of it lies past the left and the right edge of the screens, out of sight: at an
    /// edge only the corners away from it are round.
    static PAST: Cell<(i32, i32)> = const { Cell::new((0, 0)) };
    /// The control that says names beside it, once made.
    static TIP: Cell<Option<isize>> = const { Cell::new(None) };
}

fn hwnd(window: WindowRef) -> HWND {
    HWND(window.raw() as *mut c_void)
}
fn tell(event: Event) {
    if let Some(tell) = &*TELL.lock().unwrap_or_else(PoisonError::into_inner) {
        tell(event);
    }
}
fn bar(h: HWND) -> APPBARDATA {
    APPBARDATA {
        cbSize: u32::try_from(size_of::<APPBARDATA>()).unwrap_or_default(),
        hWnd: h,
        uCallbackMessage: NOTE,
        ..Default::default()
    }
}
/// The whole screen at a point, and the part of it windows use.
fn screen_at(x: i32, y: i32) -> (RECT, RECT) {
    let mut info = MONITORINFO {
        cbSize: u32::try_from(size_of::<MONITORINFO>()).unwrap_or_default(),
        ..Default::default()
    };
    // SAFETY: `info` is a local of the size it says.
    unsafe {
        let monitor = MonitorFromPoint(POINT { x, y }, MONITOR_DEFAULTTONEAREST);
        let _ = GetMonitorInfoW(monitor, &raw mut info);
    }
    (info.rcMonitor, info.rcWork)
}
/// The window's rectangle, and what is seen of it: Windows counts the invisible borders that
/// resize it as the window.
fn rects(h: HWND) -> (RECT, RECT) {
    let (mut all, mut seen) = (RECT::default(), RECT::default());
    // SAFETY: both are locals; the size is that of `seen`.
    unsafe {
        let _ = GetWindowRect(h, &raw mut all);
        let got = DwmGetWindowAttribute(
            h,
            DWMWA_EXTENDED_FRAME_BOUNDS,
            (&raw mut seen).cast(),
            u32::try_from(size_of::<RECT>()).unwrap_or_default(),
        );
        if got.is_err() || seen.right <= seen.left {
            seen = all;
        }
    }
    (all, seen)
}
/// What is seen of the window on the screen.
fn body(h: HWND) -> RECT {
    let (mut r, (left, right)) = (rects(h).1, PAST.get());
    r.left += left;
    r.right -= right;
    r
}
/// How much of the window lies past the left and the right edge of the screens, in its pixels.
pub fn past() -> (i32, i32) {
    PAST.get()
}
/// Where the panel is on the screen now.
pub fn seen(window: WindowRef) -> Place {
    place_of(body(hwnd(window)))
}
/// Whether no screen shows this point.
fn nowhere(x: i32, y: i32) -> bool {
    // SAFETY: only reads.
    unsafe { MonitorFromPoint(POINT { x, y }, MONITOR_DEFAULTTONULL) }.is_invalid()
}
const fn place_of(r: RECT) -> Place {
    (r.left, r.top, r.right, r.bottom)
}

/// Makes the window the panel's: over the others, off the taskbar, and never maximized by a drag
/// to an edge. `told` hears of what the user does to it, on the UI thread.
pub fn prepare(window: WindowRef, told: impl Fn(Event) + Send + 'static) {
    let h = hwnd(window);
    *TELL.lock().unwrap_or_else(PoisonError::into_inner) = Some(Box::new(told));
    PUT.set(None);
    HELD.set(Hold::Free);
    LISTED.set(false);
    PAST.set((0, 0));
    // SAFETY: the app's own window, on its thread; `none` is a local of the size given.
    unsafe {
        // It draws its own rim.
        let none = DWMWA_COLOR_NONE;
        let _ = DwmSetWindowAttribute(
            h,
            DWMWA_BORDER_COLOR,
            (&raw const none).cast(),
            u32::try_from(size_of_val(&none)).unwrap_or_default(),
        );
        // The taskbar drops its button only as the window is hidden.
        let _ = ShowWindow(h, SW_HIDE);
        let ex = GetWindowLongPtrW(h, GWL_EXSTYLE) as u32;
        let ex = (ex | WS_EX_TOOLWINDOW.0 | WS_EX_TOPMOST.0) & !WS_EX_APPWINDOW.0;
        SetWindowLongPtrW(h, GWL_EXSTYLE, ex as isize);
        let style = GetWindowLongPtrW(h, GWL_STYLE) as u32;
        let style = style & !(WS_MAXIMIZEBOX.0 | WS_MINIMIZEBOX.0);
        SetWindowLongPtrW(h, GWL_STYLE, style as isize);
        let _ = SetWindowSubclass(h, Some(proc), SUBCLASS, 0);
        let _ = SetWindowPos(
            h,
            Some(HWND_TOPMOST),
            0,
            0,
            0,
            0,
            SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_FRAMECHANGED,
        );
    }
}

/// Shows the prepared window without taking the keyboard.
pub fn show(window: WindowRef) {
    // SAFETY: the app's own window, on its thread.
    unsafe {
        let _ = ShowWindow(hwnd(window), SW_SHOWNOACTIVATE);
    }
}

/// How many screen pixels a unit of the interface is where the window is.
pub fn scale(window: WindowRef) -> f32 {
    // SAFETY: only reads.
    let dpi = unsafe { GetDpiForWindow(hwnd(window)) };
    if dpi == 0 { 1. } else { dpi as f32 / 96. }
}

/// Puts the panel, `width` pixels wide, at an edge of the screen `near` is on, or at `near` itself
/// when it is free. Returns where it is now.
pub fn put(window: WindowRef, hold: Hold, near: Place, width: i32) -> Place {
    let h = hwnd(window);
    let (cx, cy) = (i32::midpoint(near.0, near.2), i32::midpoint(near.1, near.3));
    let (whole, work) = screen_at(cx, cy);
    let want = if hold == Hold::Free {
        let_go(h);
        // Always where it can be reached, also when the screen it was on is gone.
        let high = (near.3 - near.1).clamp(120, (work.bottom - work.top).max(120));
        let left = near.0.clamp(work.left, (work.right - width).max(work.left));
        let top = near.1.clamp(work.top, (work.bottom - high).max(work.top));
        (left, top, left + width, top + high)
    } else {
        let mut data = bar(h);
        // SAFETY: `data` is a local that outlives the calls.
        unsafe {
            if !LISTED.get() {
                LISTED.set(SHAppBarMessage(ABM_NEW, &raw mut data) != 0);
            }
            data.uEdge = if hold == Hold::Left {
                ABE_LEFT
            } else {
                ABE_RIGHT
            };
            data.rc = whole;
            if hold == Hold::Left {
                data.rc.right = whole.left + width;
            } else {
                data.rc.left = whole.right - width;
            }
            // Above or below the taskbar and any other bar.
            SHAppBarMessage(ABM_QUERYPOS, &raw mut data);
            if hold == Hold::Left {
                data.rc.right = data.rc.left + width;
            } else {
                data.rc.left = data.rc.right - width;
            }
            if PUT.get() != Some((hold, place_of(data.rc))) {
                SHAppBarMessage(ABM_SETPOS, &raw mut data);
            }
        }
        place_of(data.rc)
    };
    PUT.set(Some((hold, want)));
    HELD.set(hold);
    // Windows rounds all corners or none: those at the edge go past it, where no screen is.
    let (middle, more) = (i32::midpoint(want.1, want.3), width_past(h));
    let past = match hold {
        Hold::Left if want.0 == whole.left && nowhere(want.0 - 1, middle) => (more, 0),
        Hold::Right if want.2 == whole.right && nowhere(want.2, middle) => (0, more),
        _ => (0, 0),
    };
    PAST.set(past);
    let corner = if hold == Hold::Free || past != (0, 0) {
        DWMWCP_ROUND
    } else {
        DWMWCP_DONOTROUND
    };
    // SAFETY: the app's own window, on its thread; `corner` is a local of the size given.
    unsafe {
        let _ = DwmSetWindowAttribute(
            h,
            DWMWA_WINDOW_CORNER_PREFERENCE,
            (&raw const corner).cast(),
            u32::try_from(size_of_val(&corner)).unwrap_or_default(),
        );
        // Twice: on a screen of another scale the invisible borders change with the first move.
        for _ in 0..2 {
            let (all, seen) = rects(h);
            let (l, t) = (seen.left - all.left, seen.top - all.top);
            let (r, b) = (all.right - seen.right, all.bottom - seen.bottom);
            let _ = SetWindowPos(
                h,
                None,
                want.0 - l - past.0,
                want.1 - t,
                want.2 - want.0 + l + r + past.0 + past.1,
                want.3 - want.1 + t + b,
                SWP_NOZORDER | SWP_NOACTIVATE,
            );
        }
    }
    want
}

/// Takes the app's own maximized windows out from under the panel. Windows does it as the edge is
/// taken, but one that is being opened meanwhile can keep the size it was given before.
pub fn uncover(window: WindowRef) {
    if HELD.get() == Hold::Free {
        return;
    }
    let panel = place_of(body(hwnd(window)));
    // SAFETY: only this thread's windows, told in `beside`; `panel` outlives the call.
    unsafe {
        let _ = EnumThreadWindows(
            GetCurrentThreadId(),
            Some(beside),
            LPARAM(&raw const panel as isize),
        );
    }
}
unsafe extern "system" fn beside(h: HWND, panel: LPARAM) -> BOOL {
    // SAFETY: the place `uncover` passes, which waits for this.
    let panel = unsafe { *(panel.0 as *const Place) };
    let seen = rects(h).1;
    // SAFETY: a window of this thread.
    unsafe {
        let under = seen.left < panel.2
            && seen.right > panel.0
            && seen.top < panel.3
            && seen.bottom > panel.1;
        if under && IsZoomed(h).as_bool() && IsWindowVisible(h).as_bool() {
            let (_, work) = screen_at(
                i32::midpoint(seen.left, seen.right),
                i32::midpoint(seen.top, seen.bottom),
            );
            let dpi = GetDpiForWindow(h);
            // The borders of a maximized window are past the edges.
            let b = GetSystemMetricsForDpi(SM_CXFRAME, dpi)
                + GetSystemMetricsForDpi(SM_CXPADDEDBORDER, dpi);
            let _ = SetWindowPos(
                h,
                None,
                work.left - b,
                work.top - b,
                work.right - work.left + 2 * b,
                work.bottom - work.top + 2 * b,
                SWP_NOZORDER | SWP_NOACTIVATE,
            );
        }
    }
    TRUE
}

/// How far past the edge the corners there go.
fn width_past(h: HWND) -> i32 {
    // SAFETY: only reads.
    12 * i32::try_from(unsafe { GetDpiForWindow(h) }).unwrap_or(96) / 96
}

/// Gives the edge back to the other windows.
fn let_go(h: HWND) {
    if LISTED.replace(false) {
        let mut data = bar(h);
        // SAFETY: `data` is a local that outlives the call.
        unsafe { SHAppBarMessage(ABM_REMOVE, &raw mut data) };
    }
    HELD.set(Hold::Free);
    PUT.set(None);
}

unsafe extern "system" fn proc(
    h: HWND,
    msg: u32,
    wp: WPARAM,
    lp: LPARAM,
    _: usize,
    _: usize,
) -> LRESULT {
    // SAFETY: the arguments are those Windows called with.
    let next = || unsafe { DefSubclassProc(h, msg, wp, lp) };
    match msg {
        WM_NCHITTEST => {
            let hit = next();
            let at = u32::try_from(hit.0).unwrap_or(HTCLIENT);
            // At an edge only the side away from it is dragged.
            let keep = match HELD.get() {
                Hold::Free => None,
                Hold::Left => Some(HTRIGHT),
                Hold::Right => Some(HTLEFT),
            };
            let border = matches!(
                at,
                HTLEFT
                    | HTRIGHT
                    | HTTOP
                    | HTBOTTOM
                    | HTTOPLEFT
                    | HTTOPRIGHT
                    | HTBOTTOMLEFT
                    | HTBOTTOMRIGHT
            );
            // The grip begins at the very top, over most of the border there.
            let grip = at == HTTOP && {
                let y = (lp.0 >> 16) as i16;
                // SAFETY: only reads.
                let dpi = i32::try_from(unsafe { GetDpiForWindow(h) }).unwrap_or(96);
                keep.is_some() || i32::from(y) >= body(h).top + 3 * dpi / 96
            };
            match keep {
                _ if grip => LRESULT(HTCAPTION as isize),
                Some(side) if border && at != side => LRESULT(HTCLIENT as isize),
                _ => hit,
            }
        }
        WM_ENTERSIZEMOVE => {
            DRAG.set(None);
            next()
        }
        WM_MOVING => {
            DRAG.set(Some(false));
            next()
        }
        WM_SIZING => {
            DRAG.set(Some(true));
            next()
        }
        WM_EXITSIZEMOVE => {
            let done = next();
            match DRAG.take() {
                Some(true) => tell(Event::Sized(place_of(body(h)))),
                Some(false) => tell(moved(h)),
                None => {}
            }
            done
        }
        NOTE => {
            match u32::try_from(wp.0).unwrap_or_default() {
                ABN_POSCHANGED => tell(Event::Rearranged),
                // Something fills the screen (a film, a presentation): it goes over the panel.
                ABN_FULLSCREENAPP => {
                    let after = if lp.0 != 0 { HWND_BOTTOM } else { HWND_TOPMOST };
                    // SAFETY: the app's own window, on its thread.
                    unsafe {
                        let _ = SetWindowPos(
                            h,
                            Some(after),
                            0,
                            0,
                            0,
                            0,
                            SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE,
                        );
                    }
                }
                _ => {}
            }
            LRESULT(0)
        }
        // The pointer left the panel: nothing in it is pointed at.
        WM_MOUSELEAVE => {
            hide_tip();
            next()
        }
        WM_DISPLAYCHANGE => {
            let done = next();
            PUT.set(None);
            tell(Event::Rearranged);
            done
        }
        WM_NCDESTROY => {
            let_go(h);
            hide_tip();
            TIP.take();
            // SAFETY: the subclass set in `prepare`.
            unsafe {
                let _ = RemoveWindowSubclass(h, Some(proc), SUBCLASS);
            }
            next()
        }
        // What is behind is looked up anyway: other settings tell little for nothing.
        WM_SETTINGCHANGE if wp.0 == 0 || wp.0 == SPI_SETDESKWALLPAPER.0 as usize => {
            tell(Event::Picture);
            next()
        }
        // Explorer started again and knows of no bars.
        _ if msg == restarted() => {
            LISTED.set(false);
            PUT.set(None);
            tell(Event::Rearranged);
            next()
        }
        _ => next(),
    }
}
fn restarted() -> u32 {
    static MSG: std::sync::OnceLock<u32> = std::sync::OnceLock::new();
    // SAFETY: a constant string.
    *MSG.get_or_init(|| unsafe { RegisterWindowMessageW(w!("TaskbarCreated")) })
}

/// Where the user let the panel go: at an edge if the pointer or the panel is at one.
fn moved(h: HWND) -> Event {
    let seen = body(h);
    let mut p = POINT::default();
    // SAFETY: `p` is a local; the rest only reads.
    let dpi = unsafe {
        let _ = GetCursorPos(&raw mut p);
        GetDpiForWindow(h)
    };
    let near = NEAR * i32::try_from(dpi).unwrap_or(96) / 96;
    let (whole, work) = screen_at(p.x, p.y);
    let hold = edge(p.x, (seen.left, seen.right), (whole, work), near);
    // The screen is the pointer's, also where the panel reaches over to another.
    let (w, high) = (seen.right - seen.left, seen.bottom - seen.top);
    let at = if hold == Hold::Free {
        place_of(seen)
    } else {
        (p.x - w / 2, seen.top, p.x + w / 2, seen.top + high)
    };
    Event::Moved(hold, at)
}
fn edge(x: i32, (left, right): (i32, i32), (whole, work): (RECT, RECT), near: i32) -> Hold {
    if x <= whole.left + near || left <= work.left && x < i32::midpoint(whole.left, whole.right) {
        Hold::Left
    } else if x >= whole.right - 1 - near
        || right >= work.right && x > i32::midpoint(whole.left, whole.right)
    {
        Hold::Right
    } else {
        Hold::Free
    }
}

/// Says `text` beside the panel at the pointer's height: a column of icons has no room for it.
pub fn show_tip(window: WindowRef, text: &str, dark: bool) {
    let h = hwnd(window);
    let mut p = POINT::default();
    let seen = body(h);
    // SAFETY: `p` is a local.
    let over = unsafe { GetCursorPos(&raw mut p) }.is_ok()
        && (seen.left..seen.right).contains(&p.x)
        && (seen.top..seen.bottom).contains(&p.y);
    // It left while the words were on their way.
    if !over {
        return;
    }
    let mut words = arke_core::wide(text);
    let mut tool = TTTOOLINFOW {
        cbSize: u32::try_from(size_of::<TTTOOLINFOW>()).unwrap_or_default(),
        uFlags: TTF_TRACK | TTF_ABSOLUTE,
        hwnd: h,
        uId: 1,
        lpszText: PWSTR(words.as_mut_ptr()),
        ..Default::default()
    };
    let info = LPARAM(&raw mut tool as isize);
    // SAFETY: the control copies the text during each call; `tool` and `words` outlive them.
    unsafe {
        let made = TIP.get();
        let tip = match made {
            Some(tip) => HWND(tip as *mut c_void),
            None => {
                let style = WS_POPUP | WINDOW_STYLE(TTS_ALWAYSTIP | TTS_NOPREFIX);
                let Ok(tip) = CreateWindowExW(
                    WS_EX_TOPMOST,
                    TOOLTIPS_CLASSW,
                    PCWSTR::null(),
                    style,
                    0,
                    0,
                    0,
                    0,
                    Some(h),
                    None,
                    None,
                    None,
                ) else {
                    return;
                };
                SendMessageW(tip, TTM_SETMAXTIPWIDTH, None, Some(LPARAM(480)));
                SendMessageW(tip, TTM_ADDTOOLW, None, Some(info));
                TIP.set(Some(tip.0 as isize));
                tip
            }
        };
        let theme = if dark {
            w!("DarkMode_Explorer")
        } else {
            w!("Explorer")
        };
        let _ = SetWindowTheme(tip, theme, PCWSTR::null());
        SendMessageW(tip, TTM_UPDATETIPTEXTW, None, Some(info));
        let (whole, _) = screen_at(p.x, p.y);
        // To the side with more room, clear of the panel.
        let right = whole.right - seen.right >= seen.left - whole.left;
        let gap = 6 * i32::try_from(GetDpiForWindow(h)).unwrap_or(96) / 96;
        let place = |x: i32| {
            let y = p.y - gap * 2;
            LPARAM(((y as u16 as isize) << 16) | x as u16 as isize)
        };
        SendMessageW(tip, TTM_TRACKPOSITION, None, Some(place(seen.right + gap)));
        SendMessageW(tip, TTM_TRACKACTIVATE, Some(WPARAM(1)), Some(info));
        if !right {
            let mut own = RECT::default();
            let _ = GetWindowRect(tip, &raw mut own);
            let x = seen.left - gap - (own.right - own.left);
            SendMessageW(tip, TTM_TRACKPOSITION, None, Some(place(x)));
        }
    }
}
/// Takes the words beside the panel away.
pub fn hide_tip() {
    let Some(tip) = TIP.get() else { return };
    let tip = HWND(tip as *mut c_void);
    // SAFETY: the control made in `show_tip`, on this thread; gone, the calls fail harmlessly.
    // `tool` is a local that outlives the call.
    unsafe {
        let mut tool = TTTOOLINFOW {
            cbSize: u32::try_from(size_of::<TTTOOLINFOW>()).unwrap_or_default(),
            hwnd: GetWindow(tip, GW_OWNER).unwrap_or_default(),
            uId: 1,
            ..Default::default()
        };
        // Only hidden, it still counts as shown and comes back by itself.
        let info = LPARAM(&raw mut tool as isize);
        SendMessageW(tip, TTM_TRACKACTIVATE, Some(WPARAM(0)), Some(info));
        let _ = ShowWindow(tip, SW_HIDE);
    }
}

/// The mean color of the desktop picture under `at`, each part from 0 to 1. Reads the picture's
/// file: not for the UI thread.
pub fn behind(at: Place) -> Option<[f32; 3]> {
    let (x, y) = (i32::midpoint(at.0, at.2), i32::midpoint(at.1, at.3));
    let screen = screen_at(x, y).0;
    // SAFETY: COM is started for this thread and ended again only if this started it.
    let started = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) }.is_ok();
    let picture = picture_at(x, y);
    if started {
        // SAFETY: pairs with the start above; nothing of COM is kept.
        unsafe { CoUninitialize() };
    }
    match picture.ok()? {
        Picture::File(path) => mean_under(&small(&path)?, screen, at),
        Picture::Color(c) => Some(c),
    }
}
enum Picture {
    File(PathBuf),
    Color([f32; 3]),
}
fn picture_at(x: i32, y: i32) -> windows::core::Result<Picture> {
    let take = |p: PWSTR| {
        // SAFETY: a string Windows made for the caller, freed once.
        unsafe {
            let text = p.to_string().unwrap_or_default();
            CoTaskMemFree(Some(p.0.cast()));
            text
        }
    };
    // SAFETY: plain calls of the object made here; the strings are freed in `take`.
    unsafe {
        let desktop: IDesktopWallpaper = CoCreateInstance(&DesktopWallpaper, None, CLSCTX_ALL)?;
        let mut path = String::new();
        for i in 0..desktop.GetMonitorDevicePathCount()? {
            let id = take(desktop.GetMonitorDevicePathAt(i)?);
            let id = arke_core::wide(&id);
            let id = PCWSTR(id.as_ptr());
            let r = desktop.GetMonitorRECT(id).unwrap_or_default();
            if (r.left..r.right).contains(&x) && (r.top..r.bottom).contains(&y) {
                path = desktop.GetWallpaper(id).map(take).unwrap_or_default();
                break;
            }
        }
        if path.is_empty() {
            path = desktop
                .GetWallpaper(PCWSTR::null())
                .map(take)
                .unwrap_or_default();
        }
        if !path.is_empty() {
            return Ok(Picture::File(path.into()));
        }
        let c = desktop.GetBackgroundColor()?.0;
        let part = |shift: u32| (c >> shift & 0xFF) as f32 / 255.;
        Ok(Picture::Color([part(0), part(8), part(16)]))
    }
}
/// The picture made small, kept until the file is another.
fn small(path: &Path) -> Option<RgbImage> {
    type Kept = (PathBuf, Option<std::time::SystemTime>, RgbImage);
    static KEPT: Mutex<Option<Kept>> = Mutex::new(None);
    let changed = std::fs::metadata(path).ok()?.modified().ok();
    let mut kept = KEPT.lock().unwrap_or_else(PoisonError::into_inner);
    if let Some((p, t, image)) = &*kept
        && p == path
        && *t == changed
    {
        return Some(image.clone());
    }
    let image = image::ImageReader::open(path)
        .ok()?
        .with_guessed_format()
        .ok()?
        .decode()
        .ok()?
        .thumbnail(480, 480)
        .to_rgb8();
    *kept = Some((path.to_owned(), changed, image.clone()));
    Some(image)
}
/// The mean of what `at` covers of `image`, which fills `screen` cut at the longer sides.
fn mean_under(image: &RgbImage, screen: RECT, at: Place) -> Option<[f32; 3]> {
    let (sw, sh) = (
        (screen.right - screen.left) as f32,
        (screen.bottom - screen.top) as f32,
    );
    let (iw, ih) = (image.width() as f32, image.height() as f32);
    if sw <= 0. || sh <= 0. || iw <= 0. || ih <= 0. {
        return None;
    }
    let k = (sw / iw).max(sh / ih);
    let (dx, dy) = ((iw - sw / k) / 2., (ih - sh / k) / 2.);
    let x = |v: i32| (v - screen.left) as f32 / k + dx;
    let y = |v: i32| (v - screen.top) as f32 / k + dy;
    let span = |a: f32, b: f32, n: u32| {
        let a = (a.max(0.) as u32).min(n - 1);
        a..(b.ceil().max(0.) as u32).clamp(a + 1, n)
    };
    let (mut sum, mut n) = ([0f32; 3], 0f32);
    for py in span(y(at.1), y(at.3), image.height()) {
        for px in span(x(at.0), x(at.2), image.width()) {
            for (s, v) in sum.iter_mut().zip(image.get_pixel(px, py).0) {
                *s += f32::from(v) / 255.;
            }
            n += 1.;
        }
    }
    Some(sum.map(|s| s / n))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Only the part of the picture under the panel counts, cut as Windows fills the screen.
    #[test]
    fn what_is_behind_is_the_picture_there() {
        // Twice as wide as the screen: its outer quarters are cut off.
        let image = RgbImage::from_fn(80, 20, |x, _| {
            image::Rgb(if x < 40 { [255; 3] } else { [0; 3] })
        });
        let screen = RECT {
            left: 100,
            top: 0,
            right: 500,
            bottom: 200,
        };
        let mean = |left, right| mean_under(&image, screen, (left, 0, right, 200));
        assert_eq!(mean(100, 200), Some([1.; 3]));
        assert_eq!(mean(400, 500), Some([0.; 3]));
        assert_eq!(mean(200, 400), Some([0.5; 3]));
    }

    /// Let go at an edge of the screen the pointer is on it stays there; anywhere else it floats.
    #[test]
    fn it_holds_the_edge_it_is_let_go_at() {
        let r = |left, right| RECT {
            left,
            top: 0,
            right,
            bottom: 1080,
        };
        // The second screen, to the left of the first.
        let second = (r(-1920, 0), r(-1920, 0));
        let at = |x, l, w| edge(x, (l, l + w), second, 28);
        assert_eq!(at(-1915, -1940, 240), Hold::Left);
        assert_eq!(at(-1800, -1920, 240), Hold::Left);
        assert_eq!(at(-10, -120, 240), Hold::Right);
        assert_eq!(at(-900, -1020, 240), Hold::Free);
        // Wide enough to reach the far edge from the middle, it still goes by the pointer.
        assert_eq!(at(-1000, -1100, 1100), Hold::Free);
    }
}
