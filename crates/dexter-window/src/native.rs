//! One Win32 window on one UI thread. All callbacks are synchronous. Only
//! the adapter holds native handles. No Rust pointers are stored in HWNDs.
use super::{Host, LINE, rehearsal};
use std::{
    cell::RefCell,
    ffi::OsString,
    os::windows::ffi::OsStringExt,
    path::PathBuf,
    ptr::{null, null_mut},
};
use windows_sys::{
    Win32::{
        Foundation::*,
        Graphics::Gdi::*,
        System::LibraryLoader::GetModuleHandleW,
        UI::{Controls::Dialogs::*, HiDpi::*, Input::KeyboardAndMouse::*, WindowsAndMessaging::*},
    },
    core::w,
};

thread_local! {
    static STATE: RefCell<Option<Host>> = const {RefCell::new(None)};
}

fn host<T>(f: impl FnOnce(&mut Host) -> T) -> T {
    STATE.with_borrow_mut(|cell| f(cell.as_mut().expect("window lifetime")))
}

use super::{
    fonts,
    history::{History, Step},
    privacy::Totals,
    web,
};
use std::sync::mpsc::{self, Receiver};
use url::Url;
use windows_sys::Win32::UI::Controls::{EM_SETCUEBANNER, EM_SETLIMITTEXT, EM_SETSEL};

const BAR: i32 = 38;
const ADDRESS: i32 = 101;
const GO: usize = 102;
const BACK: usize = 103;
const DONE: u32 = WM_APP + 9;
type Reply = Result<(Url, String), String>;
#[derive(Default)]
struct Browser {
    history: History,
    pending: Option<(Receiver<Reply>, Step)>,
}
thread_local! {
    // Session privacy counters survive local document changes.
    static PRIVACY: RefCell<Totals> = RefCell::default();
}
thread_local! {static WEB:RefCell<Browser>=RefCell::default();}

fn current() -> Option<Url> {
    WEB.with_borrow(|b| b.history.current.clone())
}
// Resolve an address with the privacy rules and count what they removed.
fn navigate(input: &str) -> Result<Url, String> {
    match web::navigate(input) {
        Ok((url, report)) => {
            PRIVACY.with_borrow_mut(|p| p.add(report));
            Ok(url)
        }
        Err(e) => {
            if e.starts_with("Blocked") {
                PRIVACY.with_borrow_mut(|p| p.blocked = p.blocked.saturating_add(1));
            }
            Err(e)
        }
    }
}

