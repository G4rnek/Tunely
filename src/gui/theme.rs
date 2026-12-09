//! Kolory, czcionki i ikony. Paleta jak w poprzedniej wersji (style.css), z akcentem
//! opcjonalnie wziętym z okładki grającego utworu.

use eframe::egui::{
    self, Color32, CornerRadius, FontData, FontDefinitions, FontFamily, FontId, Stroke, TextStyle,
    Visuals,
};
use std::sync::Arc;

#[derive(Clone, Copy, PartialEq)]
pub struct Palette {
    pub dark: bool,
    pub bg: Color32,
    pub side: Color32,
    pub card: Color32,
    pub card2: Color32,
    pub hover: Color32,
    pub line: Color32,
    pub line2: Color32,
    pub text: Color32,
    pub muted: Color32,
    pub faint: Color32,
    pub accent: Color32,
    pub accent_h: Color32,
    pub accent_soft: Color32,
    pub on_accent: Color32,
    pub err: Color32,
    /// Material 3: powierzchnia treści (zaokrąglony panel środkowy).
    pub pane: Color32,
    /// Material 3: „secondary container” (zaznaczenie w menu, przyciski tonalne) i tekst na nim.
    pub sc: Color32,
    pub on_sc: Color32,
}

const fn hex(rgb: u32) -> Color32 {
    Color32::from_rgb((rgb >> 16) as u8, (rgb >> 8) as u8, rgb as u8)
}

impl Palette {
    /// Material 3 (schemat tonalny jak na Pixelu), odcień ciepły jak w Tweakly.
    pub const DARK: Self = Self {
        dark: true,
        bg: hex(0x1a1210),
        side: hex(0x1a1210),
        card: hex(0x2e2421),
        card2: hex(0x3d3230),
        hover: hex(0x3a2f2c),
        line: hex(0x463733),
        line2: hex(0x7d6a64),
        text: hex(0xf1dfda),
        muted: hex(0xd8c2bb),
        faint: hex(0xa08c86),
        accent: hex(0xffb59c),
        accent_h: hex(0xffc6b3),
        accent_soft: Color32::from_rgba_premultiplied(36, 25, 22, 36),
        on_accent: hex(0x561e0b),
        err: hex(0xffb4ab),
        pane: hex(0x221917),
        sc: hex(0x5d3f36),
        on_sc: hex(0xffdbd0),
    };

    pub const LIGHT: Self = Self {
        dark: false,
        bg: hex(0xfff8f6),
        side: hex(0xfff8f6),
        card: hex(0xfffbfa),
        card2: hex(0xf1dfda),
        hover: hex(0xf6e8e3),
        line: hex(0xead6d0),
        line2: hex(0xb9a49e),
        text: hex(0x231917),
        muted: hex(0x53433f),
        faint: hex(0x85736e),
        accent: hex(0x8f4c34),
        accent_h: hex(0x7a3e28),
        accent_soft: Color32::from_rgba_premultiplied(17, 9, 6, 31),
        on_accent: hex(0xffffff),
        err: hex(0xba1a1a),
        pane: hex(0xf8ebe6),
        sc: hex(0xffdbd0),
        on_sc: hex(0x2c160f),
    };

