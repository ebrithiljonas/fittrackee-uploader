//! An application whose worker is played by the test: the synthetic fixtures read by the real
//! parsers, and a made up account.

#![allow(dead_code, clippy::unwrap_used)]

use std::path::PathBuf;

use ftu_core::{
    api::models::{Equipment, EquipmentType, Sport},
    config::Config,
    queue::{Disposition, Entry, History},
};
use ftu_gui::{
    app::{App, Options},
    model::Catalog,
    protocol::{Account, Command, Event, Memory, ScannedFile},
    worker::{Handle, Remote},
};

pub fn config() -> Config {
    Config {
        instance_url: Some("https://fit.example.org/".into()),
        email: Some("alex@example.test".into()),
        source_dir: Some("/media/watch/Activity".into()),
        ..Config::default()
    }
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

pub fn account() -> Account {
    let sports = [
        (1, "Cycling (Sport)", "#4c9be8"),
        (13, "Cycling (Virtual)", "#8e7cf0"),
        (3, "Hiking", "#b08a57"),
        (5, "Running", "#f2894e"),
        (8, "Trail", "#6fae5a"),
        (30, "Triathlon", "#e0607e"),
        (6, "Walking", "#38b6a8"),
    ];
    Account {
        instance_url: "https://fit.example.org/".into(),
        instance: "fit.example.org".into(),
        email: "alex@example.test".into(),
        password_saved: true,
        username: "alex".into(),
        timezone: Some("America/New_York".into()),
        imperial_units: false,
        catalog: Catalog {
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
        },
    }
}

pub fn fixture(name: &str) -> Entry {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../ftu-core/tests/fixtures")
        .join(name);
    Entry::load(path).unwrap()
}

pub fn files() -> Vec<ScannedFile> {
    let mut files: Vec<ScannedFile> = [
        ("run.fit", None),
        ("run.gpx", None),
        ("indoor_ride.fit", None),
        ("triathlon.fit", None),
        ("run.tcx", Some(Disposition::Uploaded)),
        ("sparse.fit", Some(Disposition::Skipped)),
        ("broken.gpx", None),
    ]
    .into_iter()
    .map(|(name, disposition)| {
        let entry = fixture(name);
        let earlier = disposition.map(|disposition| {
            let mut history = History::default();
            history.record(&entry.hash, name, disposition);
            history.get(&entry.hash).unwrap().clone()
        });
        ScannedFile { entry, earlier }
    })
    .collect();
    let mut route = fixture("broken.gpx");
    route.path = route.path.with_file_name("old_route.kml");
    route.kind = ftu_core::parse::FileKind::Kml;
    route.preview = Ok(None);
    route.hash = "route".into();
    files.push(ScannedFile {
        entry: route,
        earlier: None,
    });
    files
}

pub fn memory() -> Memory {
    Memory {
        recent_titles: [
            "Morning loop in the park",
            "Morning commute",
            "Long Sunday ride",
            "Intervals on the trainer",
            "Evening recovery run",
        ]
        .map(String::from)
        .into(),
        last_sport_id: Some(1),
    }
}

pub fn app(ctx: &eframe::egui::Context, options: Options) -> (App, Remote) {
    let (handle, remote) = Handle::detached();
    (App::new(ctx, options, handle), remote)
}

/// Reports a connected account with a scanned folder.
pub fn populate(remote: &Remote) {
    for event in [
        Event::Memory(memory()),
        Event::Online(Box::new(account())),
        Event::Scanned {
            generation: 1,
            result: Ok(files()),
        },
    ] {
        remote.events.send(event).unwrap();
    }
}

/// Everything the application has asked for since the last call.
pub fn commands(remote: &mut Remote) -> Vec<Command> {
    std::iter::from_fn(|| remote.commands.try_recv().ok()).collect()
}
