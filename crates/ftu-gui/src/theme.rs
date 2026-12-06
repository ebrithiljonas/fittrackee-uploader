//! Colors, type and spacing. Everything visual that is not a widget lives here.

use eframe::egui::{
    self, Color32, CornerRadius, FontFamily, FontId, Margin, Stroke, TextStyle, Theme, Visuals,
    style::WidgetVisuals, vec2,
};

use crate::fonts::{self, NUMBERS, SEMIBOLD};

pub const RADIUS: u8 = 8;
pub const RADIUS_LARGE: u8 = 12;
/// The spacing grid.
pub const SPACE: f32 = 8.0;

#[derive(Debug, Clone, Copy)]
pub struct Palette {
    /// Behind everything.
    pub background: Color32,
    /// Bars and side panels.
    pub surface: Color32,
    /// Cards and inputs on a surface.
    pub raised: Color32,
    pub hover: Color32,
    pub border: Color32,
    pub text: Color32,
    pub muted: Color32,
    pub accent: Color32,
    pub accent_hover: Color32,
    pub on_accent: Color32,
    /// Tint behind selected things.
    pub accent_soft: Color32,
    pub success: Color32,
    pub warning: Color32,
    pub danger: Color32,
}

const fn rgb(hex: u32) -> Color32 {
    Color32::from_rgb((hex >> 16) as u8, (hex >> 8) as u8, hex as u8)
}

pub const DARK: Palette = Palette {
    background: rgb(0x0f1317),
    surface: rgb(0x161b21),
    raised: rgb(0x1e252d),
    hover: rgb(0x262f39),
    border: rgb(0x2c3641),
    text: rgb(0xe8edf2),
    muted: rgb(0x93a0ae),
    accent: rgb(0x35c6a0),
    accent_hover: rgb(0x52d6b3),
    on_accent: rgb(0x05231b),
    accent_soft: rgb(0x17362f),
    success: rgb(0x5ccf7f),
    warning: rgb(0xe9b44c),
    danger: rgb(0xf0716b),
};

pub const LIGHT: Palette = Palette {
    background: rgb(0xeef1f4),
    surface: rgb(0xffffff),
    raised: rgb(0xf5f7f9),
    hover: rgb(0xebeff3),
    border: rgb(0xdbe1e8),
    text: rgb(0x19222c),
    muted: rgb(0x5d6a79),
    accent: rgb(0x0b7d64),
    accent_hover: rgb(0x096a55),
    on_accent: rgb(0xffffff),
    accent_soft: rgb(0xdcf2ec),
    success: rgb(0x1d7f42),
    warning: rgb(0x96650a),
    danger: rgb(0xc0352f),
};

pub fn palette(ui: &egui::Ui) -> Palette {
    if ui.visuals().dark_mode { DARK } else { LIGHT }
}

pub fn semibold(size: f32) -> FontId {
    FontId::new(size, FontFamily::Name(SEMIBOLD.into()))
}

pub fn numbers(size: f32) -> FontId {
    FontId::new(size, FontFamily::Name(NUMBERS.into()))
}

/// Parses `#rrggbb`.
pub fn hex_color(text: &str) -> Option<Color32> {
    let digits = text.strip_prefix('#')?;
    (digits.len() == 6).then_some(())?;
    u32::from_str_radix(digits, 16).ok().map(rgb)
}

pub fn install(ctx: &egui::Context) {
    ctx.set_fonts(fonts::definitions());
    for (theme, palette) in [(Theme::Dark, DARK), (Theme::Light, LIGHT)] {
        ctx.style_mut_of(theme, |style| apply(style, &palette, theme == Theme::Dark));
    }
}

