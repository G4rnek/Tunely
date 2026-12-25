//! Pierwsze uruchomienie: własna aplikacja Spotify (Client ID) i logowanie w przeglądarce.

use super::theme::{bold, icon};
use super::{Gui, Screen, widgets};
use eframe::egui::{self, Align, CornerRadius, FontId, Layout, RichText};
use serde_json::json;

pub const REDIRECT: &str = "http://127.0.0.1:8990/login";

pub struct Setup {
    pub client_id: String,
    /// Komunikat pod formularzem: (tekst, czy błąd).
    pub message: Option<(String, bool)>,
    pub busy: bool,
    /// Pola Soloista, te same co w ustawieniach.
    pub soloist: super::settings::State,
}

impl Setup {
    pub fn new(client_id: &str) -> Self {
        Self { client_id: client_id.to_string(), message: None, busy: false, soloist: Default::default() }
    }
}

fn sign_in(g: &mut Gui) {
    let Screen::Setup(s) = &mut g.screen else { return };
    let id = s.client_id.trim().to_string();
    s.busy = true;
    s.message = Some((g.lang.t("Finish signing in in the browser window that just opened.").to_string(), false));
    g.call("login", json!({ "clientId": id }), |g, r| match r {
        Ok(_) => {
            g.config = g.app.config();
            g.screen = Screen::Boot;
            g.after_login = true;
            g.boot();
        }
        Err(e) => {
            if let Screen::Setup(s) = &mut g.screen {
                s.busy = false;
                s.message = Some((g.lang.error(&e), true));
            }
        }
    });
}

pub fn show(g: &mut Gui, ui: &mut egui::Ui) {
    let p = g.p;
    egui::CentralPanel::default().frame(egui::Frame::new().fill(p.bg)).show(ui, |ui| {
        egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
            ui.vertical_centered(|ui| {
                ui.add_space(50.0);
                ui.set_max_width(560.0);
                widgets::icon_label(ui, icon::MUSIC, 40.0, p.accent);
                ui.add_space(8.0);
                widgets::title(ui, &p, g.t("Welcome to Tunely"), 42.0);
                ui.label(widgets::muted(&p, g.t("Tunely uses your own Spotify app. It takes two minutes, once.")).size(15.0));
                ui.add_space(24.0);
            });
            let width = ui.available_width().min(720.0);
            let left = ((ui.available_width() - width) / 2.0).max(0.0);
            ui.horizontal(|ui| {
                ui.add_space(left);
                ui.allocate_ui_with_layout(egui::vec2(width, 0.0), Layout::top_down(Align::Min), |ui| {
                    player(g, ui);
                    ui.add_space(12.0);
                    form(g, ui);
                });
            });
        });
    });
}

/// Najpierw wybór odtwarzacza; przy Soloiście od razu jego program, klucz i parowanie.
fn player(g: &mut Gui, ui: &mut egui::Ui) {
    let p = g.p;
    egui::Frame::new().fill(p.card).corner_radius(CornerRadius::same(24)).inner_margin(4).show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.spacing_mut().item_spacing.y = 0.0;
        let Screen::Setup(s) = &mut g.screen else { return };
        let mut fields = std::mem::take(&mut s.soloist);
        super::settings::engine(g, ui, &mut fields);
        if let Screen::Setup(s) = &mut g.screen {
            s.soloist = fields;
        }
    });
    if g.config.soloist() {
        ui.add_space(8.0);
        ui.add(egui::Label::new(widgets::muted(&p, g.t("Soloist only plays the music. The library and search still use your own Spotify app, so sign in below too.")).size(12.5)).wrap());
    }
}

fn step(ui: &mut egui::Ui, p: &super::theme::Palette, n: usize, text: &str) {
    ui.horizontal_top(|ui| {
        ui.label(RichText::new(format!("{n}.")).font(FontId::new(14.0, bold())).color(p.accent));
        ui.add(egui::Label::new(RichText::new(text).color(p.text).size(14.0)).wrap());
    });
    ui.add_space(6.0);
}

fn form(g: &mut Gui, ui: &mut egui::Ui) {
    let p = g.p;
    egui::Frame::new().fill(p.card).corner_radius(CornerRadius::same(24)).inner_margin(22).show(ui, |ui| {
        ui.set_width(ui.available_width());
        step(ui, &p, 1, g.t("Open the Spotify developer dashboard and create an app."));
        if widgets::icon_text_button(ui, &p, icon::LINK, g.t("Open dashboard"), false).clicked() {
            let _ = open::that("https://developer.spotify.com/dashboard");
        }
        ui.add_space(10.0);
        step(ui, &p, 2, g.t("Add this Redirect URI to the app and tick Web API:"));
        ui.horizontal(|ui| {
            egui::Frame::new().fill(p.card2).corner_radius(CornerRadius::same(12)).inner_margin(egui::Margin::symmetric(10, 6)).show(ui, |ui| {
                ui.label(RichText::new(REDIRECT).monospace().color(p.text));
            });
            if widgets::icon_button(ui, &p, icon::LINK, 13.0, false, g.t("Copy")).clicked() {
                g.ctx.copy_text(REDIRECT.to_string());
                g.toast(g.t("Copied"));
            }
        });
        ui.add_space(10.0);
        step(ui, &p, 3, g.t("Copy the Client ID of the app and paste it here:"));
        let Screen::Setup(s) = &mut g.screen else { return };
        let busy = s.busy;
        let r = ui.add_enabled(
            !busy,
            egui::TextEdit::singleline(&mut s.client_id)
                .hint_text("0123456789abcdef0123456789abcdef")
                .char_limit(64)
                .desired_width(f32::INFINITY)
                .font(egui::TextStyle::Monospace),
        );
        let enter = r.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
        let valid = s.client_id.trim().len() == 32 && s.client_id.trim().chars().all(|c| c.is_ascii_hexdigit());
        let message = s.message.clone();
        ui.add_space(14.0);
        ui.horizontal(|ui| {
            if busy {
                widgets::spinner(ui, &p, 22.0);
                if widgets::button(ui, &p, g.t("Cancel"), false).clicked() {
                    g.fire("cancelLogin", serde_json::Value::Null, false);
                    if let Screen::Setup(s) = &mut g.screen {
                        s.busy = false;
                        s.message = None;
                    }
                }
            } else {
                ui.add_enabled_ui(valid, |ui| {
                    if (widgets::button(ui, &p, g.t("Sign in with Spotify"), true).clicked() || enter) && valid {
                        sign_in(g);
                    }
                });
            }
        });
        if let Some((text, error)) = message {
            ui.add_space(10.0);
            ui.add(egui::Label::new(RichText::new(text).color(if error { p.err } else { p.muted })).wrap());
        }
    });
    ui.add_space(12.0);
    ui.add(egui::Label::new(widgets::muted(&p, g.t("Playback needs Spotify Premium. Your login stays on this computer (Windows Credential Manager).")).size(12.5)).wrap());
}
