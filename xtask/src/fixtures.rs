//! Synthetic workout files. Everything here is generated from a formula, so the test data
//! contains nothing recorded by a real person and can be reproduced at any time.

use std::{f64::consts::TAU, fmt::Write as _, fs, path::PathBuf};

use anyhow::Result;

use crate::workspace_root;

/// Seconds between the Unix epoch and the FIT epoch (1989-12-31T00:00:00Z).
const FIT_EPOCH: i64 = 631_065_600;

const CENTER: (f64, f64) = (40.7829, -73.9654);

// 2026-11-12T14:30:00Z and friends.
const RUN_START: i64 = 1_794_493_800;
const RIDE_START: i64 = 1_794_333_600;
const TRIATHLON_START: i64 = 1_793_520_000;
const TCX_START: i64 = 1_793_260_800;
const SPARSE_START: i64 = 1_793_001_600;

pub fn fixtures_dir() -> PathBuf {
    workspace_root().join("crates/ftu-core/tests/fixtures")
}

pub fn write_all() -> Result<Vec<PathBuf>> {
    let dir = fixtures_dir();
    fs::create_dir_all(&dir)?;
    let files: [(&str, Vec<u8>); 7] = [
        ("run.gpx", run_gpx().into_bytes()),
        ("run.fit", run_fit()),
        ("indoor_ride.fit", indoor_ride_fit()),
        ("triathlon.fit", triathlon_fit()),
        ("sparse.fit", sparse_fit()),
        ("run.tcx", run_tcx().into_bytes()),
        ("broken.gpx", b"<gpx><trk><trkseg><trkpt lat=".to_vec()),
    ];
    files
        .into_iter()
        .map(|(name, content)| {
            let path = dir.join(name);
            fs::write(&path, content)?;
            Ok(path)
        })
        .collect()
}

/// One sample of a loop around [`CENTER`].
#[derive(Debug, Clone, Copy)]
struct Sample {
    time: i64,
    lat: f64,
    lon: f64,
    altitude: f64,
    heart_rate: u8,
    cadence: u8,
    /// Metres since the start.
    distance: f64,
    speed: f64,
}

fn loop_track(start: i64, seconds: i64, step: i64, speed: f64, phase: f64) -> Vec<Sample> {
    let length = speed * seconds as f64;
    let radius = length / TAU;
    (0..=seconds / step)
        .map(|i| {
            let elapsed = i * step;
            let progress = elapsed as f64 / seconds as f64;
            let angle = TAU * progress + phase;
            // A slightly wobbly ring looks more like a route than a perfect circle.
            let r = radius * (1.0 + 0.18 * (3.0 * angle).sin());
            let lat = CENTER.0 + r * angle.sin() / 111_320.0;
            let lon = CENTER.1 + 0.7 * r * angle.cos() / (111_320.0 * CENTER.0.to_radians().cos());
            Sample {
                time: start + elapsed,
                lat,
                lon,
                altitude: 30.0 + 18.0 * (TAU * progress).sin(),
                heart_rate: (138.0 + 24.0 * (progress * 9.0).sin()) as u8,
                cadence: (84.0 + 4.0 * (progress * 23.0).sin()) as u8,
                distance: speed * elapsed as f64,
                speed,
            }
        })
        .collect()
}

fn iso(time: i64) -> String {
    // Civil-from-days (Howard Hinnant), enough to avoid a date library here.
    let (days, secs) = (time.div_euclid(86_400), time.rem_euclid(86_400));
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = yoe + era * 400 + i64::from(month <= 2);
    format!(
        "{year:04}-{month:02}-{day:02}T{:02}:{:02}:{:02}Z",
        secs / 3600,
        secs % 3600 / 60,
        secs % 60
    )
}

