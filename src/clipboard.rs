use crate::timeutil::now_filename_stamp;
use image::{DynamicImage, ImageFormat};
use std::io::Cursor;
use std::path::Path;
use windows::core::{PCWSTR, PWSTR};
use windows::Win32::Foundation::{HANDLE, HGLOBAL, HWND};
use windows::Win32::System::DataExchange::{
    CloseClipboard, EmptyClipboard, GetClipboardData, IsClipboardFormatAvailable, OpenClipboard,
    SetClipboardData,
};
use windows::Win32::System::Memory::{GlobalAlloc, GlobalLock, GlobalSize, GlobalUnlock, GMEM_MOVEABLE};
use windows::Win32::UI::Controls::Dialogs::{
    GetOpenFileNameW, OFN_ALLOWMULTISELECT, OFN_EXPLORER, OFN_FILEMUSTEXIST, OFN_PATHMUSTEXIST,
    OPENFILENAMEW,
};
use windows::Win32::UI::Shell::{DragQueryFileW, HDROP};

const CF_DIB: u32 = 8;
const CF_UNICODETEXT: u32 = 13;
const CF_HDROP: u32 = 15;
const CF_DIBV5: u32 = 17;

#[derive(Clone)]
pub struct PendingImage {
    pub id: u64,
    pub filename: String,
    pub mime_type: String,
    pub upload_bytes: Vec<u8>,
    pub thumb_w: u32,
    pub thumb_h: u32,
    pub thumb_bgra: Vec<u8>,
}

pub fn decode_to_thumbnail_bgra(bytes: &[u8], max_w: u32, max_h: u32) -> Option<(u32, u32, Vec<u8>)> {
    let img = image::load_from_memory(bytes).ok()?;
    Some(image_to_thumb_bgra(&img, max_w, max_h))
}

pub fn image_to_thumb_bgra(img: &DynamicImage, max_w: u32, max_h: u32) -> (u32, u32, Vec<u8>) {
    let thumb = img.thumbnail(max_w.max(1), max_h.max(1));
    let rgba = thumb.to_rgba8();
    let (w, h) = rgba.dimensions();
    let mut bgra = Vec::with_capacity((w * h * 4) as usize);
    for px in rgba.pixels() {
        let [r, g, b, a] = px.0;
        let af = a as u16;
        let pb = ((b as u16 * af + 127) / 255) as u8;
        let pg = ((g as u16 * af + 127) / 255) as u8;
        let pr = ((r as u16 * af + 127) / 255) as u8;
        bgra.push(pb);
        bgra.push(pg);
        bgra.push(pr);
        bgra.push(a);
    }
    (w, h, bgra)
}

fn encode_pending_from_dynamic(img: DynamicImage, filename: String, id: u64) -> Result<PendingImage, String> {
    let (thumb_w, thumb_h, thumb_bgra) = image_to_thumb_bgra(&img, 160, 112);

    // Resize super huge screenshots gently to keep upload fast & crisp (max 2560px)
    let upload_img = if img.width() > 2560 || img.height() > 2560 {
        img.resize(2560, 2560, image::imageops::FilterType::Lanczos3)
    } else {
        img
    };

    let mut png_bytes = Vec::new();
    upload_img
        .write_to(&mut Cursor::new(&mut png_bytes), ImageFormat::Png)
        .map_err(|e| format!("PNG 编码失败: {}", e))?;

    // If PNG is huge (> 1.2 MB), fall back to high-quality JPEG to save Memos bandwidth/storage
    let (final_bytes, mime_type, final_name) = if png_bytes.len() > 1_200_000 {
        let mut jpg_bytes = Vec::new();
        let rgb = upload_img.to_rgb8();
        let mut enc = image::codecs::jpeg::JpegEncoder::new_with_quality(&mut jpg_bytes, 88);
        if enc.encode_image(&rgb).is_ok() && jpg_bytes.len() < png_bytes.len() {
            let name = replace_ext(&filename, "jpg");
            (jpg_bytes, "image/jpeg".to_string(), name)
        } else {
            (png_bytes, "image/png".to_string(), filename)
        }
    } else {
        (png_bytes, "image/png".to_string(), filename)
    };

    Ok(PendingImage {
        id,
        filename: final_name,
        mime_type,
        upload_bytes: final_bytes,
        thumb_w,
        thumb_h,
        thumb_bgra,
    })
}

