//! The track preview on a slippy map.

use std::path::PathBuf;

use eframe::egui::{
    self, Align2, Color32, CornerRadius, FontId, Rect, Response, Shape, Stroke, Ui, vec2,
};
use egui_phosphor::regular as icon;
use ftu_core::parse::{Bounds, GeoPoint, Summary};
use walkers::{
    HeaderValue, HttpOptions, HttpTiles, Map, MapMemory, MercatorProjection, Plugin, Position,
    Projection, Projector, TileId, lat_lon,
    sources::{Attribution, TileUrls},
};

use crate::{theme::palette, widgets::common};

const MAX_FIT_ZOOM: f64 = 17.0;
/// Share of the view the track may occupy.
const FIT_FILL: f64 = 0.82;

/// Tiles from a `{z}/{x}/{y}` address template.
struct Template(String);

impl TileUrls for Template {
    fn tile_url(&self, tile: TileId) -> String {
        self.0
            .replace("{z}", &tile.zoom.to_string())
            .replace("{x}", &tile.x.to_string())
            .replace("{y}", &tile.y.to_string())
    }

    fn attribution(&self) -> Attribution {
        // Drawn by us, since the text depends on the configured server.
        Attribution {
            text: "",
            url: "",
            logo_light: None,
            logo_dark: None,
        }
    }
}

fn attribution(template: &str) -> (&'static str, Option<&'static str>) {
    if template.contains("openstreetmap.org") {
        (
            "© OpenStreetMap contributors",
            Some("https://www.openstreetmap.org/copyright"),
        )
    } else {
        ("Map tiles: see your tile provider", None)
    }
}

pub struct MapView {
    /// `None` when running without network access.
    tiles: Option<HttpTiles>,
    template: String,
    memory: MapMemory,
    /// What the view was last fitted to.
    fitted: Option<String>,
}

impl std::fmt::Debug for MapView {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("MapView")
            .field("template", &self.template)
            .field("fitted", &self.fitted)
            .finish_non_exhaustive()
    }
}

impl MapView {
    pub fn new(ctx: &egui::Context, template: &str, cache: Option<PathBuf>, online: bool) -> Self {
        let tiles = online.then(|| {
            HttpTiles::with_options(
                Template(template.to_owned()),
                HttpOptions {
                    cache,
                    // Tile servers require clients to identify themselves.
                    user_agent: Some(HeaderValue::from_static(ftu_core::USER_AGENT)),
                    ..HttpOptions::default()
                },
                ctx.clone(),
            )
        });
        Self {
            tiles,
            template: template.to_owned(),
            memory: MapMemory::default(),
            fitted: None,
        }
    }

    pub fn template(&self) -> &str {
        &self.template
    }

    /// Draws the track; `key` identifies it, so the view is only refitted when it changes.
    pub fn show(&mut self, ui: &mut Ui, key: &str, summary: &Summary) {
        let Some(bounds) = summary.bounds() else {
            return;
        };
        let rect = ui.available_rect_before_wrap();
        let center = center_of(bounds);
        if self.fitted.as_deref() != Some(key) && rect.width() > 1.0 && rect.height() > 1.0 {
            self.fit(bounds, rect);
            self.fitted = Some(key.to_owned());
        }

        let p = palette(ui);
        ui.painter()
            .rect_filled(rect, CornerRadius::ZERO, p.background);
        let track = Track {
            summary,
            color: p.accent,
        };
        let tiles = self.tiles.as_mut().map(|t| t as &mut dyn walkers::Tiles);
        Map::new(tiles, &mut self.memory, center)
            .zoom_with_ctrl(false)
            .double_click_to_zoom(true)
            .with_plugin(track)
            .show(ui, |_, _, _, _| {});

        self.controls(ui, rect, bounds);
        self.credits(ui, rect);
    }

    fn fit(&mut self, bounds: Bounds, rect: Rect) {
        let corner = |p: GeoPoint| MercatorProjection.project(lat_lon(p.lat, p.lon), 0.0);
        let (a, b) = (corner(bounds.south_west), corner(bounds.north_east));
        let scale = |available: f32, needed: f64| {
            (f64::from(available) * FIT_FILL / needed.abs().max(1e-12)).log2()
        };
        let zoom = scale(rect.width(), b.x() - a.x())
            .min(scale(rect.height(), b.y() - a.y()))
            .clamp(2.0, MAX_FIT_ZOOM);
        // Out of range zoom levels cannot happen after clamping.
        let _ = self.memory.set_zoom(zoom);
        self.memory.center_at(center_of(bounds));
    }

