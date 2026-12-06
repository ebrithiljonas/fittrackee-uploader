//! What the main screen shows and the rules of the queue and the upload form. Independent of egui.

use ftu_core::{
    api::models::{Equipment, Sport, Visibility},
    queue::{Disposition, Entry, Record},
    upload::{self, Choices},
};

use crate::protocol::ScannedFile;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Status {
    Pending,
    Uploading,
    Uploaded,
    /// Sent, but only partly imported or never confirmed.
    Incomplete(String),
    Skipped,
    Failed(String),
}

impl Status {
    /// What the history says about a file.
    fn recorded(record: &Record) -> Self {
        match record.disposition {
            Disposition::Uploaded => Self::Uploaded,
            Disposition::Incomplete => Self::Incomplete(record.note.clone()),
            Disposition::Skipped => Self::Skipped,
        }
    }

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

/// Settings and memories that fill in a fresh upload form.
#[derive(Debug, Clone, Copy, Default)]
pub struct Defaults {
    pub last_sport_id: Option<u32>,
    pub add_stats: bool,
}

/// The user's input for one file; kept per file so nothing is lost when switching around.
#[derive(Debug, Clone, Default)]
pub struct Draft {
    pub sport_id: Option<u32>,
    /// Once the user picked a sport, it is no longer suggested.
    pub sport_chosen: bool,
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
        self.sport_chosen = true;
        self.apply_default_equipment(catalog);
    }

    fn apply_default_equipment(&mut self, catalog: &Catalog) {
        if self.equipment_chosen {
            return;
        }
        self.equipment = self
            .sport_id
            .map(|id| upload::default_equipment(&catalog.equipment, id))
            .unwrap_or_default()
            .iter()
            .map(|e| e.id.clone())
            .collect();
    }

    /// Fills in or corrects the form after the sports and equipment became known or changed: the
    /// sport the file suggests, or else the last one used.
    pub fn adapt(&mut self, entry: &Entry, catalog: &Catalog, defaults: Defaults) {
        let selectable = |id: u32| catalog.sport(id).is_some_and(Sport::is_selectable);
        if self.sport_chosen && !self.sport_id.is_some_and(selectable) {
            self.sport_chosen = false;
        }
        if !self.sport_chosen {
            let hint = entry.summary().and_then(|s| s.sport);
            self.sport_id = upload::suggest_sport(&catalog.sports, hint)
                .map(|s| s.id)
                .or_else(|| defaults.last_sport_id.filter(|&id| selectable(id)));
        }
        self.equipment
            .retain(|id| catalog.equipment_by_id(id).is_some_and(|e| e.is_active));
        self.apply_default_equipment(catalog);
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

    pub fn choices(&self, sport_id: u32) -> Choices {
        Choices {
            sport_id,
            title: self.title.clone(),
            notes: self.notes.clone(),
            // Exactly what the form shows, including "none".
            equipment_ids: Some(self.equipment.clone()),
            visibility: self.visibility,
            add_stats: self.add_stats,
        }
    }
}

#[derive(Debug, Clone)]
pub struct Item {
    /// Identifies the item for the lifetime of the application.
    pub key: u64,
    pub entry: Entry,
    pub status: Status,
    pub draft: Draft,
    /// Dealt with in an earlier run; hidden unless asked for.
    pub from_history: bool,
    /// Percent, while the server processes an archive.
    pub progress: Option<u8>,
}

impl Item {
    pub fn is_manual(&self) -> bool {
        upload::needs_manual_entry(self.entry.kind, self.entry.summary())
    }

    /// Why the upload button is disabled, if it is.
    pub fn blocker(&self, online: bool) -> Option<&'static str> {
        match (&self.status, &self.entry.preview) {
            (Status::Uploading, _) => Some("Upload in progress"),
            (Status::Uploaded | Status::Incomplete(_), _) => Some("Already uploaded"),
            (Status::Skipped, _) => Some("Skipped"),
            (_, Err(_)) => Some("This file cannot be read"),
            _ if !online => Some("Not connected to FitTrackee"),
            _ if self.draft.sport_id.is_none() => Some("Choose a sport"),
            _ => None,
        }
    }

    fn is_tucked_away(&self) -> bool {
        self.from_history && matches!(self.status, Status::Uploaded | Status::Skipped)
    }
}

#[derive(Debug, Clone, Default)]
pub struct Queue {
    pub items: Vec<Item>,
    pub selected: usize,
    /// Also list files dealt with in earlier runs.
    pub show_done: bool,
    next_key: u64,
}

impl Queue {
    pub fn is_visible(&self, index: usize) -> bool {
        self.items
            .get(index)
            .is_some_and(|item| self.show_done || !item.is_tucked_away())
    }

