use std::{
    ffi::OsString,
    io::{self, Read},
    os::windows::{ffi::OsStringExt, process::CommandExt},
    path::PathBuf,
    process::{Child, Command, Stdio},
    thread::JoinHandle,
};
use windows::{
    Win32::{Foundation::HMODULE, System::LibraryLoader::*},
    core::PCWSTR,
};

// Resolve only the helper packaged next to the loaded VST3, never via PATH.
fn picker_path() -> Result<PathBuf, String> {
    let mut module = HMODULE::default();
    let mut name = vec![0u16; 32768];
    unsafe {
        GetModuleHandleExW(
            GET_MODULE_HANDLE_EX_FLAG_FROM_ADDRESS | GET_MODULE_HANDLE_EX_FLAG_UNCHANGED_REFCOUNT,
            PCWSTR(picker_path as *const () as *const u16),
            &mut module,
        )
        .map_err(|e| e.to_string())?;
        let len = GetModuleFileNameW(Some(module), &mut name) as usize;
        if len == 0 || len >= name.len() {
            return Err("Cannot locate FreeTone".into());
        }
        name.truncate(len);
    }
    Ok(PathBuf::from(OsString::from_wide(&name)).with_file_name("FreeTonePicker.exe"))
}

fn decode(bytes: Vec<u8>) -> Result<Option<PathBuf>, String> {
    if bytes.is_empty() {
        return Ok(None);
    }
    if bytes.len() % 2 != 0 || bytes.len() > 65536 {
        return Err("Invalid file picker response".into());
    }
    let wide: Vec<_> = bytes
        .chunks_exact(2)
        .map(|b| u16::from_le_bytes([b[0], b[1]]))
        .collect();
    let path = PathBuf::from(OsString::from_wide(&wide));
    if !path.is_absolute() || wide.contains(&0) {
        return Err("Invalid file path".into());
    }
    Ok(Some(path))
}

#[derive(Default)]
pub struct Browser {
    child: Option<Child>,
    reader: Option<JoinHandle<io::Result<Vec<u8>>>>,
    #[cfg(test)]
    pub test_path: Option<PathBuf>,
    #[cfg(test)]
    test_waiting: bool,
}
impl Browser {
    pub fn active(&self) -> bool {
        #[cfg(test)]
        if self.test_waiting {
            return true;
        }
        self.child.is_some()
    }
    pub fn open(&mut self) -> Result<(), String> {
        self.launch(false)
    }
    pub fn launch(&mut self, save: bool) -> Result<(), String> {
        if self.active() {
            return Ok(());
        }
        #[cfg(test)]
        if self.test_path.is_some() {
            self.test_waiting = true;
            return Ok(());
        }
        let path = picker_path()?;
        let mut child = Command::new(path)
            .args(save.then_some("--save"))
            .creation_flags(0x08000000) // CREATE_NO_WINDOW suppresses only the console
            .stdin(Stdio::null())
            .stderr(Stdio::null())
            .stdout(Stdio::piped())
            .spawn()
            .map_err(|e| {
                format!("Could not launch FreeTonePicker.exe. Check the VST3 installation. {e}")
            })?;
        let Some(pipe) = child.stdout.take() else {
            let _ = child.kill();
            let _ = child.wait();
            return Err("Missing picker pipe".into());
        };
        self.child = Some(child);
        // Drain while the picker runs, including paths longer than a pipe buffer.
        match std::thread::Builder::new()
            .name("FreeTone picker".into())
            .spawn(move || {
                let mut bytes = Vec::new();
                pipe.take(65537).read_to_end(&mut bytes)?;
                Ok(bytes)
            }) {
            Ok(reader) => {
                self.reader = Some(reader);
                Ok(())
            }
            Err(e) => {
                self.stop();
                Err(e.to_string())
            }
        }
    }
    fn stop(&mut self) {
        if let Some(mut child) = self.child.take() {
            let _ = child.kill();
            let _ = child.wait();
        }
        if let Some(reader) = self.reader.take() {
            let _ = reader.join();
        }
    }
    pub fn poll(&mut self) -> Result<Option<PathBuf>, String> {
        #[cfg(test)]
        if self.test_waiting {
            self.test_waiting = false;
            return Ok(self.test_path.clone());
        }
        let Some(child) = self.child.as_mut() else {
            return Ok(None);
        };
        let status = match child.try_wait() {
            Ok(Some(status)) => status,
            Ok(None) => return Ok(None),
            Err(e) => {
                self.stop();
                return Err(e.to_string());
            }
        };
        if self.reader.as_ref().is_some_and(|r| !r.is_finished()) {
            return Ok(None);
        }
        self.child = None;
        let bytes = self
            .reader
            .take()
            .ok_or("Missing picker result")?
            .join()
            .map_err(|_| "File picker interrupted")?
            .map_err(|e| e.to_string())?;
        if !status.success() {
            return Err(format!("Windows file picker failed ({status})"));
        }
        decode(bytes)
    }
}
impl Drop for Browser {
    fn drop(&mut self) {
        self.stop();
    }
}

#[test]
fn picker_reply() {
    let name = "C:\\Users\\test\\\u{0412}\u{043e}\u{043a}\u{0430}\u{043b} 01.wav";
    assert_eq!(
        decode(name.encode_utf16().flat_map(u16::to_le_bytes).collect()).unwrap(),
        Some(PathBuf::from(name))
    );
    assert_eq!(decode(vec![]).unwrap(), None);
    assert!(decode(vec![1]).is_err());
    assert!(picker_path().unwrap().is_absolute());
}