fn replace_ext(name: &str, new_ext: &str) -> String {
    match name.rfind('.') {
        Some(idx) => format!("{}.{}", &name[..idx], new_ext),
        None => format!("{}.{}", name, new_ext),
    }
}

pub fn load_image_from_path(path: &Path, id: u64) -> Result<PendingImage, String> {
    let raw = std::fs::read(path).map_err(|e| format!("读取图片失败: {}", e))?;
    let img = image::load_from_memory(&raw).map_err(|e| format!("解析图片失败: {}", e))?;
    let filename = path
        .file_name()
        .and_then(|s| s.to_str())
        .map(|s| s.to_string())
        .unwrap_or_else(|| format!("image_{}.png", now_filename_stamp()));
    encode_pending_from_dynamic(img, filename, id)
}

/// Checks clipboard for image data (CF_DIB / CF_DIBV5) or copied image files (CF_HDROP).
/// Returns Ok(Some(images)) if images were found, Ok(None) if clipboard has text/no images.
pub fn try_read_clipboard_images(hwnd: HWND, next_id: &mut u64) -> Result<Option<Vec<PendingImage>>, String> {
    unsafe {
        let has_dib = IsClipboardFormatAvailable(CF_DIB).is_ok()
            || IsClipboardFormatAvailable(CF_DIBV5).is_ok();
        let has_hdrop = IsClipboardFormatAvailable(CF_HDROP).is_ok();
        if !has_dib && !has_hdrop {
            return Ok(None);
        }

        if OpenClipboard(hwnd).is_err() {
            return Ok(None);
        }

        let result = (|| -> Result<Option<Vec<PendingImage>>, String> {
            // 1. Check copied image files first (CF_HDROP)
            if has_hdrop {
                if let Ok(handle) = GetClipboardData(CF_HDROP) {
                    let hdrop = HDROP(handle.0);
                    let count = DragQueryFileW(hdrop, 0xFFFF_FFFF, None);
                    if count > 0 {
                        let mut paths = Vec::new();
                        let mut all_images = true;
                        for i in 0..count {
                            let len = DragQueryFileW(hdrop, i, None);
                            let mut buf = vec![0u16; (len + 1) as usize];
                            DragQueryFileW(hdrop, i, Some(&mut buf));
                            let s = String::from_utf16_lossy(&buf[..len as usize]);
                            let p = Path::new(&s);
                            if is_image_path(p) {
                                paths.push(p.to_path_buf());
                            } else {
                                all_images = false;
                                break;
                            }
                        }
                        if all_images && !paths.is_empty() {
                            let mut loaded = Vec::new();
                            for p in paths {
                                *next_id += 1;
                                loaded.push(load_image_from_path(&p, *next_id)?);
                            }
                            return Ok(Some(loaded));
                        }
                    }
                }
            }

            // 2. Check raw bitmap in clipboard (CF_DIB preferred for broadest compatibility)
            if has_dib {
                let fmt = if IsClipboardFormatAvailable(CF_DIB).is_ok() {
                    CF_DIB
                } else {
                    CF_DIBV5
                };
                if let Ok(handle) = GetClipboardData(fmt) {
                    let hglob = HGLOBAL(handle.0);
                    let size = GlobalSize(hglob);
                    if size >= 40 {
                        let ptr = GlobalLock(hglob) as *const u8;
                        if !ptr.is_null() {
                            let dib = std::slice::from_raw_parts(ptr, size).to_vec();
                            let _ = GlobalUnlock(hglob);

                            let img = decode_dib_to_image(&dib)?;
                            *next_id += 1;
                            let filename = format!("paste_{}.png", now_filename_stamp());
                            let pending = encode_pending_from_dynamic(img, filename, *next_id)?;
                            return Ok(Some(vec![pending]));
                        }
                    }
                }
            }

            Ok(None)
        })();

        let _ = CloseClipboard();
        result
    }
}