    /// Material You: cały schemat tonalny z koloru okładki (odcień 0–360, nasycenie 0–1).
    /// Tła mają niskie nasycenie, akcent i „container” wyraźniejsze, jak dynamiczne kolory Pixela.
    pub fn from_cover(dark: bool, hue: f32, sat: f32) -> Self {
        let base = if dark { Self::DARK } else { Self::LIGHT };
        // szare okładki: prawie neutralny schemat
        let k = ((sat - 0.06) / 0.4).clamp(0.0, 1.0);
        let n = 0.04 + 0.16 * k; // nasycenie teł (neutral)
        let nv = 0.06 + 0.24 * k; // tła lekko kolorowe (neutral variant)
        let pr = 0.18 + 0.72 * k; // akcent (primary)
        let se = 0.10 + 0.30 * k; // secondary container
        let t = |s: f32, l: f32| hsl(hue, s, l);
        if dark {
            let accent = t(pr, 0.80);
            Self {
                dark: true,
                bg: t(n, 0.065),
                side: t(n, 0.065),
                pane: t(n, 0.095),
                card: t(n, 0.145),
                card2: t(nv, 0.205),
                hover: t(nv, 0.185),
                line: t(nv, 0.24),
                line2: t(nv, 0.44),
                text: t(n + 0.25 * k, 0.91),
                muted: t(0.05 + 0.13 * k, 0.79),
                faint: t(0.05 + 0.10 * k, 0.60),
                accent,
                accent_h: t(pr, 0.86),
                accent_soft: accent.gamma_multiply(0.14),
                on_accent: t(pr * 0.8, 0.17),
                sc: t(se, 0.29),
                on_sc: t(pr * 0.7, 0.92),
                ..base
            }
        } else {
            let accent = t(pr * 0.65, 0.36);
            Self {
                dark: false,
                bg: t(n + 0.5 * k, 0.985),
                side: t(n + 0.5 * k, 0.985),
                pane: t(n + 0.3 * k, 0.945),
                card: t(n + 0.5 * k, 0.99),
                card2: t(nv + 0.2 * k, 0.90),
                hover: t(nv + 0.2 * k, 0.925),
                line: t(nv, 0.87),
                line2: t(nv, 0.68),
                text: t(n, 0.11),
                muted: t(nv, 0.29),
                faint: t(nv, 0.48),
                accent,
                accent_h: t(pr * 0.65, 0.30),
                accent_soft: accent.gamma_multiply(0.12),
                on_accent: Color32::WHITE,
                sc: t(se + 0.4 * k, 0.89),
                on_sc: t(pr * 0.5, 0.12),
                ..base
            }
        }
    }
}

/// Promienie zaokrągleń Material 3 Expressive (jak w Swiftify).
pub mod radius {
    pub const LARGE: u8 = 16;
    pub const XL: u8 = 24;
    pub const XXL: u8 = 28;
    /// Pigułka: egui przycina promień do połowy wysokości.
    pub const FULL: u8 = 255;
}

pub fn hsl(h: f32, s: f32, l: f32) -> Color32 {
    let c = (1.0 - (2.0 * l - 1.0).abs()) * s;
    let hp = (h.rem_euclid(360.0)) / 60.0;
    let x = c * (1.0 - (hp % 2.0 - 1.0).abs());
    let (r, g, b) = match hp as u32 {
        0 => (c, x, 0.0),
        1 => (x, c, 0.0),
        2 => (0.0, c, x),
        3 => (0.0, x, c),
        4 => (x, 0.0, c),
        _ => (c, 0.0, x),
    };
    let m = l - c / 2.0;
    let to = |v: f32| ((v + m).clamp(0.0, 1.0) * 255.0).round() as u8;
    Color32::from_rgb(to(r), to(g), to(b))
}

pub fn apply(ctx: &egui::Context, p: &Palette) {
    let mut v = if p.dark { Visuals::dark() } else { Visuals::light() };
    // Linux: tło okna z zaokrąglonymi rogami rysuje `Gui::draw`, panele nie mogą go zakrywać
    v.panel_fill = if cfg!(windows) { p.bg } else { Color32::TRANSPARENT };
    // okienka i menu zostają kryjące, żeby dało się je czytać nad treścią
    v.window_fill = if p.dark { Palette::DARK.card } else { p.card.to_opaque() };
    v.extreme_bg_color = if p.dark { Palette::DARK.card } else { p.card };
    v.faint_bg_color = p.card;
    v.override_text_color = Some(p.text);
    v.hyperlink_color = p.accent;
    v.selection.bg_fill = p.accent_soft;
    v.selection.stroke = Stroke::new(1.0, p.accent);
    // Material 3: bez obramowań, duże zaokrąglenia, cień zamiast kreski
    v.window_stroke = Stroke::NONE;
    v.window_corner_radius = CornerRadius::same(radius::XXL);
    v.menu_corner_radius = CornerRadius::same(radius::LARGE);
    v.window_fill = p.card2.to_opaque();
    v.popup_shadow = egui::Shadow { offset: [0, 8], blur: 28, spread: 0, color: Color32::from_black_alpha(if p.dark { 120 } else { 45 }) };
    v.window_shadow = egui::Shadow { offset: [0, 12], blur: 40, spread: 0, color: Color32::from_black_alpha(if p.dark { 130 } else { 50 }) };
    v.text_cursor.stroke = Stroke::new(2.0, p.accent);
    for (w, fill) in [
        (&mut v.widgets.noninteractive, p.bg),
        (&mut v.widgets.inactive, p.card),
        (&mut v.widgets.hovered, p.sc.to_opaque()),
        (&mut v.widgets.active, p.sc.to_opaque()),
        (&mut v.widgets.open, p.sc.to_opaque()),
    ] {
        w.bg_fill = fill;
        w.weak_bg_fill = fill;
        w.corner_radius = CornerRadius::same(radius::FULL);
        w.bg_stroke = Stroke::NONE;
        w.fg_stroke = Stroke::new(1.0, p.text);
    }
    v.widgets.noninteractive.bg_stroke = Stroke::new(1.5, p.line);
    v.widgets.noninteractive.fg_stroke = Stroke::new(1.0, p.muted);
    v.widgets.hovered.bg_stroke = Stroke::NONE;
    v.widgets.hovered.fg_stroke = Stroke::new(1.0, p.on_sc);
    v.widgets.active.fg_stroke = Stroke::new(1.0, p.on_sc);
    v.widgets.open.fg_stroke = Stroke::new(1.0, p.on_sc);
    ctx.set_visuals(v);
}

