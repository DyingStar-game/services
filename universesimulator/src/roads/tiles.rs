//! Reads the roads of the game's terrain modifiers, tiles of the HEALPix grid (`DyingStar` ›
//! `scenes/planet/modifier_pack.gd`, "DSMP v1"; `scenes/planet/healpix.gd`).

use miniz_oxide::inflate::decompress_to_vec_zlib;

use super::Direction;

const MAGIC: u32 = 0x4c54_5344;
const ENVELOPE: usize = 12;
const DEFLATED: u32 = 1;
const ROADS: u8 = 5;
const RAILWAY: &str = "railway";
/// Bytes of a point: longitude, latitude (1e-7 degree) and a height left alone.
const POINT: usize = 12;

const FACES: usize = 12;
const RING: [f64; FACES] = [2.0, 2.0, 2.0, 2.0, 3.0, 3.0, 3.0, 3.0, 4.0, 4.0, 4.0, 4.0];
const TURN: [f64; FACES] = [1.0, 3.0, 5.0, 7.0, 0.0, 2.0, 4.0, 6.0, 1.0, 3.0, 5.0, 7.0];

/// Edge of a tile, in radians: twelve faces of the same area share the sphere.
pub fn tile_radians(nside: u64) -> f64 {
    (4.0 * std::f64::consts::PI / FACES as f64).sqrt() / nside as f64
}

/// The number, in nested order, of the tile of a level a direction falls in.
pub fn pixel_at([x, height, z]: Direction, nside: u64) -> u64 {
    let far = height.abs();
    let cap = if far > 2.0 / 3.0 { (3.0 * (1.0 - far.min(1.0))).sqrt() } else { 1.0 };
    let ring = if far <= 2.0 / 3.0 {
        2.0 - height * 1.5
    } else if height > 0.0 {
        cap
    } else {
        4.0 - cap
    };
    let angle = (-z).atan2(x) * 4.0 / std::f64::consts::PI;
    let on_face = |face: usize| {
        // The turn nearest to the face's own, whichever way round the angle was counted.
        let mut along = angle - TURN[face];
        along -= 8.0 * (along / 8.0).round();
        let sum = RING[face] - ring;
        ((sum + along * cap) / 2.0, (sum - along * cap) / 2.0)
    };
    let out = |(u, v): (f64, f64)| (-u).max(-v).max(u - 1.0).max(v - 1.0);
    let face = (0..FACES).min_by(|a, b| out(on_face(*a)).total_cmp(&out(on_face(*b)))).unwrap_or(0);
    let cell = |f: f64| ((f * nside as f64).floor().max(0.0) as u64).min(nside - 1);
    let (u, v) = on_face(face);
    let (u, v) = (cell(u), cell(v));
    let nested = (0..nside.ilog2()).fold(0, |sum, bit| sum | ((u >> bit & 1) << (2 * bit)) | ((v >> bit & 1) << (2 * bit + 1)));
    face as u64 * nside * nside + nested
}

/// The roads of a published tile, railways left out; None when it is not one. `layout`: 2 has four
/// more bytes before the points of a road.
pub fn roads(file: &[u8], strings: &[String], layout: u32) -> Option<Vec<Vec<Direction>>> {
    if u32_at(file, 0)? != MAGIC {
        return None;
    }
    let content = file.get(ENVELOPE..)?;
    if u32_at(file, 8)? & DEFLATED == 0 {
        return read(content, strings, layout);
    }
    read(&decompress_to_vec_zlib(content).ok()?, strings, layout)
}

fn read(data: &[u8], strings: &[String], layout: u32) -> Option<Vec<Vec<Direction>>> {
    let mut found = Vec::new();
    let kinds = u16_at(data, 2)? as usize;
    let mut block = 4 + kinds * 8;
    for head in (0..kinds).map(|k| 4 + k * 8) {
        let mut at = block;
        block += u32_at(data, head + 4)? as usize;
        if *data.get(head)? != ROADS {
            continue;
        }
        for _ in 0..u16_at(data, head + 2)? {
            let rail = strings.get(u16_at(data, at)? as usize).is_some_and(|kind| kind == RAILWAY);
            let count = u32_at(data, at + 20)? as usize;
            at += if layout >= 2 { 28 } else { 24 };
            let points = data.get(at..at.checked_add(count.checked_mul(POINT)?)?)?;
            at += points.len();
            if !rail && count >= 2 {
                found.push(points.chunks_exact(POINT).map(point).collect::<Option<_>>()?);
            }
        }
    }
    Some(found)
}