fn decode_dib_to_image(dib: &[u8]) -> Result<DynamicImage, String> {
    if dib.len() < 40 {
        return Err("剪贴板图片数据不完整".to_string());
    }
    let bi_size = u32::from_le_bytes([dib[0], dib[1], dib[2], dib[3]]);
    let bi_bit_count = u16::from_le_bytes([dib[14], dib[15]]);
    let bi_compression = u32::from_le_bytes([dib[16], dib[17], dib[18], dib[19]]);
    let bi_clr_used = u32::from_le_bytes([dib[32], dib[33], dib[34], dib[35]]);

    let color_table_bytes: u32 = if bi_clr_used > 0 {
        bi_clr_used.saturating_mul(4)
    } else if bi_bit_count <= 8 {
        (1u32 << bi_bit_count).saturating_mul(4)
    } else if bi_compression == 3 && bi_size == 40 {
        // BI_BITFIELDS with BITMAPINFOHEADER includes 3 DWORD masks after the 40-byte header
        12
    } else {
        0
    };

    let pixel_offset = 14u32
        .saturating_add(bi_size)
        .saturating_add(color_table_bytes);
    let file_size = 14u32.saturating_add(dib.len() as u32);

    let mut bmp = Vec::with_capacity(14 + dib.len());
    bmp.extend_from_slice(b"BM");
    bmp.extend_from_slice(&file_size.to_le_bytes());
    bmp.extend_from_slice(&[0u8; 4]);
    bmp.extend_from_slice(&pixel_offset.to_le_bytes());
    bmp.extend_from_slice(dib);

    image::load_from_memory_with_format(&bmp, ImageFormat::Bmp)
        .map_err(|e| format!("解析剪贴板截图失败: {}", e))
}

fn is_image_path(path: &Path) -> bool {
    let Some(ext) = path.extension().and_then(|s| s.to_str()) else {
        return false;
    };
    matches!(
        ext.to_ascii_lowercase().as_str(),
        "png" | "jpg" | "jpeg" | "webp" | "bmp" | "gif"
    )
}

pub fn copy_text_to_clipboard(hwnd: HWND, text: &str) -> bool {
    unsafe {
        if OpenClipboard(hwnd).is_err() {
            return false;
        }
        let ok = (|| -> bool {
            if EmptyClipboard().is_err() {
                return false;
            }
            let wide: Vec<u16> = text.encode_utf16().chain(std::iter::once(0)).collect();
            let byte_len = wide.len() * 2;
            let Ok(hmem) = GlobalAlloc(GMEM_MOVEABLE, byte_len) else {
                return false;
            };
            let ptr = GlobalLock(hmem) as *mut u16;
            if ptr.is_null() {
                return false;
            }
            std::ptr::copy_nonoverlapping(wide.as_ptr(), ptr, wide.len());
            let _ = GlobalUnlock(hmem);
            SetClipboardData(CF_UNICODETEXT, HANDLE(hmem.0)).is_ok()
        })();
        let _ = CloseClipboard();
        ok
    }
}

pub fn pick_image_files(hwnd: HWND) -> Vec<std::path::PathBuf> {
    unsafe {
        let mut file_buf = vec![0u16; 4096];
        let filter: Vec<u16> = "图片文件 (*.png;*.jpg;*.jpeg;*.webp;*.bmp;*.gif)\0*.png;*.jpg;*.jpeg;*.webp;*.bmp;*.gif\0所有文件 (*.*)\0*.*\0\0"
            .encode_utf16()
            .collect();
        let title: Vec<u16> = "选择要添加的图片\0".encode_utf16().collect();

        let mut ofn = OPENFILENAMEW {
            lStructSize: std::mem::size_of::<OPENFILENAMEW>() as u32,
            hwndOwner: hwnd,
            lpstrFilter: PCWSTR(filter.as_ptr()),
            lpstrFile: PWSTR(file_buf.as_mut_ptr()),
            nMaxFile: file_buf.len() as u32,
            lpstrTitle: PCWSTR(title.as_ptr()),
            Flags: OFN_EXPLORER | OFN_FILEMUSTEXIST | OFN_PATHMUSTEXIST | OFN_ALLOWMULTISELECT,
            ..Default::default()
        };

        if !GetOpenFileNameW(&mut ofn).as_bool() {
            return Vec::new();
        }

        // Parse single or multi-select null-separated UTF-16 buffer
        let mut parts = Vec::new();
        let mut start = 0;
        while start < file_buf.len() {
            let mut end = start;
            while end < file_buf.len() && file_buf[end] != 0 {
                end += 1;
            }
            if end == start {
                break;
            }
            parts.push(String::from_utf16_lossy(&file_buf[start..end]));
            start = end + 1;
        }

        if parts.is_empty() {
            Vec::new()
        } else if parts.len() == 1 {
            vec![std::path::PathBuf::from(&parts[0])]
        } else {
            let dir = Path::new(&parts[0]);
            parts[1..].iter().map(|name| dir.join(name)).collect()
        }
    }
}
