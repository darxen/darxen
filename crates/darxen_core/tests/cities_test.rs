use std::io::Cursor;

use darxen_core::overlay::{
    clean_city_name, parse_cities_bytes, project_cities, CityPoint, MapExtent, OverlayError, RadarProjection,
};
use shapefile::{
    dbase::{FieldName, FieldValue, Record, TableWriterBuilder},
    Point, ShapeWriter, Writer,
};

/// KTBW (Tampa Bay).
const KTBW: (f64, f64) = (27.705, -82.402);

fn ktbw(max_range_km: f64) -> RadarProjection {
    RadarProjection::new(KTBW.0, KTBW.1, MapExtent::Range(max_range_km)).unwrap()
}

/// Parses a `.shp` + `.dbf` pair and projects it around `p`.
fn project_bytes(shp: &[u8], dbf: &[u8], p: &RadarProjection) -> Result<Vec<CityPoint>, OverlayError> {
    Ok(project_cities(&parse_cities_bytes(shp, dbf)?, p))
}

/// (name, population, lon, lat); `population: None` writes a table without
/// a population column.
fn write_cities(rows: &[(&str, Option<f64>, f64, f64)]) -> (Vec<u8>, Vec<u8>) {
    let with_population = rows.iter().any(|r| r.1.is_some());
    let mut shp = Cursor::new(Vec::new());
    let mut dbf = Cursor::new(Vec::new());
    {
        let mut table = TableWriterBuilder::new()
            .add_character_field(FieldName::try_from("NAME").unwrap(), 64);
        if with_population {
            table = table.add_numeric_field(FieldName::try_from("POP_2010").unwrap(), 20, 0);
        }
        let mut writer = Writer::new(ShapeWriter::new(&mut shp), table.build_with_dest(&mut dbf));
        for &(name, population, lon, lat) in rows {
            let mut record = Record::default();
            record.insert("NAME".into(), FieldValue::Character(Some(name.into())));
            if with_population {
                record.insert("POP_2010".into(), FieldValue::Numeric(population));
            }
            writer.write_shape_and_record(&Point::new(lon, lat), &record).unwrap();
        }
    }
    (shp.into_inner(), dbf.into_inner())
}

#[test]
fn cities_are_projected_with_the_shared_projection() {
    let p = ktbw(460.0);
    let (shp, dbf) = write_cities(&[("Tampa_1", Some(335_709.0), -82.4584279, 27.9475216)]);
    let cities = project_bytes(&shp, &dbf, &p).unwrap();

    let (x, y) = p.project(-82.4584279, 27.9475216);
    assert_eq!(
        cities,
        vec![CityPoint { name: "Tampa".into(), dx_km: x as f32, dy_km: y as f32, population: 335_709 }]
    );
    assert!(x < 0.0 && y > 0.0, "downtown Tampa is NNW of the radar at Ruskin");
    assert!((x.hypot(y) - 27.4).abs() < 1.0, "~27 km, got {}", x.hypot(y));
}

#[test]
fn points_beyond_max_range_are_culled() {
    let (shp, dbf) = write_cities(&[
        ("Orlando", Some(238_300.0), -81.3792365, 28.5383355), // ~137 km
        ("Miami_1", Some(399_457.0), -80.1936589, 25.7742658), // ~308 km
        ("Atlanta", Some(420_003.0), -84.3879824, 33.7489954), // ~700 km
    ]);
    let near = project_bytes(&shp, &dbf, &ktbw(200.0)).unwrap();
    assert_eq!(near.iter().map(|c| c.name.as_str()).collect::<Vec<_>>(), ["Orlando"]);

    let wide = project_bytes(&shp, &dbf, &ktbw(460.0)).unwrap();
    assert_eq!(wide.len(), 2);
    for c in &wide {
        assert!(f64::from(c.dx_km).hypot(f64::from(c.dy_km)) <= 460.0);
    }
}

#[test]
fn results_are_ordered_by_population_then_name() {
    let (shp, dbf) = write_cities(&[
        ("Brandon", Some(103_483.0), -82.2859, 27.9378),
        ("Tampa_1", Some(335_709.0), -82.4584, 27.9475),
        ("Ruskin", Some(17_208.0), -82.4331, 27.7209),
        ("Apollo Beach", Some(14_055.0), -82.4076, 27.7731),
        ("Zephyrhills", Some(14_055.0), -82.1812, 28.2336),
    ]);
    let names: Vec<_> = project_bytes(&shp, &dbf, &ktbw(460.0))
        .unwrap()
        .into_iter()
        .map(|c| c.name)
        .collect();
    assert_eq!(names, ["Tampa", "Brandon", "Ruskin", "Apollo Beach", "Zephyrhills"]);
}

