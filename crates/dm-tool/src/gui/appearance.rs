pub(super) use egui_phosphor::regular as icon;

use eframe::egui::{self, Color32, FontId, Response, Stroke, TextStyle};
const PANEL: Color32 = Color32::from_rgb(24, 31, 39);
const TEXT: Color32 = Color32::from_rgb(236, 241, 245);
const GROUP: Color32 = Color32::from_rgb(29, 38, 48);
const NORMAL: Color32 = Color32::from_rgb(38, 51, 63);
const HOVER: Color32 = Color32::from_rgb(47, 64, 79);
const FOCUS: Color32 = Color32::from_rgb(51, 73, 94);
const BORDER: Color32 = Color32::from_rgb(178, 195, 209);
pub const WARNING: Color32 = Color32::from_rgb(255, 215, 133);
pub(super) const PLOT: Color32 = Color32::from_rgb(0x7f, 0xb4, 0xf5);
/// Waveforms read from a file rather than received.
pub(super) const LOADED: Color32 = Color32::from_rgb(0xf0, 0xa8, 0x6c);
pub const ERROR: Color32 = Color32::from_rgb(255, 178, 185);
pub fn add_icons(context: &egui::Context) {
    let mut fonts = egui::FontDefinitions::default();
    egui_phosphor::add_to_fonts(&mut fonts, egui_phosphor::Variant::Regular);
    context.set_fonts(fonts);
}
/// Read aloud instead of the shown text, which may hold an icon.
pub fn name(response: &Response, name: &str) {
    response.ctx.accesskit_node_builder(response.id, |node| {
        node.set_label(name);
    });
}
pub fn button(ui: &mut egui::Ui, enabled: bool, icon: &str, text: &str) -> Response {
    let response = ui.add_enabled(enabled, egui::Button::new(format!("{icon} {text}")));
    name(&response, text);
    response
}
/// For actions the icon alone conveys. The text appears on hover or focus.
pub fn icon_button(ui: &mut egui::Ui, enabled: bool, icon: &str, text: &str) -> Response {
    let button = egui::Button::new(icon).min_size(egui::vec2(32., 0.));
    let mut response = ui.add_enabled(enabled, button);
    name(&response, text);
    response = response.on_hover_text(text).on_disabled_hover_text(text);
    if response.has_focus() {
        response.show_tooltip_text(text);
    }
    response
}
pub fn choice(ui: &mut egui::Ui, selected: bool, icon: &str, text: &str) -> Response {
    let response = ui.selectable_label(selected, format!("{icon} {text}"));
    name(&response, text);
    response
}
/// A panel that keeps related controls together.
pub fn group<R>(ui: &mut egui::Ui, content: impl FnOnce(&mut egui::Ui) -> R) -> R {
    egui::Frame::new()
        .fill(GROUP)
        .corner_radius(6)
        .inner_margin(10)
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            content(ui)
        })
        .inner
}
pub fn configure(style: &mut egui::Style) {
    let v = &mut style.visuals;
    v.panel_fill = PANEL;
    v.override_text_color = Some(TEXT);
    v.extreme_bg_color = PANEL;
    v.selection.bg_fill = FOCUS;
    v.selection.stroke = Stroke::new(2., Color32::WHITE);
    v.disabled_alpha = 0.8;
    for (widget, fill, border, width) in [
        (&mut v.widgets.inactive, NORMAL, BORDER, 1.),
        (&mut v.widgets.hovered, HOVER, BORDER, 1.),
        (&mut v.widgets.active, FOCUS, Color32::WHITE, 2.),
        (&mut v.widgets.open, HOVER, BORDER, 1.),
    ] {
        widget.bg_fill = fill;
        widget.weak_bg_fill = fill;
        widget.bg_stroke = Stroke::new(width, border);
        widget.fg_stroke = Stroke::new(1.5, TEXT);
    }
    v.widgets.noninteractive.fg_stroke = Stroke::new(1., TEXT);
    style.spacing.button_padding = egui::vec2(8., 4.);
    style.spacing.item_spacing = egui::vec2(8., 8.);
    // 1行に並ぶ文字とボタンの中心を揃える。
    style.spacing.interact_size.y = 26.;
    for (role, size) in [
        (TextStyle::Body, 16.),
        (TextStyle::Button, 16.),
        (TextStyle::Heading, 20.),
        (TextStyle::Small, 14.),
    ] {
        style.text_styles.insert(role, FontId::proportional(size));
    }
}
pub fn status(ui: &mut egui::Ui, message: &str) {
    let color = if message.starts_with("Failed")
        || message.starts_with("Disconnected:")
        || message.starts_with("Periodic transmission stopped:")
    {
        ERROR
    } else if message.starts_with("Cancelling") || message.starts_with("Stopped:") {
        WARNING
    } else {
        TEXT
    };
    live_label(ui, message, color);
}
pub fn motor_state(ui: &mut egui::Ui, state: u8) {
    let color = if state > 1 { ERROR } else { TEXT };
    live_label(ui, dm_motor::state_text(state), color);
}
fn live_label(ui: &mut egui::Ui, message: &str, color: Color32) {
    let shown = if color == ERROR {
        format!("{} {message}", icon::WARNING)
    } else {
        message.to_owned()
    };
    let response = ui.add(
        egui::Label::new(egui::RichText::new(shown).color(color))
            .sense(egui::Sense::focusable_noninteractive()),
    );
    ui.ctx().accesskit_node_builder(response.id, |node| {
        node.set_role(egui::accesskit::Role::Status);
        node.set_label(message);
        node.set_live(egui::accesskit::Live::Polite);
        node.set_live_atomic();
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    fn luminance(rgb: [u8; 3]) -> f64 {
        let c = rgb.map(|c| {
            let n = f64::from(c) / 255.;
            if n <= 0.04045 {
                n / 12.92
            } else {
                ((n + 0.055) / 1.055).powf(2.4)
            }
        });
        c[0] * 0.2126 + c[1] * 0.7152 + c[2] * 0.0722
    }
    fn blend(color: Color32, alpha: f64) -> [u8; 3] {
        let c = color.to_array();
        let p = PANEL.to_array();
        std::array::from_fn(|i| {
            (f64::from(c[i]) * alpha + f64::from(p[i]) * (1. - alpha)).round() as u8
        })
    }
    fn ratio(a: Color32, b: Color32, alpha: f64) -> f64 {
        let a = luminance(blend(a, alpha));
        let b = luminance(blend(b, alpha));
        (a.max(b) + 0.05) / (a.min(b) + 0.05)
    }
    #[test]
    fn text_boundaries_and_focus_meet_contrast_thresholds() {
        let mut style = egui::Style::default();
        configure(&mut style);
        for (label, bg, fg, line, alpha) in [
            ("normal", NORMAL, TEXT, BORDER, 1.),
            ("hover", HOVER, TEXT, BORDER, 1.),
            ("focus/active", FOCUS, TEXT, Color32::WHITE, 1.),
            (
                "disabled",
                NORMAL,
                TEXT,
                BORDER,
                f64::from(style.visuals.disabled_alpha),
            ),
            ("busy", PANEL, TEXT, BORDER, 1.),
            ("group", GROUP, TEXT, BORDER, 1.),
            ("group failure", GROUP, ERROR, BORDER, 1.),
            ("warning", PANEL, WARNING, BORDER, 1.),
            ("loaded", PANEL, LOADED, BORDER, 1.),
            ("failure", PANEL, ERROR, BORDER, 1.),
        ] {
            let t = ratio(fg, bg, alpha);
            let b = ratio(line, bg, alpha);
            println!("{label}: text {t:.2} boundary {b:.2}");
            assert!(t >= 4.5 && b >= 3.0 && ratio(line, PANEL, alpha) >= 3.0);
        }
    }
}
