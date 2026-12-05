//! What the main screen shows and the rules of the upload form. Independent of egui.

use ftu_core::{
    api::models::{Equipment, Sport, Visibility},
    queue::Entry,
    upload,
};

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Status {
    Pending,
    Uploading,
    Uploaded,
    Skipped,
    Failed(String),
}

impl Status {
    /// Still waiting for a decision.
    pub fn is_open(&self) -> bool {
        matches!(self, Self::Pending | Self::Failed(_))
    }
}

/// The sports and equipment of the connected account.
#[derive(Debug, Clone, Default)]
pub struct Catalog {
    pub sports: Vec<Sport>,
    pub equipment: Vec<Equipment>,
}

impl Catalog {
    pub fn sport(&self, id: u32) -> Option<&Sport> {
        self.sports.iter().find(|s| s.id == id)
    }

    pub fn equipment_by_id(&self, id: &str) -> Option<&Equipment> {
        self.equipment.iter().find(|e| e.id == id)
    }
}

/// The user's input for one file; kept per file so nothing is lost when switching around.
#[derive(Debug, Clone, Default)]
pub struct Draft {
    pub sport_id: Option<u32>,
    pub equipment: Vec<String>,
    /// Once the user touched the equipment, changing the sport no longer replaces it.
    pub equipment_chosen: bool,
    pub title: String,
    pub notes: String,
    pub visibility: Option<Visibility>,
    pub add_stats: bool,
}

impl Draft {
    pub fn select_sport(&mut self, sport_id: u32, catalog: &Catalog) {
        self.sport_id = Some(sport_id);
        if !self.equipment_chosen {
            self.equipment = upload::default_equipment(&catalog.equipment, sport_id)
                .iter()
                .map(|e| e.id.clone())
                .collect();
        }
    }

    pub fn has_equipment(&self, id: &str) -> bool {
        self.equipment.iter().any(|e| e == id)
    }

    /// Adds or removes a piece of equipment. Choosing one replaces another of the same type,
    /// except for "Misc", of which several are allowed.
    pub fn toggle_equipment(&mut self, id: &str, catalog: &Catalog) {
        let Some(item) = catalog.equipment_by_id(id) else {
            return;
        };
        if self.has_equipment(id) {
            self.equipment.retain(|e| e != id);
        } else if self.can_add(id, catalog) {
            if !item.is_misc() {
                self.equipment.retain(|other| {
                    catalog
                        .equipment_by_id(other)
                        .is_none_or(|o| o.equipment_type.id != item.equipment_type.id)
                });
            }
            self.equipment.push(id.to_owned());
        } else {
            return;
        }
        self.equipment_chosen = true;
    }

    /// False only when the limit for "Misc" equipment is reached.
    pub fn can_add(&self, id: &str, catalog: &Catalog) -> bool {
        let mut selected: Vec<&Equipment> = self
            .equipment
            .iter()
            .filter_map(|e| catalog.equipment_by_id(e))
            .collect();
        match catalog.equipment_by_id(id) {
            Some(item) if item.is_misc() => {
                selected.push(item);
                upload::check_equipment(&selected).is_ok()
            }
            Some(_) => true,
            None => false,
        }
    }
}

#[derive(Debug, Clone)]
pub struct Item {
    pub entry: Entry,
    pub status: Status,
    pub draft: Draft,
}

impl Item {
    pub fn new(entry: Entry, status: Status, catalog: &Catalog) -> Self {
        let mut draft = Draft::default();
        let hint = entry.summary().and_then(|s| s.sport);
        if let Some(sport) = upload::suggest_sport(&catalog.sports, hint) {
            draft.select_sport(sport.id, catalog);
        }
        Self {
            entry,
            status,
            draft,
        }
    }

    pub fn is_manual(&self) -> bool {
        upload::needs_manual_entry(self.entry.kind, self.entry.summary())
    }

    /// Why the upload button is disabled, if it is.
    pub fn blocker(&self) -> Option<&'static str> {
        match (&self.status, &self.entry.preview) {
            (Status::Uploading, _) => Some("Upload in progress"),
            (Status::Uploaded, _) => Some("Already uploaded"),
            (_, Err(_)) => Some("This file cannot be read"),
            _ if self.draft.sport_id.is_none() => Some("Choose a sport"),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, Default)]
pub struct Queue {
    pub items: Vec<Item>,
    pub selected: usize,
}

impl Queue {
    pub fn selected(&self) -> Option<&Item> {
        self.items.get(self.selected)
    }

    pub fn selected_mut(&mut self) -> Option<&mut Item> {
        self.items.get_mut(self.selected)
    }

    pub fn open_count(&self) -> usize {
        self.items.iter().filter(|i| i.status.is_open()).count()
    }

    pub fn select(&mut self, index: usize) {
        if index < self.items.len() {
            self.selected = index;
        }
    }

    pub fn select_relative(&mut self, offset: isize) {
        let last = self.items.len().saturating_sub(1);
        self.selected = self.selected.saturating_add_signed(offset).min(last);
    }

    /// Moves on to the next file still waiting, searching downwards first. Stays put if none is.
    pub fn advance(&mut self) {
        let count = self.items.len();
        let next = (1..count)
            .map(|step| (self.selected + step) % count)
            .find(|&i| self.items[i].status == Status::Pending);
        if let Some(next) = next {
            self.selected = next;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::demo;

    fn id(catalog: &Catalog, label: &str) -> String {
        catalog
            .equipment
            .iter()
            .find(|e| e.label == label)
            .unwrap()
            .id
            .clone()
    }

    #[test]
    fn default_equipment_follows_the_sport_until_the_user_decides() {
        let catalog = demo::catalog();
        let mut draft = Draft::default();
        draft.select_sport(5, &catalog);
        assert_eq!(draft.equipment, [id(&catalog, "Road Shoes")]);
        draft.select_sport(1, &catalog);
        assert_eq!(draft.equipment, [id(&catalog, "Gravel Bike")]);

        draft.toggle_equipment(&id(&catalog, "Gravel Bike"), &catalog);
        draft.select_sport(5, &catalog);
        assert!(draft.equipment.is_empty());
    }

    #[test]
    fn one_per_type_except_misc() {
        let catalog = demo::catalog();
        let mut draft = Draft::default();
        for label in [
            "Road Shoes",
            "Heart Rate Strap",
            "Head Torch",
            "Trail Shoes",
        ] {
            draft.toggle_equipment(&id(&catalog, label), &catalog);
        }
        assert_eq!(
            draft.equipment,
            [
                id(&catalog, "Heart Rate Strap"),
                id(&catalog, "Head Torch"),
                id(&catalog, "Trail Shoes")
            ]
        );
    }

    #[test]
    fn advances_to_the_next_open_file_and_wraps() {
        let mut queue = demo::workspace().queue;
        queue.selected = queue.items.len() - 1;
        queue.advance();
        assert_eq!(queue.selected, 0);
        for item in &mut queue.items {
            item.status = Status::Uploaded;
        }
        queue.advance();
        assert_eq!(queue.selected, 0);
    }
}
