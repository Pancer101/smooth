//! Telegram Desktop's custom notifications never enter the Windows list.
//! Only request pixels from the individual banner, never from the desktop.
use crate::{util, wins, Post};
use smooth_core::telegram::{self, Kind};
use std::sync::mpsc::{sync_channel, SyncSender};
use std::sync::{Arc, Weak};
use std::time::{Duration, Instant};
use windows::Graphics::Imaging::{BitmapPixelFormat, SoftwareBitmap};
use windows::Media::Ocr::OcrEngine;
use windows::Storage::Streams::DataWriter;
use windows::Win32::Foundation::{HWND, RECT};
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::Storage::Xps::{PrintWindow, PRINT_WINDOW_FLAGS};
use windows::Win32::UI::WindowsAndMessaging::*;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Popup {
    window: isize,
    pid: u32,
    shown: Instant,
}

/// Cheap checks only in the existing out-of-process WinEvent callback.
pub(crate) fn candidate(h: HWND) -> Option<Popup> {
    let style = WINDOW_STYLE(unsafe { GetWindowLongW(h, GWL_STYLE) } as u32);
    let ex = WINDOW_EX_STYLE(unsafe { GetWindowLongW(h, GWL_EXSTYLE) } as u32);
    if !style.contains(WS_POPUP) || style.contains(WS_CHILD) || style.contains(WS_CAPTION) || !ex.contains(WS_EX_TOOLWINDOW) {
        return None;
    }
    Some(Popup { window: util::id(h), pid: wins::pid(h), shown: Instant::now() })
}

pub struct Preview {
    pub exe: String,
    pub text: Option<(String, String)>,
    generation: Weak<()>,
}

impl Preview {
    pub fn current(&self) -> bool {
        self.generation.upgrade().is_some()
    }
}

pub struct Reader {
    tx: SyncSender<Request>,
    generation: Arc<()>,
}

struct Request {
    popup: Popup,
    replace: bool,
    generation: Weak<()>,
}

struct Capture {
    preview: Preview,
    pixels: Option<Vec<u8>>,
    width: i32,
    height: i32,
}

#[derive(Clone, Copy, PartialEq, Eq)]
struct Position {
    monitor: isize,
    left: i32,
    width: i32,
    height: i32,
    kind: Kind,
}

struct Recent {
    popup: Popup,
    position: Position,
    hidden: bool,
    generation: Weak<()>,
}

impl Recent {
    // The thin button is a separate top-level window. Only suppress it
    // alongside a message we just replaced in this particular stack.
    fn same_stack(&self, popup: Popup, pos: Position) -> bool {
        self.hidden && self.popup.pid == popup.pid && self.position.monitor == pos.monitor && self.position.left == pos.left && self.position.width == pos.width
    }
}

impl Reader {
    pub fn start(post: Post<Preview>) -> Self {
        // OCR can take longer than Telegram's entire fade-in. Never let it
        // hold up the capture and suppression of the next popup in a burst.
        let (images, captures) = sync_channel::<Capture>(8);
        util::thread("telegram-ocr", move || {
            for Capture { mut preview, pixels, width, height } in captures {
                if preview.current() {
                    preview.text = pixels.and_then(|pixels| recognize(&pixels, width, height));
                    post(preview);
                }
            }
        });
        let (tx, rx) = sync_channel::<Request>(16);
        util::thread("telegram-notifications", move || {
            let mut recent = Vec::<Recent>::new();
            for request in rx {
                if request.generation.upgrade().is_none() || request.popup.shown.elapsed() > Duration::from_secs(3) {
                    continue;
                }
                if let Some(exe) = util::process_path(request.popup.pid).filter(|path| telegram::executable(path)) {
                    capture(request, exe, &mut recent, &images);
                }
            }
        });
        Self { tx, generation: Arc::new(()) }
    }
    pub fn shown(&self, popup: Popup, replace: bool) {
        let _ = self.tx.try_send(Request { popup, replace, generation: Arc::downgrade(&self.generation) });
    }
    /// Dropping the reader or clearing the list invalidates work already queued.
    pub fn clear(&mut self) {
        self.generation = Arc::new(());
    }
}

fn capture(request: Request, exe: String, recent: &mut Vec<Recent>, images: &SyncSender<Capture>) {
    let Request { popup, replace, generation } = request;
    // Allow one frame for the first paint, well before the end of the fade-in.
    std::thread::sleep(Duration::from_millis(16).saturating_sub(popup.shown.elapsed()));
    if generation.upgrade().is_none() {
        return;
    }
    let Some(position) = bounds(popup) else { return };
    recent.retain(|r| r.generation.ptr_eq(&generation) && r.popup.shown.elapsed() < Duration::from_secs(2));
    if position.kind == Kind::HideAll {
        if replace && recent.iter().any(|r| r.same_stack(popup, position)) {
            hide(popup, position);
        }
        return;
    }
    if let Some(old) = recent.iter().find(|r| r.popup.window == popup.window && r.popup.pid == popup.pid) {
        if replace && old.hidden && old.position == position {
            hide(popup, position);
        }
        return;
    }
    let window = util::hwnd(popup.window);
    let mut affinity = 0;
    let readable = unsafe { GetWindowDisplayAffinity(window, &mut affinity) }.is_ok();
    if affinity != 0 {
        return;
    }
    let Position { width, height, .. } = position;
    let pixels = if readable { print_banner(window, width, height) } else { None };
    if bounds(popup) != Some(position) || generation.upgrade().is_none() {
        return;
    }
    let preview = Preview { exe, text: None, generation: generation.clone() };
    // If the queue is full or the reader has stopped, leave the original alone.
    if images.try_send(Capture { preview, pixels, width, height }).is_err() {
        return;
    }
    let hidden = replace && generation.upgrade().is_some() && hide(popup, position);
    recent.push(Recent { popup, position, hidden, generation });
}

