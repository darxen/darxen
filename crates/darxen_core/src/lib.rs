//! `darxen_core`: the data side of Darxen, independent of any renderer.
//!
//! * [`radar`]: decoding NEXRAD Level III products and turning a sweep into a
//!   renderer-neutral [`radar::RadarRaster`].
//! * [`overlay`]: reading map shapefiles and projecting them into the same
//!   radar-centred kilometre frame as the sweep.
//! * [`annotation`]: the text and colour legend displays draw over a sweep.
//! * [`animation`]: how long each frame of a loop is shown.
//! * [`geo`]: positions on the Earth ([`geo::LatLon`]).
//! * [`sites`]: every WSR-88D and TDWR radar site, and searching them.
//! * [`zip`]: ZIP code centroids.
//! * [`warnings`]: NWS storm-based warning polygons, replayed by time.
//! * [`status`]: a radar's own outage notices (FTM) and operating state (GSM).
//! * [`storms`]: the RPG's storm cells, tracks, hail, mesocyclones and TVSs.
//! * [`level2`]: NEXRAD Level II volumes' reflectivity sweeps.
//! * [`volume`]: a Level II volume resampled into a 3D grid.
//!
//! ```no_run
//! use darxen_core::{overlay, radar};
//!
//! let file = std::fs::read("KTBW_N0Q.sn")?;
//! let product = radar::parse(&file)?;
//! let raster = radar::RadarRaster::from_product(&product)?;
//!
//! let states = overlay::ParsedLayer::parse_bytes(&std::fs::read("states.shp")?)?;
//! let extent = overlay::MapExtent::Range(raster.max_range_km.into());
//! let projection = overlay::RadarProjection::new(raster.site_lat, raster.site_lon, extent)?;
//! let lines = states.project(&projection);
//! # Ok::<(), Box<dyn std::error::Error>>(())
//! ```

pub mod animation;
pub mod annotation;
pub mod geo;
pub mod level2;
pub mod overlay;
pub mod radar;
pub mod sites;
pub mod status;
pub mod storms;
pub mod volume;
pub mod warnings;
pub mod zip;
