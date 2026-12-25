//! Rączki z samego Windows do trybu zimowego: otwarta i zaciśnięta. Zwykłe kursory systemowe mają
//! tylko rączkę z palcem, ale te dwie leżą w `edgehtml.dll`, który jest częścią systemu.

use std::sync::OnceLock;
use std::sync::atomic::{AtomicU8, Ordering};
use windows_sys::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
use windows_sys::Win32::System::LibraryLoader::{LOAD_LIBRARY_AS_DATAFILE, LOAD_LIBRARY_AS_IMAGE_RESOURCE, LoadLibraryExW};
use windows_sys::Win32::UI::Shell::{DefSubclassProc, SetWindowSubclass};
use windows_sys::Win32::UI::WindowsAndMessaging::{HTCLIENT, IDC_HAND, IMAGE_CURSOR, LR_DEFAULTSIZE, LoadCursorW, LoadImageW, SetCursor, WM_SETCURSOR};

/// 0 = zwykły kursor, 1 = otwarta rączka, 2 = zaciśnięta.
static WANTED: AtomicU8 = AtomicU8::new(0);

/// Numery kursorów w `edgehtml.dll`.
const OPEN: u16 = 9823;
const CLOSED: u16 = 9824;

fn cursors() -> [usize; 2] {
    static LOADED: OnceLock<[usize; 2]> = OnceLock::new();
    *LOADED.get_or_init(|| {
        let name: Vec<u16> = "edgehtml.dll\0".encode_utf16().collect();
        // SAFETY: nazwa kończy się zerem; moduł wczytujemy tylko jako dane i zostaje do końca programu
        unsafe {
            let library = LoadLibraryExW(name.as_ptr(), std::ptr::null_mut(), LOAD_LIBRARY_AS_DATAFILE | LOAD_LIBRARY_AS_IMAGE_RESOURCE);
            [OPEN, CLOSED].map(|id| {
                let cursor = if library.is_null() {
                    std::ptr::null_mut()
                } else {
                    LoadImageW(library, id as usize as *const u16, IMAGE_CURSOR, 0, 0, LR_DEFAULTSIZE)
                };
                // gdyby kiedyś zniknęły z systemu, zostaje zwykła rączka
                if cursor.is_null() { LoadCursorW(std::ptr::null_mut(), IDC_HAND) as usize } else { cursor as usize }
            })
        }
    })
}

fn apply() -> bool {
    let wanted = WANTED.load(Ordering::Relaxed);
    if wanted == 0 {
        return false;
    }
    // SAFETY: uchwyt kursora wczytany wyżej i nigdy niezwalniany
    unsafe { SetCursor(cursors()[usize::from(wanted == 2)] as _) };
    true
}

/// Na początku klatki: kto chce rączkę, ustawia ją od nowa.
pub fn clear() {
    WANTED.store(0, Ordering::Relaxed);
}

/// Pokazuje rączkę od razu (także bez ruchu myszy); `closed` = zaciśnięta. Wołać z wątku okna.
pub fn show(closed: bool) {
    WANTED.store(if closed { 2 } else { 1 }, Ordering::Relaxed);
    apply();
}

unsafe extern "system" fn proc(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM, _id: usize, _data: usize) -> LRESULT {
    // przy ruchu myszy Windows pyta o kursor: odpowiadamy przed winit
    if msg == WM_SETCURSOR && (lparam as u32 & 0xffff) == HTCLIENT && apply() {
        return 1;
    }
    // SAFETY: przekazanie komunikatu dalej, z tymi samymi argumentami
    unsafe { DefSubclassProc(hwnd, msg, wparam, lparam) }
}

pub fn install(hwnd: *mut std::ffi::c_void) {
    // SAFETY: `hwnd` to okno aplikacji, a `proc` żyje tak długo jak program
    unsafe { SetWindowSubclass(hwnd, Some(proc), 0x7477, 0) };
}