fn run_gpx() -> String {
    let mut out = String::from(
        r#"<?xml version="1.0" encoding="UTF-8"?>
<gpx version="1.1" creator="ftu-fixtures" xmlns="http://www.topografix.com/GPX/1/1" xmlns:gpxtpx="http://www.garmin.com/xmlschemas/TrackPointExtension/v1">
  <trk>
    <name>Morning loop</name>
    <type>running</type>
    <trkseg>
"#,
    );
    for s in loop_track(RUN_START, 1800, 10, 3.0, 0.0) {
        let _ = writeln!(
            out,
            r#"      <trkpt lat="{:.6}" lon="{:.6}"><ele>{:.1}</ele><time>{}</time><extensions><gpxtpx:TrackPointExtension><gpxtpx:hr>{}</gpxtpx:hr><gpxtpx:cad>{}</gpxtpx:cad></gpxtpx:TrackPointExtension></extensions></trkpt>"#,
            s.lat,
            s.lon,
            s.altitude,
            iso(s.time),
            s.heart_rate,
            s.cadence
        );
    }
    out.push_str("    </trkseg>\n  </trk>\n</gpx>\n");
    out
}

fn run_tcx() -> String {
    let samples = loop_track(TCX_START, 1200, 10, 2.8, 1.0);
    let distance = samples.last().map_or(0.0, |s| s.distance);
    let mut out = format!(
        r#"<?xml version="1.0" encoding="UTF-8"?>
<TrainingCenterDatabase xmlns="http://www.garmin.com/xmlschemas/TrainingCenterDatabase/v2">
  <Activities>
    <Activity Sport="Running">
      <Id>{start}</Id>
      <Lap StartTime="{start}">
        <TotalTimeSeconds>1200</TotalTimeSeconds>
        <DistanceMeters>{distance:.1}</DistanceMeters>
        <Calories>260</Calories>
        <AverageHeartRateBpm><Value>141</Value></AverageHeartRateBpm>
        <MaximumHeartRateBpm><Value>161</Value></MaximumHeartRateBpm>
        <Intensity>Active</Intensity>
        <TriggerMethod>Manual</TriggerMethod>
        <Track>
"#,
        start = iso(TCX_START),
    );
    for s in samples {
        let _ = writeln!(
            out,
            "          <Trackpoint><Time>{}</Time><Position><LatitudeDegrees>{:.6}</LatitudeDegrees><LongitudeDegrees>{:.6}</LongitudeDegrees></Position><AltitudeMeters>{:.1}</AltitudeMeters><DistanceMeters>{:.1}</DistanceMeters><HeartRateBpm><Value>{}</Value></HeartRateBpm></Trackpoint>",
            iso(s.time),
            s.lat,
            s.lon,
            s.altitude,
            s.distance,
            s.heart_rate
        );
    }
    out.push_str(
        "        </Track>\n      </Lap>\n    </Activity>\n  </Activities>\n</TrainingCenterDatabase>\n",
    );
    out
}

// --- A minimal FIT encoder ------------------------------------------------------------------

#[derive(Debug, Clone, Copy)]
enum Value {
    Enum(u8),
    U8(u8),
    U16(u16),
    U32(u32),
    S32(i32),
    Text(&'static str),
}

impl Value {
    fn base_type(self) -> u8 {
        match self {
            Self::Enum(_) => 0x00,
            Self::U8(_) => 0x02,
            Self::U16(_) => 0x84,
            Self::U32(_) => 0x86,
            Self::S32(_) => 0x85,
            Self::Text(_) => 0x07,
        }
    }

    fn bytes(self) -> Vec<u8> {
        match self {
            Self::Enum(v) | Self::U8(v) => vec![v],
            Self::U16(v) => v.to_le_bytes().to_vec(),
            Self::U32(v) => v.to_le_bytes().to_vec(),
            Self::S32(v) => v.to_le_bytes().to_vec(),
            Self::Text(v) => v.bytes().chain([0]).collect(),
        }
    }
}

#[derive(Debug, Default)]
struct Fit {
    data: Vec<u8>,
}

impl Fit {
    fn new(created: i64) -> Self {
        let mut fit = Self::default();
        // file_id: type = activity, manufacturer = development
        fit.message(
            0,
            &[
                (0, Value::Enum(4)),
                (1, Value::U16(255)),
                (2, Value::U16(1)),
                (4, timestamp(created)),
            ],
        );
        fit
    }

    /// Writes a definition message immediately followed by its data message.
    fn message(&mut self, global: u16, fields: &[(u8, Value)]) {
        self.data.extend([0x40, 0, 0]);
        self.data.extend(global.to_le_bytes());
        self.data.push(fields.len() as u8);
        for (number, value) in fields {
            self.data
                .extend([*number, value.bytes().len() as u8, value.base_type()]);
        }
        self.data.push(0);
        for (_, value) in fields {
            self.data.extend(value.bytes());
        }
    }