/// Hide only this transient window. Telegram still owns its lifetime. Never
/// close it, activate it, click it or change the Windows notification profile.
fn hide(popup: Popup, position: Position) -> bool {
    if bounds(popup) != Some(position) || wins::foreground() == popup.window {
        return false;
    }
    unsafe { ShowWindowAsync(util::hwnd(popup.window), SW_HIDE).as_bool() }
}

fn bounds(popup: Popup) -> Option<Position> {
    let window = util::hwnd(popup.window);
    if candidate(window)?.pid != popup.pid || wins::hung(popup.window) || wins::cloaked(window) {
        return None;
    }
    let mut r = RECT::default();
    let mut monitor = MONITORINFO { cbSize: size_of::<MONITORINFO>() as u32, ..Default::default() };
    let screen = unsafe { MonitorFromWindow(window, MONITOR_DEFAULTTONULL) };
    unsafe {
        // Qt can raise the tool window just after the show event.
        if !IsWindowVisible(window).as_bool() || !WINDOW_EX_STYLE(GetWindowLongW(window, GWL_EXSTYLE) as u32).contains(WS_EX_TOPMOST) {
            return None;
        }
        GetWindowRect(window, &mut r).ok()?;
        if !GetMonitorInfoW(screen, &mut monitor).as_bool() {
            return None;
        }
    }
    let (w, h) = (r.right - r.left, r.bottom - r.top);
    let gap = (r.left - monitor.rcWork.left).min(monitor.rcWork.right - r.right);
    Some(Position { monitor: screen.0 as isize, left: r.left, width: w, height: h, kind: telegram::kind(w, h, gap)? })
}

/// PrintWindow can wait for the other process, so it only runs on the dedicated worker.
fn print_banner(window: HWND, w: i32, h: i32) -> Option<Vec<u8>> {
    let header = BITMAPINFOHEADER { biSize: size_of::<BITMAPINFOHEADER>() as u32, biWidth: w, biHeight: -h, biPlanes: 1, biBitCount: 32, biCompression: BI_RGB.0, ..Default::default() };
    let info = BITMAPINFO { bmiHeader: header, ..Default::default() };
    let mut bits = std::ptr::null_mut();
    unsafe {
        let dc = CreateCompatibleDC(None);
        if dc.is_invalid() {
            return None;
        }
        let pixels = CreateDIBSection(Some(dc), &info, DIB_RGB_COLORS, &mut bits, None, 0).ok().and_then(|image| {
            let old = SelectObject(dc, image.into());
            let ok = !old.is_invalid() && !bits.is_null() && PrintWindow(window, dc, PRINT_WINDOW_FLAGS(PW_RENDERFULLCONTENT)).as_bool() && GdiFlush().as_bool();
            if !old.is_invalid() {
                SelectObject(dc, old);
            }
            let data = ok.then(|| std::slice::from_raw_parts(bits.cast::<u8>(), (w * h * 4) as usize).to_vec());
            let _ = DeleteObject(image.into());
            data
        });
        let _ = DeleteDC(dc);
        pixels
    }
}

fn recognize(pixels: &[u8], w: i32, h: i32) -> Option<(String, String)> {
    // Exclude the avatar and close button. Double small type for Windows OCR.
    let (left, right) = (w * 77 / 320, w * 297 / 320);
    let scale = if h < 140 { 2 } else { 1 };
    let (width, height) = ((right - left) * scale, h * scale);
    let mut gray = Vec::with_capacity((width * height) as usize);
    for row in pixels.chunks_exact((4 * w) as usize) {
        for _ in 0..scale {
            for p in row[(4 * left) as usize..(4 * right) as usize].as_chunks::<4>().0 {
                let y = (u16::from(p[0]) + 2 * u16::from(p[1]) + u16::from(p[2])) / 4;
                gray.extend(std::iter::repeat_n(y as u8, scale as usize));
            }
        }
    }
    let writer = DataWriter::new().ok()?;
    writer.WriteBytes(&gray).ok()?;
    let bitmap = SoftwareBitmap::CreateCopyFromBuffer(&writer.DetachBuffer().ok()?, BitmapPixelFormat::Gray8, width, height).ok()?;
    let engine = OcrEngine::TryCreateFromUserProfileLanguages().ok()?;
    let result = engine.RecognizeAsync(&bitmap).ok()?.join().ok()?;
    let lines = result.Lines().ok()?;
    telegram::preview(lines.into_iter().filter_map(|line| {
        let top = line.Words().ok()?.GetAt(0).ok()?.BoundingRect().ok()?.Y;
        Some((top / height as f32, line.Text().ok()?.to_string()))
    }))
}

