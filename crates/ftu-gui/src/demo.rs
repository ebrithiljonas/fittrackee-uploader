//! Sample data for the interface preview. The workouts are the synthetic test fixtures, read by
//! the real parsers; only the account is made up.

use chrono::{TimeZone, Utc};
use ftu_core::{
    api::models::{Equipment, EquipmentType, Sport},
    parse::{self, FileKind},
    queue::{Entry, content_hash},
};

use crate::model::{Catalog, Item, Queue, Status};

#[derive(Debug, Clone)]
pub struct Account {
    pub username: String,
    pub instance: String,
    pub timezone: String,
    pub imperial_units: bool,
}

#[derive(Debug, Clone)]
pub struct Workspace {
    pub account: Account,
    pub catalog: Catalog,
    pub queue: Queue,
    pub recent_titles: Vec<String>,
}

macro_rules! fixture {
    ($name:literal) => {
        (
            $name,
            include_bytes!(concat!("../../ftu-core/tests/fixtures/", $name)).as_slice(),
        )
    };
}

fn equipment(id: &str, label: &str, type_id: u32, kind: &str, default_for: &[u32]) -> Equipment {
    Equipment {
        id: id.into(),
        label: label.into(),
        equipment_type: EquipmentType {
            id: type_id,
            label: kind.into(),
        },
        is_active: true,
        default_for_sport_ids: default_for.into(),
    }
}

pub fn catalog() -> Catalog {
    let sports = [
        (1, "Cycling (Sport)", "#4c9be8"),
        (13, "Cycling (Virtual)", "#8e7cf0"),
        (3, "Hiking", "#b08a57"),
        (5, "Running", "#f2894e"),
        (8, "Trail", "#6fae5a"),
        (30, "Triathlon", "#e0607e"),
        (6, "Walking", "#38b6a8"),
    ];
    Catalog {
        sports: sports
            .map(|(id, label, color)| Sport {
                id,
                label: label.into(),
                is_active: true,
                is_active_for_user: true,
                color: Some(color.into()),
                default_equipments: Vec::new(),
            })
            .into(),
        equipment: vec![
            equipment("s1", "Road Shoes", 1, "Shoes", &[5]),
            equipment("s2", "Trail Shoes", 1, "Shoes", &[8]),
            equipment("b1", "Gravel Bike", 2, "Bike", &[1]),
            equipment("m1", "Heart Rate Strap", 10, "Misc", &[]),
            equipment("m2", "Head Torch", 10, "Misc", &[]),
        ],
    }
}

fn entry((name, content): (&str, &[u8])) -> Option<Entry> {
    let path = std::path::Path::new("/media/watch/Activity").join(name);
    let kind = FileKind::from_path(&path)?;
    Some(Entry {
        path,
        kind,
        size: content.len() as u64,
        modified: Utc.with_ymd_and_hms(2026, 10, 20, 7, 0, 0).single(),
        hash: content_hash(content),
        preview: parse::parse(kind, content),
    })
}

pub fn workspace() -> Workspace {
    let catalog = catalog();
    let files = [
        (fixture!("run.fit"), Status::Pending),
        (fixture!("run.gpx"), Status::Pending),
        (fixture!("indoor_ride.fit"), Status::Pending),
        (fixture!("triathlon.fit"), Status::Pending),
        (fixture!("run.tcx"), Status::Uploaded),
        (fixture!("sparse.fit"), Status::Skipped),
        (fixture!("broken.gpx"), Status::Pending),
        (("old_route.kml", b"<kml/>".as_slice()), Status::Pending),
    ];
    let items = files
        .into_iter()
        .filter_map(|(file, status)| Some(Item::new(entry(file)?, status, &catalog)))
        .collect();
    Workspace {
        account: Account {
            username: "alex".into(),
            instance: "fit.example.org".into(),
            timezone: "America/New_York".into(),
            imperial_units: false,
        },
        catalog,
        queue: Queue { items, selected: 0 },
        recent_titles: [
            "Morning loop in the park",
            "Morning commute",
            "Long Sunday ride",
            "Intervals on the trainer",
            "Evening recovery run",
        ]
        .map(String::from)
        .into(),
    }
}
