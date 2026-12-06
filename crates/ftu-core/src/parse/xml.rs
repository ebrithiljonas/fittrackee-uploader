//! GPX and TCX. Read with a small DOM instead of a format specific crate, because heart rate
//! lives in vendor extensions and both formats need the same few elements.

use chrono::{DateTime, NaiveDateTime, Utc};
use roxmltree::{Document, Node};

use super::{
    ParseError,
    summary::{GeoPoint, Sample, SportHint, Summary},
};

fn document(content: &[u8]) -> Result<String, ParseError> {
    let text = std::str::from_utf8(content)
        .map_err(|_| ParseError::Invalid("the file is not UTF-8 text".into()))?;
    // Some exporters put a byte order mark or blank lines before the XML declaration.
    Ok(text.trim_start_matches('\u{feff}').trim_start().to_owned())
}

fn parse_document(text: &str) -> Result<Document<'_>, ParseError> {
    Document::parse(text).map_err(|e| ParseError::Invalid(e.to_string()))
}

fn elements<'a, 'input>(
    node: Node<'a, 'input>,
    name: &'static str,
) -> impl Iterator<Item = Node<'a, 'input>> {
    node.children()
        .filter(move |n| n.is_element() && n.tag_name().name() == name)
}

fn descendants<'a, 'input>(
    node: Node<'a, 'input>,
    name: &'static str,
) -> impl Iterator<Item = Node<'a, 'input>> {
    node.descendants()
        .filter(move |n| n.is_element() && n.tag_name().name() == name)
}

fn child_text<'a>(node: Node<'a, '_>, name: &'static str) -> Option<&'a str> {
    elements(node, name)
        .next()?
        .text()
        .map(str::trim)
        .filter(|t| !t.is_empty())
}

fn child_number(node: Node<'_, '_>, name: &'static str) -> Option<f64> {
    child_text(node, name)?
        .parse()
        .ok()
        .filter(|v: &f64| v.is_finite())
}

fn time(text: &str) -> Option<DateTime<Utc>> {
    DateTime::parse_from_rfc3339(text)
        .map(|t| t.with_timezone(&Utc))
        .ok()
        // Times without an offset are meant to be UTC.
        .or_else(|| {
            NaiveDateTime::parse_from_str(text, "%Y-%m-%dT%H:%M:%S%.f")
                .ok()
                .map(|t| t.and_utc())
        })
}

pub(super) fn parse_gpx(content: &[u8]) -> Result<Summary, ParseError> {
    let text = document(content)?;
    let document = parse_document(&text)?;
    let root = document.root_element();
    if root.tag_name().name() != "gpx" {
        return Err(ParseError::Invalid("not a GPX file".into()));
    }

    let mut summary = Summary::default();
    let mut segments = Vec::new();
    for track in elements(root, "trk") {
        summary.name = summary
            .name
            .or_else(|| child_text(track, "name").map(str::to_owned));
        summary.sport = summary
            .sport
            .or_else(|| SportHint::from_names(child_text(track, "type")?, ""));
        for segment in elements(track, "trkseg") {
            let samples: Vec<Sample> = elements(segment, "trkpt")
                .map(|point| {
                    let coordinate = |name| point.attribute(name)?.trim().parse::<f64>().ok();
                    Sample {
                        time: child_text(point, "time").and_then(time),
                        position: coordinate("lat")
                            .zip(coordinate("lon"))
                            .and_then(|(lat, lon)| GeoPoint::new(lat, lon)),
                        altitude: child_number(point, "ele"),
                        heart_rate: descendants(point, "hr")
                            .next()
                            .and_then(|n| n.text()?.trim().parse().ok()),
                        distance: None,
                    }
                })
                .collect();
            segments.push(samples);
        }
    }
    summary.complete_from(&segments);
    // Unlike FIT and TCX, a GPX file without a track is of no use to the server.
    if !summary.has_positions() {
        return Err(ParseError::NoActivity);
    }
    Ok(summary)
}

