//! Window icons as RGBA pixels for the settings list.

use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
use windows::Win32::Graphics::Gdi::{
    BI_RGB, BITMAP, BITMAPINFO, BITMAPINFOHEADER, CreateCompatibleDC, DIB_RGB_COLORS, DeleteDC,
    DeleteObject, GetDIBits, GetObjectW, HBITMAP, HDC, HGDIOBJ,
};
use windows::Win32::UI::WindowsAndMessaging::{
    GCLP_HICON, GetClassLongPtrW, GetIconInfo, HICON, ICON_BIG, ICONINFO, SMTO_ABORTIFHUNG,
    SendMessageTimeoutW, WM_GETICON,
};

/// An icon picture, RGBA, row by row from the top.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Icon {
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
}

/// The window's large icon, or its class icon.
pub(crate) fn window_icon(hwnd: HWND) -> Option<Icon> {
    let mut result = 0usize;
    // SAFETY: a read-only message with a short timeout, so a hung window cannot block us.
    let sent = unsafe {
        SendMessageTimeoutW(
            hwnd,
            WM_GETICON,
            WPARAM(ICON_BIG as usize),
            LPARAM(0),
            SMTO_ABORTIFHUNG,
            100,
            Some(&mut result),
        )
    };
    let mut handle = if sent.0 != 0 { result } else { 0 };
    if handle == 0 {
        // SAFETY: reads a class field of a window handle; a stale handle returns 0.
        handle = unsafe { GetClassLongPtrW(hwnd, GCLP_HICON) };
    }
    (handle != 0).then(|| icon_pixels(HICON(handle as *mut _)))?
}

/// Reads an icon's colour and mask bitmaps into RGBA.
fn icon_pixels(icon: HICON) -> Option<Icon> {
    let mut info = ICONINFO::default();
    // SAFETY: `info` is a valid out-pointer; the bitmaps it returns are deleted below.
    unsafe { GetIconInfo(icon, &mut info) }.ok()?;
    let result = read_icon(&info);
    for bitmap in [info.hbmColor, info.hbmMask] {
        if !bitmap.is_invalid() {
            // SAFETY: GetIconInfo created these bitmaps for us; we own and free them once.
            let _ = unsafe { DeleteObject(HGDIOBJ(bitmap.0)) };
        }
    }
    result
}

fn read_icon(info: &ICONINFO) -> Option<Icon> {
    if info.hbmColor.is_invalid() {
        // Monochrome icons are rare in today's programs; they get no picture.
        return None;
    }
    let mut bitmap = BITMAP::default();
    // SAFETY: `bitmap` is the right struct and size for a bitmap handle.
    let got = unsafe {
        GetObjectW(
            HGDIOBJ(info.hbmColor.0),
            size_of::<BITMAP>() as i32,
            Some(&mut bitmap as *mut BITMAP as *mut _),
        )
    };
    if got == 0 || bitmap.bmWidth <= 0 || bitmap.bmHeight <= 0 || bitmap.bmWidth > 256 {
        return None;
    }
    let (width, height) = (bitmap.bmWidth as u32, bitmap.bmHeight as u32);
    // SAFETY: a memory DC for GetDIBits, deleted below.
    let dc = unsafe { CreateCompatibleDC(None) };
    let color = bits(dc, info.hbmColor, width, height);
    let mask = if info.hbmMask.is_invalid() {
        None
    } else {
        bits(dc, info.hbmMask, width, height)
    };
    // SAFETY: the DC created above, freed once.
    let _ = unsafe { DeleteDC(dc) };
    let mut bgra = color?;
    let has_alpha = bgra.chunks_exact(4).any(|px| px[3] != 0);
    if !has_alpha {
        // Old icons keep transparency in the mask: black mask pixels are opaque.
        for (px, m) in bgra.chunks_exact_mut(4).zip(
            mask.as_deref()
                .unwrap_or(&[])
                .chunks_exact(4)
                .chain(std::iter::repeat(&[0u8; 4][..])),
        ) {
            px[3] = if m[0] == 0 { 255 } else { 0 };
        }
    }
    for px in bgra.chunks_exact_mut(4) {
        px.swap(0, 2);
    }
    Some(Icon {
        width,
        height,
        rgba: bgra,
    })
}

/// A bitmap's pixels as top-down 32-bit BGRA.
fn bits(dc: HDC, bitmap: HBITMAP, width: u32, height: u32) -> Option<Vec<u8>> {
    let mut info = BITMAPINFO {
        bmiHeader: BITMAPINFOHEADER {
            biSize: size_of::<BITMAPINFOHEADER>() as u32,
            biWidth: width as i32,
            biHeight: -(height as i32),
            biPlanes: 1,
            biBitCount: 32,
            biCompression: BI_RGB.0,
            ..Default::default()
        },
        ..Default::default()
    };
    let mut data = vec![0u8; width as usize * height as usize * 4];
    // SAFETY: `data` holds exactly `height` rows of 32-bit pixels as described by `info`.
    let lines = unsafe {
        GetDIBits(
            dc,
            bitmap,
            0,
            height,
            Some(data.as_mut_ptr().cast()),
            &mut info,
            DIB_RGB_COLORS,
        )
    };
    (lines == height as i32).then_some(data)
}
