//! What the application shows about a workout before it is uploaded. The server computes the
//! authoritative numbers itself; these are for recognising a file and for manual workouts.

use chrono::{DateTime, Utc};

/// Mean earth radius in metres.
const EARTH_RADIUS: f64 = 6_371_008.8;
/// Height differences below this are treated as sensor noise.
const ELEVATION_THRESHOLD: f64 = 1.0;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct GeoPoint {
    pub lat: f64,
    pub lon: f64,
}

impl GeoPoint {
    /// Rejects coordinates outside the valid range and the `0, 0` some devices write while they
    /// have no fix.
    pub fn new(lat: f64, lon: f64) -> Option<Self> {
        let valid = lat.is_finite()
            && lon.is_finite()
            && lat.abs() <= 90.0
            && lon.abs() <= 180.0
            && (lat != 0.0 || lon != 0.0);
        valid.then_some(Self { lat, lon })
    }

    /// Great-circle distance in metres.
    pub fn distance_to(self, other: Self) -> f64 {
        let d_lat = (other.lat - self.lat).to_radians();
        let d_lon = (other.lon - self.lon).to_radians();
        let a = (d_lat / 2.0).sin().powi(2)
            + self.lat.to_radians().cos()
                * other.lat.to_radians().cos()
                * (d_lon / 2.0).sin().powi(2);
        2.0 * EARTH_RADIUS * a.sqrt().min(1.0).asin()
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Bounds {
    pub south_west: GeoPoint,
    pub north_east: GeoPoint,
}

impl Bounds {
    pub fn center(self) -> GeoPoint {
        GeoPoint {
            lat: (self.south_west.lat + self.north_east.lat) / 2.0,
            lon: (self.south_west.lon + self.north_east.lon) / 2.0,
        }
    }
}

/// Sport suggested by the file.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SportHint {
    Running,
    TrailRunning,
    Cycling,
    MountainBiking,
    VirtualCycling,
    Walking,
    Hiking,
    Mountaineering,
    OpenWaterSwimming,
    Rowing,
    Kayaking,
    StandUpPaddling,
    AlpineSkiing,
    CrossCountrySkiing,
    Snowshoeing,
    IceSkating,
    InlineSkating,
    Triathlon,
}

impl SportHint {
    /// Label of the matching sport on FitTrackee.
    pub fn label(self) -> &'static str {
        match self {
            Self::Running => "Running",
            Self::TrailRunning => "Trail",
            Self::Cycling => "Cycling (Sport)",
            Self::MountainBiking => "Mountain Biking",
            Self::VirtualCycling => "Cycling (Virtual)",
            Self::Walking => "Walking",
            Self::Hiking => "Hiking",
            Self::Mountaineering => "Mountaineering",
            Self::OpenWaterSwimming => "Open Water Swimming",
            Self::Rowing => "Rowing",
            Self::Kayaking => "Kayaking",
            Self::StandUpPaddling => "Standup Paddleboarding",
            Self::AlpineSkiing => "Skiing (Alpine)",
            Self::CrossCountrySkiing => "Skiing (Cross Country)",
            Self::Snowshoeing => "Snowshoes",
            Self::IceSkating => "Ice Skating",
            Self::InlineSkating => "Inline Skating",
            Self::Triathlon => "Triathlon",
        }
    }

    /// Understands the names used by FIT, GPX and TCX files.
    pub fn from_names(sport: &str, sub_sport: &str) -> Option<Self> {
        let normalise = |s: &str| s.trim().to_ascii_lowercase().replace([' ', '-'], "_");
        let (sport, sub_sport) = (normalise(sport), normalise(sub_sport));
        Some(match (sport.as_str(), sub_sport.as_str()) {
            ("running" | "run", "trail") | ("trail_running" | "trail", _) => Self::TrailRunning,
            ("running" | "run", _) => Self::Running,
            ("cycling" | "biking", "mountain") | ("mountain_biking", _) => Self::MountainBiking,
            ("cycling" | "biking", "indoor_cycling" | "virtual_activity" | "spin") => {
                Self::VirtualCycling
            }
            ("cycling" | "biking" | "bike" | "ride", _) => Self::Cycling,
            ("walking" | "walk", _) => Self::Walking,
            ("hiking" | "hike", _) => Self::Hiking,
            ("mountaineering", _) => Self::Mountaineering,
            ("swimming", "open_water") | ("open_water_swimming", _) => Self::OpenWaterSwimming,
            ("rowing", _) => Self::Rowing,
            ("kayaking", _) => Self::Kayaking,
            ("stand_up_paddleboarding", _) => Self::StandUpPaddling,
            ("alpine_skiing", _) => Self::AlpineSkiing,
            ("cross_country_skiing", _) => Self::CrossCountrySkiing,
            ("snowshoeing", _) => Self::Snowshoeing,
            ("ice_skating", _) => Self::IceSkating,
            ("inline_skating", _) => Self::InlineSkating,
            ("triathlon", _) => Self::Triathlon,
            _ => return None,
        })
    }
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Summary {
    pub start: Option<DateTime<Utc>>,
    /// Elapsed time in seconds.
    pub duration: Option<u64>,
    /// Metres.
    pub distance: Option<f64>,
    pub ascent: Option<f64>,
    pub descent: Option<f64>,
    pub calories: Option<u32>,
    pub avg_heart_rate: Option<u16>,
    pub max_heart_rate: Option<u16>,
    pub sport: Option<SportHint>,
    /// Activity profile or track name stored in the file.
    pub name: Option<String>,
    /// Number of sports in a multi-sport recording, otherwise one.
    pub sessions: usize,
    /// Recorded positions, split where recording was interrupted.
    pub tracks: Vec<Vec<GeoPoint>>,
}

impl Summary {
    pub fn has_positions(&self) -> bool {
        self.tracks.iter().any(|t| !t.is_empty())
    }

