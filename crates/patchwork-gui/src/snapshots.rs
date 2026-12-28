//! Pictures of places the window has left, for Back and Forward to slide in
//! (see ui/snap.js and ui/slide.js). [`keep`] takes the frame the window
//! last showed: GTK draws the webview from what WebKit last sent it, which
//! takes a few milliseconds and doesn't make WebKit draw anything again (its
//! own snapshot does, and holds the page up for 75-190 ms). Each is kept
//! here as an uncompressed BMP and served by the [`SCHEME`] protocol at
//! `/<name>`, so the page loads it as an image, decoded off its own thread.
//!
//! Only on Linux for now: elsewhere [`keep`] says it can't, and the page
//! slides an arrow in instead.

use std::borrow::Cow;
use std::collections::HashMap;
use std::sync::{Arc, LazyLock, Mutex};

use tauri::http::{Response, StatusCode, header};

/// The protocol that serves the pictures.
pub const SCHEME: &str = "pw-snap";

/// The pictures kept, by name. The page says when to drop one; it keeps
/// only a few.
static KEPT: LazyLock<Mutex<HashMap<String, Arc<Vec<u8>>>>> = LazyLock::new(Default::default);

/// Keeps a picture of what the window shows now as `name`. False where
/// that can't be done.
#[tauri::command]
pub async fn snapshot_keep(window: tauri::WebviewWindow, name: String) -> Result<bool, String> {
    #[cfg(target_os = "linux")]
    {
        let (tx, rx) = tokio::sync::oneshot::channel();
        window
            .with_webview(move |webview| {
                use gtk::prelude::Cast;
                let _ = tx.send(draw(webview.inner().upcast_ref()));
            })
            .map_err(|e| e.to_string())?;
        let bmp = rx.await.map_err(|e| e.to_string())??;
        KEPT.lock().unwrap().insert(name, Arc::new(bmp));
        Ok(true)
    }
    #[cfg(not(target_os = "linux"))]
    {
        let _ = (window, name);
        Ok(false)
    }
}

/// Forgets the pictures `names`.
#[tauri::command]
pub fn snapshot_drop(names: Vec<String>) {
    let mut kept = KEPT.lock().unwrap();
    for name in names {
        kept.remove(&name);
    }
}

/// Answers a request for `/<name>`.
pub fn respond(path: &str) -> Response<Cow<'static, [u8]>> {
    let bmp = KEPT
        .lock()
        .unwrap()
        .get(path.trim_start_matches('/'))
        .cloned();
    let response = Response::builder()
        .header(header::ACCESS_CONTROL_ALLOW_ORIGIN, "*")
        .header(header::CACHE_CONTROL, "no-store");
    match bmp {
        Some(bmp) => response
            .header(header::CONTENT_TYPE, "image/bmp")
            .body(Cow::Owned(Vec::clone(&bmp))),
        None => response
            .status(StatusCode::NOT_FOUND)
            .body(Cow::Borrowed(&[][..])),
    }
    .expect("a valid response")
}

/// The webview as it was last drawn, as a BMP. Runs on GTK's thread.
#[cfg(target_os = "linux")]
fn draw(view: &gtk::Widget) -> Result<Vec<u8>, String> {
    use gtk::prelude::WidgetExt;
    let scale = view.scale_factor();
    let (w, h) = (
        view.allocated_width() * scale,
        view.allocated_height() * scale,
    );
    // without alpha: what WebKit hands GTK has none that means anything,
    // and with it most of the picture comes out faded
    let mut image =
        cairo::ImageSurface::create(cairo::Format::Rgb24, w, h).map_err(|e| e.to_string())?;
    {
        let cr = cairo::Context::new(&image).map_err(|e| e.to_string())?;
        cr.scale(scale.into(), scale.into());
        view.draw(&cr);
    }
    image.flush();
    let stride = image.stride() as usize;
    let data = image.data().map_err(|e| e.to_string())?;
    Ok(bmp(w as u32, h as u32, stride, &data))
}

#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
/// `pixels` (cairo's RGB24: rows of `stride` bytes, each pixel B, G, R and
/// an unused byte) as a top-down 32-bit BMP whose colour masks leave that
/// byte out, so it's opaque.
fn bmp(w: u32, h: u32, stride: usize, pixels: &[u8]) -> Vec<u8> {
    const HEADERS: u32 = 14 + 40 + 12;
    let row = w as usize * 4;
    let size = row as u32 * h;
    let mut out = Vec::with_capacity((HEADERS + size) as usize);
    out.extend_from_slice(b"BM");
    for v in [HEADERS + size, 0, HEADERS] {
        out.extend_from_slice(&v.to_le_bytes());
    }
    out.extend_from_slice(&40u32.to_le_bytes());
    out.extend_from_slice(&(w as i32).to_le_bytes());
    // negative: the first row is the top one
    out.extend_from_slice(&(-(h as i32)).to_le_bytes());
    out.extend_from_slice(&1u16.to_le_bytes());
    out.extend_from_slice(&32u16.to_le_bytes());
    // BI_BITFIELDS, then the red, green and blue masks
    for v in [
        3,
        size,
        2835,
        2835,
        0,
        0,
        0x00ff_0000,
        0x0000_ff00,
        0x0000_00ff,
    ] {
        out.extend_from_slice(&u32::to_le_bytes(v));
    }
    if stride == row {
        out.extend_from_slice(&pixels[..row * h as usize]);
    } else {
        for line in pixels.chunks(stride).take(h as usize) {
            out.extend_from_slice(&line[..row]);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bmp_drops_row_padding() {
        // 1x2 pixels, rows padded to 8 bytes
        let pixels = [1, 2, 3, 0, 9, 9, 9, 9, 4, 5, 6, 0, 9, 9, 9, 9];
        let out = bmp(1, 2, 8, &pixels);
        assert_eq!(&out[..2], b"BM");
        assert_eq!(u32::from_le_bytes(out[2..6].try_into().unwrap()), 66 + 8);
        assert_eq!(i32::from_le_bytes(out[22..26].try_into().unwrap()), -2);
        assert_eq!(&out[66..], &[1, 2, 3, 0, 4, 5, 6, 0]);
    }
}
