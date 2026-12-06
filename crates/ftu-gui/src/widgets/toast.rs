//! Short messages that disappear by themselves.

use eframe::egui::{self, Align2, CornerRadius, Frame, Margin, RichText, Stroke, vec2};
use egui_phosphor::regular as icon;

use crate::theme::{self, palette};

const SECONDS: f64 = 4.5;
const MAX_VISIBLE: usize = 4;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Success,
    Info,
    Error,
}

#[derive(Debug)]
struct Toast {
    kind: Kind,
    text: String,
    /// Set when first shown.
    until: Option<f64>,
}

#[derive(Debug, Default)]
pub struct Toasts {
    visible: Vec<Toast>,
    /// A notification was added or removed since the stack was last laid out.
    changed: bool,
}

impl Toasts {
    pub fn push(&mut self, kind: Kind, text: impl Into<String>) {
        self.visible.push(Toast {
            kind,
            text: text.into(),
            until: None,
        });
        let excess = self.visible.len().saturating_sub(MAX_VISIBLE);
        self.visible.drain(..excess);
        self.changed = true;
    }

    pub fn messages(&self) -> impl Iterator<Item = (Kind, &str)> {
        self.visible.iter().map(|t| (t.kind, t.text.as_str()))
    }

    pub fn show(&mut self, ui: &mut egui::Ui) {
        let now = ui.input(|i| i.time);
        let before = self.visible.len();
        self.visible
            .retain(|t| t.until.is_none_or(|until| until > now));
        self.changed |= self.visible.len() != before;
        if self.visible.is_empty() {
            return;
        }
        let p = palette(ui);
        egui::Area::new(egui::Id::unique("toasts"))
            .order(egui::Order::Foreground)
            .anchor(Align2::CENTER_BOTTOM, vec2(0.0, -20.0))
            .show(ui.ctx(), |ui| {
                for toast in &mut self.visible {
                    let until = *toast.until.get_or_insert(now + SECONDS);
                    let (symbol, color) = match toast.kind {
                        Kind::Success => (icon::CHECK_CIRCLE, p.success),
                        Kind::Info => (icon::INFO, p.accent),
                        Kind::Error => (icon::WARNING_CIRCLE, p.danger),
                    };
                    Frame::new()
                        .fill(p.raised)
                        .stroke(Stroke::new(1.0, color.gamma_multiply(0.6)))
                        .corner_radius(CornerRadius::same(theme::RADIUS))
                        .shadow(ui.visuals().popup_shadow)
                        .inner_margin(Margin::symmetric(14, 10))
                        .show(ui, |ui| {
                            ui.set_max_width(420.0);
                            ui.horizontal(|ui| {
                                ui.label(RichText::new(symbol).size(17.0).color(color));
                                ui.add(egui::Label::new(&toast.text).wrap());
                            });
                        });
                    ui.ctx()
                        .request_repaint_after(std::time::Duration::from_secs_f64(until - now));
                }
            });
        if std::mem::take(&mut self.changed) {
            // The area was placed using the height it had before. Now that egui knows the new
            // one, lay it out again instead of showing it in the wrong place.
            ui.ctx().request_discard("the notifications changed");
            // In case egui declines because it has run out of passes.
            ui.ctx().request_repaint();
        }
    }
}
