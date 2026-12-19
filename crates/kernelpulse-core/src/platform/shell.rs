//! Shell information about an executable (Windows): version strings and the icon.
//!
//! The functions exist on every platform and answer `None` outside Windows.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, channel};

/// Strings of the version resource of an executable.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct VersionStrings {
    pub file_description: Option<String>,
    pub company_name: Option<String>,
}

/// An icon as straight (not premultiplied) RGBA pixels, row by row.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RgbaIcon {
    pub width: u32,
    pub height: u32,
    pub data: Vec<u8>,
}

/// `FileDescription` and `CompanyName` of `exe`. These strings are chosen by whoever built the
/// file: they are displayed, never trusted.
pub fn version_strings(exe: &Path) -> Option<VersionStrings> {
    imp::version_strings(exe)
}

/// The large shell icon of `exe`.
pub fn icon_rgba(exe: &Path) -> Option<RgbaIcon> {
    imp::icon_rgba(exe)
}

/// `FileVersion` of `exe` (else its `ProductVersion`), as the file states it. Windows only.
pub fn file_version(exe: &Path) -> Option<String> {
    imp::file_version(exe)
}

/// Argument that makes `explorer.exe` open the folder of `file` with the file selected. Quotes
/// are dropped: they cannot be part of a Windows path, and one would end the argument early.
pub fn explorer_select_args(file: &Path) -> String {
    format!("/select,\"{}\"", file.to_string_lossy().replace('"', ""))
}

/// The form of `path` that Windows accepts beyond the 260 characters of the old limit (`\\?\`
/// prefix). Short paths, relative ones and other systems are returned as they are.
pub fn extended_path(path: &Path) -> PathBuf {
    #[cfg(windows)]
    {
        let text = path.to_string_lossy();
        if text.len() >= 260 && !text.starts_with(r"\\?\") {
            if let Some(unc) = text.strip_prefix(r"\\") {
                return PathBuf::from(format!(r"\\?\UNC\{unc}"));
            }
            if text.as_bytes().get(1) == Some(&b':') {
                return PathBuf::from(format!(r"\\?\{text}"));
            }
        }
    }
    path.to_path_buf()
}

/// Only one launch at a time: a second click while one is under way starts nothing.
static LAUNCHING: AtomicBool = AtomicBool::new(false);

/// Takes the single launch back when dropped: at the end of the job, and when it panics.
struct EndsLaunch;

impl Drop for EndsLaunch {
    fn drop(&mut self) {
        LAUNCHING.store(false, Ordering::SeqCst);
    }
}

/// Runs `job` on a dedicated thread (the system calls can take long, and some need a thread of
/// their own to live on). `None` when a launch is already under way or no thread could start;
/// otherwise the receiver gets `true` when the job succeeded, `false` when it failed.
fn launch(file: &Path, job: fn(&Path) -> bool) -> Option<Receiver<bool>> {
    if LAUNCHING.swap(true, Ordering::SeqCst) {
        return None;
    }
    let (answer, result) = channel();
    let file = file.to_path_buf();
    let spawned = std::thread::Builder::new()
        .name("shell-launch".into())
        .spawn(move || {
            let ends = EndsLaunch;
            let ok = imp::on_com_thread(|| job(&file));
            drop(ends);
            let _ = answer.send(ok);
        });
    if spawned.is_err() {
        LAUNCHING.store(false, Ordering::SeqCst);
        return None;
    }
    Some(result)
}

/// Opens the folder that holds `file`, in the file manager, off the calling thread.
pub fn open_location(file: &Path) -> Option<Receiver<bool>> {
    launch(file, imp::open_location)
}

/// Shows the properties window of the system for `file` (Windows only), off the calling thread:
/// the answer comes once the shell has taken the request (about a second), not when the window
/// is closed: the window lives on a thread the shell creates in our process.
pub fn show_properties(file: &Path) -> Option<Receiver<bool>> {
    launch(file, imp::show_properties)
}

