//! Mapsforge binary map (`.map`, format versions 3-5) reader and Mapbox Vector Tile encoder,
//! std only.
//!
//! # Reading maps
//!
//! ```no_run
//! use std::path::Path;
//! use mapsforge::{MapFile, MultiMap};
//! let map = MapFile::open(Path::new("monaco.map"), None)?; // or Some("en") for English names
//! let (min_lat, min_lon, max_lat, max_lon) = map.bounds();
//! let maps = MultiMap::new(vec![map]);
//! let tile = maps.read_tile(8529, 5974, 14)?;          // Mapsforge readMapData
//! for w in &tile.ways {
//!     if let (Some(h), Some(n)) = (w.tag("highway"), w.tag("name")) { println!("{h} {n}"); }
//! }
//! # Ok::<(), std::io::Error>(())
//! ```
//!
//! * [`MapFile`]: `open(&Path, Option<&str>)`, `header()`, `bounds()`, `bbox()`,
//!   `start_position()`, `start_zoom()`, `supports_tile(x, y, z)`, `supports_full_tile`,
//!   `read_tile` / `read_named_items` / `read_poi_data(x, y, z) -> io::Result<TileData>`
//!   (Mapsforge `readMapData` / `readNamedItems` / `readPoiData`). `Send + Sync`; queries use
//!   positional reads plus a small locked index cache, so several threads can read at once.
//! * [`MultiMap`]: several files like `MultiMapDataStore` (default [`DataPolicy::ReturnAll`],
//!   which, as in Mapsforge, does not deduplicate; `Deduplicate` is available). `bounds()` is the
//!   union of all files.
//! * [`TileData`] `{ pois, ways, is_water }`, [`Way`] `{ layer, tags, rings, label_position }`
//!   (`rings` are `(lat, lon)`, outer first; one `Way` per way data block as in Mapsforge),
//!   [`Poi`] `{ lat, lon, layer, tags }`, [`Tag`] `{ key, value }`. `layer` is the OSM layer
//!   (-5..=10), not the file's `layer + 5`. The special fields become tags `name` (localized),
//!   `addr:housenumber`, `ref` (ways) and `ele` (POIs), appended after the tag-table tags.
//! * Queries behave like Mapsforge 0.25: zooms above the sub-file's base zoom read the covering
//!   base block and filter ways by the sub-tile bitmap and by a 20 m-extended tile bbox, and POIs
//!   by the tile bbox; zooms below read all covering blocks. `is_water` is the index water bit
//!   (all blocks read had it set).
//! * [`extract_localized`]: Mapsforge's `MapDataStore.extract` for multilingual names.
//!
//! # Vector tiles
//!
//! * [`mvt::TileBuilder`]`::new(x, y, z, extent, buffer)`, `.layer(name)` -> [`mvt::LayerBuilder`]
//!   with `add_point(lat, lon, props)`, `add_line(&[(lat, lon)], props)`, `add_multi_line`,
//!   `add_polygon(&[ring], props)` (and `*_tile` variants taking tile coordinates); `finish()`
//!   gives the encoded tile. Lines/polygons are clipped to the tile plus `buffer`, points to the
//!   tile itself.
//! * [`tile_to_mvt`]`(&MultiMap, x, y, z, &MvtOptions)` writes layers `water`, `areas`, `ways`,
//!   `pois`; see [`MvtOptions`] to rename/drop layers and filter ways/POIs.
//!
//! # Projection
//!
//! [`mercator`] has Mapsforge's `MercatorProjection` formulas and the slippy-map helpers
//! `lon_to_tile_x`, `lat_to_tile_y`, `tile_to_lon`, `tile_to_lat`.

mod buffer;
pub mod convert;
pub mod mercator;
pub mod multi;
pub mod mvt;
pub mod reader;

pub use convert::{MvtOptions, WayUse, tile_data_to_mvt, tile_to_mvt};
pub use mercator::BBox;
pub use multi::{DataPolicy, MultiMap};
pub use reader::{MapFile, MapHeader, Poi, SubFileInfo, Tag, TileData, Way, extract_localized, tag_value};

#[cfg(test)]
mod send_sync {
    fn assert_send_sync<T: Send + Sync>() {}
    #[test]
    fn maps_are_send_sync() {
        assert_send_sync::<super::MapFile>();
        assert_send_sync::<super::MultiMap>();
    }
}