    pub fn points(&self) -> impl Iterator<Item = GeoPoint> + '_ {
        self.tracks.iter().flatten().copied()
    }

    pub fn first_point(&self) -> Option<GeoPoint> {
        self.points().next()
    }

    pub fn last_point(&self) -> Option<GeoPoint> {
        self.tracks.iter().rev().find_map(|t| t.last().copied())
    }

    pub fn bounds(&self) -> Option<Bounds> {
        let first = self.first_point()?;
        let (mut south_west, mut north_east) = (first, first);
        for p in self.points() {
            south_west.lat = south_west.lat.min(p.lat);
            south_west.lon = south_west.lon.min(p.lon);
            north_east.lat = north_east.lat.max(p.lat);
            north_east.lon = north_east.lon.max(p.lon);
        }
        Some(Bounds {
            south_west,
            north_east,
        })
    }

    /// Fills whatever the file did not state from its samples.
    pub(super) fn complete_from(&mut self, segments: &[Vec<Sample>]) {
        let all = || segments.iter().flatten();

        let times = || all().filter_map(|s| s.time);
        self.start = self.start.or_else(|| times().min());
        if self.duration.is_none()
            && let (Some(first), Some(last)) = (times().min(), times().max())
        {
            self.duration = u64::try_from((last - first).num_seconds()).ok();
        }

        self.tracks = segments
            .iter()
            .map(|s| s.iter().filter_map(|s| s.position).collect::<Vec<_>>())
            .filter(|t| !t.is_empty())
            .collect();

        if self.distance.is_none() {
            self.distance = all()
                .filter_map(|s| s.distance)
                .reduce(f64::max)
                .or_else(|| self.has_positions().then(|| track_length(&self.tracks)));
        }

        if self.ascent.is_none() && self.descent.is_none() {
            let mut totals: Option<(f64, f64)> = None;
            for segment in segments {
                let altitudes: Vec<f64> = segment.iter().filter_map(|s| s.altitude).collect();
                if let Some((up, down)) = elevation_change(&altitudes) {
                    let total = totals.get_or_insert((0.0, 0.0));
                    total.0 += up;
                    total.1 += down;
                }
            }
            (self.ascent, self.descent) = totals.map_or((None, None), |(u, d)| (Some(u), Some(d)));
        }

        let heart_rates: Vec<u16> = all().filter_map(|s| s.heart_rate).collect();
        if !heart_rates.is_empty() {
            let sum: u64 = heart_rates.iter().map(|&h| u64::from(h)).sum();
            let average = (sum as f64 / heart_rates.len() as f64).round() as u16;
            self.avg_heart_rate = self.avg_heart_rate.or(Some(average));
            self.max_heart_rate = self
                .max_heart_rate
                .or_else(|| heart_rates.iter().copied().max());
        }
        self.sessions = self.sessions.max(1);
    }
}

/// One recorded moment, whatever the file format.
#[derive(Debug, Clone, Default)]
pub(super) struct Sample {
    pub time: Option<DateTime<Utc>>,
    pub position: Option<GeoPoint>,
    pub altitude: Option<f64>,
    pub heart_rate: Option<u16>,
    /// Metres since the start, as counted by the device.
    pub distance: Option<f64>,
}

fn track_length(tracks: &[Vec<GeoPoint>]) -> f64 {
    tracks
        .iter()
        .flat_map(|t| t.windows(2))
        .map(|w| w[0].distance_to(w[1]))
        .sum()
}

/// Ascent and descent in metres, ignoring jitter smaller than [`ELEVATION_THRESHOLD`].
fn elevation_change(altitudes: &[f64]) -> Option<(f64, f64)> {
    let mut reference = *altitudes.first()?;
    let (mut up, mut down) = (0.0, 0.0);
    for &altitude in altitudes {
        let delta = altitude - reference;
        if delta.abs() >= ELEVATION_THRESHOLD {
            if delta > 0.0 {
                up += delta;
            } else {
                down -= delta;
            }
            reference = altitude;
        }
    }
    Some((up, down))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn measures_a_degree_of_latitude() {
        let a = GeoPoint::new(10.0, 5.0).unwrap();
        let b = GeoPoint::new(11.0, 5.0).unwrap();
        assert!((a.distance_to(b) - 111_195.0).abs() < 10.0);
    }

    #[test]
    fn rejects_missing_fixes() {
        assert!(GeoPoint::new(0.0, 0.0).is_none());
        assert!(GeoPoint::new(91.0, 0.0).is_none());
        assert!(GeoPoint::new(f64::NAN, 1.0).is_none());
    }

    #[test]
    fn ignores_elevation_jitter() {
        let (up, down) = elevation_change(&[10.0, 10.4, 9.7, 10.2, 15.0, 12.0]).unwrap();
        assert_eq!((up, down), (5.0, 3.0));
    }
}
