//! Embedded fonts.
//!
//! The icon font lives in the Unicode private use area, where the text fonts keep glyphs of
//! their own. egui cannot restrict a fallback font to a range, so the private use area is removed
//! from the character map of the text fonts before they are installed.

use std::sync::Arc;

use eframe::egui::{FontData, FontDefinitions, FontFamily};
use skrifa::{FontRef, MetadataProvider};

pub const SEMIBOLD: &str = "semibold";
pub const NUMBERS: &str = "numbers";

const PRIVATE_USE: std::ops::RangeInclusive<u32> = 0xE000..=0xF8FF;
const ICONS: &str = "phosphor";

pub fn definitions() -> FontDefinitions {
    let mut fonts = FontDefinitions::default();
    let mut add = |name: &str, bytes: &'static [u8]| {
        // An unmodified font only means wrong icons, which beats not starting.
        let data = without_private_use(bytes)
            .map_or_else(|| FontData::from_static(bytes), FontData::from_owned);
        fonts.font_data.insert(name.to_owned(), Arc::new(data));
    };
    add("inter", include_bytes!("../assets/fonts/Inter-Regular.ttf"));
    add(
        "inter-semibold",
        include_bytes!("../assets/fonts/Inter-SemiBold.ttf"),
    );
    add(
        "jetbrains",
        include_bytes!("../assets/fonts/JetBrainsMono-Medium.ttf"),
    );
    egui_phosphor::add_to_fonts(&mut fonts, egui_phosphor::Variant::Regular);

    // Text first, then icons, then egui's own fallbacks.
    let proportional = fonts.families.entry(FontFamily::Proportional).or_default();
    proportional.retain(|name| name != ICONS);
    proportional.insert(0, ICONS.into());
    let fallbacks = proportional.clone();
    proportional.insert(0, "inter".into());
    for (family, first) in [
        (FontFamily::Name(SEMIBOLD.into()), "inter-semibold"),
        (FontFamily::Name(NUMBERS.into()), "jetbrains"),
        (FontFamily::Monospace, "jetbrains"),
    ] {
        let mut list = vec![first.to_owned()];
        list.extend(fallbacks.iter().cloned());
        fonts.families.insert(family, list);
    }
    fonts
}

/// Returns the font with a new character map lacking the private use area, or `None` if it is not
/// a font this understands.
fn without_private_use(font: &[u8]) -> Option<Vec<u8>> {
    let mut mappings: Vec<(u32, u32)> = FontRef::new(font)
        .ok()?
        .charmap()
        .mappings()
        .filter(|(c, _)| !PRIVATE_USE.contains(c))
        .map(|(c, glyph)| (c, glyph.to_u32()))
        .collect();
    mappings.sort_unstable();

    // Runs of consecutive characters with consecutive glyphs: (first, last, first glyph).
    let mut groups: Vec<(u32, u32, u32)> = Vec::new();
    for (c, glyph) in mappings {
        match groups.last_mut() {
            Some((first, last, start)) if c == *last + 1 && glyph == *start + (c - *first) => {
                *last = c;
            }
            _ => groups.push((c, c, glyph)),
        }
    }

    // A `cmap` table with a single format 12 subtable (Windows, full Unicode).
    let mut table = Vec::new();
    for value in [0_u16, 1, 3, 10] {
        table.extend(value.to_be_bytes());
    }
    table.extend(12_u32.to_be_bytes());
    table.extend(12_u16.to_be_bytes());
    table.extend(0_u16.to_be_bytes());
    let length = u32::try_from(16 + 12 * groups.len()).ok()?;
    for value in [length, 0, u32::try_from(groups.len()).ok()?] {
        table.extend(value.to_be_bytes());
    }
    for (first, last, glyph) in groups {
        for value in [first, last, glyph] {
            table.extend(value.to_be_bytes());
        }
    }

    // Append it and point the table directory there.
    let tables = usize::from(u16::from_be_bytes(font.get(4..6)?.try_into().ok()?));
    let record = (0..tables)
        .map(|i| 12 + 16 * i)
        .find(|&at| font.get(at..at + 4) == Some(b"cmap".as_slice()))?;
    let mut patched = font.to_vec();
    patched.resize(patched.len().next_multiple_of(4), 0);
    let offset = u32::try_from(patched.len()).ok()?;
    let table_length = u32::try_from(table.len()).ok()?;
    patched
        .get_mut(record + 8..record + 12)?
        .copy_from_slice(&offset.to_be_bytes());
    patched
        .get_mut(record + 12..record + 16)?
        .copy_from_slice(&table_length.to_be_bytes());
    patched.extend(table);
    Some(patched)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn glyph(font: &[u8], c: char) -> Option<u32> {
        let font = FontRef::new(font).unwrap();
        font.charmap().map(c).map(|g| g.to_u32())
    }

    #[test]
    fn text_fonts_keep_their_text_and_leave_the_icons_alone() {
        for original in [
            include_bytes!("../assets/fonts/Inter-Regular.ttf").as_slice(),
            include_bytes!("../assets/fonts/Inter-SemiBold.ttf").as_slice(),
            include_bytes!("../assets/fonts/JetBrainsMono-Medium.ttf").as_slice(),
        ] {
            let patched = without_private_use(original).unwrap();
            for c in "Az09 äé·…“”€".chars() {
                assert!(glyph(original, c).is_some(), "{c}");
                assert_eq!(glyph(&patched, c), glyph(original, c), "{c}");
            }
            let private = FontRef::new(&patched)
                .unwrap()
                .charmap()
                .mappings()
                .filter(|(c, _)| PRIVATE_USE.contains(c))
                .count();
            assert_eq!(private, 0);
        }
    }

    #[test]
    fn icons_come_right_after_the_text_font() {
        let fonts = definitions();
        for family in fonts.families.values() {
            assert_eq!(family[1], ICONS);
        }
    }

    #[test]
    fn rejects_garbage() {
        assert_eq!(without_private_use(b"not a font"), None);
    }
}
