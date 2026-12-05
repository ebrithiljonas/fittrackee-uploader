use chrono::{DateTime, Utc};
use fitparser::{FitDataRecord, Value, profile::MesgNum};

use super::{
    ParseError,
    summary::{GeoPoint, Sample, SportHint, Summary},
};

const SEMICIRCLE_DEGREES: f64 = 180.0 / 2_147_483_648.0;

#[derive(Debug, Default)]
struct Session {
    start: Option<DateTime<Utc>>,
    elapsed: Option<f64>,
    distance: Option<f64>,
    ascent: Option<f64>,
    descent: Option<f64>,
    calories: Option<f64>,
    avg_heart_rate: Option<f64>,
    max_heart_rate: Option<f64>,
    sport: String,
    sub_sport: String,
}

pub(super) fn parse(content: &[u8]) -> Result<Summary, ParseError> {
    let records = fitparser::from_bytes(content).map_err(|e| ParseError::Invalid(e.to_string()))?;

    let mut sessions = Vec::new();
    let mut segments: Vec<Vec<Sample>> = vec![Vec::new()];
    let mut profile_name = None;
    for record in &records {
        match record.kind() {
            MesgNum::Session => sessions.push(session(record)),
            MesgNum::Record => {
                if let Some(segment) = segments.last_mut() {
                    segment.push(sample(record));
                }
            }
            // A timer start begins a new piece of track: after a pause the next position may be
            // far away.
            MesgNum::Event => {
                let starts = text(record, "event") == Some("timer")
                    && text(record, "event_type") == Some("start");
                if starts && segments.last().is_some_and(|s| !s.is_empty()) {
                    segments.push(Vec::new());
                }
            }
            MesgNum::Sport => {
                profile_name = profile_name.or_else(|| text(record, "name").map(str::to_owned));
            }
            _ => {}
        }
    }
    for segment in &mut segments {
        segment.sort_by_key(|s| s.time);
    }
    if sessions.is_empty() && segments.iter().all(Vec::is_empty) {
        return Err(ParseError::NoActivity);
    }

    let mut summary = combine(&sessions);
    summary.name = profile_name;
    summary.complete_from(&segments);
    Ok(summary)
}

/// Merges the sessions of a (multi-sport) activity.
fn combine(sessions: &[Session]) -> Summary {
    let sum =
        |field: fn(&Session) -> Option<f64>| sessions.iter().filter_map(field).reduce(|a, b| a + b);
    let start = sessions.iter().filter_map(|s| s.start).min();
    let end = sessions
        .iter()
        .filter_map(|s| Some(s.start?.timestamp() as f64 + s.elapsed?))
        .reduce(f64::max);
    let duration = match (sessions, start, end) {
        ([only], ..) => only.elapsed,
        (_, Some(start), Some(end)) => Some(end - start.timestamp() as f64),
        _ => sum(|s| s.elapsed),
    };

    // Heart rate averages are weighted by the length of each session.
    let weighted = sessions
        .iter()
        .filter_map(|s| Some((s.avg_heart_rate?, s.elapsed.unwrap_or(1.0).max(1.0))))
        .fold((0.0, 0.0), |(total, weight), (hr, w)| {
            (total + hr * w, weight + w)
        });

    Summary {
        start,
        duration: duration.map(|d| d.max(0.0).round() as u64),
        distance: sum(|s| s.distance),
        ascent: sum(|s| s.ascent),
        descent: sum(|s| s.descent),
        calories: sum(|s| s.calories).map(|c| c.round() as u32),
        avg_heart_rate: (weighted.1 > 0.0).then(|| (weighted.0 / weighted.1).round() as u16),
        max_heart_rate: sessions
            .iter()
            .filter_map(|s| s.max_heart_rate)
            .reduce(f64::max)
            .map(|h| h as u16),
        sport: sport_of(sessions),
        sessions: sessions.len(),
        ..Summary::default()
    }
}

fn sport_of(sessions: &[Session]) -> Option<SportHint> {
    if let [only] = sessions {
        return SportHint::from_names(&only.sport, &only.sub_sport);
    }
    let has = |name: &str| sessions.iter().any(|s| s.sport == name);
    if has("swimming") && has("cycling") && has("running") {
        return Some(SportHint::Triathlon);
    }
    let mut hints = sessions
        .iter()
        .filter(|s| s.sport != "transition")
        .map(|s| SportHint::from_names(&s.sport, &s.sub_sport));
    let first = hints.next()??;
    hints.all(|h| h == Some(first)).then_some(first)
}

fn session(record: &FitDataRecord) -> Session {
    Session {
        start: time(record, "start_time"),
        elapsed: number(record, "total_elapsed_time"),
        distance: number(record, "total_distance"),
        ascent: number(record, "total_ascent"),
        descent: number(record, "total_descent"),
        calories: number(record, "total_calories"),
        avg_heart_rate: number(record, "avg_heart_rate"),
        max_heart_rate: number(record, "max_heart_rate"),
        sport: text(record, "sport").unwrap_or_default().to_owned(),
        sub_sport: text(record, "sub_sport").unwrap_or_default().to_owned(),
    }
}

fn sample(record: &FitDataRecord) -> Sample {
    let degrees = |name| number(record, name).map(|v| v * SEMICIRCLE_DEGREES);
    Sample {
        time: time(record, "timestamp"),
        position: degrees("position_lat")
            .zip(degrees("position_long"))
            .and_then(|(lat, lon)| GeoPoint::new(lat, lon)),
        altitude: number(record, "enhanced_altitude").or_else(|| number(record, "altitude")),
        heart_rate: number(record, "heart_rate").map(|h| h as u16),
        distance: number(record, "distance"),
    }
}

fn value<'a>(record: &'a FitDataRecord, name: &str) -> Option<&'a Value> {
    record
        .fields()
        .iter()
        .find(|f| f.name() == name)
        .map(fitparser::FitDataField::value)
}

fn number(record: &FitDataRecord, name: &str) -> Option<f64> {
    let number = match *value(record, name)? {
        Value::Byte(v) | Value::Enum(v) | Value::UInt8(v) | Value::UInt8z(v) => f64::from(v),
        Value::SInt8(v) => f64::from(v),
        Value::SInt16(v) => f64::from(v),
        Value::UInt16(v) | Value::UInt16z(v) => f64::from(v),
        Value::SInt32(v) => f64::from(v),
        Value::UInt32(v) | Value::UInt32z(v) => f64::from(v),
        Value::SInt64(v) => v as f64,
        Value::UInt64(v) | Value::UInt64z(v) => v as f64,
        Value::Float32(v) => f64::from(v),
        Value::Float64(v) => v,
        _ => return None,
    };
    number.is_finite().then_some(number)
}

fn text<'a>(record: &'a FitDataRecord, name: &str) -> Option<&'a str> {
    match value(record, name)? {
        Value::String(s) if !s.is_empty() => Some(s),
        _ => None,
    }
}

fn time(record: &FitDataRecord, name: &str) -> Option<DateTime<Utc>> {
    match value(record, name)? {
        Value::Timestamp(t) => Some(t.with_timezone(&Utc)),
        _ => None,
    }
}
