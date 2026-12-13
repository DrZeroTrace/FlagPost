//! Windows-spezifische Helfer: Einzelinstanz, Öffnen von Zielen, Autostart, Meldungen.

pub const APP_NAME: &str = "FlagPost";

/// Öffnen-Ziel prüfen: nur Web-/Mail-Links oder eine vorhandene Datei.
pub fn is_safe_open_target(target: &str) -> bool {
    let t = target.trim();
    let lower = t.to_ascii_lowercase();
    if lower.starts_with("https://") || lower.starts_with("http://") || lower.starts_with("mailto:") {
        return !t.chars().any(|c| c.is_whitespace() || c.is_control());
    }
    std::path::Path::new(t).is_file()
}

#[cfg(any(windows, mf_win_check))]
mod imp {
    use super::APP_NAME;
    use std::ffi::c_void;
    use std::ptr::{null, null_mut};
    use windows_sys::Win32::Foundation::{CloseHandle, GetLastError, ERROR_ALREADY_EXISTS, ERROR_SUCCESS, HANDLE};
    use windows_sys::Win32::System::Console::{
        AllocConsole, GetConsoleMode, GetStdHandle, SetConsoleCP, SetConsoleMode, SetConsoleOutputCP,
        SetConsoleTitleW, ENABLE_VIRTUAL_TERMINAL_PROCESSING, STD_OUTPUT_HANDLE,
    };
    use windows_sys::Win32::System::Registry::{
        RegDeleteKeyValueW, RegGetValueW, RegSetKeyValueW, HKEY_CURRENT_USER, REG_SZ, RRF_RT_REG_SZ,
    };
    use windows_sys::Win32::System::LibraryLoader::{GetProcAddress, LoadLibraryExW, LOAD_LIBRARY_SEARCH_SYSTEM32};
    use windows_sys::Win32::System::Threading::CreateMutexW;
    use windows_sys::Win32::UI::Shell::ShellExecuteW;
    use windows_sys::Win32::UI::WindowsAndMessaging::{MessageBoxW, MB_ICONERROR, MB_OK, SW_SHOWNORMAL};

    const RUN_KEY: &str = "Software\\Microsoft\\Windows\\CurrentVersion\\Run";
    const RUN_VALUE: &str = "Dr.ZeroTrace FlagPost";

    fn wide(s: &str) -> Vec<u16> {
        s.encode_utf16().chain(std::iter::once(0)).collect()
    }

    pub struct InstanceGuard(HANDLE);

    impl Drop for InstanceGuard {
        fn drop(&mut self) {
            if !self.0.is_null() {
                unsafe { CloseHandle(self.0) };
            }
        }
    }

    /// `None`, wenn bereits eine Instanz läuft.
    pub fn single_instance() -> Option<InstanceGuard> {
        let name = wide("Local\\DrZeroTrace.FlagPost");
        let handle = unsafe { CreateMutexW(null(), 0, name.as_ptr()) };
        let already = unsafe { GetLastError() } == ERROR_ALREADY_EXISTS;
        let guard = InstanceGuard(handle);
        if already {
            None
        } else {
            Some(guard)
        }
    }

    pub fn open_target(target: &str) -> Result<(), String> {
        if !super::is_safe_open_target(target) {
            return Err(crate::trf!(
                "„{target}“ ist kein gültiger Link und keine vorhandene Datei",
                "“{target}” is neither a valid link nor an existing file"
            ));
        }
        let verb = wide("open");
        let file = wide(target.trim());
        let res = unsafe { ShellExecuteW(null_mut(), verb.as_ptr(), file.as_ptr(), null(), null(), SW_SHOWNORMAL) };
        if res as isize > 32 {
            Ok(())
        } else {
            Err(crate::trf!(
                "„{}“ konnte nicht geöffnet werden (Code {})",
                "Could not open “{}” (code {})",
                target,
                res as isize
            ))
        }
    }

    fn autostart_command() -> Result<String, String> {
        let exe = std::env::current_exe().map_err(|e| e.to_string())?;
        Ok(format!("\"{}\"", exe.display()))
    }

    pub fn autostart_enabled() -> bool {
        let Ok(expected) = autostart_command() else { return false };
        let key = wide(RUN_KEY);
        let value = wide(RUN_VALUE);
        let mut buf = vec![0u16; 1024];
        let mut size = (buf.len() * 2) as u32;
        let rc = unsafe {
            RegGetValueW(
                HKEY_CURRENT_USER,
                key.as_ptr(),
                value.as_ptr(),
                RRF_RT_REG_SZ,
                null_mut(),
                buf.as_mut_ptr() as *mut c_void,
                &mut size,
            )
        };
        if rc != ERROR_SUCCESS {
            return false;
        }
        let len = (size as usize / 2).saturating_sub(1).min(buf.len());
        String::from_utf16_lossy(&buf[..len]).eq_ignore_ascii_case(&expected)
    }

    pub fn set_autostart(enable: bool) -> Result<(), String> {
        let key = wide(RUN_KEY);
        let value = wide(RUN_VALUE);
        let rc = if enable {
            let data = wide(&autostart_command()?);
            unsafe {
                RegSetKeyValueW(
                    HKEY_CURRENT_USER,
                    key.as_ptr(),
                    value.as_ptr(),
                    REG_SZ,
                    data.as_ptr() as *const c_void,
                    (data.len() * 2) as u32,
                )
            }
        } else {
            match unsafe { RegDeleteKeyValueW(HKEY_CURRENT_USER, key.as_ptr(), value.as_ptr()) } {
                2 => ERROR_SUCCESS, // ERROR_FILE_NOT_FOUND: war ohnehin nicht gesetzt
                rc => rc,
            }
        };
        if rc == ERROR_SUCCESS {
            Ok(())
        } else {
            Err(crate::trf!(
                "Autostart konnte nicht geändert werden (Code {rc})",
                "Could not change autostart (code {rc})"
            ))
        }
    }

