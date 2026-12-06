//! Draws the application icon: a winding route from a start to a finish point. Generated, so
//! there is no binary artwork of unknown origin in the repository.

use std::{fs, io::BufWriter, path::PathBuf};

use anyhow::Result;

use crate::workspace_root;

const BACKGROUND: [f64; 3] = [11.0, 125.0, 100.0];
const ROUTE: [f64; 3] = [255.0, 255.0, 255.0];
const FINISH: [f64; 3] = [255.0, 196.0, 87.0];
/// Samples per pixel and axis, for smooth edges.
const SUPERSAMPLING: u32 = 4;
const SIZE: u32 = 256;
const ICO_SIZES: [u32; 5] = [16, 32, 48, 64, 256];

fn assets_dir() -> PathBuf {
    workspace_root().join("crates/ftu-gui/assets")
}

pub fn write_all() -> Result<Vec<PathBuf>> {
    let dir = assets_dir();
    fs::create_dir_all(&dir)?;
    let png = dir.join("icon.png");
    fs::write(&png, encode(SIZE)?)?;
    let ico = dir.join("icon.ico");
    fs::write(&ico, icon_file(&ICO_SIZES)?)?;
    Ok(vec![png, ico])
}

/// The route as a polyline in a unit square: two bends of an S.
fn route() -> Vec<(f64, f64)> {
    let arc = |center: (f64, f64), radius: f64, from: f64, to: f64| {
        (0..=24).map(move |i| {
            let angle = (from + (to - from) * f64::from(i) / 24.0).to_radians();
            (
                center.0 + radius * angle.cos(),
                center.1 + radius * angle.sin(),
            )
        })
    };
    let mut points = vec![(0.70, 0.26)];
    points.extend(arc((0.38, 0.38), 0.12, 270.0, 90.0));
    points.extend(arc((0.62, 0.62), 0.12, 270.0, 450.0));
    points.push((0.30, 0.74));
    points
}

fn distance_to_segment(p: (f64, f64), a: (f64, f64), b: (f64, f64)) -> f64 {
    let (dx, dy) = (b.0 - a.0, b.1 - a.1);
    let length = dx * dx + dy * dy;
    let t = if length > 0.0 {
        (((p.0 - a.0) * dx + (p.1 - a.1) * dy) / length).clamp(0.0, 1.0)
    } else {
        0.0
    };
    (p.0 - a.0 - t * dx).hypot(p.1 - a.1 - t * dy)
}

/// Color of one point of the unit square, or nothing outside the rounded background.
fn shade(p: (f64, f64), route: &[(f64, f64)]) -> Option<[f64; 3]> {
    const CORNER: f64 = 0.22;
    let outside = |v: f64| ((v - 0.5).abs() - (0.5 - CORNER)).max(0.0);
    if outside(p.0).hypot(outside(p.1)) > CORNER {
        return None;
    }
    let near = |c: (f64, f64), radius: f64| (p.0 - c.0).hypot(p.1 - c.1) <= radius;
    if near((0.74, 0.26), 0.095) {
        return Some(FINISH);
    }
    if near((0.26, 0.74), 0.095) {
        return Some(if near((0.26, 0.74), 0.04) {
            BACKGROUND
        } else {
            ROUTE
        });
    }
    let on_route = route
        .windows(2)
        .any(|w| distance_to_segment(p, w[0], w[1]) <= 0.045);
    Some(if on_route { ROUTE } else { BACKGROUND })
}

fn render(size: u32) -> Vec<u8> {
    let route = route();
    let samples = f64::from(SUPERSAMPLING * SUPERSAMPLING);
    let mut pixels = Vec::with_capacity((size * size * 4) as usize);
    for y in 0..size {
        for x in 0..size {
            let mut sum = [0.0; 3];
            let mut covered = 0.0;
            for sy in 0..SUPERSAMPLING {
                for sx in 0..SUPERSAMPLING {
                    let offset = |i: u32| (f64::from(i) + 0.5) / f64::from(SUPERSAMPLING);
                    let point = (
                        (f64::from(x) + offset(sx)) / f64::from(size),
                        (f64::from(y) + offset(sy)) / f64::from(size),
                    );
                    if let Some(color) = shade(point, &route) {
                        covered += 1.0;
                        for (total, value) in sum.iter_mut().zip(color) {
                            *total += value;
                        }
                    }
                }
            }
            for total in sum {
                pixels.push((total / f64::max(covered, 1.0)).round() as u8);
            }
            pixels.push((covered / samples * 255.0).round() as u8);
        }
    }
    pixels
}

fn encode(size: u32) -> Result<Vec<u8>> {
    let mut bytes = Vec::new();
    {
        let mut encoder = png::Encoder::new(BufWriter::new(&mut bytes), size, size);
        encoder.set_color(png::ColorType::Rgba);
        encoder.set_depth(png::BitDepth::Eight);
        encoder.write_header()?.write_image_data(&render(size))?;
    }
    Ok(bytes)
}

/// A Windows icon holding PNG images.
fn icon_file(sizes: &[u32]) -> Result<Vec<u8>> {
    let images: Vec<(u32, Vec<u8>)> = sizes
        .iter()
        .map(|&size| Ok((size, encode(size)?)))
        .collect::<Result<_>>()?;
    let count = u16::try_from(images.len())?;
    let mut out = Vec::new();
    for value in [0, 1, count] {
        out.extend(value.to_le_bytes());
    }
    let mut offset = 6 + 16 * u32::from(count);
    for (size, data) in &images {
        // 256 is written as 0.
        let side = u8::try_from(*size).unwrap_or(0);
        out.extend([side, side, 0, 0]);
        out.extend(1_u16.to_le_bytes());
        out.extend(32_u16.to_le_bytes());
        let length = u32::try_from(data.len())?;
        out.extend(length.to_le_bytes());
        out.extend(offset.to_le_bytes());
        offset += length;
    }
    for (_, data) in images {
        out.extend(data);
    }
    Ok(out)
}
