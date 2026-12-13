//! Web-Mercator helpers, the same formulas as Mapsforge's `MercatorProjection`.
//!
//! "Pixel" coordinates are absolute pixels of the whole world map at a zoom level, `tile_size << zoom`
//! pixels wide; tile numbers are `pixel / tile_size`.

use std::f64::consts::PI;

/// Largest latitude Web Mercator can show.
pub const LATITUDE_MAX: f64 = 85.05112877980659;
/// Smallest latitude Web Mercator can show.
pub const LATITUDE_MIN: f64 = -LATITUDE_MAX;
/// Mapsforge's tile size for index calculations.
pub const DEFAULT_TILE_SIZE: u32 = 256;

/// Width (and height) of the world map in pixels.
pub fn map_size(zoom: u8, tile_size: u32) -> u64 {
    (tile_size as u64) << zoom
}

pub fn longitude_to_pixel_x(lon: f64, zoom: u8, tile_size: u32) -> f64 {
    (lon + 180.0) / 360.0 * map_size(zoom, tile_size) as f64
}

/// Clamped to `[0, map_size]` like Mapsforge.
pub fn latitude_to_pixel_y(lat: f64, zoom: u8, tile_size: u32) -> f64 {
    let ms = map_size(zoom, tile_size) as f64;
    let s = lat.to_radians().sin();
    let y = (0.5 - ((1.0 + s) / (1.0 - s)).ln() / (4.0 * PI)) * ms;
    y.clamp(0.0, ms)
}

/// Unclamped variant of [`latitude_to_pixel_y`] (finite for |lat| < 90).
pub fn latitude_to_pixel_y_unclamped(lat: f64, zoom: u8, tile_size: u32) -> f64 {
    let ms = map_size(zoom, tile_size) as f64;
    let s = lat.to_radians().sin();
    (0.5 - ((1.0 + s) / (1.0 - s)).ln() / (4.0 * PI)) * ms
}

pub fn pixel_x_to_longitude(px: f64, zoom: u8, tile_size: u32) -> f64 {
    let ms = map_size(zoom, tile_size) as f64;
    360.0 * ((px / ms) - 0.5)
}

pub fn pixel_y_to_latitude(py: f64, zoom: u8, tile_size: u32) -> f64 {
    let ms = map_size(zoom, tile_size) as f64;
    let y = 0.5 - (py / ms);
    90.0 - 360.0 * (-y * (2.0 * PI)).exp().atan() / PI
}

fn pixel_to_tile(p: f64, zoom: u8, tile_size: u32) -> u32 {
    let max = ((1u64 << zoom) - 1) as f64;
    (p / tile_size as f64).max(0.0).min(max) as u32
}

/// Tile column containing a longitude (clamped to the world).
pub fn longitude_to_tile_x(lon: f64, zoom: u8) -> u32 {
    pixel_to_tile(longitude_to_pixel_x(lon, zoom, DEFAULT_TILE_SIZE), zoom, DEFAULT_TILE_SIZE)
}

/// Tile row containing a latitude (clamped to the world).
pub fn latitude_to_tile_y(lat: f64, zoom: u8) -> u32 {
    pixel_to_tile(latitude_to_pixel_y(lat, zoom, DEFAULT_TILE_SIZE), zoom, DEFAULT_TILE_SIZE)
}

/// Longitude of the west edge of a tile column.
pub fn tile_x_to_longitude(x: i64, zoom: u8) -> f64 {
    pixel_x_to_longitude((x * DEFAULT_TILE_SIZE as i64) as f64, zoom, DEFAULT_TILE_SIZE)
}

/// Latitude of the north edge of a tile row.
pub fn tile_y_to_latitude(y: i64, zoom: u8) -> f64 {
    pixel_y_to_latitude((y * DEFAULT_TILE_SIZE as i64) as f64, zoom, DEFAULT_TILE_SIZE)
}

/// Same as [`longitude_to_tile_x`].
pub fn lon_to_tile_x(lon: f64, z: u8) -> u32 {
    longitude_to_tile_x(lon, z)
}

/// Same as [`latitude_to_tile_y`].
pub fn lat_to_tile_y(lat: f64, z: u8) -> u32 {
    latitude_to_tile_y(lat, z)
}

/// Longitude at a fractional tile x (e.g. `x + 0.5` is the tile's center column).
pub fn tile_to_lon(x: f64, z: u8) -> f64 {
    x / (1u64 << z) as f64 * 360.0 - 180.0
}

/// Latitude at a fractional tile y.
pub fn tile_to_lat(y: f64, z: u8) -> f64 {
    let n = PI - 2.0 * PI * y / (1u64 << z) as f64;
    n.sinh().atan().to_degrees()
}