fn controls(hwnd: HWND) -> Result<(), String> {
    // SAFETY: child controls belong to the parent. The small integer menu
    // handles are control identifiers. All text is static UTF-16.
    unsafe {
        for (kind, label, id, extra, ex) in [
            (w!("BUTTON"), w!("Back"), BACK, 0, 0),
            (w!("BUTTON"), w!("Fwd"), FORWARD, 0, 0),
            (
                w!("EDIT"),
                w!(""),
                ADDRESS as usize,
                ES_AUTOHSCROLL as u32,
                WS_EX_CLIENTEDGE,
            ),
            (w!("BUTTON"), w!("Go"), GO, 0, 0),
        ] {
            let child = CreateWindowExW(
                ex,
                kind,
                label,
                WS_CHILD | WS_VISIBLE | WS_TABSTOP | extra,
                0,
                0,
                0,
                0,
                hwnd,
                id as HMENU,
                GetModuleHandleW(null()),
                null(),
            );
            if child.is_null() {
                return Err("Could not create the address bar".into());
            }
            SendMessageW(
                child,
                WM_SETFONT,
                GetStockObject(DEFAULT_GUI_FONT) as usize,
                1,
            );
        }
        SendMessageW(GetDlgItem(hwnd, ADDRESS), EM_SETLIMITTEXT, 4096, 0);
        SendMessageW(
            GetDlgItem(hwnd, ADDRESS),
            EM_SETCUEBANNER,
            1,
            w!("HTTPS address, or find: text  (trackers blocked, no cookies)").cast::<u16>()
                as isize,
        );
        let mut r = RECT::default();
        GetClientRect(hwnd, &mut r);
        move_controls(hwnd, r.right);
    }
    Ok(())
}
fn move_controls(hwnd: HWND, width: i32) {
    // SAFETY: only moves controls attached to this window.
    unsafe {
        let input = GetDlgItem(hwnd, ADDRESS);
        if !input.is_null() {
            MoveWindow(GetDlgItem(hwnd, BACK as i32), 5, 5, 46, 28, 1);
            MoveWindow(GetDlgItem(hwnd, FORWARD as i32), 54, 5, 40, 28, 1);
            MoveWindow(input, 99, 6, (width - 158).max(1), 26, 1);
            MoveWindow(GetDlgItem(hwnd, GO as i32), width - 54, 5, 49, 28, 1);
        }
    }
}
const JS_TIMER: usize = 117;
fn schedule(hwnd: HWND) {
    // SAFETY: the window is live on this UI thread. No callback pointer is
    // stored. A stale WM_TIMER always rechecks the current session deadline.
    let delay = host(|h| h.delay());
    unsafe {
        KillTimer(hwnd, JS_TIMER);
        if let Some(ms) = delay
            && SetTimer(hwnd, JS_TIMER, ms, None) == 0
        {
            message(hwnd, "Could not schedule the local JavaScript timer.");
        }
    }
}
fn reset_bar(hwnd: HWND) {
    schedule(hwnd);
    let url = current();
    let value = url.as_ref().map_or("", Url::as_str);
    // SAFETY: The edit control copies its text. No state borrow crosses dispatch.
    unsafe {
        SetWindowTextW(GetDlgItem(hwnd, ADDRESS), wide(value).as_ptr());
    }
    title(hwnd);
}
fn go(hwnd: HWND) -> Result<(), String> {
    let mut buf = [0u16; 4097];
    // SAFETY: capacity includes the terminating NUL.
    let n = unsafe {
        GetWindowTextW(
            GetDlgItem(hwnd, ADDRESS),
            buf.as_mut_ptr(),
            buf.len() as i32,
        )
    };
    let text = String::from_utf16_lossy(&buf[..n as usize]);
    if let Some(query) = text.trim_start().strip_prefix("find:") {
        host(|h| h.find(query.trim()));
        reset_bar(hwnd);
        title_find(hwnd);
        invalidate(hwnd);
        return Ok(());
    }
    start(hwnd, navigate(&text)?, Step::New)
}
fn start(hwnd: HWND, u: Url, back: Step) -> Result<(), String> {
    if WEB.with_borrow(|b| b.pending.is_some()) {
        return Err("A request is already loading.".into());
    }
    let (tx, rx) = mpsc::sync_channel(1);
    let handle = hwnd as usize;
    let caption = wide(&format!(
        "Loading {} ... | Dexter Reader",
        u.domain().unwrap_or("")
    ));
    std::thread::Builder::new()
        .name("reader".into())
        .spawn(move || {
            if tx.send(web::isolated(&u)).is_ok() {
                // SAFETY: no pointers in posted message. Data goes over the channel.
                unsafe {
                    PostMessageW(handle as HWND, DONE, 0, 0);
                }
            }
        })
        .map_err(|e| e.to_string())?;
    WEB.with_borrow_mut(|b| b.pending = Some((rx, back)));
    // SAFETY: dispatch happens on the window's UI thread.
    unsafe {
        SetFocus(hwnd);
        SetWindowTextW(hwnd, caption.as_ptr());
    }
    Ok(())
}
fn complete(hwnd: HWND) -> Result<(), String> {
    let response = WEB.with_borrow_mut(|b| {
        let (rx, back) = b.pending.as_ref()?;
        let data = match rx.try_recv() {
            Ok(r) => r,
            Err(mpsc::TryRecvError::Empty) => return None,
            Err(_) => Err("Reader exited unexpectedly".into()),
        };
        let back = *back;
        b.pending = None;
        Some((data, back))
    });
    let Some((response, back)) = response else {
        return Ok(());
    };
    let (url, body) = response?;
    let page = fonts::page(web::display(&body)?);
    host(|h| {
        h.path = None;
        h.js = None;
        h.search = None;
        h.view.replace(page);
        h.pixels.clear();
        h.error = None;
    });
    WEB.with_borrow_mut(|b| b.history.commit(back, url));
    PRIVACY.with_borrow_mut(|p| p.documents = p.documents.saturating_add(1));
    reset_bar(hwnd);
    invalidate(hwnd);
    Ok(())
}
fn follow(hwnd: HWND, lp: LPARAM) -> Result<(), String> {
    let (x, y) = (i32::from(lp as i16), i32::from((lp >> 16) as i16) - BAR);
    if y < 0 {
        return Ok(());
    }
    let Some(base) = current() else {
        let changed = host(|h| h.click(x, y))?;
        schedule(hwnd);
        if changed {
            refresh(hwnd)
        }
        return Ok(());
    };
    let href = host(|h| web::link(h.view.page(), x, y, h.view.scroll_y()).map(str::to_owned));
    if let Some(link) = href {
        let target = base.join(&link).map_err(|_| "Invalid link")?;
        start(hwnd, navigate(target.as_str())?, Step::New)?;
    }
    Ok(())
}

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain([0]).collect()
}

