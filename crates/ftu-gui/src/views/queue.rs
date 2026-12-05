//! The list of files on the left.

use eframe::egui::{
    self, Align, CornerRadius, Layout, Rect, RichText, Sense, Stroke, StrokeKind, Ui, vec2,
};
use egui_phosphor::regular as icon;

use crate::{
    action::Action,
    format::Units,
    model::{Item, Queue, Status},
    theme::{self, Palette, palette},
    widgets::common,
};

const ROW_HEIGHT: f32 = 56.0;

pub fn show(
    ui: &mut Ui,
    queue: &Queue,
    units: Units,
    scroll_to_selection: bool,
    actions: &mut Vec<Action>,
) {
    let p = palette(ui);
    ui.horizontal(|ui| {
        ui.label(RichText::new("Queue").font(theme::semibold(15.0)));
        common::pill(ui, format!("{} to go", queue.open_count()), p.accent);
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            if common::icon_button(ui, icon::ARROWS_CLOCKWISE, "Reload folder (Ctrl+R)").clicked() {
                actions.push(Action::Reload);
            }
        });
    });
    ui.add_space(4.0);

    if queue.items.is_empty() {
        common::empty_state(
            ui,
            icon::FOLDER_OPEN,
            "No files",
            "Choose a source folder in the settings.",
        );
        return;
    }

    egui::ScrollArea::vertical()
        .auto_shrink(false)
        .show(ui, |ui| {
            ui.spacing_mut().item_spacing.y = 4.0;
            for (index, item) in queue.items.iter().enumerate() {
                let response = row(ui, &p, item, units, index == queue.selected);
                if response.clicked() {
                    actions.push(Action::Select(index));
                }
                if scroll_to_selection && index == queue.selected {
                    response.scroll_to_me(None);
                }
            }
        });
}

fn status_icon(p: &Palette, item: &Item) -> (&'static str, egui::Color32, &'static str) {
    if item.entry.preview.is_err() {
        return (icon::WARNING, p.danger, "Unreadable");
    }
    match item.status {
        Status::Pending => (icon::CIRCLE, p.muted, "Waiting"),
        Status::Uploading => (icon::CIRCLE_NOTCH, p.accent, "Uploading"),
        Status::Uploaded => (icon::CHECK_CIRCLE, p.success, "Uploaded"),
        Status::Skipped => (icon::SKIP_FORWARD, p.muted, "Skipped"),
        Status::Failed(_) => (icon::X_CIRCLE, p.danger, "Failed"),
    }
}

fn row(ui: &mut Ui, p: &Palette, item: &Item, units: Units, selected: bool) -> egui::Response {
    let (rect, response) =
        ui.allocate_exact_size(vec2(ui.available_width(), ROW_HEIGHT), Sense::click());
    let (symbol, color, state) = status_icon(p, item);
    let name = item.entry.file_name();
    response.widget_info(|| {
        egui::WidgetInfo::selected(
            egui::Role::Button,
            true,
            selected,
            format!("{name}, {state}"),
        )
    });
    if !ui.is_rect_visible(rect) {
        return response;
    }

    let fill = if selected {
        p.accent_soft
    } else if response.hovered() {
        p.hover
    } else {
        p.surface
    };
    let radius = CornerRadius::same(theme::RADIUS);
    ui.painter().rect_filled(rect, radius, fill);
    if selected || response.has_focus() {
        ui.painter()
            .rect_stroke(rect, radius, Stroke::new(1.0, p.accent), StrokeKind::Inside);
    }

    let quiet = matches!(item.status, Status::Uploaded | Status::Skipped);
    let title_color = if quiet { p.muted } else { p.text };
    let date = item.entry.date();
    let title = match date {
        Some(date) if item.entry.summary().is_some() => {
            format!("{} · {}", units.day(date), units.clock(date))
        }
        _ => name.clone(),
    };
    let detail = match (&item.entry.preview, item.entry.summary()) {
        (Err(_), _) => "Cannot be read".to_owned(),
        (_, Some(summary)) => {
            let mut parts = Vec::new();
            if let Some(sport) = summary.sport {
                parts.push(sport.label().to_owned());
            }
            if let Some(metres) = summary.distance {
                let (value, unit) = units.distance(metres);
                parts.push(format!("{value} {unit}"));
            }
            if parts.is_empty() {
                name.clone()
            } else {
                parts.join(" · ")
            }
        }
        _ => "No preview".to_owned(),
    };

    let text_rect = Rect::from_min_max(rect.min + vec2(38.0, 9.0), rect.max - vec2(8.0, 6.0));
    let painter = ui.painter_at(text_rect);
    painter.text(
        text_rect.left_top(),
        egui::Align2::LEFT_TOP,
        title,
        theme::semibold(13.0),
        title_color,
    );
    painter.text(
        text_rect.left_bottom() - vec2(0.0, 3.0),
        egui::Align2::LEFT_BOTTOM,
        detail,
        egui::FontId::proportional(12.0),
        p.muted,
    );
    ui.painter().text(
        rect.left_center() + vec2(20.0, 0.0),
        egui::Align2::CENTER_CENTER,
        symbol,
        egui::FontId::proportional(18.0),
        color,
    );
    response.on_hover_text(format!("{name}\n{state}"))
}
