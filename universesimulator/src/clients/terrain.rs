//! The terrain tiles the game streams (`DyingStar` › `scenes/planet/stream_channel.gd`): public
//! files, whose address holds their version.

use std::collections::{BTreeSet, HashMap};

use async_trait::async_trait;
use futures_util::{stream, StreamExt, TryStreamExt};
use serde::Deserialize;

use super::TerrainClient;
use crate::error::{AppError, Result};
use crate::roads::{tiles, Direction};

/// The modifiers of a body, its roads among them, are published beside it, under its name and this.
const MODIFIERS: &str = ".mod";
/// The level roads are read on: every level has them all, this one within a few metres, in tiles of
/// a hundred kilometres on a planet.
const ROADS_NSIDE: u64 = 64;
/// Tiles asked for at once.
const AT_ONCE: usize = 16;

pub struct HttpTerrain {
    /// None: no terrain service.
    base_url: Option<String>,
    channel: String,
    http: reqwest::Client,
}

#[derive(Deserialize)]
struct Channel {
    planets: HashMap<String, Published>,
}

#[derive(Deserialize)]
struct Published {
    data_version: String,
    #[serde(default = "shard")]
    shard_tiles: u64,
}

fn shard() -> u64 {
    4096
}

#[derive(Deserialize)]
struct Manifest {
    strings: Vec<String>,
    #[serde(default)]
    parts: Parts,
    tile_counts: HashMap<String, HashMap<String, u64>>,
}
#[derive(Default, Deserialize)]
struct Parts {
    #[serde(default)]
    road: Part,
}
#[derive(Default, Deserialize)]
struct Part {
    record_layout: Option<u32>,
}

impl HttpTerrain {
    pub fn new(base_url: Option<&str>, channel: &str, http: reqwest::Client) -> Self {
        Self { base_url: base_url.map(|u| u.trim_end_matches('/').to_string()), channel: channel.to_string(), http }
    }

    /// A file as published; None where there is none.
    async fn file(&self, path: &str) -> Result<Option<Vec<u8>>> {
        let Some(base) = &self.base_url else { return Ok(None) };
        let failed = |e: reqwest::Error| error(e.status().map_or(0, |s| s.as_u16()), &e.to_string());
        let res = self.http.get(format!("{base}{path}")).send().await.map_err(failed)?;
        if res.status() == reqwest::StatusCode::NOT_FOUND {
            return Ok(None);
        }
        Ok(Some(res.error_for_status().map_err(failed)?.bytes().await.map_err(failed)?.to_vec()))
    }

    async fn published(&self, ground: &str) -> Result<Option<Published>> {
        if self.base_url.is_none() {
            return Ok(None);
        }
        let file = self.file(&format!("/channels/{}.json", self.channel)).await?;
        let mut channel: Channel = read(&file.ok_or_else(|| error(404, &format!("no terrain channel {}", self.channel)))?)?;
        Ok(channel.planets.remove(&format!("{ground}{MODIFIERS}")))
    }
}

fn error(status: u16, message: &str) -> AppError {
    AppError::Upstream { service: "terrain", status, code: "UNREADABLE".into(), message: message.into() }
}

fn read<T: serde::de::DeserializeOwned>(file: &[u8]) -> Result<T> {
    serde_json::from_slice(file).map_err(|e| error(200, &e.to_string()))
}

#[async_trait]
impl TerrainClient for HttpTerrain {
    async fn roads_version(&self, ground: &str) -> Result<Option<String>> {
        Ok(self.published(ground).await?.map(|p| p.data_version))
    }

    async fn roads_near(&self, ground: &str, places: &[Direction]) -> Result<Vec<Vec<Direction>>> {
        let Some(Published { data_version, shard_tiles }) = self.published(ground).await? else { return Ok(Vec::new()) };
        let root = format!("/{ground}{MODIFIERS}/{data_version}");
        let manifest: Manifest = read(&self.file(&format!("{root}/manifest.json")).await?.ok_or_else(|| error(404, "no manifest"))?)?;
        let levels = manifest.tile_counts.iter().filter(|(_, kinds)| kinds.get("road").is_some_and(|n| *n > 0));
        let Some(nside) = levels.filter_map(|(level, _)| level.parse().ok()).filter(|l| *l <= ROADS_NSIDE).max() else { return Ok(Vec::new()) };
        let layout = manifest.parts.road.record_layout.unwrap_or(1);
        let pixels: BTreeSet<u64> = places.iter().flat_map(|p| tiles_beside(*p, nside)).collect();
        let (root, strings) = (&root, &manifest.strings);
        let found: Vec<Vec<Vec<Direction>>> = stream::iter(pixels)
            .map(|pixel| async move {
                match self.file(&format!("{root}/n{nside}/f{}/f{pixel}.bin", pixel / shard_tiles.max(1))).await? {
                    Some(file) => tiles::roads(&file, strings, layout).ok_or_else(|| error(200, &format!("tile {pixel} cannot be read"))),
                    None => Ok(Vec::new()),
                }
            })
            .buffer_unordered(AT_ONCE)
            .try_collect()
            .await?;
        Ok(found.into_iter().flatten().collect())
    }
}

/// The tile of a place and those half a tile away: a road may go round by them.
fn tiles_beside(place: Direction, nside: u64) -> impl Iterator<Item = u64> {
    let away = tiles::tile_radians(nside) / 2.0;
    (0..27).map(move |i| {
        let step = |n: i32| f64::from(n % 3 - 1) * away;
        let moved = [place[0] + step(i), place[1] + step(i / 3), place[2] + step(i / 9)];
        let length = moved.iter().map(|n| n * n).sum::<f64>().sqrt().max(f64::MIN_POSITIVE);
        tiles::pixel_at(moved.map(|n| n / length), nside)
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn without_a_terrain_service_nothing_is_known_of_the_roads() {
        let terrain = HttpTerrain::new(None, "dev", reqwest::Client::new());
        assert_eq!(terrain.roads_version("tarsis_3").await.unwrap(), None);
        assert!(terrain.roads_near("tarsis_3", &[[1.0, 0.0, 0.0]]).await.unwrap().is_empty());
    }

    #[test]
    fn a_place_looks_in_its_own_tile_and_its_neighbours() {
        let place = crate::roads::direction(24.698703, 39.537559);
        let around: BTreeSet<u64> = tiles_beside(place, 64).collect();
        assert!(around.contains(&tiles::pixel_at(place, 64)));
        assert!((3..=9).contains(&around.len()), "{}", around.len());
    }
}