/// Wygląd pozycji w menu (egui ustawia w menu odstęp 2 px, przez co tekst dotykał podświetlenia):
/// większy odstęp i zaokrąglony prostokąt zamiast pigułki, jak podświetlenia wierszy.
pub fn menu_look(ui: &mut egui::Ui) {
    ui.spacing_mut().button_padding = egui::vec2(12.0, 8.0);
    ui.spacing_mut().item_spacing.y = 2.0;
    let w = &mut ui.visuals_mut().widgets;
    for s in [&mut w.inactive, &mut w.hovered, &mut w.active, &mut w.open] {
        s.corner_radius = CornerRadius::same(12);
    }
}

pub fn style(ctx: &egui::Context) {
    // jedno oczko kółka myszy = ok. 110 px, jak w przeglądarce (domyślnie egui daje znacznie mniej)
    ctx.options_mut(|o| o.input_options.line_scroll_speed = 110.0);
    ctx.all_styles_mut(|s| {
        s.text_styles = [
            (TextStyle::Small, FontId::proportional(12.0)),
            (TextStyle::Body, FontId::proportional(14.0)),
            (TextStyle::Button, FontId::proportional(14.0)),
            (TextStyle::Monospace, FontId::monospace(13.0)),
            (TextStyle::Heading, FontId::new(30.0, serif())),
        ]
        .into();
        s.spacing.item_spacing = egui::vec2(8.0, 6.0);
        s.spacing.button_padding = egui::vec2(14.0, 7.0);
        s.spacing.interact_size.y = 30.0;
        s.spacing.scroll.bar_width = 8.0;
        s.spacing.scroll.floating = true;
        // menu Material 3: większe odstępy wewnątrz i wyższe pozycje
        s.spacing.menu_margin = egui::Margin::same(8);
        s.spacing.menu_width = 180.0;
        s.interaction.selectable_labels = false;
    });
}

pub fn bold() -> FontFamily {
    FontFamily::Name("bold".into())
}

pub fn serif() -> FontFamily {
    FontFamily::Name("serif".into())
}

/// Inter 500 (`font-weight:500` w starym CSS).
pub fn medium() -> FontFamily {
    FontFamily::Name("medium".into())
}

/// Source Serif 4 o grubości 500 (marka, „Biblioteka”, nagłówki panelu).
pub fn serif_medium() -> FontFamily {
    FontFamily::Name("serif-medium".into())
}

fn system_font(file: &str) -> Option<Vec<u8>> {
    #[cfg(windows)]
    {
        let dir = std::env::var_os("WINDIR").map_or_else(|| "C:\\Windows".into(), std::path::PathBuf::from);
        std::fs::read(dir.join("Fonts").join(file)).ok()
    }
    // Linux: czcionki Windows zwykle nie istnieją; zostają wbudowane (Google Sans Flex, Inter)
    #[cfg(not(windows))]
    {
        let _ = file;
        None
    }
}

