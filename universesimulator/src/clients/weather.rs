//! The weather of the game (`services/weather`): the wind a wall of dust comes with.

use async_trait::async_trait;
use serde::Deserialize;
use uuid::Uuid;

use super::http::{optional, Upstream};
use super::WeatherClient;
use crate::error::{AppError, Result};

pub struct HttpWeather {
    api: Upstream,
    http: reqwest::Client,
    base_url: String,
}

#[derive(Deserialize)]
struct Bodies {
    bodies: Vec<Body>,
}
#[derive(Deserialize)]
struct Body {
    name: String,
    horizon_uuid: Option<Uuid>,
    has_atmosphere: bool,
}
#[derive(Deserialize)]
struct Point {
    sample: Sample,
}
#[derive(Deserialize)]
struct Sample {
    wind_east_m_s: f64,
    wind_north_m_s: f64,
}
#[derive(Deserialize)]
struct Atmosphere {
    model: Model,
}
#[derive(Deserialize)]
struct Model {
    status: String,
}
#[derive(Deserialize)]
struct Range {
    min: f64,
    max: f64,
}

fn unreadable(message: impl Into<String>) -> AppError {
    AppError::Upstream { service: "weather", status: 0, code: "UNREADABLE".into(), message: message.into() }
}

impl HttpWeather {
    pub fn new(base_url: &str, http: reqwest::Client) -> Self {
        let base_url = format!("{}/api/v1", base_url.trim_end_matches('/'));
        Self { api: Upstream::new("weather", &base_url, http.clone(), None), http, base_url }
    }

    /// A layer of the full model of the air at a place.
    async fn table(&self, body: &str, name: &str, lat: f64, lon: f64) -> Result<f64> {
        let path = format!("/{body}/atmosphere/tables/{name}");
        let range: Range = self.api.get(&format!("{path}.json")).await?;
        let failed = |e: reqwest::Error| unreadable(e.to_string());
        let png = self.http.get(format!("{}{path}.png", self.base_url)).send().await.map_err(failed)?.error_for_status().map_err(failed)?.bytes().await.map_err(failed)?;
        let share = grey_at(&png, (lon + 180.0) / 360.0, (90.0 - lat) / 180.0).ok_or_else(|| unreadable(format!("{name}.png")))?;
        Ok(range.min + (range.max - range.min) * share)
    }
}

#[async_trait]
impl WeatherClient for HttpWeather {
    async fn wind(&self, body: Uuid, lat: f64, lon: f64) -> Result<Option<[f64; 2]>> {
        let all: Bodies = self.api.get("/bodies").await?;
        let Some(body) = all.bodies.into_iter().find(|b| b.horizon_uuid == Some(body) && b.has_atmosphere) else { return Ok(None) };
        let name = super::live::enc(&body.name);
        // The game follows the full model of the air where one runs.
        let full = optional(self.api.get::<Atmosphere>(&format!("/{name}/atmosphere")).await)?.is_some_and(|a| a.model.status == "running");
        if full {
            return Ok(Some([self.table(&name, "u_bas", lat, lon).await?, self.table(&name, "v_bas", lat, lon).await?]));
        }
        let Point { sample } = self.api.get(&format!("/{name}/point?lat={lat}&lon={lon}")).await?;
        Ok(Some([sample.wind_east_m_s, sample.wind_north_m_s]))
    }
}

