//! Numbers of the selected workout and the upload form on the right.

use eframe::egui::{
    self, Align, ComboBox, Key, Layout, Modifiers, PopupCloseBehavior, RichText, TextEdit, Ui, vec2,
};
use egui_phosphor::regular as icon;
use ftu_core::{
    api::models::{NOTES_MAX_CHARS, TITLE_MAX_CHARS, Visibility},
    parse::Summary,
};

use crate::{
    action::Action,
    format::{self, Units},
    model::{Catalog, Draft, Item, Status},
    theme::{self, palette},
    widgets::common,
};

const SUGGESTIONS: usize = 5;

/// What the form needs besides the item itself.
#[derive(Debug)]
pub struct Context<'a> {
    pub catalog: &'a Catalog,
    pub online: bool,
    pub recent_titles: &'a [String],
    pub units: Units,
}

/// The buttons stay visible at the bottom however long the form gets.
pub fn show(ui: &mut Ui, item: &mut Item, context: &Context<'_>, actions: &mut Vec<Action>) {
    egui::Panel::bottom("upload_actions")
        .resizable(false)
        .frame(egui::Frame::new().inner_margin(egui::Margin::symmetric(0, 10)))
        .show(ui, |ui| buttons(ui, item, context.online, actions));

    egui::CentralPanel::default()
        .frame(egui::Frame::new())
        .show(ui, |ui| {
            egui::ScrollArea::vertical()
                .auto_shrink(false)
                .show(ui, |ui| {
                    header(ui, item, context.units);
                    if let Some(summary) = item.entry.summary() {
                        stats(ui, summary, context.units);
                    }
                    notices(ui, item);
                    if item.entry.preview.is_ok() {
                        ui.add_space(6.0);
                        let editable = item.status.is_open() || item.status == Status::Skipped;
                        ui.add_enabled_ui(editable, |ui| {
                            form(ui, &mut item.draft, context, actions);
                        });
                    }
                });
        });
}

fn header(ui: &mut Ui, item: &Item, units: Units) {
    let p = palette(ui);
    let summary = item.entry.summary();
    if let Some(start) = summary.and_then(|s| s.start) {
        ui.label(RichText::new(units.day(start)).font(theme::semibold(19.0)));
        let mut line = units.clock(start);
        if let Some(name) = summary.and_then(|s| s.name.as_deref()) {
            line = format!("{line} · {name}");
        }
        ui.label(RichText::new(line).color(p.muted));
    } else {
        ui.label(RichText::new(item.entry.file_name()).font(theme::semibold(17.0)));
    }
    ui.add(
        egui::Label::new(
            RichText::new(format!("{}  {}", icon::FILE, item.entry.file_name()))
                .size(12.0)
                .color(p.muted),
        )
        .truncate(),
    )
    .on_hover_text(item.entry.path.display().to_string());
}

fn stats(ui: &mut Ui, summary: &Summary, units: Units) {
    let mut tiles: Vec<(&str, &str, String, &str)> = Vec::new();
    if let Some(metres) = summary.distance {
        let (value, unit) = units.distance(metres);
        tiles.push((icon::PATH, "Distance", value, unit));
    }
    if let Some(seconds) = summary.duration {
        tiles.push((icon::TIMER, "Duration", format::duration(seconds), ""));
    }
    if let Some(metres) = summary.ascent {
        let (value, unit) = units.height(metres);
        tiles.push((icon::TREND_UP, "Ascent", value, unit));
    }
    if let Some(calories) = summary.calories {
        tiles.push((icon::FIRE, "Energy", calories.to_string(), "kcal"));
    }
    if let Some(bpm) = summary.avg_heart_rate {
        tiles.push((icon::HEARTBEAT, "Avg HR", bpm.to_string(), "bpm"));
    }
    if let Some(bpm) = summary.max_heart_rate {
        tiles.push((icon::HEART, "Max HR", bpm.to_string(), "bpm"));
    }
    ui.add_space(2.0);
    const COLUMNS: usize = 3;
    const GAP: f32 = 6.0;
    let width = (ui.available_width() - GAP * (COLUMNS - 1) as f32) / COLUMNS as f32;
    for row in tiles.chunks(COLUMNS) {
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = GAP;
            for (symbol, caption, value, unit) in row {
                common::stat_tile(ui, width, symbol, caption, value, unit);
            }
        });
    }
}

