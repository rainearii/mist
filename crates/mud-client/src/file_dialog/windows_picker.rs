//! Windows Common Item Dialog shared by launcher controls and the Lua host.
use std::path::{Path, PathBuf};

pub fn choose(
    owner: Option<windows::Win32::Foundation::HWND>,
    folder: bool,
    suggested: Option<&str>,
    title: &str,
    directory: Option<&Path>,
) -> windows::core::Result<Option<PathBuf>> {
    use std::{ffi::OsString, os::windows::ffi::OsStringExt};
    use windows::{
        core::{HRESULT, HSTRING},
        Win32::{
            Foundation::ERROR_CANCELLED,
            System::Com::{
                CoCreateInstance, CoInitializeEx, CoTaskMemFree, CoUninitialize, CLSCTX_INPROC_SERVER,
                COINIT_APARTMENTTHREADED,
            },
            UI::Shell::{
                FileOpenDialog, FileSaveDialog, IFileDialog, IShellItem, SHCreateItemFromParsingName,
                FOS_DONTADDTORECENT, FOS_FORCEFILESYSTEM, FOS_NOCHANGEDIR, FOS_NOTESTFILECREATE, FOS_PICKFOLDERS,
                SIGDN_FILESYSPATH,
            },
        },
    };

    struct Apartment;
    impl Drop for Apartment {
        fn drop(&mut self) {
            // SAFETY: each successful CoInitializeEx requires a matching call,
            // even when Tauri already initialized the apartment.
            unsafe { CoUninitialize() }
        }
    }

    // SAFETY: an owner, when supplied, is the launcher HWND on its UI thread. All COM
    // interfaces are dropped on this thread before the apartment guard.
    unsafe {
        CoInitializeEx(None, COINIT_APARTMENTTHREADED).ok()?;
        let _apartment = Apartment;
        let class = if suggested.is_some() {
            FileSaveDialog
        } else {
            FileOpenDialog
        };
        let dialog: IFileDialog = CoCreateInstance(&class, None, CLSCTX_INPROC_SERVER)?;
        let mut flags = dialog.GetOptions()? | FOS_FORCEFILESYSTEM | FOS_NOCHANGEDIR | FOS_DONTADDTORECENT;
        if folder {
            flags |= FOS_PICKFOLDERS;
        }
        if let Some(name) = suggested {
            flags |= FOS_NOTESTFILECREATE;
            dialog.SetFileName(&HSTRING::from(name))?;
        }
        dialog.SetTitle(&HSTRING::from(title))?;
        if let Some(path) = directory.filter(|p| p.is_dir()) {
            let path = HSTRING::from(path.as_os_str());
            let item: IShellItem = SHCreateItemFromParsingName(&path, None)?;
            dialog.SetFolder(&item)?;
        }
        dialog.SetOptions(flags)?;
        if let Err(e) = dialog.Show(owner) {
            if e.code() == HRESULT::from_win32(ERROR_CANCELLED.0) {
                return Ok(None);
            }
            return Err(e);
        }
        let result = dialog.GetResult()?;
        let path = result.GetDisplayName(SIGDN_FILESYSPATH)?;
        let owned = OsString::from_wide(path.as_wide());
        CoTaskMemFree(Some(path.0.cast()));
        Ok(Some(owned.into()))
    }
}