    fn timer(&mut self, time: i64, start: bool) {
        let event_type = if start { 0 } else { 4 };
        self.message(
            21,
            &[
                (253, timestamp(time)),
                (0, Value::Enum(0)),
                (1, Value::Enum(event_type)),
            ],
        );
    }

    fn records(&mut self, samples: &[Sample]) {
        let semicircles = |deg: f64| Value::S32((deg * (2_f64.powi(31) / 180.0)).round() as i32);
        for s in samples {
            self.message(
                20,
                &[
                    (253, timestamp(s.time)),
                    (0, semicircles(s.lat)),
                    (1, semicircles(s.lon)),
                    (78, Value::U32(((s.altitude + 500.0) * 5.0) as u32)),
                    (73, Value::U32((s.speed * 1000.0) as u32)),
                    (5, Value::U32((s.distance * 100.0) as u32)),
                    (3, Value::U8(s.heart_rate)),
                    (4, Value::U8(s.cadence)),
                ],
            );
        }
    }

    fn finish(self) -> Vec<u8> {
        let mut out = vec![14, 0x20];
        out.extend(2132_u16.to_le_bytes());
        out.extend((self.data.len() as u32).to_le_bytes());
        out.extend(b".FIT");
        let header_crc = crc(&out);
        out.extend(header_crc.to_le_bytes());
        out.extend(self.data);
        let file_crc = crc(&out);
        out.extend(file_crc.to_le_bytes());
        out
    }
}

fn timestamp(unix: i64) -> Value {
    Value::U32((unix - FIT_EPOCH) as u32)
}

fn crc(bytes: &[u8]) -> u16 {
    const TABLE: [u16; 16] = [
        0x0000, 0xCC01, 0xD801, 0x1400, 0xF001, 0x3C00, 0x2800, 0xE401, 0xA001, 0x6C00, 0x7800,
        0xB401, 0x5000, 0x9C01, 0x8801, 0x4400,
    ];
    bytes.iter().fold(0, |mut crc, byte| {
        for nibble in [byte & 0xF, byte >> 4] {
            let tmp = TABLE[usize::from(crc & 0xF)];
            crc = (crc >> 4) & 0x0FFF;
            crc ^= tmp ^ TABLE[usize::from(nibble)];
        }
        crc
    })
}

#[derive(Debug, Clone, Copy)]
struct Session {
    start: i64,
    seconds: i64,
    sport: u8,
    sub_sport: u8,
    distance: f64,
    index: u16,
    /// Calories, average and maximum heart rate, ascent and descent.
    stats: Option<(u16, u8, u8, u16, u16)>,
}

fn lap_and_session(fit: &mut Fit, s: Session) {
    let millis = Value::U32((s.seconds * 1000) as u32);
    let centimetres = Value::U32((s.distance * 100.0) as u32);
    let end = timestamp(s.start + s.seconds);
    fit.message(
        19,
        &[
            (254, Value::U16(s.index)),
            (253, end),
            (2, timestamp(s.start)),
            (7, millis),
            (8, millis),
            (9, centimetres),
            (25, Value::Enum(s.sport)),
        ],
    );
    let mut fields = vec![
        (254, Value::U16(s.index)),
        (253, end),
        (2, timestamp(s.start)),
        (5, Value::Enum(s.sport)),
        (6, Value::Enum(s.sub_sport)),
        (7, millis),
        (8, millis),
        (9, centimetres),
        (25, Value::U16(s.index)),
        (26, Value::U16(1)),
    ];
    if let Some((calories, avg_hr, max_hr, ascent, descent)) = s.stats {
        fields.extend([
            (11, Value::U16(calories)),
            (16, Value::U8(avg_hr)),
            (17, Value::U8(max_hr)),
            (22, Value::U16(ascent)),
            (23, Value::U16(descent)),
        ]);
    }
    fit.message(18, &fields);
}

fn activity(fit: &mut Fit, end: i64, seconds: i64, sessions: u16) {
    fit.message(
        34,
        &[
            (253, timestamp(end)),
            (0, Value::U32((seconds * 1000) as u32)),
            (1, Value::U16(sessions)),
            (2, Value::Enum(0)),
            (3, Value::Enum(26)),
            (4, Value::Enum(1)),
        ],
    );
}

fn single_sport_fit(
    session: Session,
    sport_name: Option<&'static str>,
    samples: &[Sample],
) -> Vec<u8> {
    let mut fit = Fit::new(session.start);
    if let Some(name) = sport_name {
        fit.message(
            12,
            &[
                (0, Value::Enum(session.sport)),
                (1, Value::Enum(session.sub_sport)),
                (3, Value::Text(name)),
            ],
        );
    }
    fit.timer(session.start, true);
    fit.records(samples);
    let end = session.start + session.seconds;
    fit.timer(end, false);
    lap_and_session(&mut fit, session);
    activity(&mut fit, end, session.seconds, 1);
    fit.finish()
}

fn run_fit() -> Vec<u8> {
    let samples = loop_track(RUN_START + 86_400, 2700, 5, 3.1, 2.0);
    single_sport_fit(
        Session {
            start: RUN_START + 86_400,
            seconds: 2700,
            sport: 1,
            sub_sport: 0,
            distance: 3.1 * 2700.0,
            index: 0,
            stats: Some((612, 149, 171, 74, 74)),
        },
        Some("Easy Run"),
        &samples,
    )
}

/// A trainer ride: heart rate and distance, but no positions.
fn indoor_ride_fit() -> Vec<u8> {
    let session = Session {
        start: RIDE_START,
        seconds: 3600,
        sport: 2,
        sub_sport: 6,
        distance: 28_400.0,
        index: 0,
        stats: Some((540, 132, 158, 0, 0)),
    };
    let mut fit = Fit::new(session.start);
    fit.timer(session.start, true);
    for i in 0..=360_i64 {
        fit.message(
            20,
            &[
                (253, timestamp(session.start + i * 10)),
                (5, Value::U32((i * 789 * 10) as u32)),
                (3, Value::U8(132 + (i % 20) as u8)),
            ],
        );
    }
    let end = session.start + session.seconds;
    fit.timer(end, false);
    lap_and_session(&mut fit, session);
    activity(&mut fit, end, session.seconds, 1);
    fit.finish()
}

/// A GPS recording without calories, heart rate or sport name.
fn sparse_fit() -> Vec<u8> {
    let samples = loop_track(SPARSE_START, 600, 10, 1.4, 4.0);
    let mut fit = Fit::new(SPARSE_START);
    fit.timer(SPARSE_START, true);
    let semicircles = |deg: f64| Value::S32((deg * (2_f64.powi(31) / 180.0)).round() as i32);
    for s in &samples {
        fit.message(
            20,
            &[
                (253, timestamp(s.time)),
                (0, semicircles(s.lat)),
                (1, semicircles(s.lon)),
                (5, Value::U32((s.distance * 100.0) as u32)),
            ],
        );
    }
    let end = SPARSE_START + 600;
    fit.timer(end, false);
    lap_and_session(
        &mut fit,
        Session {
            start: SPARSE_START,
            seconds: 600,
            sport: 11,
            sub_sport: 0,
            distance: 840.0,
            index: 0,
            stats: None,
        },
    );
    activity(&mut fit, end, 600, 1);
    fit.finish()
}

fn triathlon_fit() -> Vec<u8> {
    // (sport, sub sport, seconds, metres per second, calories)
    let legs: [(u8, u8, i64, f64, u16); 5] = [
        (5, 18, 900, 1.1, 210),
        (3, 0, 120, 1.5, 15),
        (2, 7, 2400, 8.0, 580),
        (3, 0, 90, 1.5, 10),
        (1, 0, 1500, 3.2, 360),
    ];
    let mut fit = Fit::new(TRIATHLON_START);
    let mut start = TRIATHLON_START;
    for (index, (sport, sub_sport, seconds, speed, calories)) in legs.into_iter().enumerate() {
        fit.timer(start, true);
        fit.records(&loop_track(start, seconds, 10, speed, index as f64 * 1.3));
        fit.timer(start + seconds, false);
        lap_and_session(
            &mut fit,
            Session {
                start,
                seconds,
                sport,
                sub_sport,
                distance: speed * seconds as f64,
                index: index as u16,
                stats: Some((calories, 145, 168, 20, 20)),
            },
        );
        start += seconds + 10;
    }
    activity(&mut fit, start, start - TRIATHLON_START, legs.len() as u16);
    fit.finish()
}