fn notices(ui: &mut Ui, item: &Item) {
    let p = palette(ui);
    let notice = |ui: &mut Ui, symbol: &str, color, text: &str| {
        common::card(ui, |ui| {
            ui.horizontal(|ui| {
                ui.label(RichText::new(symbol).size(17.0).color(color));
                ui.add(egui::Label::new(text).wrap());
            });
        });
    };
    match &item.entry.preview {
        Err(error) => notice(ui, icon::WARNING, p.danger, &error.to_string()),
        Ok(None) => notice(
            ui,
            icon::INFO,
            p.accent,
            "There is no preview for this format. FitTrackee reads the file after the upload.",
        ),
        Ok(Some(summary)) if item.is_manual() => notice(
            ui,
            icon::MAP_PIN_LINE,
            p.warning,
            if summary.distance.is_some_and(|d| d > 0.0) {
                "No GPS data: this will be added as a workout without a file."
            } else {
                "No GPS data and no distance: FitTrackee cannot take this workout."
            },
        ),
        Ok(Some(summary)) if summary.sessions > 1 => notice(
            ui,
            icon::STACK,
            p.accent,
            &format!("Multi-sport recording with {} parts.", summary.sessions),
        ),
        Ok(Some(_)) => {}
    }
    match &item.status {
        Status::Failed(reason) => notice(ui, icon::X_CIRCLE, p.danger, reason),
        Status::Incomplete(reason) => notice(ui, icon::WARNING_CIRCLE, p.warning, reason),
        Status::Uploaded => notice(
            ui,
            icon::CHECK_CIRCLE,
            p.success,
            "This file has been uploaded.",
        ),
        _ => {}
    }
}

fn form(ui: &mut Ui, draft: &mut Draft, context: &Context<'_>, actions: &mut Vec<Action>) {
    let catalog = context.catalog;
    let width = ui.available_width();

    let label = common::section_label(ui, "Sport");
    sport_picker(ui, draft, catalog, width).labelled_by(label.id);

    if catalog.equipment.iter().any(|e| e.is_active) {
        ui.add_space(4.0);
        common::section_label(ui, "Equipment");
        equipment_picker(ui, draft, catalog);
    }

    ui.add_space(4.0);
    common::section_label(ui, "Title");
    title_input(ui, draft, context.recent_titles, actions);

    ui.add_space(4.0);
    ui.horizontal(|ui| {
        common::section_label(ui, "Notes");
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            let count = draft.notes.chars().count();
            ui.label(
                RichText::new(format!("{count} / {NOTES_MAX_CHARS}"))
                    .size(11.0)
                    .weak(),
            );
        });
    });
    ui.add(
        TextEdit::multiline(&mut draft.notes)
            .hint_text("Optional")
            .desired_rows(3)
            .char_limit(NOTES_MAX_CHARS)
            .desired_width(f32::INFINITY),
    );
    ui.checkbox(&mut draft.add_stats, "Append heart rate and calories");

    ui.add_space(4.0);
    let label = common::section_label(ui, "Visibility");
    let name = |v: Option<Visibility>| match v {
        None => "As set in FitTrackee",
        Some(Visibility::Private) => "Only me",
        Some(Visibility::FollowersOnly) => "Followers",
        Some(Visibility::Public) => "Everyone",
    };
    ComboBox::from_id_salt("visibility")
        .width(width)
        .selected_text(name(draft.visibility))
        .show_ui(ui, |ui| {
            for option in [
                None,
                Some(Visibility::Private),
                Some(Visibility::FollowersOnly),
                Some(Visibility::Public),
            ] {
                ui.selectable_value(&mut draft.visibility, option, name(option));
            }
        })
        .response
        .labelled_by(label.id);
}

fn sport_picker(ui: &mut Ui, draft: &mut Draft, catalog: &Catalog, width: f32) -> egui::Response {
    let p = palette(ui);
    let selected = draft.sport_id.and_then(|id| catalog.sport(id));
    let color = |sport: &ftu_core::api::models::Sport| {
        sport
            .color
            .as_deref()
            .and_then(theme::hex_color)
            .unwrap_or(p.muted)
    };
    ui.horizontal(|ui| {
        let swatch = selected.map_or(p.border, color);
        common::dot(ui, swatch);
        let mut choice = None;
        let combo = ComboBox::from_id_salt("sport")
            .width(width - 18.0)
            .selected_text(selected.map_or("Choose a sport…", |s| s.label.as_str()))
            .show_ui(ui, |ui| {
                for sport in catalog.sports.iter().filter(|s| s.is_selectable()) {
                    ui.horizontal(|ui| {
                        common::dot(ui, color(sport));
                        let chosen = draft.sport_id == Some(sport.id);
                        if ui.selectable_label(chosen, &sport.label).clicked() {
                            choice = Some(sport.id);
                        }
                    });
                }
            });
        if let Some(id) = choice {
            draft.select_sport(id, catalog);
        }
        combo.response
    })
    .inner
}