    #[cfg_attr(not(windows), allow(dead_code))]
    /// Meldet FlagPost als Absender für Windows-Benachrichtigungen an (nur für diesen Benutzer).
    pub fn register_app_id(app_id: &str, display_name: &str, icon: &std::path::Path) {
        let key = wide(&format!("Software\\Classes\\AppUserModelId\\{app_id}"));
        let set = |name: &str, value: &str| {
            let name = wide(name);
            let data = wide(value);
            unsafe {
                RegSetKeyValueW(
                    HKEY_CURRENT_USER,
                    key.as_ptr(),
                    name.as_ptr(),
                    REG_SZ,
                    data.as_ptr() as *const c_void,
                    (data.len() * 2) as u32,
                )
            };
        };
        set("DisplayName", display_name);
        set("IconUri", &icon.display().to_string());
    }

    pub fn error_box(text: &str) {
        let caption = wide(APP_NAME);
        let body = wide(text);
        unsafe { MessageBoxW(null_mut(), body.as_ptr(), caption.as_ptr(), MB_OK | MB_ICONERROR) };
    }

    /// Lädt uxtheme.dll ausschließlich aus System32 – schützt vor untergeschobenen DLLs.
    unsafe fn uxtheme_ordinal(ordinal: usize) -> windows_sys::Win32::Foundation::FARPROC {
        let dll = wide("uxtheme.dll");
        let module = LoadLibraryExW(dll.as_ptr(), null_mut(), LOAD_LIBRARY_SEARCH_SYSTEM32);
        if module.is_null() {
            return None;
        }
        GetProcAddress(module, ordinal as *const u8)
    }

    /// Rechtsklick-Menüs folgen dem Windows-Design (hell/dunkel).
    ///
    /// Windows bietet dafür keine offizielle Funktion; Explorer, Notepad++ & Co. nutzen
    /// `SetPreferredAppMode` (uxtheme.dll, Ordinal 135) und `FlushMenuThemes` (Ordinal 136),
    /// verfügbar ab Windows 10 1903. Fehlen sie, bleibt das Menü einfach hell.
    pub fn follow_system_menu_theme() {
        type SetPreferredAppMode = unsafe extern "system" fn(i32) -> i32;
        const ALLOW_DARK: i32 = 1; // folgt der Systemeinstellung
        unsafe {
            if let Some(f) = uxtheme_ordinal(135) {
                let set_mode: SetPreferredAppMode = std::mem::transmute(f);
                set_mode(ALLOW_DARK);
            }
        }
        refresh_menu_theme();
    }

    /// Menü-Designs neu einlesen (nach einem Wechsel zwischen hell und dunkel).
    pub fn refresh_menu_theme() {
        type FlushMenuThemes = unsafe extern "system" fn();
        unsafe {
            if let Some(f) = uxtheme_ordinal(136) {
                let flush: FlushMenuThemes = std::mem::transmute(f);
                flush();
            }
        }
    }

    /// Für die Kontoeinrichtung: eigenes Konsolenfenster öffnen, UTF-8 und
    /// ANSI-Steuerzeichen (Bildschirm löschen) einschalten.
    pub fn open_console() {
        const UTF8: u32 = 65001;
        unsafe {
            AllocConsole();
            SetConsoleOutputCP(UTF8);
            SetConsoleCP(UTF8);
            let out = GetStdHandle(STD_OUTPUT_HANDLE);
            let mut mode = 0;
            if !out.is_null() && GetConsoleMode(out, &mut mode) != 0 {
                SetConsoleMode(out, mode | ENABLE_VIRTUAL_TERMINAL_PROCESSING);
            }
            let title = wide(APP_NAME);
            SetConsoleTitleW(title.as_ptr());
        }
    }
}

#[cfg(not(any(windows, mf_win_check)))]
mod imp {
    pub struct InstanceGuard;

    pub fn single_instance() -> Option<InstanceGuard> {
        Some(InstanceGuard)
    }

    pub fn open_target(target: &str) -> Result<(), String> {
        if !super::is_safe_open_target(target) {
            return Err(crate::trf!(
                "„{target}“ ist kein gültiger Link und keine vorhandene Datei",
                "“{target}” is neither a valid link nor an existing file"
            ));
        }
        std::process::Command::new("xdg-open")
            .arg(target.trim())
            .spawn()
            .map(|_| ())
            .map_err(|e| e.to_string())
    }

    pub fn autostart_enabled() -> bool {
        false
    }

    pub fn set_autostart(_enable: bool) -> Result<(), String> {
        Err(crate::tr!("Autostart wird nur unter Windows unterstützt", "Autostart is only supported on Windows").into())
    }

    pub fn error_box(text: &str) {
        eprintln!("{}: {text}", super::APP_NAME);
    }

    pub fn open_console() {}

    pub fn follow_system_menu_theme() {}

    #[allow(dead_code)]
    pub fn register_app_id(_app_id: &str, _display_name: &str, _icon: &std::path::Path) {}

    pub fn refresh_menu_theme() {}
}

pub use imp::*;