#[cfg(windows)]
mod imp {
    use std::ffi::c_void;
    use std::os::windows::ffi::OsStrExt;
    use std::path::{Path, PathBuf};

    use windows_sys::Win32::Graphics::Gdi::{
        BI_RGB, BITMAP, BITMAPINFO, BITMAPINFOHEADER, CreateCompatibleDC, DIB_RGB_COLORS, DeleteDC,
        DeleteObject, GetDIBits, GetObjectW,
    };
    use windows_sys::Win32::Storage::FileSystem::{
        GetFileVersionInfoSizeW, GetFileVersionInfoW, VerQueryValueW,
    };
    use windows_sys::Win32::System::Com::{
        COINIT_APARTMENTTHREADED, CoInitializeEx, CoUninitialize,
    };
    use windows_sys::Win32::System::SystemInformation::GetWindowsDirectoryW;
    use windows_sys::Win32::UI::Shell::{
        SEE_MASK_FLAG_NO_UI, SEE_MASK_INVOKEIDLIST, SEE_MASK_NOASYNC, SHELLEXECUTEINFOW,
        SHFILEINFOW, SHGFI_ICON, SHGFI_LARGEICON, SHGetFileInfoW, ShellExecuteExW, ShellExecuteW,
    };
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        DestroyIcon, GetIconInfo, ICONINFO, SW_SHOWNORMAL,
    };

    use super::{RgbaIcon, VersionStrings};

    fn wide_str(text: &str) -> Vec<u16> {
        text.encode_utf16().chain([0]).collect()
    }

    /// Reads one string of the version resource: `\StringFileInfo\<lang+codepage>\<name>`.
    fn query_string(block: &[u32], lang_codepage: &str, name: &str) -> Option<String> {
        let sub_block = wide_str(&format!("\\StringFileInfo\\{lang_codepage}\\{name}"));
        let mut value: *mut c_void = std::ptr::null_mut();
        let mut len = 0u32;
        // SAFETY: `block` holds a version resource filled by GetFileVersionInfoW and outlives
        // the call; the returned pointer lies inside `block` and is copied before returning.
        let found = unsafe {
            VerQueryValueW(
                block.as_ptr().cast(),
                sub_block.as_ptr(),
                &mut value,
                &mut len,
            )
        };
        if found == 0 || value.is_null() || len == 0 {
            return None;
        }
        // SAFETY: for string values `len` is the number of UTF-16 units, including the NUL, of
        // the data that `value` points to inside `block`.
        let units = unsafe { std::slice::from_raw_parts(value as *const u16, len as usize) };
        let text = String::from_utf16_lossy(units);
        let text = text.trim_end_matches('\0').trim();
        (!text.is_empty()).then(|| text.to_string())
    }

    /// The `(language, code page)` pairs declared by the file, as 8 hexadecimal digits.
    fn translations(block: &[u32]) -> Vec<String> {
        let sub_block = wide_str("\\VarFileInfo\\Translation");
        let mut value: *mut c_void = std::ptr::null_mut();
        let mut len = 0u32;
        // SAFETY: same contract as in `query_string`.
        let found = unsafe {
            VerQueryValueW(
                block.as_ptr().cast(),
                sub_block.as_ptr(),
                &mut value,
                &mut len,
            )
        };
        let mut result = Vec::new();
        if found != 0 && !value.is_null() {
            // SAFETY: the translation value is an array of `len` bytes made of u16 pairs, laid
            // out inside `block` (4-byte aligned).
            let words =
                unsafe { std::slice::from_raw_parts(value as *const u16, (len / 2) as usize) };
            for pair in words.chunks_exact(2) {
                result.push(format!("{:04X}{:04X}", pair[0], pair[1]));
            }
        }
        // Common fallbacks: US English Unicode and Windows-1252, language neutral Unicode.
        for fallback in ["040904B0", "040904E4", "000004B0"] {
            if !result.iter().any(|t| t == fallback) {
                result.push(fallback.to_string());
            }
        }
        result
    }

    /// The version resource of `exe`, in a buffer the other functions of this module read.
    fn version_block(exe: &Path) -> Option<Vec<u32>> {
        let path: Vec<u16> = exe.as_os_str().encode_wide().chain([0]).collect();
        let mut handle = 0u32;
        // SAFETY: `path` is a NUL-terminated UTF-16 buffer.
        let size = unsafe { GetFileVersionInfoSizeW(path.as_ptr(), &mut handle) };
        if size == 0 {
            return None;
        }
        // u32 elements keep the buffer 4-byte aligned, as the version resource expects.
        let mut block = vec![0u32; (size as usize).div_ceil(4)];
        // SAFETY: `block` is at least `size` bytes long.
        let ok = unsafe { GetFileVersionInfoW(path.as_ptr(), 0, size, block.as_mut_ptr().cast()) };
        (ok != 0).then_some(block)
    }

    pub fn file_version(exe: &Path) -> Option<String> {
        let block = version_block(exe)?;
        let translations = translations(&block);
        ["FileVersion", "ProductVersion"]
            .into_iter()
            .find_map(|name| {
                translations
                    .iter()
                    .find_map(|translation| query_string(&block, translation, name))
            })
    }

    /// Runs `f` on a thread that is an apartment of COM, as the shell expects.
    pub fn on_com_thread<R>(f: impl FnOnce() -> R) -> R {
        // SAFETY: plain call; the thread is not yet initialised for COM.
        let initialised =
            unsafe { CoInitializeEx(std::ptr::null(), COINIT_APARTMENTTHREADED as u32) } >= 0;
        let result = f();
        if initialised {
            // SAFETY: balances the successful `CoInitializeEx` above on this same thread.
            unsafe { CoUninitialize() };
        }
        result
    }

    /// `explorer.exe` by its full path (the one of the Windows folder), never found by name.
    fn explorer_path() -> Option<PathBuf> {
        let mut dir = [0u16; 260];
        // SAFETY: the buffer is 260 UTF-16 units long, as announced.
        let len = unsafe { GetWindowsDirectoryW(dir.as_mut_ptr(), dir.len() as u32) } as usize;
        (len > 0 && len < dir.len())
            .then(|| PathBuf::from(String::from_utf16_lossy(&dir[..len])).join("explorer.exe"))
    }

    pub fn open_location(file: &Path) -> bool {
        let Some(explorer) = explorer_path() else {
            return false;
        };
        let args = wide_str(&super::explorer_select_args(file));
        let verb = wide_str("open");
        let program: Vec<u16> = explorer.as_os_str().encode_wide().chain([0]).collect();
        // SAFETY: the three strings are NUL-terminated UTF-16 buffers that outlive the call; the
        // other arguments are null (no parent window, no working directory) or a plain flag.
        let result = unsafe {
            ShellExecuteW(
                std::ptr::null_mut(),
                verb.as_ptr(),
                program.as_ptr(),
                args.as_ptr(),
                std::ptr::null(),
                SW_SHOWNORMAL,
            )
        };
        // Documented: a value above 32 is a success.
        result as isize > 32
    }

    pub fn show_properties(file: &Path) -> bool {
        let path: Vec<u16> = file.as_os_str().encode_wide().chain([0]).collect();
        let verb = wide_str("properties");
        // SAFETY: the structure is plain data for which all-zero is "nothing set".
        let mut info: SHELLEXECUTEINFOW = unsafe { std::mem::zeroed() };
        info.cbSize = std::mem::size_of::<SHELLEXECUTEINFOW>() as u32;
        // No error window of the shell. NOASYNC makes the call return after the shell has started
        // the sheet (about a second); the window then lives on a shell thread of this process.
        info.fMask = SEE_MASK_INVOKEIDLIST | SEE_MASK_FLAG_NO_UI | SEE_MASK_NOASYNC;
        info.lpVerb = verb.as_ptr();
        info.lpFile = path.as_ptr();
        info.nShow = SW_SHOWNORMAL;
        // SAFETY: `info` is filled in and points to `verb` and `path`, which outlive the call.
        unsafe { ShellExecuteExW(&mut info) != 0 }
    }

    pub fn version_strings(exe: &Path) -> Option<VersionStrings> {
        let block = version_block(exe)?;
        let mut strings = VersionStrings::default();
        for translation in translations(&block) {
            strings.file_description = strings
                .file_description
                .or_else(|| query_string(&block, &translation, "FileDescription"));
            strings.company_name = strings
                .company_name
                .or_else(|| query_string(&block, &translation, "CompanyName"));
            if strings.file_description.is_some() && strings.company_name.is_some() {
                break;
            }
        }
        (strings != VersionStrings::default()).then_some(strings)
    }

    /// Reads the pixels of a bitmap as 32-bit BGRA, top row first.
    ///
    /// # Safety
    /// `bitmap` must be a valid bitmap handle of `width` x `height` pixels, not selected in a
    /// device context.
    unsafe fn bitmap_bgra(
        dc: *mut c_void,
        bitmap: *mut c_void,
        width: i32,
        height: i32,
    ) -> Option<Vec<u8>> {
        let mut info = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: width,
                // Negative height: top-down rows.
                biHeight: -height,
                biPlanes: 1,
                biBitCount: 32,
                biCompression: BI_RGB,
                biSizeImage: 0,
                biXPelsPerMeter: 0,
                biYPelsPerMeter: 0,
                biClrUsed: 0,
                biClrImportant: 0,
            },
            bmiColors: [Default::default()],
        };
        let mut pixels = vec![0u8; width as usize * height as usize * 4];
        // SAFETY: `pixels` has room for `height` rows of `width` 32-bit pixels, as declared in
        // `info`; the caller guarantees the bitmap handle.
        let lines = unsafe {
            GetDIBits(
                dc,
                bitmap,
                0,
                height as u32,
                pixels.as_mut_ptr().cast(),
                &mut info,
                DIB_RGB_COLORS,
            )
        };
        (lines != 0).then_some(pixels)
    }

    pub fn icon_rgba(exe: &Path) -> Option<RgbaIcon> {
        let path: Vec<u16> = exe.as_os_str().encode_wide().chain([0]).collect();
        let mut file_info = SHFILEINFOW::default();
        // SAFETY: `path` is NUL-terminated and `file_info` is a valid output structure of the
        // size passed along.
        let found = unsafe {
            SHGetFileInfoW(
                path.as_ptr(),
                0,
                &mut file_info,
                std::mem::size_of::<SHFILEINFOW>() as u32,
                SHGFI_ICON | SHGFI_LARGEICON,
            )
        };
        if found == 0 || file_info.hIcon.is_null() {
            return None;
        }
        let icon = file_info.hIcon;
        let mut icon_info = ICONINFO {
            fIcon: 0,
            xHotspot: 0,
            yHotspot: 0,
            hbmMask: std::ptr::null_mut(),
            hbmColor: std::ptr::null_mut(),
        };
        // SAFETY: `icon` is the live icon handle returned above; `icon_info` is a valid output
        // structure. The two bitmaps it receives and the icon itself are released below on every
        // path, the device context too.
        unsafe {
            let result = if GetIconInfo(icon, &mut icon_info) != 0 && !icon_info.hbmColor.is_null()
            {
                read_icon(&icon_info)
            } else {
                None
            };
            if !icon_info.hbmColor.is_null() {
                DeleteObject(icon_info.hbmColor);
            }
            if !icon_info.hbmMask.is_null() {
                DeleteObject(icon_info.hbmMask);
            }
            DestroyIcon(icon);
            result
        }
    }

    /// Converts the bitmaps of an icon to RGBA.
    ///
    /// # Safety
    /// `info` must hold valid bitmap handles obtained from `GetIconInfo`.
    unsafe fn read_icon(info: &ICONINFO) -> Option<RgbaIcon> {
        // SAFETY: the bitmap handle is valid per the function contract; BITMAP is plain data.
        let mut bitmap: BITMAP = unsafe { std::mem::zeroed() };
        let got = unsafe {
            GetObjectW(
                info.hbmColor,
                std::mem::size_of::<BITMAP>() as i32,
                (&mut bitmap as *mut BITMAP).cast(),
            )
        };
        if got == 0 || bitmap.bmWidth <= 0 || bitmap.bmHeight <= 0 {
            return None;
        }
        let (width, height) = (bitmap.bmWidth, bitmap.bmHeight);
        // SAFETY: creating a memory device context compatible with the screen; deleted below.
        let dc = unsafe { CreateCompatibleDC(std::ptr::null_mut()) };
        if dc.is_null() {
            return None;
        }
        // SAFETY: the bitmaps are valid and not selected into any context.
        let (color, mask) = unsafe {
            (
                bitmap_bgra(dc, info.hbmColor, width, height),
                if info.hbmMask.is_null() {
                    None
                } else {
                    bitmap_bgra(dc, info.hbmMask, width, height)
                },
            )
        };
        // SAFETY: `dc` was created above and is deleted once.
        unsafe {
            DeleteDC(dc);
        }
        let mut data = color?;
        // Old icons have no alpha channel (every alpha is 0): use the mask instead, where a
        // black mask pixel means "opaque".
        let has_alpha = data.chunks_exact(4).any(|px| px[3] != 0);
        for (index, px) in data.chunks_exact_mut(4).enumerate() {
            px.swap(0, 2); // BGRA -> RGBA
            if !has_alpha {
                let transparent = mask
                    .as_ref()
                    .is_some_and(|m| m.get(index * 4).is_some_and(|&b| b != 0));
                px[3] = if transparent { 0 } else { 255 };
            }
        }
        Some(RgbaIcon {
            width: width as u32,
            height: height as u32,
            data,
        })
    }
}

