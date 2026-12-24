//! Jedna kopia aplikacji naraz. Dwie zgłaszałyby w Spotify Connect to samo urządzenie
//! i walczyły o ten sam plik ustawień i pamięć podręczną.

/// Argument, z którym nowa wersja startuje po aktualizacji: `--after-update=<pid starej>`.
pub const AFTER_UPDATE: &str = "--after-update=";

fn previous_pid() -> Option<u32> {
    std::env::args().find_map(|a| a.strip_prefix(AFTER_UPDATE).and_then(|p| p.parse::<u32>().ok()))
}

#[cfg(windows)]
mod imp {
    use windows_sys::Win32::Foundation::{CloseHandle, ERROR_ALREADY_EXISTS, GetLastError, HANDLE, HWND, LPARAM};
    use windows_sys::Win32::System::Threading::{
        CreateMutexW, OpenProcess, PROCESS_SYNCHRONIZE, WaitForSingleObject,
    };
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        ASFW_ANY, AllowSetForegroundWindow, PostMessageW, RegisterWindowMessageW, EnumWindows, FindWindowW, GetPropW, IsIconic, SW_RESTORE, SW_SHOW, SetForegroundWindow, SetPropW, ShowWindow,
    };

    const MARK: &str = "Tunely.MainWindow";

    fn wide(text: &str) -> Vec<u16> {
        text.encode_utf16().chain(std::iter::once(0)).collect()
    }

    /// Oznacza główne okno, żeby druga kopia mogła je znaleźć.
    pub fn mark_window(window: *mut std::ffi::c_void) {
        let name = wide(MARK);
        // SAFETY: uchwyt okna pochodzi od winit, a nazwa jest zakończona zerem.
        unsafe { SetPropW(window, name.as_ptr(), 1 as HANDLE) };
    }

    unsafe extern "system" fn find_marked(window: HWND, found: LPARAM) -> i32 {
        let name = wide(MARK);
        // SAFETY: `found` to wskaźnik na zmienną z `main_window`, żywą przez całe wyliczanie.
        unsafe {
            if GetPropW(window, name.as_ptr()).is_null() {
                return 1;
            }
            *(found as *mut HWND) = window;
        }
        0
    }

    fn main_window() -> HWND {
        let mut found: HWND = std::ptr::null_mut();
        // SAFETY: funkcja zwrotna zapisuje tylko do `found`.
        unsafe { EnumWindows(Some(find_marked), &raw mut found as LPARAM) };
        if found.is_null() {
            // starsza, jeszcze działająca wersja nie ma znacznika
            let title = wide("Tunely");
            // SAFETY: tytuł jest zakończony zerem.
            found = unsafe { FindWindowW(std::ptr::null(), title.as_ptr()) };
        }
        found
    }

    /// Po aktualizacji czeka (najwyżej 15 s), aż poprzednia wersja całkiem się zamknie.
    pub fn wait_for_previous() {
        let Some(pid) = super::previous_pid() else { return };
        // SAFETY: zwykłe wywołania Win32 na uchwycie, który sami otwieramy i zamykamy.
        unsafe {
            let process = OpenProcess(PROCESS_SYNCHRONIZE, 0, pid);
            if !process.is_null() {
                WaitForSingleObject(process, 15_000);
                CloseHandle(process);
            }
        }
    }

    /// Uchwyt trzymany przez cały czas działania aplikacji.
    pub struct Instance(HANDLE);

    // Uchwyt muteksu nazwanego wolno przenosić między wątkami.
    unsafe impl Send for Instance {}

    impl Drop for Instance {
        fn drop(&mut self) {
            // SAFETY: uchwyt pochodzi z CreateMutexW i zamykamy go dokładnie raz.
            unsafe { CloseHandle(self.0) };
        }
    }

    /// `None`, gdy Tunely już działa: wtedy pokazujemy tamto okno i ta kopia się kończy.
    pub fn acquire() -> Option<Instance> {
        let name = wide("Local\\Tunely.SingleInstance");
        // SAFETY: nazwa jest zakończona zerem i żyje do końca wywołania.
        unsafe {
            let handle = CreateMutexW(std::ptr::null(), 0, name.as_ptr());
            if handle.is_null() {
                return Some(Instance(handle));
            }
            if GetLastError() == ERROR_ALREADY_EXISTS {
                CloseHandle(handle);
                let window = main_window();
                if !window.is_null() && !GetPropW(window, wide(MARK).as_ptr()).is_null() {
                    AllowSetForegroundWindow(ASFW_ANY);
                    PostMessageW(window, RegisterWindowMessageW(wide("Tunely.Show").as_ptr()), 0, 0);
                } else if !window.is_null() {
                    // SW_RESTORE na zmaksymalizowanym oknie by je zmniejszyło
                    ShowWindow(window, if IsIconic(window) != 0 { SW_RESTORE } else { SW_SHOW });
                    SetForegroundWindow(window);
                }
                return None;
            }
            Some(Instance(handle))
        }
    }
}

#[cfg(not(windows))]
mod imp {
    use std::time::{Duration, Instant};

    /// Po aktualizacji czeka (najwyżej 15 s), aż poprzednia wersja całkiem się zamknie.
    pub fn wait_for_previous() {
        let Some(pid) = super::previous_pid() else { return };
        let start = Instant::now();
        while std::path::Path::new(&format!("/proc/{pid}")).exists() && start.elapsed() < Duration::from_secs(15) {
            std::thread::sleep(Duration::from_millis(100));
        }
    }

    /// Plik z blokadą trzymaną przez cały czas działania aplikacji (system zwalnia ją sam po zamknięciu).
    pub struct Instance(#[allow(dead_code)] std::fs::File);

    /// `None`, gdy Tunely już działa.
    pub fn acquire() -> Option<Instance> {
        let dir = crate::config::data_dir();
        let _ = std::fs::create_dir_all(&dir);
        let Ok(file) = std::fs::OpenOptions::new().create(true).truncate(false).write(true).open(dir.join("instance.lock")) else {
            return Some(Instance(std::fs::File::open("/dev/null").ok()?));
        };
        match file.try_lock() {
            Ok(()) => Some(Instance(file)),
            Err(std::fs::TryLockError::WouldBlock) => None,
            Err(_) => Some(Instance(file)),
        }
    }
}

pub use imp::{acquire, wait_for_previous};
#[cfg(windows)]
pub use imp::mark_window;