pub(super) fn parse_tcx(content: &[u8]) -> Result<Summary, ParseError> {
    let text = document(content)?;
    let document = parse_document(&text)?;
    let root = document.root_element();
    if root.tag_name().name() != "TrainingCenterDatabase" {
        return Err(ParseError::Invalid("not a TCX file".into()));
    }
    let activities: Vec<_> = descendants(root, "Activity").collect();
    if activities.is_empty() {
        return Err(ParseError::NoActivity);
    }

    let mut summary = Summary {
        sessions: activities.len(),
        sport: activities
            .first()
            .and_then(|a| SportHint::from_names(a.attribute("Sport")?, "")),
        ..Summary::default()
    };
    let mut segments = Vec::new();
    let mut weighted_heart_rate = (0.0, 0.0);
    let mut elapsed = 0.0;
    let mut distance: Option<f64> = None;
    let mut calories: Option<f64> = None;
    for lap in activities.iter().flat_map(|a| elements(*a, "Lap")) {
        let seconds = child_number(lap, "TotalTimeSeconds").unwrap_or(0.0);
        elapsed += seconds;
        if let Some(d) = child_number(lap, "DistanceMeters") {
            *distance.get_or_insert(0.0) += d;
        }
        if let Some(c) = child_number(lap, "Calories") {
            *calories.get_or_insert(0.0) += c;
        }
        let value_of = |name| {
            elements(lap, name)
                .next()
                .and_then(|n| child_number(n, "Value"))
        };
        if let Some(average) = value_of("AverageHeartRateBpm") {
            weighted_heart_rate.0 += average * seconds.max(1.0);
            weighted_heart_rate.1 += seconds.max(1.0);
        }
        if let Some(maximum) = value_of("MaximumHeartRateBpm") {
            summary.max_heart_rate = summary.max_heart_rate.max(Some(maximum as u16));
        }
        if let Some(start) = lap.attribute("StartTime").and_then(time) {
            summary.start = Some(summary.start.map_or(start, |s| s.min(start)));
        }
        for track in elements(lap, "Track") {
            let samples: Vec<Sample> = elements(track, "Trackpoint")
                .map(|point| Sample {
                    time: child_text(point, "Time").and_then(time),
                    position: elements(point, "Position").next().and_then(|p| {
                        GeoPoint::new(
                            child_number(p, "LatitudeDegrees")?,
                            child_number(p, "LongitudeDegrees")?,
                        )
                    }),
                    altitude: child_number(point, "AltitudeMeters"),
                    heart_rate: elements(point, "HeartRateBpm")
                        .next()
                        .and_then(|n| child_number(n, "Value"))
                        .map(|h| h as u16),
                    distance: None,
                })
                .collect();
            segments.push(samples);
        }
    }
    summary.duration = (elapsed > 0.0).then(|| elapsed.round() as u64);
    summary.distance = distance;
    summary.calories = calories.map(|c| c.round() as u32);
    summary.avg_heart_rate = (weighted_heart_rate.1 > 0.0)
        .then(|| (weighted_heart_rate.0 / weighted_heart_rate.1).round() as u16);
    summary.complete_from(&segments);
    Ok(summary)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tolerates_a_byte_order_mark_and_times_without_offset() {
        let gpx = "\u{feff}\n <?xml version=\"1.0\"?><gpx><trk><trkseg>\
            <trkpt lat=\"1\" lon=\"2\"><time>2026-01-01T10:00:00</time></trkpt>\
            <trkpt lat=\"1.001\" lon=\"2\"><time>2026-01-01T10:01:00Z</time></trkpt>\
            </trkseg></trk></gpx>";
        let summary = parse_gpx(gpx.as_bytes()).unwrap();
        assert_eq!(summary.duration, Some(60));
        assert!((summary.distance.unwrap() - 111.2).abs() < 0.1);
        assert_eq!(summary.ascent, None);
    }

    #[test]
    fn rejects_gpx_without_a_track() {
        let gpx = "<gpx><wpt lat=\"1\" lon=\"2\"/></gpx>";
        assert!(matches!(
            parse_gpx(gpx.as_bytes()),
            Err(ParseError::NoActivity)
        ));
    }

    #[test]
    fn rejects_entity_bombs() {
        let bomb = "<!DOCTYPE gpx [<!ENTITY a \"aaaa\">]><gpx>&a;</gpx>";
        assert!(parse_gpx(bomb.as_bytes()).is_err());
    }
}
