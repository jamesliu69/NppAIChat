//! Images attached to a message: picked files or the clipboard, sent as data URLs.
//! Limits and error texts follow `AIChatDlg.cpp`.

use crate::ffi::wide;
use crate::session::Attachment;
use std::ffi::{c_void, OsString};
use std::io::Read;
use std::os::windows::ffi::OsStringExt;
use std::path::{Path, PathBuf};
use std::ptr::{null, null_mut};
use windows_sys::core::GUID;
use windows_sys::Win32::Foundation::HWND;
use windows_sys::Win32::Graphics::Gdi::HBITMAP;
use windows_sys::Win32::Graphics::GdiPlus::{
    GdipCreateBitmapFromHBITMAP, GdipDisposeImage, GdipSaveImageToStream, GdiplusShutdown, GdiplusStartup, GdiplusStartupInput,
    GpBitmap, Ok as GDIP_OK,
};
use windows_sys::Win32::Security::Cryptography::{CryptBinaryToStringA, CRYPT_STRING_BASE64, CRYPT_STRING_NOCRLF};
use windows_sys::Win32::System::DataExchange::{
    CloseClipboard, GetClipboardData, IsClipboardFormatAvailable, OpenClipboard, RegisterClipboardFormatW,
};
use windows_sys::Win32::System::Memory::{GlobalLock, GlobalSize, GlobalUnlock};
use windows_sys::Win32::System::Ole::CF_BITMAP;
use windows_sys::Win32::UI::Controls::Dialogs::*;
use windows_sys::Win32::UI::Shell::{IStream_Read, IStream_Reset, IStream_Size, IUnknown_AtomicRelease, SHCreateMemStream};

pub const MAX_IMAGES: usize = 3;
pub const MAX_BYTES: u64 = 10 * 1024 * 1024;
const PNG_SIGNATURE: &[u8] = b"\x89PNG\r\n\x1a\n";
const TOO_LARGE: &str = "Select a readable image up to 10 MB.";
const UNREADABLE_CLIPBOARD: &str = "Could not read the clipboard image.";
const TOO_MANY: &str = "Select up to 3 images.";

pub fn detect_mime(bytes: &[u8]) -> Option<&'static str> {
    if bytes.starts_with(PNG_SIGNATURE) {
        Some("image/png")
    } else if bytes.starts_with(b"\xff\xd8\xff") {
        Some("image/jpeg")
    } else {
        None
    }
}

pub fn data_url(bytes: &[u8], mime: &str) -> String {
    let flags = CRYPT_STRING_BASE64 | CRYPT_STRING_NOCRLF;
    let length = bytes.len() as u32;
    let mut size = 0u32;
    unsafe { CryptBinaryToStringA(bytes.as_ptr(), length, flags, null_mut(), &mut size) };
    let mut encoded = vec![0u8; size as usize];
    unsafe { CryptBinaryToStringA(bytes.as_ptr(), length, flags, encoded.as_mut_ptr(), &mut size) };
    // The second call reports the length without the NUL.
    encoded.truncate(size as usize);
    format!("data:{mime};base64,{}", String::from_utf8_lossy(&encoded))
}

fn attachment(name: String, bytes: &[u8], mime: &str) -> Attachment {
    Attachment { name, data_url: data_url(bytes, mime).into() }
}

pub fn load_file(path: &Path) -> Result<Attachment, String> {
    let file = std::fs::File::open(path).map_err(|_| TOO_LARGE)?;
    let mut bytes = Vec::new();
    // Bounded even if the file grows while it is read.
    file.take(MAX_BYTES + 1).read_to_end(&mut bytes).map_err(|_| "Could not read the image.")?;
    if bytes.is_empty() || bytes.len() as u64 > MAX_BYTES {
        return Err(TOO_LARGE.into());
    }
    let mime = detect_mime(&bytes).ok_or("Select a PNG or JPEG image.")?;
    let name = path.file_name().unwrap_or_default().to_string_lossy().into_owned();
    Ok(attachment(name, &bytes, mime))
}

