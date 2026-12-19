//! 32 px exe icon → PNG (L06 "Add app", R47): resources only via `SHDefExtractIconW` (the exe never runs and
//! no shell extension handler loads), encoded with WIC into a memory stream. Blocks: call via `spawn_blocking`.

use std::ffi::c_void;

use windows::Win32::Graphics::Imaging::{
    CLSID_WICImagingFactory, GUID_ContainerFormatPng, GUID_WICPixelFormat32bppBGRA, IWICBitmap,
    IWICImagingFactory, WICBitmapEncoderNoCache,
};
use windows::Win32::Storage::FileSystem::GetDriveTypeW;
use windows::Win32::System::Com::{
    CLSCTX_INPROC_SERVER, CoCreateInstance, IStream, STREAM_SEEK_CUR, STREAM_SEEK_SET,
};
use windows::Win32::UI::Shell::{SHCreateMemStream, SHDefExtractIconW};
use windows::Win32::UI::WindowsAndMessaging::{DestroyIcon, HICON};
use windows::core::PCWSTR;

use crate::win::{ComScope, wide};

const ICON_PX: u32 = 32;
/// Largest PNG handed back; the data URL limit (16 KiB) is checked again by the caller.
const MAX_PNG_BYTES: u64 = 12 * 1024;
/// `GetDriveTypeW` results of local drives (removable, fixed, CD-ROM, RAM disk); remote, unknown and
/// no-root drives are never touched (SMB/NTLM, R47).
const LOCAL_DRIVE_TYPES: [u32; 4] = [2, 3, 5, 6];

/// PNG of the exe's 32 px icon; `None` for a non-normalizable path, a non-local drive (checked before any
/// file access), no icon, or an encoding failure.
pub fn exe_icon_png(path: &str) -> Option<Vec<u8>> {
    let normal = sb_core::exclusions::normalize(path)?;
    if !is_local_drive(&normal[..3]) {
        return None;
    }
    let _com = ComScope::enter();
    let icon = OwnedIcon::extract(path)?;
    encode_png(icon.0).ok().flatten()
}

fn is_local_drive(root: &str) -> bool {
    let root = wide(root);
    // SAFETY: `root` is a NUL-terminated `X:\`; the call only asks the mount manager.
    let kind = unsafe { GetDriveTypeW(PCWSTR(root.as_ptr())) };
    LOCAL_DRIVE_TYPES.contains(&kind)
}

/// An `HICON` destroyed on drop.
struct OwnedIcon(HICON);

impl OwnedIcon {
    fn extract(path: &str) -> Option<Self> {
        let file = wide(path);
        let mut large = HICON::default();
        let size = ICON_PX | (16 << 16);
        // SAFETY: `file` is NUL-terminated; `large` is a writable out-param; no small icon requested.
        let hr =
            unsafe { SHDefExtractIconW(PCWSTR(file.as_ptr()), 0, 0, Some(&mut large), None, size) };
        (hr.is_ok() && !large.is_invalid()).then_some(Self(large))
    }
}

impl Drop for OwnedIcon {
    fn drop(&mut self) {
        // SAFETY: the icon came from SHDefExtractIconW and is destroyed exactly once.
        let _ = unsafe { DestroyIcon(self.0) };
    }
}

fn encode_png(icon: HICON) -> windows::core::Result<Option<Vec<u8>>> {
    // SAFETY: COM is initialized on this thread by the caller; every interface is released on drop.
    unsafe {
        let factory: IWICImagingFactory =
            CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER)?;
        let bitmap = factory.CreateBitmapFromHICON(icon)?;
        let (mut width, mut height) = (0u32, 0u32);
        bitmap.GetSize(&mut width, &mut height)?;
        if width == 0 || height == 0 || width > ICON_PX || height > ICON_PX {
            return Ok(None);
        }
        let Some(stream) = SHCreateMemStream(None) else {
            return Ok(None);
        };
        write_png(&factory, &bitmap, &stream, (width, height))?;
        read_stream(&stream)
    }
}

/// # Safety
/// COM must be initialized on this thread.
unsafe fn write_png(
    factory: &IWICImagingFactory,
    bitmap: &IWICBitmap,
    stream: &IStream,
    (width, height): (u32, u32),
) -> windows::core::Result<()> {
    // SAFETY: the caller holds COM; all pointers are locals that outlive each call.
    unsafe {
        let encoder = factory.CreateEncoder(&GUID_ContainerFormatPng, std::ptr::null())?;
        encoder.Initialize(stream, WICBitmapEncoderNoCache)?;
        let mut frame = None;
        let mut props = None;
        encoder.CreateNewFrame(&mut frame, &mut props)?;
        let frame = frame.ok_or_else(windows::core::Error::empty)?;
        frame.Initialize(props.as_ref())?;
        frame.SetSize(width, height)?;
        let mut format = GUID_WICPixelFormat32bppBGRA;
        frame.SetPixelFormat(&mut format)?;
        frame.WriteSource(bitmap, std::ptr::null())?;
        frame.Commit()?;
        encoder.Commit()
    }
}

/// The encoded bytes, or `None` when they exceed `MAX_PNG_BYTES`.
///
/// # Safety
/// COM must be initialized on this thread.
unsafe fn read_stream(stream: &IStream) -> windows::core::Result<Option<Vec<u8>>> {
    let mut len = 0u64;
    // SAFETY: `len` is a writable local; the stream is a live memory stream.
    unsafe { stream.Seek(0, STREAM_SEEK_CUR, Some(&mut len))? };
    if len == 0 || len > MAX_PNG_BYTES {
        return Ok(None);
    }
    let mut buf = vec![0u8; len as usize];
    let mut read = 0u32;
    // SAFETY: `buf` is writable for `len` bytes (≤ 12 KiB, fits u32); `read` is a writable local.
    unsafe {
        stream.Seek(0, STREAM_SEEK_SET, None)?;
        stream
            .Read(
                buf.as_mut_ptr().cast::<c_void>(),
                len as u32,
                Some(&mut read),
            )
            .ok()?;
    }
    buf.truncate(read as usize);
    Ok(Some(buf))
}