#[cfg(not(windows))]
mod imp {
    use std::path::Path;

    use super::{RgbaIcon, VersionStrings};

    pub fn version_strings(_exe: &Path) -> Option<VersionStrings> {
        None
    }

    pub fn icon_rgba(_exe: &Path) -> Option<RgbaIcon> {
        None
    }

    pub fn file_version(_exe: &Path) -> Option<String> {
        None
    }

    pub fn on_com_thread<R>(f: impl FnOnce() -> R) -> R {
        f()
    }

    /// The folder of the file, handed to the desktop's own opener.
    pub fn open_location(file: &Path) -> bool {
        let Some(folder) = file.parent().filter(|p| !p.as_os_str().is_empty()) else {
            return false;
        };
        let Ok(mut child) = std::process::Command::new("xdg-open")
            .arg(folder)
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .spawn()
        else {
            return false;
        };
        // An opener that stays in the foreground must not hold the single launch for long: after
        // a few seconds it is taken as started and left to a thread that reaps it.
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(3);
        loop {
            match child.try_wait() {
                Ok(Some(status)) => return status.success(),
                Ok(None) if std::time::Instant::now() < deadline => {
                    std::thread::sleep(std::time::Duration::from_millis(50));
                }
                Ok(None) => {
                    std::thread::spawn(move || {
                        let _ = child.wait();
                    });
                    return true;
                }
                Err(_) => return false,
            }
        }
    }

    pub fn show_properties(_file: &Path) -> bool {
        false
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn panics(_: &Path) -> bool {
        panic!("scripted failure of the launch");
    }

    fn succeeds(_: &Path) -> bool {
        true
    }

    /// A job that panics must not leave the single launch taken: every later click would be
    /// refused without a word.
    #[test]
    fn a_launch_that_panics_does_not_block_the_next_one() {
        let first = launch(Path::new("file"), panics).expect("the first launch starts");
        // No answer will come: the job died, and the channel closes.
        assert!(first.recv().is_err());
        let second =
            launch(Path::new("file"), succeeds).expect("the next launch is not refused");
        assert_eq!(second.recv(), Ok(true));
    }
}