/// Fractional tile x of a longitude (no clamping).
pub fn lon_to_tile_xf(lon: f64, z: u8) -> f64 {
    (lon + 180.0) / 360.0 * (1u64 << z) as f64
}

/// Fractional tile y of a latitude (no clamping).
pub fn lat_to_tile_yf(lat: f64, z: u8) -> f64 {
    latitude_to_pixel_y_unclamped(lat, z, 1)
}

/// A geographic bounding box in degrees.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct BBox {
    pub min_lat: f64,
    pub min_lon: f64,
    pub max_lat: f64,
    pub max_lon: f64,
}

impl BBox {
    pub fn new(min_lat: f64, min_lon: f64, max_lat: f64, max_lon: f64) -> Self {
        BBox { min_lat, min_lon, max_lat, max_lon }
    }

    /// Bounding box of a tile, as Mapsforge's `Tile.getBoundingBox()`.
    pub fn of_tile(x: u32, y: u32, z: u8) -> Self {
        let (x, y) = (x as i64, y as i64);
        let min_lat = tile_y_to_latitude(y + 1, z).max(LATITUDE_MIN);
        let min_lon = tile_x_to_longitude(x, z).max(-180.0);
        let max_lat = tile_y_to_latitude(y, z).min(LATITUDE_MAX);
        let mut max_lon = tile_x_to_longitude(x + 1, z).min(180.0);
        if max_lon == -180.0 {
            max_lon = 180.0;
        }
        BBox { min_lat, min_lon, max_lat, max_lon }
    }

    pub fn contains(&self, lat: f64, lon: f64) -> bool {
        self.min_lat <= lat && self.max_lat >= lat && self.min_lon <= lon && self.max_lon >= lon
    }

    pub fn intersects(&self, o: &BBox) -> bool {
        self.max_lat >= o.min_lat && self.max_lon >= o.min_lon && self.min_lat <= o.max_lat && self.min_lon <= o.max_lon
    }

    /// Whether `o` lies completely inside.
    pub fn contains_bbox(&self, o: &BBox) -> bool {
        self.contains(o.max_lat, o.max_lon)
            && self.contains(o.min_lat, o.min_lon)
            && self.contains(o.max_lat, o.min_lon)
            && self.contains(o.min_lat, o.max_lon)
    }

    pub fn union(&self, o: &BBox) -> BBox {
        BBox {
            min_lat: self.min_lat.min(o.min_lat),
            min_lon: self.min_lon.min(o.min_lon),
            max_lat: self.max_lat.max(o.max_lat),
            max_lon: self.max_lon.max(o.max_lon),
        }
    }

    pub fn center(&self) -> (f64, f64) {
        (
            self.min_lat + (self.max_lat - self.min_lat) / 2.0,
            self.min_lon + (self.max_lon - self.min_lon) / 2.0,
        )
    }

    /// Grown by `meters` on every side (Mapsforge `extendMeters`).
    pub fn extend_meters(&self, meters: i32) -> BBox {
        if meters == 0 {
            return *self;
        }
        const R: f64 = 6378137.0;
        let m = meters as f64;
        let v = (m * 360.0) / (2.0 * PI * R);
        let lat = self.min_lat.abs().max(self.max_lat.abs());
        let h = (m * 360.0) / (2.0 * PI * R * lat.to_radians().cos());
        BBox {
            min_lat: (self.min_lat - v).max(LATITUDE_MIN),
            min_lon: (self.min_lon - h).max(-180.0),
            max_lat: (self.max_lat + v).min(LATITUDE_MAX),
            max_lon: (self.max_lon + h).min(180.0),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn roundtrip() {
        let (lat, lon) = (43.7384, 7.4246);
        for z in [0u8, 5, 12, 18, 21] {
            let px = longitude_to_pixel_x(lon, z, 256);
            let py = latitude_to_pixel_y(lat, z, 256);
            assert!((pixel_x_to_longitude(px, z, 256) - lon).abs() < 1e-9);
            assert!((pixel_y_to_latitude(py, z, 256) - lat).abs() < 1e-9);
        }
        assert_eq!(longitude_to_tile_x(7.4246, 14), 8529);
        assert_eq!(latitude_to_tile_y(43.7384, 14), 5974);
        assert_eq!(lat_to_tile_y(43.7384, 14), 5974);
        assert!((tile_to_lat(lat_to_tile_yf(43.7384, 14), 14) - 43.7384).abs() < 1e-9);
        assert!((tile_to_lon(lon_to_tile_xf(7.4246, 14), 14) - 7.4246).abs() < 1e-9);
        assert_eq!(longitude_to_tile_x(180.0, 3), 7);
        let b = BBox::of_tile(0, 0, 0);
        assert_eq!(b.min_lon, -180.0);
        assert_eq!(b.max_lon, 180.0);
        assert!((b.max_lat - LATITUDE_MAX).abs() < 1e-9);
    }
}
