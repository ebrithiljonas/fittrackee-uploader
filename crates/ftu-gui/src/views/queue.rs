//! The list of files on the left.

use std::path::Path;

use eframe::egui::{
    self, Align, CornerRadius, Layout, Rect, RichText, Sense, Stroke, StrokeKind, Ui, vec2,
};
use egui_phosphor::regular as icon;

use crate::{
    action::Action,
    app::Scan,
    format::Units,
    model::{Item, Queue, Status},
    theme::{self, Palette, palette},
    widgets::common,
};

const ROW_HEIGHT: f32 = 56.0;

#[derive(Debug)]
pub struct View<'a> {
    pub queue: &'a Queue,
    pub scan: &'a Scan,
    pub folder: Option<&'a Path>,
    pub units: Units,
    pub scroll_to_selection: bool,
}

pub fn show(ui: &mut Ui, view: &View<'_>, actions: &mut Vec<Action>) {
    let p = palette(ui);
    let queue = view.queue;
    ui.horizontal(|ui| {
        ui.label(RichText::new("Queue").font(theme::semibold(15.0)));
        common::pill(ui, format!("{} to go", queue.open_count()), p.accent);
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            if common::icon_button(ui, icon::ARROWS_CLOCKWISE, "Reload folder (Ctrl+R)").clicked() {
                actions.push(Action::Reload);
            }
        });
    });
    if let Some(folder) = view.folder {
        ui.add(
            egui::Label::new(
                RichText::new(format!("{}  {}", icon::FOLDER_OPEN, folder.display()))
                    .size(11.5)
                    .color(p.muted),
            )
            .truncate(),
        );
    }
    match view.scan {
        Scan::Running { done, total } => {
            ui.horizontal(|ui| {
                ui.add(egui::Spinner::new().size(14.0));
                ui.label(RichText::new(format!("Reading {done} / {total}")).color(p.muted));
            });
        }
        Scan::Failed(message) => {
            ui.add(egui::Label::new(RichText::new(message).color(p.danger)).wrap());
        }
        Scan::Idle => {}
    }
    ui.add_space(4.0);

    if view.folder.is_none() {
        if ui
            .button(format!("{}  Choose a folder", icon::GEAR_SIX))
            .clicked()
        {
            actions.push(Action::OpenSettings);
        }
        return;
    }

    let hidden = queue.hidden_count();
    if hidden > 0 {
        egui::Panel::bottom("done_toggle")
            .resizable(false)
            .frame(egui::Frame::new().inner_margin(egui::Margin::symmetric(0, 6)))
            .show(ui, |ui| {
                let text = if queue.show_done {
                    format!("{}  Hide earlier files", icon::EYE_SLASH)
                } else {
                    format!("{}  Show {hidden} earlier file(s)", icon::EYE)
                };
                if ui.button(text).clicked() {
                    actions.push(Action::ToggleDone);
                }
            });
    }

    let visible: Vec<usize> = queue.visible().collect();
    egui::CentralPanel::default()
        .frame(egui::Frame::new())
        .show(ui, |ui| {
            // Only the rows in view are laid out, as a watch can hold thousands of files.
            let mut area = egui::ScrollArea::vertical().auto_shrink(false);
            ui.spacing_mut().item_spacing.y = 4.0;
            if view.scroll_to_selection
                && let Some(position) = visible.iter().position(|&i| i == queue.selected)
            {
                let row = ROW_HEIGHT + 4.0;
                let top = position as f32 * row;
                let height = ui.available_height();
                let id = ui.make_persistent_id(egui::Id::unique("queue_offset"));
                let offset = ui.data(|d| d.get_temp::<f32>(id)).unwrap_or(0.0);
                if top < offset {
                    area = area.vertical_scroll_offset(top);
                } else if top + row > offset + height {
                    area = area.vertical_scroll_offset(top + row - height);
                }
            }
            let output = area.show_rows(ui, ROW_HEIGHT, visible.len(), |ui, range| {
                for &index in &visible[range] {
                    let item = &queue.items[index];
                    let response = row(ui, &p, item, view.units, index == queue.selected);
                    if response.clicked() {
                        actions.push(Action::Select(index));
                    }
                }
            });
            let id = ui.make_persistent_id(egui::Id::unique("queue_offset"));
            ui.data_mut(|d| d.insert_temp(id, output.state.unclamped_offset().y));
        });
}

fn status_icon(p: &Palette, item: &Item) -> (&'static str, egui::Color32, &'static str) {
    match item.status {
        Status::Pending if item.entry.preview.is_err() => (icon::WARNING, p.danger, "Unreadable"),
        Status::Pending => (icon::CIRCLE, p.muted, "Waiting"),
        Status::Uploading => (icon::CIRCLE_NOTCH, p.accent, "Uploading"),
        Status::Uploaded => (icon::CHECK_CIRCLE, p.success, "Uploaded"),
        Status::Incomplete(_) => (icon::WARNING_CIRCLE, p.warning, "Needs checking"),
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
    let title = match item.entry.date() {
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
    let painter = ui.painter_at(text_rect.intersect(ui.clip_rect()));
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