/// Czcionki Windows: Segoe UI do tekstu, Georgia do nagłówków, a ikony to SVG (Lucide).
/// Każda brakująca zostaje zastąpiona wbudowaną czcionką egui.
pub fn fonts(ctx: &egui::Context) {
    let mut fonts = FontDefinitions::default();
    // czcionki z poprzedniej wersji (Inter, Source Serif 4): woff2 rozpakowujemy przy starcie
    // Inter i Source Serif 4 są czcionkami zmiennymi: każdą grubość z CSS (500, 600) rejestrujemy
    // jako osobną twarz z ustawioną osią `wght`
    let mut bundled = |key: &str, bytes: &[u8]| -> bool {
        match woff2_patched::convert_woff2_to_ttf(&mut &bytes[..]) {
            Ok(ttf) => {
                let blob: Arc<[u8]> = ttf.into();
                for (suffix, weight) in [("", 400.0), ("-500", 500.0), ("-600", 600.0)] {
                    let tweak = egui::FontTweak { coords: egui::epaint::text::VariationCoords::new([("wght", weight)]), ..Default::default() };
                    let data = FontData::from_owned(blob.to_vec()).tweak(tweak);
                    fonts.font_data.insert(format!("{key}{suffix}"), Arc::new(data));
                }
                true
            }
            Err(_) => false,
        }
    };
    // Google Sans Flex (OFL) jak na Pixelu i w Tweakly: główna czcionka interfejsu
    let gsf = bundled("gsf", include_bytes!("../../assets/fonts/GoogleSansFlex-latin.woff2"));
    let gsf_ext = bundled("gsf-ext", include_bytes!("../../assets/fonts/GoogleSansFlex-latin-ext.woff2"));
    let inter = bundled("inter", include_bytes!("../../assets/fonts/Inter-latin.woff2"));
    let inter_ext = bundled("inter-ext", include_bytes!("../../assets/fonts/Inter-latin-ext.woff2"));
    let mut add = |key: &str, files: &[&str]| -> bool {
        for file in files {
            if let Some(data) = system_font(file) {
                fonts.font_data.insert(key.into(), Arc::new(FontData::from_owned(data)));
                return true;
            }
        }
        false
    };
    let text = add("text", &["segoeui.ttf"]);
    let strong = add("strong", &["seguisb.ttf", "segoeuib.ttf"]);
    let symbols = add("symbols", &["seguisym.ttf"]);
    // tytuły po japońsku, chińsku i koreańsku
    let cjk = add("cjk", &["YuGothM.ttc", "msyh.ttc", "malgun.ttf"]);

    let mut fallback = Vec::new();
    if symbols {
        fallback.push("symbols".to_string());
    }
    if cjk {
        fallback.push("cjk".to_string());
    }
    let defaults = fonts.families.get(&FontFamily::Proportional).cloned().unwrap_or_default();
    let family = |first: &[(bool, &str)]| -> Vec<String> {
        let heads = first.iter().filter(|(ok, _)| *ok).map(|(_, k)| k.to_string());
        heads.chain(defaults.iter().cloned()).chain(fallback.iter().cloned()).collect()
    };
    fonts.families.insert(
        FontFamily::Proportional,
        family(&[(gsf, "gsf"), (gsf_ext, "gsf-ext"), (inter, "inter"), (inter_ext, "inter-ext"), (text, "text")]),
    );
    fonts.families.insert(
        medium(),
        family(&[(gsf, "gsf-500"), (gsf_ext, "gsf-ext-500"), (inter, "inter-500"), (inter_ext, "inter-ext-500"), (text, "text")]),
    );
    fonts.families.insert(
        bold(),
        family(&[(gsf, "gsf-600"), (gsf_ext, "gsf-ext-600"), (inter, "inter-600"), (inter_ext, "inter-ext-600"), (strong, "strong"), (text, "text")]),
    );
    // nagłówki: zamiast szeryfowej, Google Sans w grubości 600/500 (typografia Material 3)
    fonts.families.insert(
        serif(),
        family(&[(gsf, "gsf-600"), (gsf_ext, "gsf-ext-600"), (inter, "inter-600"), (inter_ext, "inter-ext-600"), (strong, "strong")]),
    );
    fonts.families.insert(
        serif_medium(),
        family(&[(gsf, "gsf-500"), (gsf_ext, "gsf-ext-500"), (inter, "inter-500"), (inter_ext, "inter-ext-500"), (strong, "strong")]),
    );
    ctx.set_fonts(fonts);
    register_icons(ctx);
}