pub(super) fn message(hwnd: HWND, s: &str) {
    // Unattended runs, such as CI self-tests, must never block on a dialog.
    if std::env::var_os("DEXTER_NO_DIALOGS").is_some() {
        eprintln!("{s}");
        return;
    }
    // SAFETY: caller passes the owning window or null. Text lives for the modal call.
    unsafe {
        MessageBoxW(hwnd, wide(s).as_ptr(), w!("Dexter Engine"), MB_OK);
    }
}

const OPEN: usize = 1;
const RELOAD: usize = 2;
const SAMPLE: usize = 3;
const INFO: usize = 4;
const DEMO: usize = 5;
const RUN: usize = 6;
const FORWARD: usize = 7;
const FIND: usize = 8;
const FIND_NEXT: usize = 9;
const FIND_PREVIOUS: usize = 10;

fn title_find(hwnd: HWND) {
    let text = host(|h| match h.find_status() {
        Some((i, n, q)) if n > 0 => format!(
            "Find \u{201c}{q}\u{201d}  {i} of {n}  |  F3 next, Shift+F3 previous, Esc clears"
        ),
        Some((_, _, q)) => format!("Find \u{201c}{q}\u{201d}  no matches"),
        None => String::new(),
    });
    if text.is_empty() {
        title(hwnd);
        return;
    }
    // SAFETY: Win32 copies the temporary string synchronously.
    unsafe {
        SetWindowTextW(hwnd, wide(&format!("{text}  |  Dexter")).as_ptr());
    }
}

fn choose(hwnd: HWND) -> Result<Option<PathBuf>, String> {
    let mut file = vec![0u16; 32768];
    let mut dialog = OPENFILENAMEW {
        lStructSize: size_of::<OPENFILENAMEW>() as u32,
        hwndOwner: hwnd,
        lpstrFilter: w!("HTML files\0*.html;*.htm\0\0"),
        lpstrFile: file.as_mut_ptr(),
        nMaxFile: file.len() as u32,
        Flags: OFN_FILEMUSTEXIST | OFN_PATHMUSTEXIST | OFN_NOCHANGEDIR | OFN_HIDEREADONLY,
        ..Default::default()
    };
    // SAFETY: The dialog owns no buffers. Both pointers are valid for
    // the synchronous call, and no RefCell borrow spans a modal loop.
    unsafe {
        if GetOpenFileNameW(&mut dialog) == 0 {
            let err = CommDlgExtendedError();
            return if err == 0 {
                Ok(None)
            } else {
                Err(format!("File dialog error {err}"))
            };
        }
    }
    let n = file
        .iter()
        .position(|&c| c == 0)
        .ok_or("Invalid file path")?;
    Ok(Some(PathBuf::from(OsString::from_wide(&file[..n]))))
}