    pub fn visible(&self) -> impl Iterator<Item = usize> + '_ {
        (0..self.items.len()).filter(|&i| self.is_visible(i))
    }

    pub fn hidden_count(&self) -> usize {
        self.items.iter().filter(|i| i.is_tucked_away()).count()
    }

    pub fn selected(&self) -> Option<&Item> {
        self.items
            .get(self.selected)
            .filter(|_| self.is_visible(self.selected))
    }

    pub fn selected_mut(&mut self) -> Option<&mut Item> {
        if !self.is_visible(self.selected) {
            return None;
        }
        self.items.get_mut(self.selected)
    }

    pub fn item_mut(&mut self, key: u64) -> Option<&mut Item> {
        self.items.iter_mut().find(|i| i.key == key)
    }

    pub fn open_count(&self) -> usize {
        self.items.iter().filter(|i| i.status.is_open()).count()
    }

    pub fn uploading_count(&self) -> usize {
        self.items
            .iter()
            .filter(|i| i.status == Status::Uploading)
            .count()
    }

    pub fn select(&mut self, index: usize) {
        if self.is_visible(index) {
            self.selected = index;
        }
    }

    pub fn select_relative(&mut self, offset: isize) {
        let visible: Vec<usize> = self.visible().collect();
        let Some(last) = visible.len().checked_sub(1) else {
            return;
        };
        let current = visible
            .iter()
            .position(|&i| i >= self.selected)
            .unwrap_or(last);
        self.selected = visible[current.saturating_add_signed(offset).min(last)];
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

    /// Keeps the selection on something that can be seen.
    pub fn settle(&mut self) {
        if self.is_visible(self.selected) {
            return;
        }
        let after = self.visible().find(|&i| i > self.selected);
        let before = self.visible().take_while(|&i| i < self.selected).last();
        self.selected = after.or(before).unwrap_or(0);
    }

    /// Replaces the queue with a fresh scan. Whatever the user entered for a file that is still
    /// there is kept, as are uploads under way.
    pub fn merge(
        &mut self,
        scanned: Vec<ScannedFile>,
        catalog: &Catalog,
        defaults: Defaults,
        skip_unreadable: bool,
    ) {
        let selected = self.selected().map(|i| i.entry.path.clone());
        let mut previous = std::mem::take(&mut self.items);
        for file in scanned {
            let known = previous
                .iter()
                .position(|i| i.entry.path == file.entry.path && i.entry.hash == file.entry.hash);
            let mut item = match known {
                Some(index) => {
                    let mut item = previous.remove(index);
                    item.entry = file.entry;
                    // The command line tool may have dealt with the file in the meantime.
                    if let Some(record) = &file.earlier
                        && item.status != Status::Uploading
                    {
                        item.status = Status::recorded(record);
                    }
                    item
                }
                None => {
                    self.next_key += 1;
                    let status = file
                        .earlier
                        .as_ref()
                        .map_or(Status::Pending, Status::recorded);
                    Item {
                        key: self.next_key,
                        entry: file.entry,
                        status,
                        draft: Draft {
                            add_stats: defaults.add_stats,
                            ..Draft::default()
                        },
                        from_history: file.earlier.is_some(),
                        progress: None,
                    }
                }
            };
            if skip_unreadable && item.status == Status::Pending && item.entry.preview.is_err() {
                item.status = Status::Skipped;
            }
            item.draft.adapt(&item.entry, catalog, defaults);
            self.items.push(item);
        }
        self.items.extend(
            previous
                .into_iter()
                .filter(|i| i.status == Status::Uploading),
        );

        self.selected = selected
            .and_then(|path| self.items.iter().position(|i| i.entry.path == path))
            .or_else(|| self.items.iter().position(|i| i.status == Status::Pending))
            .unwrap_or(0);
        self.settle();
    }

    /// Re-applies suggestions, e.g. once the sports of the account are known.
    pub fn adapt(&mut self, catalog: &Catalog, defaults: Defaults) {
        for item in &mut self.items {
            if item.status.is_open() || item.status == Status::Skipped {
                item.draft.adapt(&item.entry, catalog, defaults);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use ftu_core::{api::models::EquipmentType, queue::History};

    use super::*;

    fn equipment(id: &str, type_id: u32, kind: &str, default_for: &[u32]) -> Equipment {
        Equipment {
            id: id.into(),
            label: id.into(),
            equipment_type: EquipmentType {
                id: type_id,
                label: kind.into(),
            },
            is_active: true,
            default_for_sport_ids: default_for.into(),
        }
    }

    fn catalog() -> Catalog {
        let sport = |id, label: &str| Sport {
            id,
            label: label.into(),
            is_active: true,
            is_active_for_user: true,
            color: None,
            default_equipments: Vec::new(),
        };
        Catalog {
            sports: vec![sport(1, "Cycling (Sport)"), sport(5, "Running")],
            equipment: vec![
                equipment("road", 1, "Shoes", &[5]),
                equipment("trail", 1, "Shoes", &[]),
                equipment("bike", 2, "Bike", &[1]),
                equipment("strap", 10, "Misc", &[]),
                equipment("torch", 10, "Misc", &[]),
            ],
        }
    }

    fn fixture(name: &str) -> Entry {
        let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../ftu-core/tests/fixtures")
            .join(name);
        Entry::load(path).unwrap()
    }

    fn scanned(name: &str, earlier: Option<Disposition>) -> ScannedFile {
        let entry = fixture(name);
        let earlier = earlier.map(|disposition| {
            let mut history = History::default();
            history.record(&entry.hash, name, disposition);
            history.get(&entry.hash).unwrap().clone()
        });
        ScannedFile { entry, earlier }
    }

    #[test]
    fn a_rescan_takes_over_what_happened_elsewhere() {
        let mut queue = queue(vec![scanned("run.fit", None), scanned("run.gpx", None)]);
        queue.merge(
            vec![
                scanned("run.fit", Some(Disposition::Uploaded)),
                scanned("run.gpx", Some(Disposition::Incomplete)),
            ],
            &catalog(),
            Defaults::default(),
            false,
        );
        assert_eq!(queue.items[0].status, Status::Uploaded);
        assert!(matches!(queue.items[1].status, Status::Incomplete(_)));
        // Incomplete uploads stay in sight even after a restart.
        assert_eq!(queue.hidden_count(), 0);
    }

    fn queue(files: Vec<ScannedFile>) -> Queue {
        let mut queue = Queue::default();
        queue.merge(files, &catalog(), Defaults::default(), false);
        queue
    }

    #[test]
    fn default_equipment_follows_the_sport_until_the_user_decides() {
        let catalog = catalog();
        let mut draft = Draft::default();
        draft.select_sport(5, &catalog);
        assert_eq!(draft.equipment, ["road"]);
        draft.select_sport(1, &catalog);
        assert_eq!(draft.equipment, ["bike"]);
        draft.toggle_equipment("bike", &catalog);
        draft.select_sport(5, &catalog);
        assert!(draft.equipment.is_empty());
    }

    #[test]
    fn one_per_type_except_misc() {
        let catalog = catalog();
        let mut draft = Draft::default();
        for id in ["road", "strap", "torch", "trail"] {
            draft.toggle_equipment(id, &catalog);
        }
        assert_eq!(draft.equipment, ["strap", "torch", "trail"]);
    }

    #[test]
    fn suggests_the_sport_of_the_file_then_the_last_used_one() {
        let defaults = Defaults {
            last_sport_id: Some(1),
            add_stats: false,
        };
        let mut draft = Draft::default();
        draft.adapt(&fixture("run.fit"), &catalog(), defaults);
        assert_eq!(draft.sport_id, Some(5));
        // The triathlon sport is not enabled in this catalog.
        let mut draft = Draft::default();
        draft.adapt(&fixture("triathlon.fit"), &catalog(), defaults);
        assert_eq!(draft.sport_id, Some(1));
        assert_eq!(draft.equipment, ["bike"]);
    }

    #[test]
    fn fills_in_the_form_once_the_account_is_known() {
        let mut queue = Queue::default();
        let nothing = Catalog::default();
        queue.merge(
            vec![scanned("run.fit", None)],
            &nothing,
            Defaults::default(),
            false,
        );
        assert_eq!(queue.items[0].draft.sport_id, None);
        queue.adapt(&catalog(), Defaults::default());
        assert_eq!(queue.items[0].draft.sport_id, Some(5));
    }

    #[test]
    fn rescanning_keeps_input_and_running_uploads() {
        let mut queue = queue(vec![scanned("run.fit", None), scanned("run.gpx", None)]);
        queue.items[0].draft.title = "kept".into();
        queue.items[1].status = Status::Uploading;
        let keys: Vec<_> = queue.items.iter().map(|i| i.key).collect();

        // The uploading file has been moved away in the meantime.
        queue.merge(
            vec![scanned("run.tcx", None), scanned("run.fit", None)],
            &catalog(),
            Defaults::default(),
            false,
        );
        assert_eq!(queue.items.len(), 3);
        assert_eq!(queue.items[1].draft.title, "kept");
        assert_eq!(queue.items[1].key, keys[0]);
        assert_eq!(queue.items[2].key, keys[1]);
        assert_eq!(queue.selected, 1);
    }

    #[test]
    fn hides_files_from_earlier_runs_and_skips_unreadable_ones_when_asked() {
        let mut queue = Queue::default();
        queue.merge(
            vec![
                scanned("run.fit", Some(Disposition::Uploaded)),
                scanned("broken.gpx", None),
                scanned("run.gpx", None),
                scanned("run.tcx", Some(Disposition::Skipped)),
            ],
            &catalog(),
            Defaults::default(),
            true,
        );
        assert_eq!(queue.visible().collect::<Vec<_>>(), [1, 2]);
        assert_eq!(queue.items[1].status, Status::Skipped);
        assert_eq!(queue.selected, 2);
        assert_eq!(queue.hidden_count(), 2);
        queue.select_relative(-5);
        assert_eq!(queue.selected, 1);
        queue.show_done = true;
        queue.select(0);
        queue.show_done = false;
        queue.settle();
        assert_eq!(queue.selected, 1);
    }

    #[test]
    fn advances_to_the_next_open_file_and_wraps() {
        let mut queue = queue(vec![scanned("run.fit", None), scanned("run.gpx", None)]);
        queue.selected = 1;
        queue.advance();
        assert_eq!(queue.selected, 0);
        for item in &mut queue.items {
            item.status = Status::Uploaded;
        }
        queue.advance();
        assert_eq!(queue.selected, 0);
    }
}