/// Nazwy ikon (Lucide, licencja ISC); rysuje je `paint`.
pub mod icon {
    pub const HOME: &str = "home";
    pub const SEARCH: &str = "search";
    pub const SETTINGS: &str = "settings";
    pub const LIBRARY: &str = "library";
    pub const PLUS: &str = "plus";
    pub const CLOSE: &str = "x";
    pub const LEFT: &str = "left";
    pub const RIGHT: &str = "right";
    pub const DOWN: &str = "down";
    pub const PLAY: &str = "play";
    pub const PAUSE: &str = "pause";
    pub const PREV: &str = "prev";
    pub const NEXT: &str = "next";
    pub const SHUFFLE: &str = "shuffle";
    pub const REPEAT: &str = "repeat";
    pub const REPEAT_ONE: &str = "repeat1";
    pub const VOLUME: &str = "volume";
    pub const MUTE: &str = "mute";
    pub const HEART: &str = "heart";
    pub const HEART_FILL: &str = "heart_fill";
    pub const MORE: &str = "more";
    pub const PIN: &str = "pin";
    pub const EXPAND: &str = "expand";
    pub const FULLSCREEN: &str = "fullscreen";
    pub const WINDOWED: &str = "windowed";
    pub const MIC: &str = "mic";
    pub const QUEUE: &str = "queue";
    pub const SPEAKER: &str = "speaker";
    pub const CHECK: &str = "check";
    pub const COMPUTER: &str = "devices";
    pub const PHONE: &str = "phone";
    pub const CLOCK: &str = "clock";
    pub const LINK: &str = "link";
    pub const PANEL: &str = "panel";
    pub const SLIDERS: &str = "sliders";
    pub const USER: &str = "user";
    pub const DISC: &str = "disc";
    pub const SUN: &str = "sun";
    pub const MUSIC: &str = "music";
}