fn title(hwnd: HWND) {
    let name = host(|h| {
        if h.js.is_some() && h.path.is_none() {
            return "Orbit kit | Local JS".to_string();
        }
        h.path
            .as_ref()
            .and_then(|p| p.file_name())
            .map(|s| s.to_string_lossy().into_owned())
            .unwrap_or_else(|| "The Night Shift".into())
    });
    let name = current().map_or(name, |u| {
        format!("{} | HTTPS reader", u.domain().unwrap_or(""))
    });
    // SAFETY: Win32 copies the temporary string synchronously.
    unsafe {
        SetWindowTextW(hwnd, wide(&format!("{name}  |  Dexter Engine")).as_ptr());
    }
}

fn command(hwnd: HWND, id: usize) -> Result<(), String> {
    if id == FIND {
        // Reuse the address field: "find: text" then Enter searches.
        // SAFETY: the edit control is a live child of hwnd.
        unsafe {
            let input = GetDlgItem(hwnd, ADDRESS);
            SetWindowTextW(input, wide("find: ").as_ptr());
            SetFocus(input);
            SendMessageW(input, EM_SETSEL, 6, 6);
        }
        return Ok(());
    }
    if id == FIND_NEXT || id == FIND_PREVIOUS {
        if host(|h| h.find_next(id == FIND_NEXT)).is_some() {
            title_find(hwnd);
            invalidate(hwnd);
        }
        return Ok(());
    }
    if matches!(
        id,
        GO | BACK | FORWARD | RELOAD | SAMPLE | OPEN | DEMO | RUN
    ) {
        unsafe {
            SetFocus(hwnd);
        }
    }
    if id == DEMO || (id == RELOAD && host(|h| h.js.is_some() && h.path.is_none())) {
        host(Host::demo)?;
        WEB.with_borrow_mut(|b| *b = Browser::default());
        reset_bar(hwnd);
        invalidate(hwnd);
        return Ok(());
    }
    if id == RUN {
        host(Host::enable_local)?;
        reset_bar(hwnd);
        invalidate(hwnd);
        return Ok(());
    }
    let path = match id {
        GO => return go(hwnd),
        BACK | FORWARD => {
            let target = WEB.with_borrow(|b| {
                if id == BACK {
                    b.history.back_target().cloned()
                } else {
                    b.history.forward_target().cloned()
                }
            });
            if let Some(url) = target {
                return start(
                    hwnd,
                    url,
                    if id == BACK {
                        Step::Back
                    } else {
                        Step::Forward
                    },
                );
            }
            return Ok(());
        }
        RELOAD if current().is_some() => return start(hwnd, current().unwrap(), Step::Reload),
        OPEN => match choose(hwnd)? {
            Some(p) => Some(p),
            None => return Ok(()),
        },
        RELOAD => host(|h| h.path.clone()),
        SAMPLE => None,
        INFO => {
            // SAFETY: hwnd is live during dispatch.
            let dpi = unsafe { GetDpiForWindow(hwnd) };
            let info = host(|h| {
                format!(
                    "Dexter E-004  /  Private by default\nDPI {dpi}  /  1 CSS px per client pixel\nPaint events {}   Renders {}   Layouts {}\nScroll {} px   BGRA bytes {}\nConsole  {}\n{}\n{}\n\nCtrl+L   HTTPS address  |  Ctrl+O   Local HTML\nCtrl+F   Find  |  F3 / Shift+F3   Next / previous match\nAlt+Left / Alt+Right   Back / Forward\nF5   Reload\nHome / End   Jump\nPage Up / Down   Scroll\nF12   Show these counters",
                    h.paints,
                    h.renders,
                    h.view.page().layout_count(),
                    h.view.scroll_y(),
                    h.pixels.len(),
                    h.console(),
                    PRIVACY.with_borrow(Totals::summary),
                    h.error.as_deref().unwrap_or("")
                )
            });
            message(hwnd, &info);
            return Ok(());
        }
        _ => return Ok(()),
    };
    host(|h| h.open(path))?;
    WEB.with_borrow_mut(|b| *b = Browser::default());
    reset_bar(hwnd);
    invalidate(hwnd);
    Ok(())
}

