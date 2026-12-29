//! Telegram Desktop's custom notifications never enter the Windows list.
//! Only request pixels from the individual banner, never from the desktop.
use crate::{util, wins, Post};
use smooth_core::telegram;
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
    tx: SyncSender<(Popup, Weak<()>)>,
    generation: Arc<()>,
}

impl Reader {
    pub fn start(post: Post<Preview>) -> Self {
        let (tx, rx) = sync_channel::<(Popup, Weak<()>)>(16);
        util::thread("telegram-notifications", move || {
            let mut recent = Vec::<Popup>::new();
            for (popup, generation) in rx {
                if generation.upgrade().is_none() || popup.shown.elapsed() > Duration::from_secs(3) {
                    continue;
                }
                let Some(exe) = util::process_path(popup.pid).filter(|path| telegram::executable(path)) else { continue };
                recent.retain(|p| p.shown.elapsed() < Duration::from_secs(2));
                if recent.iter().any(|p| p.window == popup.window && p.pid == popup.pid) {
                    continue;
                }
                // Allow the first paint, while Qt still uses a layered window
                // for its 150 ms fade-in and we can verify display affinity.
                std::thread::sleep(Duration::from_millis(75).saturating_sub(popup.shown.elapsed()));
                if generation.upgrade().is_none() {
                    continue;
                }
                let Some((w, h)) = bounds(popup) else { continue };
                recent.push(popup);
                let window = util::hwnd(popup.window);
                let mut affinity = 0;
                let readable = unsafe { GetWindowDisplayAffinity(window, &mut affinity) }.is_ok();
                if affinity != 0 {
                    continue;
                }
                let pixels = if readable { print_banner(window, w, h) } else { None };
                if bounds(popup) != Some((w, h)) {
                    continue;
                }
                let text = pixels.and_then(|pixels| recognize(&pixels, w, h));
                post(Preview { exe, text, generation });
            }
        });
        Self { tx, generation: Arc::new(()) }
    }
    pub fn shown(&self, popup: Popup) {
        let _ = self.tx.try_send((popup, Arc::downgrade(&self.generation)));
    }
    /// Dropping the reader or clearing the list invalidates work already queued.
    pub fn clear(&mut self) {
        self.generation = Arc::new(());
    }
}

fn bounds(popup: Popup) -> Option<(i32, i32)> {
    let window = util::hwnd(popup.window);
    if candidate(window)?.pid != popup.pid || wins::hung(popup.window) || wins::cloaked(window) {
        return None;
    }
    let mut r = RECT::default();
    let mut monitor = MONITORINFO { cbSize: size_of::<MONITORINFO>() as u32, ..Default::default() };
    unsafe {
        // Qt can raise the tool window just after the show event.
        if !IsWindowVisible(window).as_bool() || !WINDOW_EX_STYLE(GetWindowLongW(window, GWL_EXSTYLE) as u32).contains(WS_EX_TOPMOST) {
            return None;
        }
        GetWindowRect(window, &mut r).ok()?;
        if !GetMonitorInfoW(MonitorFromWindow(window, MONITOR_DEFAULTTONULL), &mut monitor).as_bool() {
            return None;
        }
    }
    let (w, h) = (r.right - r.left, r.bottom - r.top);
    let gap = (r.left - monitor.rcWork.left).min(monitor.rcWork.right - r.right);
    telegram::banner(w, h, gap).then_some((w, h))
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
    fn reads_a_synthetic_banner_without_telegram() {
        unsafe {
            CoInitializeEx(None, COINIT_MULTITHREADED).ok().unwrap();
            let style = WS_EX_TOOLWINDOW | WS_EX_TOPMOST | WS_EX_NOACTIVATE | WS_EX_LAYERED;
            let window = CreateWindowExW(style, w!("STATIC"), None, WS_POPUP, -32000, -32000, 480, 120, None, None, None, None).unwrap();
            SetLayeredWindowAttributes(window, Default::default(), 250, LWA_ALPHA).unwrap();
            assert!(candidate(window).is_some());
            for (y, line) in [(12, w!("Telegram 12345")), (51, w!("Message 67890"))] {
                CreateWindowExW(Default::default(), w!("STATIC"), line, WS_CHILD | WS_VISIBLE, 125, y, 300, 30, Some(window), None, None, None).unwrap();
            }
            let _ = ShowWindow(window, SW_SHOWNOACTIVATE);
            let pixels = print_banner(window, 480, 120);
            DestroyWindow(window).unwrap();
            let text = recognize(&pixels.unwrap(), 480, 120);
            CoUninitialize();
            let (title, body) = text.expect("recognize two lines");
            assert!(title.contains("12345") && body.contains("67890"), "{title} / {body}");
        }
    }
}
