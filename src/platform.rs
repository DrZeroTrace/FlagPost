//! Betriebssystem-Helfer (Windows und Linux): Einzelinstanz, Öffnen von Zielen, Autostart, Meldungen, Schriften.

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
        AllocConsole, GetConsoleMode, GetStdHandle, SetConsoleCP, SetConsoleMode, SetConsoleOutputCP, SetConsoleTitleW,
        ENABLE_VIRTUAL_TERMINAL_PROCESSING, STD_OUTPUT_HANDLE,
    };
    use windows_sys::Win32::System::LibraryLoader::{GetProcAddress, LoadLibraryExW, LOAD_LIBRARY_SEARCH_SYSTEM32};
    use windows_sys::Win32::System::Registry::{
        RegDeleteKeyValueW, RegGetValueW, RegSetKeyValueW, HKEY_CURRENT_USER, REG_SZ, RRF_RT_REG_SZ,
    };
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
        let Ok(expected) = autostart_command() else {
            return false;
        };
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

    /// Verzeichnis für erzeugte Dateien (Benachrichtigungs-Symbol).
    pub fn data_dir() -> std::path::PathBuf {
        std::env::var_os("LOCALAPPDATA")
            .map(std::path::PathBuf::from)
            .unwrap_or_else(crate::config::dir)
            .join("Dr.ZeroTrace")
            .join("FlagPost")
    }

    /// Segoe UI, sonst Arial.
    pub fn ui_fonts() -> (Vec<std::path::PathBuf>, Vec<std::path::PathBuf>) {
        let windir = std::env::var("WINDIR").unwrap_or_else(|_| "C:\\Windows".into());
        let f = |name: &str| std::path::PathBuf::from(format!("{windir}\\Fonts\\{name}"));
        (
            vec![f("segoeui.ttf"), f("arial.ttf")],
            vec![f("seguisb.ttf"), f("segoeuib.ttf"), f("arialbd.ttf")],
        )
    }

    pub fn autostart_label() -> &'static str {
        crate::tr!("Mit Windows starten", "Start with Windows")
    }
}

#[cfg(not(any(windows, mf_win_check)))]
mod imp {
    use super::APP_NAME;
    use std::fs::File;
    use std::io::{IsTerminal, Write};
    use std::path::PathBuf;
    use std::process::{Command, Stdio};

    const DESKTOP_FILE: &str = "flagpost.desktop";

    fn home() -> PathBuf {
        std::env::var_os("HOME")
            .map(PathBuf::from)
            .unwrap_or_else(|| PathBuf::from("."))
    }

    fn xdg(var: &str, fallback: &str) -> PathBuf {
        std::env::var_os(var)
            .map(PathBuf::from)
            .filter(|p| p.is_absolute())
            .unwrap_or_else(|| home().join(fallback))
    }

    /// Startet ein Hilfsprogramm ohne Shell und räumt den Prozess im Hintergrund ab.
    fn spawn_detached(cmd: &mut Command) -> std::io::Result<()> {
        let mut child = cmd
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()?;
        std::thread::spawn(move || {
            let _ = child.wait();
        });
        Ok(())
    }