fn invalidate(hwnd: HWND) {
    // SAFETY: null means the full client area. Painting covers the background.
    unsafe {
        InvalidateRect(hwnd, null(), 0);
    }
}

// Present now and invalidate only the rows an incremental update changed.
fn refresh(hwnd: HWND) {
    let dirty = host(|h| {
        h.present();
        (h.dirty, h.width)
    });
    match dirty {
        (Some((_, 0)), _) => {}
        (Some((top, rows)), width) => {
            let rect = RECT {
                left: 0,
                top: BAR + top as i32,
                right: width as i32,
                bottom: BAR + (top + rows) as i32,
            };
            // SAFETY: the rectangle is copied synchronously.
            unsafe {
                InvalidateRect(hwnd, &rect, 0);
            }
        }
        (None, _) => invalidate(hwnd),
    }
}

fn key_name(vk: u16) -> Option<&'static str> {
    Some(match vk {
        VK_RETURN => "Enter",
        VK_TAB => "Tab",
        VK_BACK => "Backspace",
        VK_DELETE => "Delete",
        VK_LEFT => "ArrowLeft",
        VK_RIGHT => "ArrowRight",
        VK_UP => "ArrowUp",
        VK_DOWN => "ArrowDown",
        VK_HOME => "Home",
        VK_END => "End",
        VK_PRIOR => "PageUp",
        VK_NEXT => "PageDown",
        VK_SPACE => " ",
        _ => return None,
    })
}

// Offer a key to local script first. True when script prevented the default.
fn script_key(hwnd: HWND, key: &str) -> bool {
    if !host(|h| h.js.is_some()) {
        return false;
    }
    match host(|h| h.key("keydown", key)) {
        Ok((changed, prevented)) => {
            schedule(hwnd);
            if changed {
                refresh(hwnd);
            }
            prevented
        }
        Err(e) => {
            message(hwnd, &e);
            false
        }
    }
}

fn redraw_if_pending(hwnd: HWND) {
    if host(|h| h.view.needs_update()) {
        invalidate(hwnd);
    }
}

fn paint(hwnd: HWND) {
    // SAFETY: BeginPaint and EndPaint are paired for this WM_PAINT.
    // GDI reads the top-down BGRA bytes synchronously. No modal calls
    // occur while host state is borrowed.
    unsafe {
        let mut ps = PAINTSTRUCT::default();
        let dc = BeginPaint(hwnd, &mut ps);
        if !dc.is_null() {
            let mut bar = RECT::default();
            GetClientRect(hwnd, &mut bar);
            bar.bottom = BAR;
            FillRect(dc, &bar, GetStockObject(LTGRAY_BRUSH));
            let ok = host(|h| {
                h.present();
                let Some(f) = h.view.frame() else {
                    return false;
                };
                if h.pixels.len() != f.pixels().len() {
                    return false;
                }
                let (w, height) = (f.width() as i32, f.height() as i32);
                let info = BITMAPINFO {
                    bmiHeader: BITMAPINFOHEADER {
                        biSize: size_of::<BITMAPINFOHEADER>() as u32,
                        biWidth: w,
                        biHeight: -height,
                        biPlanes: 1,
                        biBitCount: 32,
                        biCompression: BI_RGB,
                        ..Default::default()
                    },
                    ..Default::default()
                };
                StretchDIBits(
                    dc,
                    0,
                    BAR,
                    w,
                    height,
                    0,
                    0,
                    w,
                    height,
                    h.pixels.as_ptr().cast(),
                    &info,
                    DIB_RGB_COLORS,
                    SRCCOPY,
                ) > 0
            });
            if !ok {
                let mut rect = RECT::default();
                GetClientRect(hwnd, &mut rect);
                rect.top = BAR;
                FillRect(dc, &rect, GetStockObject(WHITE_BRUSH));
                DrawTextW(
                    dc,
                    w!("Frame unavailable. Resize or reload. Press F12 for details."),
                    -1,
                    &mut rect,
                    DT_CENTER | DT_WORDBREAK,
                );
            }
        }
        EndPaint(hwnd, &ps);
    }
}