#[test]
fn missing_population_column_or_value_reads_as_zero() {
    let (shp, dbf) = write_cities(&[("Ruskin", None, -82.4331, 27.7209)]);
    assert_eq!(project_bytes(&shp, &dbf, &ktbw(460.0)).unwrap()[0].population, 0);
}

#[test]
fn table_without_a_name_column_is_an_error() {
    let mut shp = Cursor::new(Vec::new());
    let mut dbf = Cursor::new(Vec::new());
    {
        let table = TableWriterBuilder::new()
            .add_numeric_field(FieldName::try_from("POP_2010").unwrap(), 20, 0)
            .build_with_dest(&mut dbf);
        let mut writer = Writer::new(ShapeWriter::new(&mut shp), table);
        let mut record = Record::default();
        record.insert("POP_2010".into(), FieldValue::Numeric(Some(1.0)));
        writer.write_shape_and_record(&Point::new(-82.4, 27.7), &record).unwrap();
    }
    assert!(matches!(
        project_bytes(shp.get_ref(), dbf.get_ref(), &ktbw(460.0)),
        Err(OverlayError::MissingField("NAME"))
    ));
}

/// NOAA's AWIPS cities.dbf pads fields with NUL bytes instead of spaces.
/// Builds such a table by hand to make sure it still parses.
#[test]
fn nul_padded_noaa_style_dbf_is_read() {
    let (shp, _) = write_cities(&[("x", Some(1.0), -82.4584, 27.9475)]);
    let fields: [(&str, u8, u8); 2] = [("NAME", b'C', 64), ("POP_2010", b'N', 20)];
    let record_len = 1 + fields.iter().map(|f| usize::from(f.2)).sum::<usize>();
    let header_len = 32 + 32 * fields.len() + 1;

    let mut dbf = vec![0u8; 32];
    dbf[0] = 0x03; // dBASE III
    dbf[1..4].copy_from_slice(&[126, 11, 9]); // last update: 2026-11-09
    dbf[4..8].copy_from_slice(&1u32.to_le_bytes());
    dbf[8..10].copy_from_slice(&(header_len as u16).to_le_bytes());
    dbf[10..12].copy_from_slice(&(record_len as u16).to_le_bytes());
    for (name, kind, len) in fields {
        let mut d = [0u8; 32];
        d[..name.len()].copy_from_slice(name.as_bytes());
        d[11] = kind;
        d[16] = len;
        dbf.extend_from_slice(&d);
    }
    dbf.push(0x0D);
    let mut row = vec![0u8; record_len];
    row[0] = b' ';
    row[1..8].copy_from_slice(b"Tampa_1");
    row[65..82].copy_from_slice(b"335709.0000000000");
    dbf.extend_from_slice(&row);
    dbf.push(0x1A);

    let cities = project_bytes(&shp, &dbf, &ktbw(460.0)).unwrap();
    assert_eq!(cities[0].name, "Tampa");
    assert_eq!(cities[0].population, 335_709);
}

#[test]
fn noaa_disambiguation_suffix_is_removed() {
    assert_eq!(clean_city_name("Jacksonville_9"), "Jacksonville");
    assert_eq!(clean_city_name("  Miami_1  "), "Miami");
    assert_eq!(clean_city_name("Orlando"), "Orlando");
    assert_eq!(clean_city_name("Lake_Wales"), "Lake_Wales", "only numeric suffixes");
    assert_eq!(clean_city_name("Area_51x"), "Area_51x");
}

#[test]
fn parsed_cities_are_cleaned_sorted_and_reprojected_per_site() {
    let (shp, dbf) = write_cities(&[
        ("Orlando_2", Some(238_300.0), -81.379, 28.538),
        ("Tampa_1", Some(335_709.0), -82.458, 27.948),
        ("Albany", Some(97_856.0), -73.756, 42.653),
        ("", Some(1e6), -82.0, 28.0),
    ]);
    let parsed = parse_cities_bytes(&shp, &dbf).unwrap();
    let names: Vec<_> = parsed.iter().map(|c| c.name.as_str()).collect();
    assert_eq!(names, ["Tampa", "Orlando", "Albany"], "cleaned, unnamed dropped, by population");
    assert_eq!((parsed[0].lon_deg, parsed[0].lat_deg), (-82.458, 27.948));

    // Same parsed table, two sites; each matches parsing from scratch.
    let tampa = project_cities(&parsed, &ktbw(460.0));
    assert_eq!(tampa, project_bytes(&shp, &dbf, &ktbw(460.0)).unwrap());
    assert_eq!(tampa.iter().map(|c| c.name.as_str()).collect::<Vec<_>>(), ["Tampa", "Orlando"]);
    let kenx = RadarProjection::new(42.586, -74.064, MapExtent::Range(230.0)).unwrap();
    let albany = project_cities(&parsed, &kenx);
    assert_eq!(albany.iter().map(|c| c.name.as_str()).collect::<Vec<_>>(), ["Albany"]);
}
