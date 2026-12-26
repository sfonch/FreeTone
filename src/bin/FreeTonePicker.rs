//! One-shot file picker. No COM initialization or nested message loop in the DAW.
use std::io::Write;
use windows::{
    Win32::{
        Foundation::ERROR_CANCELLED,
        System::Com::*,
        UI::Shell::{Common::COMDLG_FILTERSPEC, *},
    },
    core::{GUID, HRESULT, Interface, Result, w},
};

fn create_dialog(save: bool) -> Result<IFileDialog> {
    unsafe {
        if save {
            let d: IFileSaveDialog = CoCreateInstance(&FileSaveDialog, None, CLSCTX_INPROC_SERVER)?;
            d.SetTitle(w!("FreeTone - Export WAV"))?;
            d.SetOptions(
                d.GetOptions()?
                    | FOS_FORCEFILESYSTEM
                    | FOS_PATHMUSTEXIST
                    | FOS_NOCHANGEDIR
                    | FOS_OVERWRITEPROMPT
                    | FOS_STRICTFILETYPES,
            )?;
            d.SetFileTypes(&[COMDLG_FILTERSPEC {
                pszName: w!("WAV 32-bit float"),
                pszSpec: w!("*.wav"),
            }])?;
            d.SetDefaultExtension(w!("wav"))?;
            d.SetFileName(w!("FreeTone.wav"))?;
            return d.cast();
        }
        let dialog: IFileOpenDialog =
            CoCreateInstance(&FileOpenDialog, None, CLSCTX_INPROC_SERVER)?;
        dialog.SetClientGuid(&GUID::from_u128(0x74efb083_238c_4a55_8c8b_c32ccf03080d))?;
        dialog.SetTitle(w!("FreeTone - Import vocal"))?;
        dialog.SetOptions(
            dialog.GetOptions()?
                | FOS_FORCEFILESYSTEM
                | FOS_FILEMUSTEXIST
                | FOS_PATHMUSTEXIST
                | FOS_NOCHANGEDIR,
        )?;
        dialog.SetFileTypes(&[
            COMDLG_FILTERSPEC {
                pszName: w!("Audio"),
                pszSpec: w!(
                    "*.wav;*.wave;*.mp3;*.flac;*.ogg;*.oga;*.m4a;*.aac;*.aiff;*.aif;*.caf;*.mp4"
                ),
            },
            COMDLG_FILTERSPEC {
                pszName: w!("All files"),
                pszSpec: w!("*.*"),
            },
        ])?;
        dialog.cast()
    }
}
fn choose(dialog: IFileDialog) -> Result<Option<Vec<u16>>> {
    unsafe {
        if let Err(e) = dialog.Show(None) {
            if e.code() == HRESULT::from_win32(ERROR_CANCELLED.0) {
                return Ok(None);
            }
            return Err(e);
        }
        let name = dialog.GetResult()?.GetDisplayName(SIGDN_FILESYSPATH)?;
        let text = name.as_wide().to_vec();
        CoTaskMemFree(Some(name.0.cast()));
        Ok(Some(text))
    }
}
fn main() -> Result<()> {
    unsafe {
        CoInitializeEx(None, COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE).ok()?;
    }
    let result =
        create_dialog(std::env::args_os().nth(1).is_some_and(|v| v == "--save")).and_then(choose);
    unsafe {
        CoUninitialize();
    }
    if let Some(path) = result? {
        let bytes: Vec<u8> = path.into_iter().flat_map(u16::to_le_bytes).collect();
        std::io::stdout().lock().write_all(&bytes)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use windows::Win32::{
        Foundation::HWND,
        UI::WindowsAndMessaging::{KillTimer, SetTimer},
    };
    thread_local! {static ACTIVE:std::cell::RefCell<Option<IFileDialog>>=const{std::cell::RefCell::new(None)};}
    unsafe extern "system" fn cancel(_: HWND, _: u32, _: usize, _: u32) {
        ACTIVE.with(|slot| {
            let dialog = slot.borrow().clone();
            if let Some(dialog) = dialog {
                unsafe {
                    let _ = dialog.Close(HRESULT::from_win32(ERROR_CANCELLED.0));
                }
            }
        });
    }
    #[test]
    #[ignore = "opens a real dialog and cancels it on the same thread"]
    fn open_and_cancel() -> Result<()> {
        unsafe {
            CoInitializeEx(None, COINIT_APARTMENTTHREADED).ok()?;
        }
        for save in [true, false] {
            let dialog = create_dialog(save)?;
            ACTIVE.with(|slot| slot.replace(Some(dialog.clone())));
            let timer = unsafe { SetTimer(None, 0, 800, Some(cancel)) };
            assert_ne!(timer, 0);
            let result = choose(dialog);
            unsafe {
                KillTimer(None, timer)?;
            }
            ACTIVE.with(|slot| {
                slot.take();
            });
            assert!(result?.is_none());
        }
        unsafe {
            CoUninitialize();
        }
        Ok(())
    }
}