unsafe extern "system" fn window(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    // SAFETY: Windows invokes this procedure on the creating thread. Only
    // WM_DPICHANGED supplies a RECT pointer. No reference escapes the call.
    unsafe {
        match msg {
            DONE => {
                if let Err(e) = complete(hwnd) {
                    reset_bar(hwnd);
                    message(hwnd, &e);
                }
            }
            WM_TIMER if wp == JS_TIMER => {
                KillTimer(hwnd, JS_TIMER);
                match host(|h| h.timer(None)) {
                    Ok(true) => refresh(hwnd),
                    Ok(false) => (),
                    Err(e) => message(hwnd, &e),
                }
                schedule(hwnd);
            }
            WM_LBUTTONUP => {
                SetFocus(hwnd);
                if let Err(e) = follow(hwnd, lp) {
                    message(hwnd, &e);
                }
            }
            WM_SIZE => {
                let mut r = RECT::default();
                if wp != SIZE_MINIMIZED as usize {
                    GetClientRect(hwnd, &mut r);
                }
                if wp != SIZE_MINIMIZED as usize {
                    move_controls(hwnd, r.right);
                }
                host(|h| h.resize(r.right.max(0) as u32, (r.bottom - BAR).max(0) as u32));
                schedule(hwnd);
                redraw_if_pending(hwnd);
            }
            WM_DPICHANGED if lp != 0 => {
                let r = *(lp as *const RECT);
                SetWindowPos(
                    hwnd,
                    null_mut(),
                    r.left,
                    r.top,
                    r.right - r.left,
                    r.bottom - r.top,
                    SWP_NOZORDER | SWP_NOACTIVATE,
                );
            }
            WM_MOUSEWHEEL => {
                let mut lines = 3u32;
                SystemParametersInfoW(
                    SPI_GETWHEELSCROLLLINES,
                    0,
                    (&mut lines as *mut u32).cast(),
                    0,
                );
                host(|h| h.wheel((wp >> 16) as i16, lines));
                redraw_if_pending(hwnd);
            }
            WM_CHAR => {
                let c = char::from_u32(wp as u32).filter(|c| !c.is_control() && *c != ' ');
                if let Some(c) = c {
                    script_key(hwnd, &c.to_string());
                }
            }
            WM_SYSKEYDOWN if matches!(wp as u16, VK_LEFT | VK_RIGHT) => {
                let id = if wp as u16 == VK_LEFT { BACK } else { FORWARD };
                if let Err(e) = command(hwnd, id) {
                    message(hwnd, &e);
                }
            }
            WM_KEYDOWN => {
                if let Some(name) = key_name(wp as u16)
                    && GetKeyState(i32::from(VK_CONTROL)) >= 0
                    && script_key(hwnd, name)
                {
                    return 0;
                }
                let id = match wp as u16 {
                    VK_F5 => RELOAD,
                    VK_F12 => INFO,
                    VK_F3 if GetKeyState(i32::from(VK_SHIFT)) < 0 => FIND_PREVIOUS,
                    VK_F3 => FIND_NEXT,
                    VK_F if GetKeyState(i32::from(VK_CONTROL)) < 0 => FIND,
                    VK_O if GetKeyState(i32::from(VK_CONTROL)) < 0 => OPEN,
                    VK_HOME | VK_END | VK_UP | VK_DOWN | VK_PRIOR | VK_NEXT | VK_SPACE => {
                        host(|h| match wp as u16 {
                            VK_HOME => h.view.scroll_to(0),
                            VK_END => h.view.scroll_to(i64::MAX),
                            VK_UP => h.view.scroll_by(-i64::from(LINE)),
                            VK_DOWN => h.view.scroll_by(i64::from(LINE)),
                            key => h.view.page_step(key != VK_PRIOR, LINE),
                        });
                        redraw_if_pending(hwnd);
                        return 0;
                    }
                    _ => return DefWindowProcW(hwnd, msg, wp, lp),
                };
                if lp & (1 << 30) == 0
                    && let Err(e) = command(hwnd, id)
                {
                    message(hwnd, &e);
                }
            }
            WM_COMMAND => {
                if let Err(e) = command(hwnd, wp & 0xffff) {
                    message(hwnd, &e);
                }
            }
            WM_PAINT => paint(hwnd),
            WM_ERASEBKGND => return 1,
            WM_DESTROY => PostQuitMessage(0),
            _ => return DefWindowProcW(hwnd, msg, wp, lp),
        }
    }
    0
}