fn point(bytes: &[u8]) -> Option<Direction> {
    let degrees = |at| Some(u32_at(bytes, at)? as i32 as f64 * 1e-7);
    // The tiles count longitudes the other way round than the game shows them.
    Some(super::direction(degrees(4)?, -degrees(0)?))
}

fn u16_at(data: &[u8], at: usize) -> Option<u16> {
    Some(u16::from_le_bytes(data.get(at..at.checked_add(2)?)?.try_into().ok()?))
}

fn u32_at(data: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_le_bytes(data.get(at..at.checked_add(4)?)?.try_into().ok()?))
}

#[cfg(test)]
mod tests {
    use super::*;
    use miniz_oxide::deflate::compress_to_vec_zlib;

    fn tile(roads: &[(u16, &[(i32, i32)])]) -> Vec<u8> {
        let mut block = Vec::new();
        for (kind, points) in roads {
            block.extend(kind.to_le_bytes());
            block.extend([0; 18]);
            block.extend((points.len() as u32).to_le_bytes());
            block.extend([0; 4]);
            for (lon, lat) in *points {
                block.extend(lon.to_le_bytes());
                block.extend(lat.to_le_bytes());
                block.extend([0; 4]);
            }
        }
        // A kind nobody reads comes first, as in the real ones.
        let mut content = vec![1, 0, 2, 0, 6, 0, 1, 0, 4, 0, 0, 0, ROADS, 0];
        content.extend((roads.len() as u16).to_le_bytes());
        content.extend((block.len() as u32).to_le_bytes());
        content.extend([1, 2, 3, 4]);
        content.extend(block);
        let mut file = MAGIC.to_le_bytes().to_vec();
        file.extend([0, 0, 0, 0, 1, 0, 0, 0]);
        file.extend(compress_to_vec_zlib(&content, 6));
        file
    }

    #[test]
    fn it_reads_the_roads_and_leaves_railways() {
        let line = [(450_000_000, 300_000_000), (450_000_000, 310_000_000)];
        let strings = ["road".to_string(), RAILWAY.to_string()];
        let found = roads(&tile(&[(0, &line), (1, &line), (0, &line[..1])]), &strings, 2).unwrap();
        assert_eq!(found.len(), 1);
        let expected = super::super::direction(31.0, -45.0);
        assert!((0..3).all(|k| (found[0][1][k] - expected[k]).abs() < 1e-9));
    }

    #[test]
    fn what_is_no_tile_or_is_cut_short_is_refused() {
        assert!(roads(b"<html>An error</html>", &[], 2).is_none());
        let mut raw = MAGIC.to_le_bytes().to_vec();
        raw.extend([0; 8]);
        raw.extend([1, 0, 1, 0, ROADS, 0, 1, 0, 28, 0, 0, 0, 0, 0]);
        assert!(roads(&raw, &[], 2).is_none());
    }

    #[test]
    fn places_fall_in_the_tiles_the_game_publishes_them_in() {
        // A face of the north, one of the equator, one of the south.
        assert_eq!(pixel_at(super::super::direction(45.0, -45.0), 1), 0);
        assert_eq!(pixel_at(super::super::direction(0.0, 0.0), 1), 4);
        assert_eq!(pixel_at(super::super::direction(-60.0, -45.0), 1), 8);
        // Four children to a tile, all the way down.
        let place = super::super::direction(24.698703, 39.537559);
        for level in 0..13 {
            assert_eq!(pixel_at(place, 2 << level) / 4, pixel_at(place, 1 << level));
        }
        assert!((tile_radians(64) * 6_361_000.0 - 101_700.0).abs() < 100.0);
    }
}
