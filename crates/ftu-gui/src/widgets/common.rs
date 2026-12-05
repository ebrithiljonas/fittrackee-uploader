//! Small building blocks used all over the interface.

use eframe::egui::{
    self, Align, Button, Color32, CornerRadius, FontId, Frame, Layout, Margin, Response, RichText,
    Sense, Stroke, TextFormat, Ui, text::LayoutJob, vec2,
};

use crate::theme::{self, palette};

/// A bordered block on a surface.
pub fn card<R>(ui: &mut Ui, add: impl FnOnce(&mut Ui) -> R) -> R {
    let p = palette(ui);
    Frame::new()
        .fill(p.raised)
        .stroke(Stroke::new(1.0, p.border))
        .corner_radius(CornerRadius::same(theme::RADIUS_LARGE))
        .inner_margin(Margin::same(12))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            add(ui)
        })
        .inner
}

/// Caption above a group of controls.
/// Returns the label, so the control below can be named after it.
pub fn section_label(ui: &mut Ui, text: &str) -> Response {
    let p = palette(ui);
    ui.label(
        RichText::new(text.to_uppercase())
            .font(theme::semibold(10.5))
            .color(p.muted)
            .extra_letter_spacing(0.6),
    )
}

/// A big number with a small caption.
pub fn stat_tile(ui: &mut Ui, width: f32, icon: &str, caption: &str, value: &str, unit: &str) {
    let p = palette(ui);
    Frame::new()
        .fill(p.raised)
        .stroke(Stroke::new(1.0, p.border))
        .corner_radius(CornerRadius::same(theme::RADIUS))
        .inner_margin(Margin::symmetric(8, 7))
        .show(ui, |ui| {
            ui.set_width(width - 18.0);
            ui.vertical(|ui| {
                ui.spacing_mut().item_spacing.y = 2.0;
                ui.add(
                    egui::Label::new(
                        RichText::new(format!("{icon} {caption}"))
                            .size(11.0)
                            .color(p.muted),
                    )
                    .truncate(),
                );
                // One layout job, so number and unit share a baseline.
                let mut text = LayoutJob::default();
                let number = TextFormat::simple(theme::numbers(16.0), p.text);
                text.append(value, 0.0, number);
                let small = TextFormat::simple(FontId::proportional(11.0), p.muted);
                text.append(unit, 3.0, small);
                ui.add(egui::Label::new(text).truncate());
            });
        });
}

/// A rounded, tinted label.
pub fn pill(ui: &mut Ui, text: impl Into<String>, color: Color32) -> Response {
    Frame::new()
        .fill(color.gamma_multiply(0.14))
        .corner_radius(CornerRadius::same(255))
        .inner_margin(Margin::symmetric(9, 3))
        .show(ui, |ui| {
            ui.label(RichText::new(text.into()).size(11.5).color(color));
        })
        .response
}

/// The one action a screen is about.
pub fn primary_button(ui: &mut Ui, enabled: bool, text: &str, width: f32) -> Response {
    let p = palette(ui);
    ui.scope(|ui| {
        let widgets = &mut ui.visuals_mut().widgets;
        for (state, fill) in [
            (&mut widgets.inactive, p.accent),
            (&mut widgets.hovered, p.accent_hover),
            (&mut widgets.active, p.accent_hover),
        ] {
            state.weak_bg_fill = fill;
            state.bg_stroke = Stroke::NONE;
            state.fg_stroke = Stroke::new(1.0, p.on_accent);
        }
        let button = Button::new(RichText::new(text).font(theme::semibold(14.0)))
            .min_size(vec2(width, 36.0));
        ui.add_enabled(enabled, button)
    })
    .inner
}

pub fn secondary_button(ui: &mut Ui, enabled: bool, text: &str, width: f32) -> Response {
    ui.add_enabled(enabled, Button::new(text).min_size(vec2(width, 36.0)))
}

/// A button showing only an icon; `name` is its tooltip and accessible label.
pub fn icon_button(ui: &mut Ui, icon: &str, name: &str) -> Response {
    let response = ui.add(
        Button::new(RichText::new(icon).size(17.0))
            .frame_when_inactive(false)
            .min_size(vec2(32.0, 32.0)),
    );
    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, name));
    response.on_hover_text(name)
}

/// A toggle shaped like a tag.
pub fn chip(ui: &mut Ui, selected: bool, enabled: bool, text: &str) -> Response {
    let p = palette(ui);
    let mut button = Button::new(RichText::new(text).size(12.5))
        .corner_radius(CornerRadius::same(255))
        .selected(selected);
    if selected {
        button = button
            .fill(p.accent_soft)
            .stroke(Stroke::new(1.0, p.accent));
    }
    ui.add_enabled(enabled, button)
}

/// A colored dot, e.g. for a sport.
pub fn dot(ui: &mut Ui, color: Color32) {
    let (rect, _) = ui.allocate_exact_size(vec2(10.0, 10.0), Sense::hover());
    ui.painter().circle_filled(rect.center(), 5.0, color);
}

/// A centered icon, title and explanation filling the available space.
pub fn empty_state(ui: &mut Ui, icon: &str, title: &str, text: &str) {
    let p = palette(ui);
    let height = ui.available_height();
    ui.allocate_ui_with_layout(
        vec2(ui.available_width(), height),
        Layout::top_down(Align::Center),
        |ui| {
            ui.add_space((height / 2.0 - 70.0).max(0.0));
            ui.label(RichText::new(icon).size(44.0).color(p.muted));
            ui.label(RichText::new(title).font(theme::semibold(17.0)));
            ui.scope(|ui| {
                ui.set_max_width(340.0);
                ui.add(egui::Label::new(RichText::new(text).color(p.muted)).wrap());
            });
        },
    );
}
