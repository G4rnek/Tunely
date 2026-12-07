//! Przyciski „poprzedni / odtwarzaj-pauza / następny” w miniaturze okna na pasku zadań Windows
//! (pojawiają się po najechaniu na ikonę aplikacji).

use crate::bus::{Bus, Event};
use std::cell::RefCell;
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::System::Com::{CLSCTX_INPROC_SERVER, CoCreateInstance};
use windows::Win32::UI::Shell::{
    DefSubclassProc, ITaskbarList3, SetWindowSubclass, TaskbarList, THB_ICON, THB_TOOLTIP, THBF_ENABLED, THUMBBUTTON,
};
use windows::Win32::UI::WindowsAndMessaging::{CreateIcon, HICON, RegisterWindowMessageW, WM_COMMAND};
use windows::core::w;

const SHUFFLE: u32 = 1;
const PREV: u32 = 2;
const TOGGLE: u32 = 3;
const NEXT: u32 = 4;
const REPEAT: u32 = 5;
const THBN_CLICKED: u32 = 0x1800;

struct State {
    list: ITaskbarList3,
    hwnd: HWND,
    bus: Bus,
    shuffle: HICON,
    prev: HICON,
    play: HICON,
    pause: HICON,
    next: HICON,
    repeat: HICON,
    playing: bool,
    added: bool,
}

thread_local! {
    static STATE: RefCell<Option<State>> = const { RefCell::new(None) };
}

/// Ikona 32 × 32 z tych samych rysunków SVG co przyciski w aplikacji (rasteryzowana resvg).
/// `body` to zawartość SVG 24 × 24; `stroke` — kolor kresek, `bg` — opcjonalne koło pod spodem.
fn svg_icon(body: &str, stroke: &str, bg: Option<&str>) -> Option<HICON> {
    const N: u32 = 32;
    let circle = bg.map(|c| format!(r#"<circle cx="12" cy="12" r="11.5" fill="{c}"/>"#)).unwrap_or_default();
    let svg = format!(
        r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="{stroke}" stroke-width="1.9" stroke-linecap="round" stroke-linejoin="round">{circle}{body}</svg>"#
    );
    let tree = resvg::usvg::Tree::from_str(&svg, &resvg::usvg::Options::default()).ok()?;
    let mut pixmap = resvg::tiny_skia::Pixmap::new(N, N)?;
    let scale = N as f32 / 24.0;
    resvg::render(&tree, resvg::tiny_skia::Transform::from_scale(scale, scale), &mut pixmap.as_mut());
    // tiny-skia: RGBA z mnożeniem wstępnym; ikona Windows: BGRA
    let mut bgra = pixmap.data().to_vec();
    for px in bgra.chunks_exact_mut(4) {
        px.swap(0, 2);
    }
    let and = vec![0u8; (N * N / 8) as usize];
    unsafe { CreateIcon(None, N as i32, N as i32, 1, 32, and.as_ptr(), bgra.as_ptr()).ok() }
}

/// Znak w jasnym kółku (środkowy przycisk): ciemny znak pomniejszony do 50 %.
fn disc_glyph(name: &str) -> Option<HICON> {
    let body = crate::gui::theme::shape(name)?;
    let small = format!(r##"<g transform="translate(12 12) scale(.52) translate(-12 -12)" fill="#2a2523" stroke="none">{}</g>"##, body.replace(r#" fill="white""#, ""));
    svg_icon(&small, "none", Some("#ece1de"))
}
fn button(id: u32, icon: HICON, tip: &str) -> THUMBBUTTON {
    let mut tip_buf = [0u16; 260];
    for (d, s) in tip_buf.iter_mut().zip(tip.encode_utf16().take(259)) {
        *d = s;
    }
    THUMBBUTTON {
        dwMask: THB_ICON | THB_TOOLTIP,
        iId: id,
        iBitmap: 0,
        hIcon: icon,
        szTip: tip_buf,
        dwFlags: THBF_ENABLED,
    }
}

unsafe extern "system" fn proc(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM, _id: usize, created_msg: usize) -> LRESULT {
    if msg == created_msg as u32 {
        // pasek zadań utworzył przycisk okna: teraz można dodać przyciski miniatury
        STATE.with(|s| {
            if let Some(st) = s.borrow_mut().as_mut() {
                let buttons = [
                    button(SHUFFLE, st.shuffle, "Shuffle"),
                    button(PREV, st.prev, "Previous"),
                    button(TOGGLE, if st.playing { st.pause } else { st.play }, "Play / pause"),
                    button(NEXT, st.next, "Next"),
                    button(REPEAT, st.repeat, "Repeat"),
                ];
                unsafe {
                    let _ = st.list.HrInit();
                    st.added = st.list.ThumbBarAddButtons(st.hwnd, &buttons).is_ok();
                }
            }
        });
    } else if msg == WM_COMMAND && ((wparam.0 >> 16) as u32) == THBN_CLICKED {
        let action = match (wparam.0 & 0xffff) as u32 {
            SHUFFLE => Some("shuffle"),
            REPEAT => Some("repeat"),
            PREV => Some("prev"),
            TOGGLE => Some("toggle"),
            NEXT => Some("next"),
            _ => None,
        };
        if let Some(action) = action {
            STATE.with(|s| {
                if let Some(st) = s.borrow().as_ref() {
                    st.bus.send(Event::Media(action));
                }
            });
            return LRESULT(0);
        }
    }
    unsafe { DefSubclassProc(hwnd, msg, wparam, lparam) }
}

/// Podpina przyciski miniatury do okna (wołać raz, z wątku okna).
pub fn install(hwnd: *mut std::ffi::c_void, bus: Bus) {
    let shape = |n: &str| crate::gui::theme::shape(n).unwrap_or_default();
    let icons = (
        svg_icon(shape("shuffle"), "#ece1de", None),
        svg_icon(r#"<path d="M19 5 9 12l10 7zM5 5v14"/>"#, "#ece1de", None),
        disc_glyph("play"),
        disc_glyph("pause"),
        svg_icon(r#"<path d="m5 5 10 7-10 7zM19 5v14"/>"#, "#ece1de", None),
        svg_icon(shape("repeat"), "#ece1de", None),
    );
    let (Some(shuffle), Some(prev), Some(play), Some(pause), Some(next), Some(repeat)) = icons else { return };
    let Ok(list) = (unsafe { CoCreateInstance::<_, ITaskbarList3>(&TaskbarList, None, CLSCTX_INPROC_SERVER) }) else { return };
    let hwnd = HWND(hwnd);
    STATE.with(|s| *s.borrow_mut() = Some(State { list, hwnd, bus, shuffle, prev, play, pause, next, repeat, playing: false, added: false }));    unsafe {
        let msg = RegisterWindowMessageW(w!("TaskbarButtonCreated"));
        let _ = SetWindowSubclass(hwnd, Some(proc), 0x7475, msg as usize);
    }
}

/// Zmienia ikonę środkowego przycisku (odtwarzaj / pauza).
pub fn set_playing(playing: bool) {
    STATE.with(|s| {
        if let Some(st) = s.borrow_mut().as_mut() {
            if st.playing == playing {
                return;
            }
            st.playing = playing;
            if st.added {
                let b = [button(TOGGLE, if playing { st.pause } else { st.play }, "Play / pause")];
                unsafe {
                    let _ = st.list.ThumbBarUpdateButtons(st.hwnd, &b);
                }
            }
        }
    });
}