fn smoke(hwnd: HWND) -> Result<(), String> {
    // SAFETY: Synchronous input to our own live window only. Release the
    // client DC after the pixel read, including on a mismatch.
    unsafe {
        UpdateWindow(hwnd);
        let dc = GetDC(hwnd);
        if dc.is_null() {
            return Err("No client DC".into());
        }
        let color = GetPixel(dc, 4, BAR + 4);
        ReleaseDC(hwnd, dc);
        if color != 0x00392614 {
            return Err(format!("Header pixel mismatch {color:x}"));
        }
        let (renders, before) = host(|h| (h.renders, h.view.frame().map(|f| f.digest())));
        invalidate(hwnd);
        UpdateWindow(hwnd);
        if host(|h| h.renders) != renders {
            return Err("Expose triggered redundant rendering".into());
        }
        for width in [512, 800] {
            if SetWindowPos(
                hwnd,
                null_mut(),
                0,
                0,
                width,
                640,
                SWP_NOMOVE | SWP_NOZORDER | SWP_NOACTIVATE,
            ) == 0
            {
                return Err("Resize request failed".into());
            }
            UpdateWindow(hwnd);
        }
        if !host(|h| h.renders >= renders + 2 && h.view.frame().map(|f| f.digest()) == before) {
            return Err("Resize round trip changed pixels".into());
        }
        SendMessageW(hwnd, WM_KEYDOWN, VK_END as usize, 0);
        UpdateWindow(hwnd);
        if host(|h| h.view.scroll_y()) == 0 {
            return Err("End key failed".into());
        }
        SendMessageW(hwnd, WM_KEYDOWN, VK_HOME as usize, 0);
        UpdateWindow(hwnd);
        ShowWindow(hwnd, SW_MINIMIZE);
        if host(|h| h.view.frame().is_some()) {
            return Err("Frame retained after minimize".into());
        }
        ShowWindow(hwnd, SW_RESTORE);
        UpdateWindow(hwnd);
        if !host(|h| h.view.scroll_y() == 0 && h.view.frame().is_some() && h.error.is_none()) {
            return Err("Restore failed".into());
        }
        command(hwnd, DEMO)?;
        UpdateWindow(hwnd);
        let (x, y) = host(|h| h.center("radio"))?;
        SendMessageW(hwnd, WM_LBUTTONUP, 0, (((y + BAR) << 16) | x) as isize);
        UpdateWindow(hwnd);
        if !host(|h| {
            h.console() == "Payload 3 kg Radio beacon"
                && h.error.is_none()
                && h.view.frame().is_some()
        }) {
            return Err("Local JS click failed".into());
        }
    }
    Ok(())
}

