//! Export an explorer item through the same OLE data object Windows Explorer uses.
use std::{ffi::c_void, path::Path};

use anyhow::{Context, Result, bail};
use gpui::{App, PromptLevel, Window};
use raw_window_handle::{HasWindowHandle, RawWindowHandle};
use windows::{
    Win32::{
        Foundation::{
            DRAGDROP_S_CANCEL, DRAGDROP_S_DROP, DRAGDROP_S_USEDEFAULTCURSORS, HWND, POINT, S_OK,
        },
        System::{
            Com::IDataObject,
            Ole::{DROPEFFECT, DROPEFFECT_COPY, DoDragDrop, IDropSource, IDropSource_Impl},
            SystemServices::{MK_LBUTTON, MODIFIERKEYS_FLAGS},
        },
        UI::{
            Input::KeyboardAndMouse::{GetAsyncKeyState, VK_LBUTTON, VK_RBUTTON},
            Shell::{BHID_DataObject, IShellItem, SHCreateItemFromParsingName},
            WindowsAndMessaging::{
                GA_ROOT, GetAncestor, GetCursorPos, GetSystemMetrics, IsWindow, SM_SWAPBUTTON,
                WindowFromPoint,
            },
        },
    },
    core::{BOOL, HRESULT, HSTRING, implement},
};

#[implement(IDropSource)]
struct FileDrag;

impl IDropSource_Impl for FileDrag_Impl {
    fn QueryContinueDrag(&self, escape: BOOL, keys: MODIFIERKEYS_FLAGS) -> HRESULT {
        if escape.as_bool() {
            DRAGDROP_S_CANCEL
        } else if !keys.contains(MK_LBUTTON) {
            DRAGDROP_S_DROP
        } else {
            S_OK
        }
    }

    fn GiveFeedback(&self, _: DROPEFFECT) -> HRESULT {
        DRAGDROP_S_USEDEFAULTCURSORS
    }
}

fn run_shell_drag(data: &IDataObject) -> windows::core::Result<()> {
    let source: IDropSource = FileDrag.into();
    let mut result = DROPEFFECT::default();
    unsafe { DoDragDrop(data, &source, DROPEFFECT_COPY, &mut result) }.ok()
}

fn shell_data(path: &Path) -> Result<IDataObject> {
    let absolute = dunce::canonicalize(path)?;
    let name = HSTRING::from(absolute.as_os_str());
    // GPUI initializes OLE on its Windows UI thread. Both interfaces remain on that thread.
    let item: IShellItem = unsafe { SHCreateItemFromParsingName(&name, None) }
        .with_context(|| format!("Opening {} in the Windows shell", path.display()))?;
    unsafe { item.BindToHandler(None, &BHID_DataObject) }.context("Preparing the file for dragging")
}

fn native_window(window: &Window) -> Result<HWND> {
    let RawWindowHandle::Win32(handle) = HasWindowHandle::window_handle(window)?.as_raw() else {
        bail!("The file drag requires a Windows window");
    };
    Ok(HWND(handle.hwnd.get() as *mut c_void))
}

pub(super) fn pointer_outside(window: &Window) -> bool {
    // SetCapture keeps mouse events flowing to GPUI while another app covers its window.
    // Screen coordinates reveal the actual drop target even inside our client rectangle.
    let Ok(source) = native_window(window) else {
        return false;
    };
    let mut position = POINT::default();
    unsafe {
        GetCursorPos(&mut position).is_ok()
            && GetAncestor(WindowFromPoint(position), GA_ROOT) != GetAncestor(source, GA_ROOT)
    }
}

pub(super) fn drag_file(window: &Window, path: &Path, cx: &App) -> Result<()> {
    let hwnd = native_window(window)?;
    let data = shell_data(path)?;
    let window_handle = window.window_handle();
    let mut app = cx.to_async();

    // OLE runs a nested message loop. Leave the GPUI input handler before entering it so the
    // editor can receive paint, focus, and other events during the drag.
    cx.foreground_executor()
        .spawn(async move {
            // GetAsyncKeyState reads physical buttons. The explorer gesture uses the logical primary button.
            let primary = if unsafe { GetSystemMetrics(SM_SWAPBUTTON) } == 0 {
                VK_LBUTTON
            } else {
                VK_RBUTTON
            };
            if !unsafe { IsWindow(Some(hwnd)) }.as_bool()
                || unsafe { GetAsyncKeyState(primary.0 as i32) } >= 0
            {
                return;
            }
            if let Err(error) = run_shell_drag(&data) {
                let _ = window_handle.update(&mut app, |_, w, cx| {
                    w.prompt(
                        PromptLevel::Warning,
                        "Could not drag the file",
                        Some(&error.to_string()),
                        &["OK"],
                        cx,
                    )
                });
            }
        })
        .detach();
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{ffi::OsString, os::windows::ffi::OsStringExt, path::PathBuf};
    use windows::Win32::{
        System::{
            Com::{DVASPECT_CONTENT, FORMATETC, TYMED_HGLOBAL},
            Ole::{CF_HDROP, OleInitialize, OleUninitialize, ReleaseStgMedium},
        },
        UI::Shell::{DragQueryFileW, HDROP},
    };

    #[test]
    fn explorer_can_read_the_filesystem_path() -> Result<()> {
        let source = tempfile::tempdir()?;
        let path = source.path().join("Élytra sample.png");
        std::fs::write(&path, [])?;
        unsafe { OleInitialize(None)? };
        struct Apartment;
        impl Drop for Apartment {
            fn drop(&mut self) {
                unsafe { OleUninitialize() }
            }
        }
        let _apartment = Apartment;
        let data = shell_data(&path)?;
        let format = FORMATETC {
            cfFormat: CF_HDROP.0,
            dwAspect: DVASPECT_CONTENT.0,
            lindex: -1,
            tymed: TYMED_HGLOBAL.0 as u32,
            ..Default::default()
        };
        let mut medium = unsafe { data.GetData(&format)? };
        let files = HDROP(unsafe { medium.u.hGlobal }.0);
        let count = unsafe { DragQueryFileW(files, u32::MAX, None) };
        let length = unsafe { DragQueryFileW(files, 0, None) } as usize;
        let mut name = vec![0; length + 1];
        let written = unsafe { DragQueryFileW(files, 0, Some(&mut name)) } as usize;
        unsafe { ReleaseStgMedium(&mut medium) };
        assert_eq!(count, 1);
        let exported = PathBuf::from(OsString::from_wide(&name[..written]));
        assert_eq!(dunce::canonicalize(exported)?, dunce::canonicalize(path)?);
        Ok(())
    }
}