/// Zawartość ikon w układzie 24×24 (na podstawie Lucide).
const SHAPES: &[(&str, &str)] = &[
    ("home", r#"<path d="m3 10 9-7 9 7v10a1 1 0 0 1-1 1h-5v-7H9v7H4a1 1 0 0 1-1-1z"/>"#),
    ("search", r#"<circle cx="11" cy="11" r="7"/><path d="m20 20-3.8-3.8"/>"#),
    ("heart", r#"<path d="M19 14c1.5-1.5 3-3.2 3-5.5A5.5 5.5 0 0 0 16.5 3c-1.8 0-3 .5-4.5 2-1.5-1.5-2.7-2-4.5-2A5.5 5.5 0 0 0 2 8.5c0 2.3 1.5 4 3 5.5l7 7z"/>"#),
    ("heart_fill", r#"<path d="M19 14c1.5-1.5 3-3.2 3-5.5A5.5 5.5 0 0 0 16.5 3c-1.8 0-3 .5-4.5 2-1.5-1.5-2.7-2-4.5-2A5.5 5.5 0 0 0 2 8.5c0 2.3 1.5 4 3 5.5l7 7z" fill="white"/>"#),
    ("disc", r#"<circle cx="12" cy="12" r="9"/><circle cx="12" cy="12" r="2.5"/>"#),
    ("user", r#"<circle cx="12" cy="8" r="4"/><path d="M4 21a8 8 0 0 1 16 0"/>"#),
    ("queue", r#"<path d="M3 6h13M3 12h9M3 18h9M17 12v7l5-3.5z"/>"#),
    ("mic", r#"<rect x="9" y="2" width="6" height="12" rx="3"/><path d="M5 11a7 7 0 0 0 14 0M12 18v4"/>"#),
    ("devices", r#"<rect x="4" y="5" width="16" height="11" rx="2"/><path d="M2 20h20"/>"#),
    ("check", r#"<path d="M20 6 9 17l-5-5"/>"#),
    ("speaker", r#"<rect x="4" y="2" width="16" height="20" rx="2"/><circle cx="12" cy="14" r="4"/><path d="M12 6h.01"/>"#),
    ("phone", r#"<rect x="6" y="2" width="12" height="20" rx="2"/><path d="M12 18h.01"/>"#),
    ("link", r#"<rect x="9" y="9" width="12" height="12" rx="2"/><path d="M5 15H4a1 1 0 0 1-1-1V4a1 1 0 0 1 1-1h10a1 1 0 0 1 1 1v1"/>"#),
    ("settings", r#"<path d="M12.22 2h-.44a2 2 0 0 0-2 2v.18a2 2 0 0 1-1 1.73l-.43.25a2 2 0 0 1-2 0l-.15-.08a2 2 0 0 0-2.73.73l-.22.38a2 2 0 0 0 .73 2.73l.15.1a2 2 0 0 1 1 1.72v.51a2 2 0 0 1-1 1.74l-.15.09a2 2 0 0 0-.73 2.73l.22.38a2 2 0 0 0 2.73.73l.15-.08a2 2 0 0 1 2 0l.43.25a2 2 0 0 1 1 1.73V20a2 2 0 0 0 2 2h.44a2 2 0 0 0 2-2v-.18a2 2 0 0 1 1-1.73l.43-.25a2 2 0 0 1 2 0l.15.08a2 2 0 0 0 2.73-.73l.22-.39a2 2 0 0 0-.73-2.73l-.15-.08a2 2 0 0 1-1-1.74v-.5a2 2 0 0 1 1-1.74l.15-.09a2 2 0 0 0 .73-2.73l-.22-.38a2 2 0 0 0-2.73-.73l-.15.08a2 2 0 0 1-2 0l-.43-.25a2 2 0 0 1-1-1.73V4a2 2 0 0 0-2-2z"/><circle cx="12" cy="12" r="3"/>"#),
    ("plus", r#"<path d="M12 5v14M5 12h14"/>"#),
    ("more", r#"<circle cx="5" cy="12" r="1"/><circle cx="12" cy="12" r="1"/><circle cx="19" cy="12" r="1"/>"#),
    ("play", r#"<path d="M7 4.5v15l12-7.5z" fill="white"/>"#),
    ("pause", r#"<path d="M7 5h3v14H7zM14 5h3v14h-3z" fill="white"/>"#),
    // pełne trójkąty (w aplikacji)
    ("prev", r#"<path d="M19 5 9 12l10 7z" fill="white"/><path d="M5 5v14"/>"#),
    ("next", r#"<path d="m5 5 10 7-10 7z" fill="white"/><path d="M19 5v14"/>"#),
    ("shuffle", r#"<path d="M16 3h5v5M4 20 21 3M21 16v5h-5M15 15l6 6M4 4l5 5"/>"#),
    ("repeat", r#"<path d="m17 2 4 4-4 4"/><path d="M3 11v-1a4 4 0 0 1 4-4h14M7 22l-4-4 4-4"/><path d="M21 13v1a4 4 0 0 1-4 4H3"/>"#),
    ("repeat1", r#"<path d="m17 2 4 4-4 4"/><path d="M3 11v-1a4 4 0 0 1 4-4h14M7 22l-4-4 4-4"/><path d="M21 13v1a4 4 0 0 1-4 4H3M11 10h1v4"/>"#),
    ("volume", r#"<path d="M11 5 6 9H2v6h4l5 4zM15.5 8.5a5 5 0 0 1 0 7M19 5a10 10 0 0 1 0 14"/>"#),
    ("mute", r#"<path d="M11 5 6 9H2v6h4l5 4zM22 9l-6 6M16 9l6 6"/>"#),
    ("library", r#"<path d="M4 4v16M9 4v16M14 5l5 15"/>"#),
    ("grid", r#"<rect x="4" y="4" width="6" height="6" rx="1"/><rect x="14" y="4" width="6" height="6" rx="1"/><rect x="4" y="14" width="6" height="6" rx="1"/><rect x="14" y="14" width="6" height="6" rx="1"/>"#),
    ("panel", r#"<rect x="3" y="3" width="18" height="18" rx="2"/><path d="M9 3v18"/>"#),
    ("left", r#"<path d="m15 18-6-6 6-6"/>"#),
    ("right", r#"<path d="m9 18 6-6-6-6"/>"#),
    ("down", r#"<path d="m6 9 6 6 6-6"/>"#),
    ("pin", r#"<path d="M12 17v5M8 3h8l-1 7 3 4H6l3-4z"/>"#),
    ("expand", r#"<path d="M15 3h6v6M9 21H3v-6M21 3l-7 7M3 21l7-7"/>"#),
    ("fullscreen", r#"<path d="M8 3H5a2 2 0 0 0-2 2v3m18 0V5a2 2 0 0 0-2-2h-3m0 18h3a2 2 0 0 0 2-2v-3M3 16v3a2 2 0 0 0 2 2h3"/>"#),
    ("windowed", r#"<path d="M8 3v3a2 2 0 0 1-2 2H3m18 0h-3a2 2 0 0 1-2-2V3m0 18v-3a2 2 0 0 1 2-2h3M3 16h3a2 2 0 0 1 2 2v3"/>"#),
    ("shrink", r#"<path d="M4 14h6v6M20 10h-6V4M14 10l7-7M3 21l7-7"/>"#),
    ("x", r#"<path d="M18 6 6 18M6 6l12 12"/>"#),
    ("sliders", r#"<path d="M4 21v-7M4 10V3M12 21v-9M12 8V3M20 21v-5M20 12V3M1 14h6M9 8h6M17 16h6"/>"#),
    ("clock", r#"<circle cx="12" cy="12" r="9"/><path d="M12 7v5l3 2"/>"#),
    ("music", r#"<path d="M9 18V5l12-2v13"/><circle cx="6" cy="18" r="3"/><circle cx="18" cy="16" r="3"/>"#),
    ("info", r#"<circle cx="12" cy="12" r="9"/><path d="M12 11v5M12 8h.01"/>"#),
    ("storage", r#"<ellipse cx="12" cy="6" rx="8" ry="3"/><path d="M4 6v12c0 1.7 3.6 3 8 3s8-1.3 8-3V6M4 12c0 1.7 3.6 3 8 3s8-1.3 8-3"/>"#),
    ("download", r#"<path d="M12 3v12M7 10l5 5 5-5M4 21h16"/>"#),
    ("sun", r#"<circle cx="12" cy="12" r="4"/><path d="M12 2v2M12 20v2M4.9 4.9l1.4 1.4M17.7 17.7l1.4 1.4M2 12h2M20 12h2M4.9 19.1l1.4-1.4M17.7 6.3l1.4-1.4"/>"#),
];

/// Zawartość ikony SVG (układ 24×24), np. do miniatury na pasku zadań.
pub fn shape(name: &str) -> Option<&'static str> {
    SHAPES.iter().find(|(n, _)| *n == name).map(|(_, body)| *body)
}

fn uri(name: &str) -> String {
    format!("bytes://icon-{name}.svg")
}

/// Rejestruje ikony SVG i ich dekoder (raz, przy starcie).
pub fn register_icons(ctx: &egui::Context) {
    egui_extras::install_image_loaders(ctx);
    for (name, body) in SHAPES {
        let svg = format!(
            r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="white" stroke-width="1.7" stroke-linecap="round" stroke-linejoin="round">{body}</svg>"#
        );
        ctx.include_bytes(uri(name), svg.into_bytes());
    }
}

/// Rysuje ikonę o podanym rozmiarze (w pikselach okna) w kolorze `color`.
/// To samo co `paint`, ale obrócone o `angle` radianów wokół środka.
pub fn paint_rotated(painter: &egui::Painter, center: egui::Pos2, size: f32, name: &str, color: Color32, angle: f32) {
    let ctx = painter.ctx();
    let hint = egui::SizeHint::Size { width: (size * ctx.pixels_per_point()).round().max(4.0) as u32, height: (size * ctx.pixels_per_point()).round().max(4.0) as u32, maintain_aspect_ratio: true };
    if let Ok(egui::load::TexturePoll::Ready { texture }) = ctx.try_load_texture(&uri(name), egui::TextureOptions::LINEAR, hint) {
        let rect = egui::Rect::from_center_size(center, egui::vec2(size, size));
        let mut mesh = egui::Mesh::with_texture(texture.id);
        mesh.add_rect_with_uv(rect, egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0)), color);
        mesh.rotate(egui::emath::Rot2::from_angle(angle), center);
        painter.add(egui::Shape::mesh(mesh));
    } else {
        ctx.request_repaint();
    }
}

/// Włącza poświatę ikon i kształtów (pasek odtwarzacza) do wywołania `glow_set(ctx, false)`.
pub fn glow_set(ctx: &egui::Context, on: bool) {
    ctx.data_mut(|d| d.insert_temp(egui::Id::new("glow-on"), on));
}

pub fn glow_on(ctx: &egui::Context) -> bool {
    ctx.data(|d| d.get_temp::<bool>(egui::Id::new("glow-on"))).unwrap_or(false)
}

pub fn paint(painter: &egui::Painter, center: egui::Pos2, size: f32, name: &str, color: Color32) {
    if glow_on(painter.ctx()) {
        // delikatna poświata: powiększone, bardzo przezroczyste kopie pod ikoną
        paint_raw(painter, center, size * 1.45, name, color.gamma_multiply(0.045));
        paint_raw(painter, center, size * 1.2, name, color.gamma_multiply(0.09));
    }
    paint_raw(painter, center, size, name, color);
}

fn paint_raw(painter: &egui::Painter, center: egui::Pos2, size: f32, name: &str, color: Color32) {
    // jak `svg{width:Npx}` w CSS: pole N×N, rysunek 24×24 przeskalowany; rasteryzujemy w dokładnym
    // rozmiarze w pikselach i w pełnych pikselach, żeby kreski 1,7 px nie rozmywały się
    let ctx = painter.ctx();
    let ppp = ctx.pixels_per_point();
    let px = (size * ppp).round().max(4.0) as u32;
    let side = px as f32 / ppp;
    let hint = egui::SizeHint::Size { width: px, height: px, maintain_aspect_ratio: true };
    if let Ok(egui::load::TexturePoll::Ready { texture }) = ctx.try_load_texture(&uri(name), egui::TextureOptions::LINEAR, hint) {
        let min = ((center - egui::vec2(side, side) / 2.0) * ppp).round() / ppp;
        let rect = egui::Rect::from_min_size(min, egui::vec2(side, side));
        let uv = egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0));
        painter.image(texture.id, rect, uv, color);
    } else {
        ctx.request_repaint();
    }
}
/// Kolory motywu z Pixela („Basic colors” w Tapeta i styl): nazwa, odcień (0–360), nasycenie.
/// Kolejność = kolejność w ustawieniach; `dynamic` (kolor z okładki) jest poza listą.
pub const PIXEL_COLORS: [(&str, f32, f32); 9] = [
    ("blue", 218.0, 0.62),
    ("sky", 197.0, 0.62),
    ("teal", 175.0, 0.55),
    ("mint", 140.0, 0.45),
    ("lemon", 50.0, 0.62),
    ("peach", 22.0, 0.65),
    ("cherry", 355.0, 0.62),
    ("rose", 330.0, 0.55),
    ("lavender", 268.0, 0.50),
];

/// Akryl Windows 11 pod przezroczystym oknem (rozmyty pulpit), ciemny tryb i zaokrąglone rogi.
#[cfg(windows)]
pub fn backdrop(hwnd: *mut std::ffi::c_void) {
    use windows_sys::Win32::Graphics::Dwm::DwmSetWindowAttribute;
    const DWMWA_USE_IMMERSIVE_DARK_MODE: u32 = 20;
    const DWMWA_WINDOW_CORNER_PREFERENCE: u32 = 33;
    const DWMWA_SYSTEMBACKDROP_TYPE: u32 = 38;
    let set = |attr: u32, value: u32| unsafe {
        DwmSetWindowAttribute(hwnd, attr, (&raw const value).cast(), 4);
    };
    set(DWMWA_USE_IMMERSIVE_DARK_MODE, 1);
    set(DWMWA_WINDOW_CORNER_PREFERENCE, 2);
    // 3 = DWMSBT_TRANSIENTWINDOW (akryl)
    set(DWMWA_SYSTEMBACKDROP_TYPE, 3);
}