pub(super) fn run() -> Result<(), String> {
    let arg = std::env::args_os().nth(1);
    let testing = arg.as_deref() == Some(std::ffi::OsStr::new("--self-test"));
    let path = if testing {
        rehearsal()?;
        None
    } else {
        arg.map(PathBuf::from)
    };
    let demo = !testing && path.is_none();
    let mut model = Host::new(path)?;
    if demo {
        model.demo()?
    }
    STATE.with_borrow_mut(|cell| *cell = Some(model));
    // SAFETY: Process-owned class and static UTF-16 literals. The window
    // owns its menu after successful creation. The thread-local host is
    // installed before any callbacks and lives through destruction.
    unsafe {
        SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        let instance = GetModuleHandleW(null());
        let class = WNDCLASSW {
            lpfnWndProc: Some(window),
            hInstance: instance,
            hCursor: LoadCursorW(null_mut(), IDC_ARROW),
            lpszClassName: w!("DexterLocalReader"),
            ..Default::default()
        };
        if RegisterClassW(&class) == 0 {
            return Err(std::io::Error::last_os_error().to_string());
        }
        let menu = CreateMenu();
        if menu.is_null() {
            return Err("Could not create menu".into());
        }
        for (id, text) in [
            (OPEN, w!("&Open...")),
            (RELOAD, w!("&Reload")),
            (SAMPLE, w!("&Sample")),
            (DEMO, w!("&JS Demo")),
            (RUN, w!("&Run JS")),
            (INFO, w!("&Info")),
        ] {
            if AppendMenuW(menu, MF_STRING, id, text) == 0 {
                DestroyMenu(menu);
                return Err("Menu initialization failed".into());
            }
        }
        let hwnd = CreateWindowExW(
            0,
            class.lpszClassName,
            w!("Dexter Engine"),
            WS_OVERLAPPEDWINDOW | WS_CLIPCHILDREN,
            CW_USEDEFAULT,
            CW_USEDEFAULT,
            800,
            640,
            null_mut(),
            menu,
            instance,
            null(),
        );
        if hwnd.is_null() {
            let err = std::io::Error::last_os_error();
            DestroyMenu(menu);
            return Err(err.to_string());
        }
        controls(hwnd)?;
        title(hwnd);
        ShowWindow(hwnd, SW_SHOW);
        if testing {
            let result = smoke(hwnd);
            DestroyWindow(hwnd);
            return result;
        }
        let mut msg = MSG::default();
        loop {
            match GetMessageW(&mut msg, null_mut(), 0, 0) {
                -1 => return Err(std::io::Error::last_os_error().to_string()),
                0 => break,
                _ => {
                    if msg.message == WM_KEYDOWN {
                        let input = GetDlgItem(hwnd, ADDRESS);
                        let key = msg.wParam as u16;
                        let ctrl = GetKeyState(i32::from(VK_CONTROL)) < 0;
                        if ctrl && key == VK_L {
                            SetFocus(input);
                            SendMessageW(input, EM_SETSEL, 0, -1);
                            continue;
                        }
                        if msg.hwnd == input && key == VK_RETURN {
                            if let Err(e) = go(hwnd) {
                                message(hwnd, &e);
                            }
                            continue;
                        }
                        if key == VK_ESCAPE {
                            reset_bar(hwnd);
                            SetFocus(hwnd);
                            if host(|h| h.find_status().is_some()) {
                                host(|h| h.find(""));
                                title(hwnd);
                                invalidate(hwnd);
                            }
                            continue;
                        }
                        if msg.hwnd != hwnd
                            && ((ctrl && matches!(key, VK_O | VK_F))
                                || matches!(key, VK_F3 | VK_F5 | VK_F12))
                        {
                            SendMessageW(hwnd, WM_KEYDOWN, msg.wParam, msg.lParam);
                            continue;
                        }
                    }
                    TranslateMessage(&msg);
                    DispatchMessageW(&msg);
                }
            }
        }
    }
    STATE.with_borrow_mut(|cell| *cell = None);
    Ok(())
}