/// The open dialog returns one full path, or a folder followed by file names.
fn picked_paths(buffer: &[u16], file_offset: u16) -> Result<Vec<PathBuf>, String> {
    let mut parts = buffer.split(|&c| c == 0).take_while(|part| !part.is_empty()).map(OsString::from_wide);
    let Some(first) = parts.next() else {
        return Ok(Vec::new());
    };
    if usize::from(file_offset) <= first.len() {
        return Ok(vec![first.into()]);
    }
    let directory = PathBuf::from(first);
    let paths: Vec<PathBuf> = parts.map(|name| directory.join(name)).collect();
    if paths.len() > MAX_IMAGES {
        return Err(TOO_MANY.into());
    }
    Ok(paths)
}

/// Cancelling gives an empty list.
pub fn pick_files(owner: HWND) -> Result<Vec<PathBuf>, String> {
    let mut buffer = vec![0u16; 32768];
    let title = wide("Attach up to 3 images");
    let filter: Vec<u16> = "Images (*.png;*.jpg;*.jpeg)\0*.png;*.jpg;*.jpeg\0\0".encode_utf16().collect();
    let mut dialog: OPENFILENAMEW = unsafe { std::mem::zeroed() };
    dialog.lStructSize = std::mem::size_of::<OPENFILENAMEW>() as u32;
    dialog.hwndOwner = owner;
    dialog.lpstrTitle = title.as_ptr();
    dialog.lpstrFilter = filter.as_ptr();
    dialog.lpstrFile = buffer.as_mut_ptr();
    dialog.nMaxFile = buffer.len() as u32;
    dialog.Flags = OFN_FILEMUSTEXIST | OFN_PATHMUSTEXIST | OFN_NOCHANGEDIR | OFN_EXPLORER | OFN_ALLOWMULTISELECT;
    if unsafe { GetOpenFileNameW(&mut dialog) } == 0 {
        return match unsafe { CommDlgExtendedError() } {
            0 => Ok(Vec::new()),
            FNERR_BUFFERTOOSMALL => Err(TOO_MANY.into()),
            _ => Err("Could not open the image picker.".into()),
        };
    }
    picked_paths(&buffer, dialog.nFileOffset)
}

pub fn bitmap_to_png(bitmap: HBITMAP) -> Result<Vec<u8>, String> {
    const PNG_ENCODER: GUID = GUID::from_u128(0x557cf406_1a04_11d3_9a73_0000f81ef32e);
    let failed = || UNREADABLE_CLIPBOARD.to_owned();
    unsafe {
        let mut token = 0usize;
        let mut input: GdiplusStartupInput = std::mem::zeroed();
        input.GdiplusVersion = 1;
        if GdiplusStartup(&mut token, &input, null_mut()) != GDIP_OK {
            return Err(failed());
        }
        let mut image: *mut GpBitmap = null_mut();
        let mut stream: *mut c_void = SHCreateMemStream(null(), 0);
        let mut size = 0u64;
        let mut bytes = Vec::new();
        if !stream.is_null()
            && GdipCreateBitmapFromHBITMAP(bitmap, null_mut(), &mut image) == GDIP_OK
            && GdipSaveImageToStream(image.cast(), stream, &PNG_ENCODER, null()) == GDIP_OK
            && IStream_Size(stream, &mut size) >= 0
            && size <= MAX_BYTES + 1
            && IStream_Reset(stream) >= 0
        {
            bytes.resize(size as usize, 0);
            if IStream_Read(stream, bytes.as_mut_ptr().cast(), size as u32) < 0 {
                bytes.clear();
            }
        }
        if !image.is_null() {
            GdipDisposeImage(image.cast());
        }
        if !stream.is_null() {
            IUnknown_AtomicRelease(&mut stream);
        }
        GdiplusShutdown(token);
        if size > MAX_BYTES {
            Result::Err(TOO_LARGE.to_owned())
        } else if bytes.is_empty() {
            Result::Err(failed())
        } else {
            Result::Ok(bytes)
        }
    }
}

fn png_format() -> u32 {
    unsafe { RegisterClipboardFormatW(wide("PNG").as_ptr()) }
}