    /// Hält eine Sperrdatei; solange sie gesperrt ist, läuft FlagPost bereits.
    pub struct InstanceGuard(#[allow(dead_code)] File);

    /// `None`, wenn bereits eine Instanz läuft.
    pub fn single_instance() -> Option<InstanceGuard> {
        let dir = std::env::var_os("XDG_RUNTIME_DIR")
            .map(PathBuf::from)
            .filter(|p| p.is_absolute() && p.is_dir())
            .unwrap_or_else(|| xdg("XDG_CACHE_HOME", ".cache"));
        let _ = std::fs::create_dir_all(&dir);
        let path = dir.join("flagpost.lock");
        let file = match File::options().create(true).truncate(false).write(true).open(&path) {
            Ok(f) => f,
            // Ohne Sperrdatei lieber starten als gar nicht.
            Err(_) => return File::open("/dev/null").ok().map(InstanceGuard),
        };
        match file.try_lock() {
            Ok(()) => Some(InstanceGuard(file)),
            Err(std::fs::TryLockError::WouldBlock) => None,
            Err(std::fs::TryLockError::Error(_)) => Some(InstanceGuard(file)),
        }
    }

    pub fn open_target(target: &str) -> Result<(), String> {
        if !super::is_safe_open_target(target) {
            return Err(crate::trf!(
                "„{target}“ ist kein gültiger Link und keine vorhandene Datei",
                "“{target}” is neither a valid link nor an existing file"
            ));
        }
        spawn_detached(Command::new("xdg-open").arg(target.trim())).map_err(|e| {
            crate::trf!(
                "Öffnen fehlgeschlagen (xdg-open): {e}",
                "Could not open (xdg-open): {e}"
            )
        })
    }

    fn autostart_file() -> PathBuf {
        xdg("XDG_CONFIG_HOME", ".config").join("autostart").join(DESKTOP_FILE)
    }

    pub fn autostart_enabled() -> bool {
        match std::fs::read_to_string(autostart_file()) {
            Ok(text) => {
                text.contains("X-DrZeroTrace-FlagPost=true")
                    && !text.lines().any(|l| l.trim().eq_ignore_ascii_case("Hidden=true"))
                    && !text
                        .lines()
                        .any(|l| l.trim().eq_ignore_ascii_case("X-GNOME-Autostart-enabled=false"))
            }
            Err(_) => false,
        }
    }

    /// Programmpfad für `Exec=`: in Anführungszeichen; Zeichen, die dort besondere
    /// Bedeutung hätten, werden abgelehnt statt umständlich maskiert.
    fn exec_line() -> Result<String, String> {
        let exe = std::env::current_exe()
            .map_err(|e| crate::trf!("Programmpfad unbekannt: {e}", "Unknown program path: {e}"))?;
        let path = exe.to_str().ok_or_else(|| {
            crate::tr!(
                "Programmpfad ist kein gültiges UTF-8",
                "Program path is not valid UTF-8"
            )
            .to_owned()
        })?;
        if path
            .chars()
            .any(|c| matches!(c, '"' | '`' | '$' | '\\' | '%') || c.is_control())
        {
            return Err(crate::trf!(
                "Programmpfad enthält Sonderzeichen, Autostart nicht möglich: {path}",
                "Program path contains special characters, autostart not possible: {path}"
            ));
        }
        Ok(format!("\"{path}\""))
    }

    pub fn set_autostart(enable: bool) -> Result<(), String> {
        let file = autostart_file();
        if !enable {
            return match std::fs::remove_file(&file) {
                Ok(()) => Ok(()),
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
                Err(e) => Err(crate::trf!(
                    "Autostart konnte nicht entfernt werden: {e}",
                    "Could not remove autostart: {e}"
                )),
            };
        }
        let content = format!(
            "[Desktop Entry]\nType=Application\nName=FlagPost\nComment=New mail notifier\nExec={}\n\
             Icon=flagpost\nTerminal=false\nCategories=Network;Email;\nX-GNOME-Autostart-enabled=true\n\
             X-GNOME-Autostart-Delay=3\nX-DrZeroTrace-FlagPost=true\n",
            exec_line()?
        );
        let write = || -> std::io::Result<()> {
            if let Some(dir) = file.parent() {
                std::fs::create_dir_all(dir)?;
            }
            let tmp = file.with_extension("desktop.tmp");
            let mut f = File::create(&tmp)?;
            f.write_all(content.as_bytes())?;
            f.sync_all()?;
            std::fs::rename(&tmp, &file)
        };
        write().map_err(|e| {
            crate::trf!(
                "Autostart konnte nicht gesetzt werden: {e}",
                "Could not enable autostart: {e}"
            )
        })
    }

    /// Fehlermeldung als Dialog (zenity / kdialog), sonst auf stderr.
    pub fn error_box(text: &str) {
        eprintln!("{APP_NAME}: {text}");
        let shown = Command::new("zenity")
            .args([
                "--error",
                "--no-markup",
                "--width=420",
                "--title",
                APP_NAME,
                "--text",
                text,
            ])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status()
            .map(|s| s.code() != Some(127))
            .unwrap_or(false);
        if !shown {
            let _ = Command::new("kdialog")
                .args(["--title", APP_NAME, "--error", text])
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .status();
        }
    }

    /// Konsolen-Rückfall der Kontoverwaltung: nur sinnvoll in einem Terminal.
    pub fn open_console() {
        if !std::io::stdin().is_terminal() {
            error_box(crate::tr!(
                "Das Fenster der Kontoverwaltung konnte nicht geöffnet werden.\nStarte im Terminal: flagpost --setup",
                "The account manager window could not be opened.\nRun in a terminal: flagpost --setup"
            ));
            std::process::exit(1);
        }
    }

    /// Verzeichnis für erzeugte Dateien (Benachrichtigungs-Symbol).
    pub fn data_dir() -> PathBuf {
        xdg("XDG_DATA_HOME", ".local/share")
            .join("Dr.ZeroTrace")
            .join("FlagPost")
    }

    /// Systemschrift über fontconfig, dann gängige Pfade (Mint/Ubuntu/Debian/Fedora).
    pub fn ui_fonts() -> (Vec<PathBuf>, Vec<PathBuf>) {
        let fc = |pattern: &str| -> Option<PathBuf> {
            let out = Command::new("fc-match")
                .args(["-f", "%{file}", pattern])
                .output()
                .ok()?;
            let p = PathBuf::from(String::from_utf8(out.stdout).ok()?);
            p.is_file().then_some(p)
        };
        let known = |names: &[&str]| names.iter().map(PathBuf::from).collect::<Vec<_>>();
        let mut regular: Vec<PathBuf> = fc("sans-serif:weight=regular").into_iter().collect();
        regular.extend(known(&[
            "/usr/share/fonts/truetype/ubuntu/Ubuntu-R.ttf",
            "/usr/share/fonts/truetype/noto/NotoSans-Regular.ttf",
            "/usr/share/fonts/noto/NotoSans-Regular.ttf",
            "/usr/share/fonts/truetype/dejavu/DejaVuSans.ttf",
            "/usr/share/fonts/dejavu-sans-fonts/DejaVuSans.ttf",
        ]));
        let mut bold: Vec<PathBuf> = fc("sans-serif:weight=semibold").into_iter().collect();
        bold.extend(fc("sans-serif:bold"));
        bold.extend(known(&[
            "/usr/share/fonts/truetype/ubuntu/Ubuntu-M.ttf",
            "/usr/share/fonts/truetype/noto/NotoSans-SemiBold.ttf",
            "/usr/share/fonts/truetype/noto/NotoSans-Bold.ttf",
            "/usr/share/fonts/noto/NotoSans-Bold.ttf",
            "/usr/share/fonts/truetype/dejavu/DejaVuSans-Bold.ttf",
            "/usr/share/fonts/dejavu-sans-fonts/DejaVuSans-Bold.ttf",
        ]));
        (regular, bold)
    }

    pub fn autostart_label() -> &'static str {
        crate::tr!("Beim Anmelden starten", "Start at login")
    }
}

pub use imp::*;