#[cfg(test)]
mod tests {
    use super::*;
    use windows::core::w;
    use windows::Win32::System::Com::{CoInitializeEx, CoUninitialize, COINIT_MULTITHREADED};

    #[test]
    fn only_a_replaced_message_can_hide_its_own_stack_button() {
        let popup = Popup { window: 10, pid: 7, shown: Instant::now() };
        let position = Position { monitor: 1, left: 6, width: 320, height: 80, kind: Kind::Message };
        let button = Popup { window: 11, ..popup };
        let strip = Position { height: 36, kind: Kind::HideAll, ..position };
        let mut recent = Recent { popup, position, hidden: true, generation: Weak::new() };
        assert!(recent.same_stack(button, strip));
        assert!(!recent.same_stack(Popup { pid: 9, ..button }, strip));
        assert!(!recent.same_stack(button, Position { monitor: 2, ..strip }));
        assert!(!recent.same_stack(button, Position { left: 1594, ..strip }));
        assert!(!recent.same_stack(button, Position { width: 400, ..strip }));
        recent.hidden = false;
        assert!(!recent.same_stack(button, strip));
    }

    #[test]
    fn clearing_and_disabling_discard_late_results() {
        let mut reader = Reader::start(Arc::new(|_| {}));
        let result = |r: &Reader| Preview { exe: String::new(), text: None, generation: Arc::downgrade(&r.generation) };
        let first = result(&reader);
        assert!(first.current());
        reader.clear();
        assert!(!first.current());
        let second = result(&reader);
        assert!(second.current());
        drop(reader);
        assert!(!second.current());
    }

    #[test]
    #[ignore = "requires a Windows desktop and an installed OCR language"]
    fn replaces_only_queued_banners_and_reads_the_copy_after_hiding() {
        unsafe {
            CoInitializeEx(None, COINIT_MULTITHREADED).ok().unwrap();
            let style = WS_EX_TOOLWINDOW | WS_EX_TOPMOST | WS_EX_NOACTIVATE | WS_EX_LAYERED;
            let mut work = RECT::default();
            SystemParametersInfoW(SPI_GETWORKAREA, 0, Some(&mut work as *mut _ as _), Default::default()).unwrap();
            let make = |height| {
                let h = CreateWindowExW(style, w!("STATIC"), None, WS_POPUP, work.left + 9, work.top + 10, 480, height, None, None, None, None).unwrap();
                SetLayeredWindowAttributes(h, Default::default(), 1, LWA_ALPHA).unwrap();
                let _ = ShowWindow(h, SW_SHOWNOACTIVATE);
                h
            };
            let window = make(120);
            for (y, line) in [(12, w!("Telegram 12345")), (51, w!("Message 67890"))] {
                CreateWindowExW(Default::default(), w!("STATIC"), line, WS_CHILD | WS_VISIBLE, 125, y, 300, 30, Some(window), None, None, None).unwrap();
            }
            let button = make(54);
            let generation = Arc::new(());
            let request = |h, replace| Request { popup: candidate(h).unwrap(), replace, generation: Arc::downgrade(&generation) };
            let (images, captures) = sync_channel(1);
            let mut recent = vec![];
            let send = |h, replace, recent: &mut Vec<Recent>| capture(request(h, replace), "test".into(), recent, &images);
            let visible = |h| {
                let mut msg = MSG::default();
                while PeekMessageW(&mut msg, None, 0, 0, PM_REMOVE).as_bool() {
                    DispatchMessageW(&msg);
                }
                IsWindowVisible(h).as_bool()
            };
            send(button, true, &mut recent);
            assert!(visible(button), "an unrelated strip is untouched");
            send(window, false, &mut recent);
            assert!(visible(window), "trial mode leaves the original visible");
            recent.clear();
            send(window, true, &mut recent);
            assert!(visible(window), "the queue is full");
            captures.try_recv().unwrap();
            send(window, true, &mut recent);
            assert!(!visible(window), "the preview was queued");
            let saved = captures.try_recv().unwrap();
            let _ = ShowWindow(window, SW_SHOWNOACTIVATE);
            assert!(visible(window));
            send(window, true, &mut recent);
            assert!(!visible(window), "a repeated show of the same popup is hidden again");
            assert!(captures.try_recv().is_err(), "only one preview for the same popup");
            send(button, true, &mut recent);
            assert!(!visible(button), "the stack control goes with its message");
            assert!(captures.try_recv().is_err(), "the button is not a notification");
            DestroyWindow(button).unwrap();
            DestroyWindow(window).unwrap();
            let text = recognize(&saved.pixels.unwrap(), saved.width, saved.height);
            CoUninitialize();
            let (title, body) = text.expect("recognize two lines");
            assert!(title.contains("12345") && body.contains("67890"), "{title} / {body}");
        }
    }
}
