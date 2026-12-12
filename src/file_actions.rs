//! Native actions for a single saved recording.

use std::path::{Path, PathBuf};

use windows::Win32::Storage::FileSystem::{MOVE_FILE_FLAGS, MoveFileExW};
use windows::Win32::System::Com::{DVASPECT_CONTENT, FORMATETC, IDataObject, TYMED_HGLOBAL};
use windows::Win32::System::Ole::{
    CF_HDROP, DROPEFFECT_COPY, OleFlushClipboard, OleInitialize, OleSetClipboard, OleUninitialize,
};
use windows::Win32::UI::Input::KeyboardAndMouse::{GetKeyState, ReleaseCapture, VK_LBUTTON};
use windows::Win32::UI::Shell::{
    BHID_DataObject, BHID_Transfer, FOLDERID_RecycleBinFolder, IShellItem, ITransferSource,
    KF_FLAG_DEFAULT, SHCreateItemFromParsingName, SHDoDragDrop, SHGetKnownFolderItem, TSF_NORMAL,
};
use windows::core::{HSTRING, Result as WinResult};

fn reserved_device(name: &str) -> bool {
    // Windows also resolves device names with extensions, spaces before the
    // first dot, and superscript digits in COM/LPT aliases.
    let device = name
        .split('.')
        .next()
        .unwrap_or_default()
        .trim_end_matches(' ')
        .to_ascii_uppercase();
    matches!(
        device.as_str(),
        "CON" | "PRN" | "AUX" | "NUL" | "CONIN$" | "CONOUT$" | "CLOCK$"
    ) || matches!(
        device
            .strip_prefix("COM")
            .or_else(|| device.strip_prefix("LPT")),
        Some("0" | "1" | "2" | "3" | "4" | "5" | "6" | "7" | "8" | "9" | "¹" | "²" | "³")
    )
}

fn gif_name(name: &str) -> Result<String, String> {
    let stem = match name.rsplit_once('.') {
        Some((stem, ext)) if ext.eq_ignore_ascii_case("gif") => stem,
        _ => name,
    };
    if stem.trim().is_empty()
        || stem.ends_with([' ', '.'])
        || stem.chars().any(|c| c < ' ' || r#"<>:"/\|?*"#.contains(c))
        || reserved_device(stem)
    {
        return Err("Enter a valid Windows file name without a folder.".into());
    }
    if stem.encode_utf16().count() + 4 > 255 {
        return Err("The GIF file name is too long.".into());
    }
    Ok(if stem == name {
        format!("{stem}.gif")
    } else {
        name.to_owned()
    })
}

fn check_gif(path: &Path) -> Result<(), String> {
    if !path
        .extension()
        .is_some_and(|ext| ext.eq_ignore_ascii_case("gif"))
        || path
            .file_name()
            .is_none_or(|name| name.as_encoded_bytes().contains(&b':'))
    {
        return Err("Choose a GIF file.".into());
    }
    let metadata = path
        .symlink_metadata()
        .map_err(|e| format!("Cannot access the GIF: {e}"))?;
    if !metadata.is_file() {
        return Err("The recording must be a regular file.".into());
    }
    Ok(())
}

/// Accepts a single name with or without the .gif extension. Never replaces a file.
pub fn rename_gif(path: &Path, new_name: &str) -> Result<PathBuf, String> {
    let target = path.with_file_name(gif_name(new_name)?);
    check_gif(path)?;
    if path != target {
        // SAFETY: both strings live through the call. No REPLACE_EXISTING flag:
        // Windows checks for a collision as part of the rename itself.
        unsafe {
            MoveFileExW(
                &HSTRING::from(path),
                &HSTRING::from(target.as_path()),
                MOVE_FILE_FLAGS::default(),
            )
        }
        .map_err(|e| format!("Could not rename the GIF: {e}"))?;
    }
    Ok(target)
}

fn with_item(path: &Path, action: impl FnOnce(&IShellItem) -> WinResult<()>) -> Result<(), String> {
    check_gif(path)?;
    let full_path = std::path::absolute(path).map_err(|e| e.to_string())?;
    // SAFETY: OLE uses the calling thread's STA. Balance even an existing
    // initialization from winit and release every interface before leaving.
    unsafe {
        OleInitialize(None).map_err(|e| e.to_string())?;
        let result = SHCreateItemFromParsingName(&HSTRING::from(full_path.as_path()), None)
            .and_then(|item| action(&item));
        OleUninitialize();
        result.map_err(|e| e.to_string())
    }
}

/// Caller confirms first. Request only a transfer to the system Recycle Bin.
/// No delete operation is queued if recycling is unavailable.
pub fn recycle_gif(path: &Path) -> Result<(), String> {
    with_item(path, |item| {
        // SAFETY: these Shell interfaces all belong to the current OLE apartment.
        unsafe {
            let source: ITransferSource = item.GetParent()?.BindToHandler(None, &BHID_Transfer)?;
            let bin: IShellItem =
                SHGetKnownFolderItem(&FOLDERID_RecycleBinFolder, KF_FLAG_DEFAULT, None)?;
            source.RecycleItem(item, &bin, TSF_NORMAL.0 as u32)?;
        }
        Ok(())
    })
    .map_err(|e| format!("Could not move the GIF to the Recycle Bin: {e}"))
}

const FILE_DROP: FORMATETC = FORMATETC {
    cfFormat: CF_HDROP.0,
    ptd: std::ptr::null_mut(),
    dwAspect: DVASPECT_CONTENT.0,
    lindex: -1,
    tymed: TYMED_HGLOBAL.0 as u32,
};

fn file_data(item: &IShellItem) -> WinResult<IDataObject> {
    // SAFETY: the Shell provides the data object for this file. Require a
    // file list in global memory before starting the drag or changing the clipboard.
    unsafe {
        let data: IDataObject = item.BindToHandler(None, &BHID_DataObject)?;
        data.QueryGetData(&FILE_DROP).ok()?;
        Ok(data)
    }
}

/// Run once on the Rune thread when a left-button drag crosses the threshold.
/// The Shell runs the modal drag loop. Cancellation is a normal outcome.
pub fn drag_file(path: &Path) -> Result<(), String> {
    with_item(path, |item| {
        let data = file_data(item)?;
        // SAFETY: relinquish winit's pointer capture to OLE on this thread.
        // Windows supplies the drop source and drag image.
        unsafe {
            if GetKeyState(VK_LBUTTON.0.into()) < 0 {
                let _ = ReleaseCapture();
                SHDoDragDrop(None, &data, None, DROPEFFECT_COPY)?;
            }
        }
        Ok(())
    })
    .map_err(|e| format!("Could not drag the GIF: {e}"))
}

/// Flush the file object so paste works after the window or worker exits.
pub fn copy_file(path: &Path) -> Result<(), String> {
    with_item(path, |item| {
        let data = file_data(item)?;
        // SAFETY: data stays alive in its apartment through both calls.
        unsafe {
            OleSetClipboard(&data)?;
            OleFlushClipboard()
        }
    })
    .map_err(|e| format!("Could not copy the GIF: {e}"))
}

#[cfg(test)]
mod tests;