/// How bright (0 to 1) a 16-bit grey PNG is at a share of its width and height; None for any other image.
fn grey_at(png: &[u8], across: f64, down: f64) -> Option<f64> {
    let word = |at: usize| Some(u32::from_be_bytes(png.get(at..at + 4)?.try_into().ok()?) as usize);
    let (mut size, mut packed, mut at) = (None, Vec::new(), 8);
    while let Some(length) = word(at) {
        let (kind, data) = (png.get(at + 4..at + 8)?, png.get(at + 8..at + 8 + length)?);
        match kind {
            b"IHDR" => {
                let (depth, colour, interlaced) = (*data.get(8)?, *data.get(9)?, *data.get(12)?);
                if (depth, colour, interlaced) != (16, 0, 0) {
                    return None;
                }
                size = Some((word(at + 8)?, word(at + 12)?));
            }
            b"IDAT" => packed.extend_from_slice(data),
            _ => {}
        }
        at += length + 12;
    }
    let (width, height) = size.filter(|(w, h)| (1..=8192).contains(w) && (1..=8192).contains(h))?;
    let stride = width * 2;
    let raw = miniz_oxide::inflate::decompress_to_vec_zlib_with_limit(&packed, (stride + 1) * height).ok()?;
    let cell = |share: f64, count: usize| ((share * count as f64).floor().max(0.0) as usize).min(count - 1);
    let (column, wanted) = (cell(across, width), cell(down, height));
    let mut above = vec![0u8; stride];
    for line in raw.chunks_exact(stride + 1).take(wanted + 1) {
        let (filter, mut row) = (line[0], line[1..].to_vec());
        for i in 0..stride {
            let left = if i >= 2 { row[i - 2] } else { 0 };
            let corner = if i >= 2 { above[i - 2] } else { 0 };
            row[i] = row[i].wrapping_add(guess(filter, left, above[i], corner));
        }
        above = row;
    }
    (raw.len() == (stride + 1) * height).then(|| u16::from_be_bytes([above[column * 2], above[column * 2 + 1]]) as f64 / 65_535.0)
}

/// What each filter of the format takes from the bytes around.
fn guess(filter: u8, left: u8, up: u8, corner: u8) -> u8 {
    match filter {
        1 => left,
        2 => up,
        3 => ((left as u16 + up as u16) / 2) as u8,
        4 => {
            let p = left as i16 + up as i16 - corner as i16;
            let [a, b, c] = [left, up, corner].map(|n| (p - n as i16).abs());
            if a <= b && a <= c {
                left
            } else if b <= c {
                up
            } else {
                corner
            }
        }
        _ => 0,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 3 by 5, one row for each filter of the format.
    fn png() -> Vec<u8> {
        let value = |x: usize, y: usize| (x * 9000 + y * 1234) as u16;
        let bytes = |y: usize| (0..3).flat_map(|x| value(x, y).to_be_bytes()).collect::<Vec<u8>>();
        let mut raw = vec![];
        for y in 0..5 {
            let (row, above) = (bytes(y), if y > 0 { bytes(y - 1) } else { vec![0; 6] });
            raw.push(y as u8);
            for i in 0..6 {
                let (left, corner) = if i >= 2 { (row[i - 2], above[i - 2]) } else { (0, 0) };
                raw.push(row[i].wrapping_sub(guess(y as u8, left, above[i], corner)));
            }
        }
        let chunk = |kind: &[u8], data: &[u8]| [&(data.len() as u32).to_be_bytes()[..], kind, data, &[0; 4]].concat();
        let header = [&3u32.to_be_bytes()[..], &5u32.to_be_bytes(), &[16, 0, 0, 0, 0]].concat();
        [&[0u8; 8][..], &chunk(b"IHDR", &header), &chunk(b"IDAT", &miniz_oxide::deflate::compress_to_vec_zlib(&raw, 6)), &chunk(b"IEND", &[])].concat()
    }

    #[test]
    fn a_table_is_read_at_a_place() {
        let png = png();
        for (x, y) in [(0, 0), (2, 1), (1, 2), (2, 3), (0, 4), (2, 4)] {
            let at = grey_at(&png, (x as f64 + 0.5) / 3.0, (y as f64 + 0.5) / 5.0).unwrap();
            assert!((at * 65_535.0 - (x * 9000 + y * 1234) as f64).abs() < 0.01, "{x} {y}");
        }
        assert!(grey_at(&png, 1.0, 1.0).is_some(), "the far edge is of the last cell");
        assert!(grey_at(&png[..40], 0.5, 0.5).is_none() && grey_at(b"GIF89a", 0.5, 0.5).is_none());
    }
}