pub fn clipboard_has_image() -> bool {
    unsafe {
        IsClipboardFormatAvailable(png_format()) != 0 || IsClipboardFormatAvailable(u32::from(CF_BITMAP)) != 0
    }
}

/// Call with the clipboard open. Prefers the application's own PNG.
fn clipboard_png() -> Result<Vec<u8>, String> {
    unsafe {
        let png = GetClipboardData(png_format());
        if !png.is_null() {
            let size = GlobalSize(png);
            if size as u64 > MAX_BYTES {
                return Result::Err(TOO_LARGE.into());
            }
            let data = GlobalLock(png).cast::<u8>();
            if !data.is_null() {
                let bytes = std::slice::from_raw_parts(data, size).to_vec();
                GlobalUnlock(png);
                if bytes.starts_with(PNG_SIGNATURE) {
                    return Result::Ok(bytes);
                }
            }
        }
        let bitmap = GetClipboardData(u32::from(CF_BITMAP));
        if bitmap.is_null() {
            return Result::Err(UNREADABLE_CLIPBOARD.into());
        }
        bitmap_to_png(bitmap)
    }
}

pub fn paste(owner: HWND) -> Result<Attachment, String> {
    if unsafe { OpenClipboard(owner) } == 0 {
        return Result::Err("Could not open the clipboard.".into());
    }
    let bytes = clipboard_png();
    unsafe { CloseClipboard() };
    bytes.map(|bytes| attachment("Clipboard image.png".into(), &bytes, "image/png"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use windows_sys::Win32::Graphics::Gdi::{CreateBitmap, DeleteObject};

    #[test]
    fn mime_by_signature() {
        assert_eq!(detect_mime(b"\x89PNG\r\n\x1a\n.."), Some("image/png"));
        assert_eq!(detect_mime(b"\xff\xd8\xff\xe0"), Some("image/jpeg"));
        assert_eq!(detect_mime(b"GIF89a"), None);
        assert_eq!(data_url(b"a", "image/png"), "data:image/png;base64,YQ==");
    }

    #[test]
    fn rejects_bad_files() {
        let dir = std::env::temp_dir().join(format!("nppaichatrust-img-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let file = |name: &str, bytes: &[u8]| {
            let path = dir.join(name);
            std::fs::write(&path, bytes).unwrap();
            path
        };
        let error = |path: PathBuf| load_file(&path).err().unwrap();
        assert_eq!(error(file("empty.png", b"")), "Select a readable image up to 10 MB.");
        assert_eq!(error(file("big.png", &vec![0; MAX_BYTES as usize + 1])), "Select a readable image up to 10 MB.");
        assert_eq!(error(file("text.png", b"hello")), "Select a PNG or JPEG image.");
        assert_eq!(error(dir.join("missing.png")), "Select a readable image up to 10 MB.");
        let image = load_file(&file("測試.png", b"\x89PNG\r\n\x1a\n")).unwrap();
        assert_eq!(image.name, "測試.png");
        assert!(image.data_url.starts_with("data:image/png;base64,"));
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn bitmap_encodes_as_png() {
        let bitmap = unsafe { CreateBitmap(2, 2, 1, 32, [0u32; 4].as_ptr().cast()) };
        assert_eq!(detect_mime(&bitmap_to_png(bitmap).unwrap()), Some("image/png"));
        unsafe { DeleteObject(bitmap) };
    }

    #[test]
    fn picker_result_splits_into_paths() {
        let wide = |s: &str| s.encode_utf16().collect::<Vec<u16>>();
        let one = wide("C:\\a\\b.png\0\0");
        assert_eq!(picked_paths(&one, 5).unwrap(), [PathBuf::from("C:\\a\\b.png")]);
        let many = wide("C:\\a\0b.png\0c.jpg\0\0");
        assert_eq!(picked_paths(&many, 5).unwrap(), [PathBuf::from("C:\\a\\b.png"), PathBuf::from("C:\\a\\c.jpg")]);
        assert_eq!(picked_paths(&wide("C:\\a\0a\0b\0c\0d\0\0"), 5).err().unwrap(), "Select up to 3 images.");
    }
}