fn apply(style: &mut egui::Style, p: &Palette, dark: bool) {
    style.text_styles = [
        (TextStyle::Small, FontId::proportional(11.5)),
        (TextStyle::Body, FontId::proportional(13.5)),
        (TextStyle::Button, FontId::proportional(13.5)),
        (TextStyle::Heading, semibold(19.0)),
        (TextStyle::Monospace, FontId::monospace(12.5)),
    ]
    .into();

    let spacing = &mut style.spacing;
    spacing.item_spacing = vec2(SPACE, SPACE);
    spacing.button_padding = vec2(12.0, 6.0);
    spacing.interact_size.y = 30.0;
    spacing.window_margin = Margin::same(16);
    spacing.menu_margin = Margin::same(6);
    spacing.icon_width = 18.0;
    spacing.combo_height = 320.0;
    spacing.scroll = egui::style::ScrollStyle::thin();

    style.interaction.selectable_labels = false;

    let mut visuals = if dark {
        Visuals::dark()
    } else {
        Visuals::light()
    };
    visuals.panel_fill = p.surface;
    visuals.window_fill = p.surface;
    visuals.window_stroke = Stroke::new(1.0, p.border);
    visuals.extreme_bg_color = p.background;
    visuals.text_edit_bg_color = Some(p.raised);
    visuals.faint_bg_color = p.raised;
    visuals.hyperlink_color = p.accent;
    visuals.warn_fg_color = p.warning;
    visuals.error_fg_color = p.danger;
    visuals.weak_text_color = Some(p.muted);
    visuals.window_corner_radius = CornerRadius::same(RADIUS_LARGE);
    visuals.menu_corner_radius = CornerRadius::same(RADIUS);
    visuals.selection.bg_fill = p.accent_soft;
    visuals.selection.stroke = Stroke::new(1.0, p.accent);

    let widget = |fill: Color32, border: Color32, text: Color32| WidgetVisuals {
        bg_fill: fill,
        weak_bg_fill: fill,
        bg_stroke: Stroke::new(1.0, border),
        corner_radius: CornerRadius::same(RADIUS),
        fg_stroke: Stroke::new(1.0, text),
        expansion: 0.0,
    };
    let widgets = &mut visuals.widgets;
    widgets.noninteractive = widget(p.surface, p.border, p.text);
    widgets.inactive = widget(p.raised, p.border, p.text);
    widgets.hovered = widget(p.hover, p.muted.gamma_multiply(0.6), p.text);
    widgets.active = widget(p.hover, p.accent, p.text);
    widgets.open = widget(p.hover, p.accent, p.text);
    style.visuals = visuals;
}

#[cfg(test)]
mod tests {
    use super::*;

    /// WCAG relative luminance.
    fn luminance(c: Color32) -> f64 {
        let channel = |v: u8| {
            let v = f64::from(v) / 255.0;
            if v <= 0.039_28 {
                v / 12.92
            } else {
                ((v + 0.055) / 1.055).powf(2.4)
            }
        };
        0.2126 * channel(c.r()) + 0.7152 * channel(c.g()) + 0.0722 * channel(c.b())
    }

    fn contrast(a: Color32, b: Color32) -> f64 {
        let (a, b) = (luminance(a), luminance(b));
        (a.max(b) + 0.05) / (a.min(b) + 0.05)
    }

    #[test]
    fn text_stays_readable_in_both_themes() {
        for p in [DARK, LIGHT] {
            for background in [p.surface, p.raised] {
                assert!(contrast(p.text, background) >= 7.0);
                for color in [p.muted, p.accent, p.success, p.warning, p.danger] {
                    let ratio = contrast(color, background);
                    assert!(ratio >= 4.5, "{color:?} on {background:?}: {ratio:.2}");
                }
            }
            for fill in [p.accent, p.accent_hover] {
                assert!(contrast(p.on_accent, fill) >= 4.5);
            }
        }
    }

    #[test]
    fn parses_sport_colors() {
        assert_eq!(hex_color("#ff8000"), Some(Color32::from_rgb(255, 128, 0)));
        assert_eq!(hex_color("ff8000"), None);
        assert_eq!(hex_color("#ff80"), None);
        assert_eq!(hex_color("#gggggg"), None);
    }
}
