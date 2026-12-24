//! Ikona obok zegara (Windows): po zamknięciu okna muzyka gra dalej, a stąd okno wraca.

use crate::bus::{Bus, Event};
use std::cell::RefCell;
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, WPARAM};
use windows::Win32::UI::Shell::{
    DefSubclassProc, NIF_ICON, NIF_MESSAGE, NIF_TIP, NIM_ADD, NIM_DELETE, NIM_MODIFY, NOTIFYICONDATAW, SetWindowSubclass, Shell_NotifyIconW,
};
use windows::Win32::UI::WindowsAndMessaging::{
    AppendMenuW, CreateIcon, CreatePopupMenu, DestroyMenu, GetCursorPos, HICON, MF_SEPARATOR, MF_STRING, RegisterWindowMessageW,
    SetForegroundWindow, TPM_RETURNCMD, TPM_RIGHTBUTTON, TrackPopupMenu, WM_APP, WM_CONTEXTMENU, WM_DESTROY, WM_LBUTTONUP, WM_RBUTTONUP,
};
use windows::core::{PCWSTR, w};

/// Wiadomość, którą Windows przysyła po kliknięciu ikony.
const CLICK: u32 = WM_APP + 7;
const ID: u32 = 1;

struct State {
    hwnd: HWND,
    bus: Bus,
    icon: HICON,
    tip: String,
    /// Napisy menu: pokaż, odtwarzaj/pauza, następny, poprzedni, zakończ.
    labels: [&'static str; 5],
    wanted: bool,
    taskbar_created: u32,
    show: u32,
}

thread_local! {
    static STATE: RefCell<Option<State>> = const { RefCell::new(None) };
}

fn icon() -> Option<HICON> {
    let mut bgra = include_bytes!("../assets/icon64.rgba").to_vec();
    for px in bgra.chunks_exact_mut(4) {
        px.swap(0, 2);
    }
    let and = vec![0u8; 64 * 64 / 8];
    // SAFETY: bufory mają rozmiar ikony 64 × 64 i żyją do końca wywołania.
    unsafe { CreateIcon(None, 64, 64, 1, 32, and.as_ptr(), bgra.as_ptr()).ok() }
}

fn data(st: &State) -> NOTIFYICONDATAW {
    let mut d = NOTIFYICONDATAW {
        cbSize: size_of::<NOTIFYICONDATAW>() as u32,
        hWnd: st.hwnd,
        uID: ID,
        uFlags: NIF_MESSAGE | NIF_ICON | NIF_TIP,
        uCallbackMessage: CLICK,
        hIcon: st.icon,
        ..Default::default()
    };
    let mut tip = [0u16; 128];
    for (out, c) in tip.iter_mut().zip(st.tip.encode_utf16().take(127)) {
        *out = c;
    }
    d.szTip = tip;
    d
}

/// Menu pod prawym przyciskiem; zwraca numer wybranej pozycji (0: nic).
fn menu(hwnd: HWND, labels: [&'static str; 5]) -> i32 {
    // SAFETY: menu tworzymy, pokazujemy i niszczymy w tej funkcji; napisy żyją przez całe wywołanie.
    unsafe {
        let Ok(menu) = CreatePopupMenu() else { return 0 };
        for (i, label) in labels.iter().enumerate() {
            let wide: Vec<u16> = label.encode_utf16().chain(std::iter::once(0)).collect();
            if i == 1 || i == 4 {
                let _ = AppendMenuW(menu, MF_SEPARATOR, 0, PCWSTR::null());
            }
            let _ = AppendMenuW(menu, MF_STRING, i + 1, PCWSTR(wide.as_ptr()));
        }
        let mut at = POINT::default();
        let _ = GetCursorPos(&mut at);
        // bez tego menu nie zamyka się po kliknięciu obok
        let _ = SetForegroundWindow(hwnd);
        let picked = TrackPopupMenu(menu, TPM_RETURNCMD | TPM_RIGHTBUTTON, at.x, at.y, None, hwnd, None).0;
        let _ = DestroyMenu(menu);
        picked
    }
}

unsafe extern "system" fn proc(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM, _id: usize, _data: usize) -> LRESULT {
    // pożyczka kończy się przed menu: ono ma własną pętlę komunikatów i wraca do tej funkcji
    let state = STATE.with(|s| s.borrow().as_ref().map(|st| (st.bus.clone(), st.labels, st.taskbar_created, st.show)));
    if let Some((bus, labels, taskbar_created, show)) = state {
        if msg == show {
            bus.send(Event::Show);
            return LRESULT(0);
        }
        if msg == CLICK {
            match lparam.0 as u32 {
                WM_LBUTTONUP => bus.send(Event::Show),
                WM_RBUTTONUP | WM_CONTEXTMENU => match menu(hwnd, labels) {
                    1 => bus.send(Event::Show),
                    2 => bus.send(Event::Media("toggle")),
                    3 => bus.send(Event::Media("next")),
                    4 => bus.send(Event::Media("prev")),
                    5 => bus.send(Event::Quit),
                    _ => {}
                },
                _ => {}
            }
            return LRESULT(0);
        }
        // Eksplorator uruchomił się od nowa: ikonę trzeba dodać jeszcze raz
        if msg == taskbar_created {
            STATE.with(|s| {
                if let Some(st) = s.borrow().as_ref()
                    && st.wanted
                {
                    // SAFETY: dane ikony budujemy z aktualnego stanu.
                    unsafe {
                        let _ = Shell_NotifyIconW(NIM_ADD, &data(st));
                    }
                }
            });
        }
        if msg == WM_DESTROY {
            set_enabled(false);
        }
    }
    // SAFETY: przekazujemy komunikat dalej bez zmian.
    unsafe { DefSubclassProc(hwnd, msg, wparam, lparam) }
}

/// Ciemnoszare menu zamiast białego. Windows nie ma na to oficjalnej funkcji: to `SetPreferredAppMode`
/// (numer 135) i `FlushMenuThemes` (136) z uxtheme.dll. Gdy ich brakuje, menu zostaje jasne.
fn dark_menus() {
    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn LoadLibraryW(name: *const u16) -> *mut std::ffi::c_void;
        fn GetProcAddress(module: *mut std::ffi::c_void, name: *const u8) -> *const std::ffi::c_void;
    }
    const FORCE_DARK: i32 = 2;
    let name: Vec<u16> = "uxtheme.dll\0".encode_utf16().collect();
    // SAFETY: biblioteka systemowa; sygnatury tych dwóch funkcji są stałe od Windows 10 1903.
    unsafe {
        let module = LoadLibraryW(name.as_ptr());
        if module.is_null() {
            return;
        }
        let mode = GetProcAddress(module, 135 as *const u8);
        let flush = GetProcAddress(module, 136 as *const u8);
        if !mode.is_null() && !flush.is_null() {
            std::mem::transmute::<*const std::ffi::c_void, unsafe extern "system" fn(i32) -> i32>(mode)(FORCE_DARK);
            std::mem::transmute::<*const std::ffi::c_void, unsafe extern "system" fn()>(flush)();
        }
    }
}

/// Podpina obsługę do okna (raz, z wątku okna). Ikonę pokazuje `set_enabled`.
pub fn install(hwnd: *mut std::ffi::c_void, bus: Bus) {
    let Some(icon) = icon() else { return };
    let hwnd = HWND(hwnd);
    dark_menus();
    // SAFETY: rejestracja nazw komunikatów i podklasa własnego okna.
    unsafe {
        let taskbar_created = RegisterWindowMessageW(w!("TaskbarCreated"));
        let show = RegisterWindowMessageW(w!("Tunely.Show"));
        STATE.with(|s| {
            *s.borrow_mut() = Some(State {
                hwnd,
                bus,
                icon,
                tip: "Tunely".into(),
                labels: ["Show Tunely", "Play / pause", "Next", "Previous", "Quit"],
                wanted: false,
                taskbar_created,
                show,
            });
        });
        let _ = SetWindowSubclass(hwnd, Some(proc), 0x7476, 0);
    }
}

pub fn set_enabled(on: bool) {
    STATE.with(|s| {
        if let Some(st) = s.borrow_mut().as_mut()
            && st.wanted != on
        {
            st.wanted = on;
            // SAFETY: dane ikony budujemy z aktualnego stanu.
            unsafe {
                let _ = Shell_NotifyIconW(if on { NIM_ADD } else { NIM_DELETE }, &data(st));
            }
        }
    });
}

/// Podpowiedź (tytuł utworu) i napisy menu w bieżącym języku.
pub fn update(tip: &str, labels: [&'static str; 5]) {
    STATE.with(|s| {
        if let Some(st) = s.borrow_mut().as_mut() {
            st.labels = labels;
            if st.tip != tip {
                st.tip = tip.to_string();
                if st.wanted {
                    // SAFETY: jak wyżej.
                    unsafe {
                        let _ = Shell_NotifyIconW(NIM_MODIFY, &data(st));
                    }
                }
            }
        }
    });
}
