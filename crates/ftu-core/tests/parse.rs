//! Parsing of the synthetic fixtures (`cargo xtask fixtures`).

#![allow(clippy::unwrap_used)]

use std::{fmt::Write, path::PathBuf};

use ftu_core::parse::{FileKind, ParseError, SportHint, Summary, parse};

fn read(name: &str) -> Result<Summary, ParseError> {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures")
        .join(name);
    let kind = FileKind::from_path(&path).unwrap();
    parse(kind, &std::fs::read(path).unwrap()).map(Option::unwrap)
}

/// A stable, readable rendering; coordinates are rounded to keep snapshots meaningful.
fn describe(s: &Summary) -> String {
    let mut out = String::new();
    let rounded = |v: Option<f64>| v.map(|v| v.round() as i64);
    writeln!(out, "start     {:?}", s.start.map(|t| t.to_rfc3339())).unwrap();
    writeln!(out, "duration  {:?}", s.duration).unwrap();
    writeln!(out, "distance  {:?}", rounded(s.distance)).unwrap();
    writeln!(
        out,
        "climb     {:?} / {:?}",
        rounded(s.ascent),
        rounded(s.descent)
    )
    .unwrap();
    writeln!(out, "calories  {:?}", s.calories).unwrap();
    writeln!(
        out,
        "heart     {:?} / {:?}",
        s.avg_heart_rate, s.max_heart_rate
    )
    .unwrap();
    writeln!(out, "sport     {:?}", s.sport).unwrap();
    writeln!(out, "name      {:?}", s.name).unwrap();
    writeln!(out, "sessions  {}", s.sessions).unwrap();
    let lengths: Vec<usize> = s.tracks.iter().map(Vec::len).collect();
    writeln!(out, "tracks    {lengths:?}").unwrap();
    if let Some(b) = s.bounds() {
        writeln!(
            out,
            "bounds    {:.3},{:.3} .. {:.3},{:.3}",
            b.south_west.lat, b.south_west.lon, b.north_east.lat, b.north_east.lon
        )
        .unwrap();
    }
    out
}

#[test]
fn run_fit() {
    insta::assert_snapshot!(describe(&read("run.fit").unwrap()));
}

#[test]
fn run_gpx() {
    insta::assert_snapshot!(describe(&read("run.gpx").unwrap()));
}

#[test]
fn run_tcx() {
    insta::assert_snapshot!(describe(&read("run.tcx").unwrap()));
}

#[test]
fn indoor_ride_has_no_positions() {
    let summary = read("indoor_ride.fit").unwrap();
    assert!(!summary.has_positions());
    assert_eq!(summary.sport, Some(SportHint::VirtualCycling));
    insta::assert_snapshot!(describe(&summary));
}

#[test]
fn triathlon_is_recognised() {
    let summary = read("triathlon.fit").unwrap();
    assert_eq!(summary.sport, Some(SportHint::Triathlon));
    assert_eq!(summary.tracks.len(), 5);
    insta::assert_snapshot!(describe(&summary));
}

/// The previous application failed on files without heart rate or calories.
#[test]
fn missing_values_are_not_an_error() {
    let summary = read("sparse.fit").unwrap();
    assert_eq!(summary.calories, None);
    assert_eq!(summary.avg_heart_rate, None);
    insta::assert_snapshot!(describe(&summary));
}

#[test]
fn broken_files_are_reported() {
    assert!(matches!(read("broken.gpx"), Err(ParseError::Invalid(_))));
    for kind in [FileKind::Fit, FileKind::Gpx, FileKind::Tcx] {
        assert!(parse(kind, b"").is_err(), "{kind:?}");
        assert!(parse(kind, &[0xff; 200]).is_err(), "{kind:?}");
    }
}

#[test]
fn truncated_fit_files_do_not_panic() {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/run.fit");
    let content = std::fs::read(path).unwrap();
    for length in (0..content.len()).step_by(997).chain(0..64) {
        let _ = parse(FileKind::Fit, &content[..length]);
    }
}