    fn controls(&mut self, ui: &mut Ui, rect: Rect, bounds: Bounds) {
        let p = palette(ui);
        let area = Rect::from_min_size(rect.right_top() + vec2(-52.0, 12.0), vec2(40.0, 120.0));
        let mut child = ui.new_child(egui::UiBuilder::new().max_rect(area));
        egui::Frame::new()
            .fill(p.surface)
            .stroke(Stroke::new(1.0, p.border))
            .corner_radius(CornerRadius::same(10))
            .inner_margin(egui::Margin::same(3))
            .show(&mut child, |ui| {
                ui.vertical(|ui| {
                    ui.spacing_mut().item_spacing.y = 2.0;
                    if common::icon_button(ui, icon::PLUS, "Zoom in").clicked() {
                        let _ = self.memory.zoom_in();
                    }
                    if common::icon_button(ui, icon::MINUS, "Zoom out").clicked() {
                        let _ = self.memory.zoom_out();
                    }
                    if common::icon_button(ui, icon::CROSSHAIR, "Show whole track").clicked() {
                        self.fit(bounds, rect);
                    }
                });
            });
    }

    fn credits(&self, ui: &mut Ui, rect: Rect) {
        let p = palette(ui);
        let (text, link) = attribution(&self.template);
        let galley =
            ui.painter()
                .layout_no_wrap(text.to_owned(), FontId::proportional(10.5), p.muted);
        let size = galley.size() + vec2(12.0, 6.0);
        let area = Rect::from_min_size(rect.right_bottom() - size, size);
        ui.painter()
            .rect_filled(area, CornerRadius::ZERO, p.surface.gamma_multiply(0.9));
        ui.painter()
            .galley(area.min + vec2(6.0, 3.0), galley, p.muted);
        if let Some(link) = link {
            let response = ui.interact(area, ui.scope_id().with("credits"), egui::Sense::click());
            if response
                .on_hover_cursor(egui::CursorIcon::PointingHand)
                .clicked()
            {
                ui.ctx().open_url(egui::OpenUrl::new_tab(link));
            }
        }
    }
}

fn center_of(bounds: Bounds) -> Position {
    let center = bounds.center();
    lat_lon(center.lat, center.lon)
}

/// Drops points closer to their predecessor than can be seen. Long recordings have far more
/// points than the view has pixels, and every one of them would be drawn in every frame.
fn thin(points: impl Iterator<Item = egui::Pos2>) -> Vec<egui::Pos2> {
    const SPACING: f32 = 1.5;
    let mut kept: Vec<egui::Pos2> = Vec::new();
    let mut skipped = None;
    for point in points {
        if kept
            .last()
            .is_none_or(|last| last.distance_sq(point) >= SPACING * SPACING)
        {
            kept.push(point);
            skipped = None;
        } else {
            skipped = Some(point);
        }
    }
    // The line has to end where the track ends.
    kept.extend(skipped);
    kept
}

/// The recorded route with its start and finish.
struct Track<'a> {
    summary: &'a Summary,
    color: Color32,
}

impl Plugin for Track<'_> {
    fn run(
        self: Box<Self>,
        ui: &mut Ui,
        _response: &Response,
        projector: &Projector<'_>,
        _memory: &MapMemory,
    ) {
        let screen = |p: GeoPoint| projector.project(lat_lon(p.lat, p.lon)).to_pos2();
        let lines: Vec<Vec<egui::Pos2>> = self
            .summary
            .tracks
            .iter()
            .map(|t| thin(t.iter().copied().map(screen)))
            .collect();
        let painter = ui.painter();
        // A light casing keeps the line visible on any map.
        for (width, color) in [(7.0, Color32::from_white_alpha(230)), (3.8, self.color)] {
            for line in &lines {
                painter.add(Shape::line(line.clone(), Stroke::new(width, color)));
            }
        }
        // Start is drawn last and smaller, so both stay visible where a loop closes.
        let finish = Color32::from_rgb(214, 69, 65);
        let start = Color32::from_rgb(33, 150, 83);
        let markers = [
            (self.summary.last_point(), "Finish", finish, 9.0),
            (self.summary.first_point(), "Start", start, 5.5),
        ];
        let pointer = ui.input(|i| i.pointer.hover_pos());
        for (point, label, color, radius) in markers {
            let Some(position) = point.map(screen) else {
                continue;
            };
            painter.circle(position, radius, color, Stroke::new(2.0, Color32::WHITE));
            if pointer.is_some_and(|p| p.distance(position) < 10.0) {
                let place = position + vec2(0.0, -14.0);
                let galley = painter.layout_no_wrap(
                    label.to_owned(),
                    FontId::proportional(12.0),
                    Color32::WHITE,
                );
                let rect = Align2::CENTER_BOTTOM
                    .anchor_size(place, galley.size())
                    .expand(4.0);
                painter.rect_filled(rect, CornerRadius::same(5), color);
                painter.galley(rect.min + vec2(4.0, 4.0), galley, Color32::WHITE);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use eframe::egui::pos2;

    use super::thin;

    #[test]
    fn thins_dense_tracks_but_keeps_both_ends() {
        let dense = (0..=1000).map(|i| pos2(i as f32 * 0.1, 0.0));
        let thinned = thin(dense);
        assert!(thinned.len() < 80);
        assert_eq!(thinned.first(), Some(&pos2(0.0, 0.0)));
        assert_eq!(thinned.last(), Some(&pos2(100.0, 0.0)));
        assert_eq!(thin(std::iter::empty()), []);
    }
}