fn equipment_picker(ui: &mut Ui, draft: &mut Draft, catalog: &Catalog) {
    let active: Vec<_> = catalog.equipment.iter().filter(|e| e.is_active).collect();
    let mut types: Vec<&str> = Vec::new();
    for item in &active {
        if !types.contains(&item.equipment_type.label.as_str()) {
            types.push(&item.equipment_type.label);
        }
    }
    let mut toggled = None;
    for kind in types {
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = vec2(6.0, 6.0);
            ui.add_sized(
                vec2(44.0, 26.0),
                egui::Label::new(RichText::new(kind).size(11.5).weak()),
            );
            for item in active.iter().filter(|e| e.equipment_type.label == kind) {
                let selected = draft.has_equipment(&item.id);
                let enabled = selected || draft.can_add(&item.id, catalog);
                if common::chip(ui, selected, enabled, &item.label).clicked() {
                    toggled = Some(item.id.clone());
                }
            }
        });
    }
    if let Some(id) = toggled {
        draft.toggle_equipment(&id, catalog);
    }
}

fn title_input(ui: &mut Ui, draft: &mut Draft, recent: &[String], actions: &mut Vec<Action>) {
    let response = ui.add(
        TextEdit::singleline(&mut draft.title)
            .id_salt("title")
            .hint_text("Leave empty for an automatic title")
            .char_limit(TITLE_MAX_CHARS)
            .desired_width(f32::INFINITY),
    );
    // Enter in the title field finishes the form.
    if response.lost_focus() && ui.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Enter)) {
        actions.push(Action::Upload);
    }

    let typed = draft.title.to_lowercase();
    let matches: Vec<&String> = recent
        .iter()
        .filter(|t| t.to_lowercase().contains(&typed) && **t != draft.title)
        .take(SUGGESTIONS)
        .collect();
    let popup_id = response.id.with("suggestions");
    let was_open = ui.data(|d| d.get_temp::<bool>(popup_id).unwrap_or(false));
    let mut open = response.has_focus() || (was_open && !response.clicked_elsewhere());
    let mut picked = None;
    if open && !matches.is_empty() {
        egui::Popup::from_response(&response)
            .open(true)
            .width(response.rect.width())
            .close_behavior(PopupCloseBehavior::IgnoreClicks)
            .show(|ui| {
                ui.set_width(ui.available_width());
                for title in &matches {
                    let label = format!("{}  {title}", icon::CLOCK_COUNTER_CLOCKWISE);
                    if ui.selectable_label(false, label).clicked() {
                        picked = Some((*title).clone());
                    }
                }
            });
    }
    if let Some(title) = picked {
        draft.title = title;
        open = false;
    }
    if ui.input(|i| i.key_pressed(Key::Escape) || i.key_pressed(Key::Tab)) {
        open = false;
    }
    ui.data_mut(|d| d.insert_temp(popup_id, open));
}

fn buttons(ui: &mut Ui, item: &Item, online: bool, actions: &mut Vec<Action>) {
    let p = palette(ui);
    let blocker = item.blocker(online);
    let width = ui.available_width();
    ui.horizontal(|ui| {
        let side = width * 0.34;
        match item.status {
            Status::Skipped => {
                let text = format!("{}  Restore", icon::ARROW_COUNTER_CLOCKWISE);
                if common::secondary_button(ui, true, &text, width).clicked() {
                    actions.push(Action::Restore);
                }
            }
            Status::Uploaded | Status::Incomplete(_) => {
                let mut again = width;
                if matches!(item.status, Status::Incomplete(_)) {
                    again = width - side - theme::SPACE;
                    let text = format!("{}  Done", icon::CHECK);
                    if common::secondary_button(ui, true, &text, side)
                        .on_hover_text("Accept it as it is")
                        .clicked()
                    {
                        actions.push(Action::MarkDone);
                    }
                }
                let text = format!("{}  Upload again", icon::ARROW_COUNTER_CLOCKWISE);
                if common::secondary_button(ui, true, &text, again)
                    .on_hover_text("Puts the file back into the queue")
                    .clicked()
                {
                    actions.push(Action::Restore);
                }
            }
            Status::Uploading => {
                ui.add(egui::Spinner::new().size(20.0));
                ui.label(match item.progress {
                    Some(percent) => format!("Importing on the server… {percent}%"),
                    None => "Uploading…".to_owned(),
                });
            }
            Status::Pending | Status::Failed(_) => {
                let text = format!("{}  Skip", icon::SKIP_FORWARD);
                if common::secondary_button(ui, true, &text, side)
                    .on_hover_text("Shortcut: S")
                    .clicked()
                {
                    actions.push(Action::Skip);
                }
                let label = match item.status {
                    Status::Failed(_) => "Try again",
                    _ => "Upload",
                };
                let text = format!("{}  {label}", icon::UPLOAD_SIMPLE);
                if common::primary_button(ui, blocker.is_none(), &text, ui.available_width())
                    .on_hover_text("Shortcut: Enter")
                    .clicked()
                {
                    actions.push(Action::Upload);
                }
            }
        }
    });
    if let Some(reason) = blocker.filter(|_| item.status.is_open()) {
        ui.label(RichText::new(reason).size(11.5).color(p.muted));
    }
}
