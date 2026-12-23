//! Projected line segments bucketed by location, so that a renderer draws
//! only what is on screen.

/// Segments filed under the square cells of a uniform km grid.
///
/// Segments longer than a cell are split into pieces of at most one cell
/// (same geometry), then each piece is filed under the cell holding its
/// midpoint. Every point of a piece is therefore within half a cell of that
/// cell, so a query only needs to widen the visible rectangle by half a cell.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct SegmentGrid {
    cells: Vec<u32>,
    starts: Vec<u32>,
    coords: Vec<f32>,
}

/// The three buffers of a [`SegmentGrid`].
#[derive(Debug, Clone, Default, PartialEq)]
pub struct SegmentGridBuffers {
    /// The populated cells, ascending: `(column + 0x8000) << 16 | (row +
    /// 0x8000)`, where cell (0, 0) has its south-west corner at the radar.
    pub cells: Vec<u32>,
    /// Where each cell's coordinates start in `coords`, then its length.
    pub starts: Vec<u32>,
    /// `[x1, y1, x2, y2, …]` in km, cell by cell; within a cell in the order
    /// given, so polylines stay joined up.
    pub coords: Vec<f32>,
}

impl SegmentGrid {
    /// Files `segments` (`[x1, y1, x2, y2, …]`, km) under cells of `cell_km`.
    pub fn new(segments: &[f32], cell_km: f64) -> Self {
        assert!(cell_km > 0.0, "cell size {cell_km} km");
        let mut pieces: Vec<(u32, [f32; 4])> = Vec::with_capacity(segments.len() / 4);
        for &[x1, y1, x2, y2] in segments.as_chunks::<4>().0 {
            let (ax, ay) = (f64::from(x1), f64::from(y1));
            let (dx, dy) = (f64::from(x2) - ax, f64::from(y2) - ay);
            let n = (dx.hypot(dy) / cell_km).ceil().max(1.0);
            for i in 0..n as u32 {
                let (t0, t1) = (f64::from(i) / n, f64::from(i + 1) / n);
                let mid = (t0 + t1) / 2.0;
                let cell = pack_cell((ax + dx * mid) / cell_km, (ay + dy * mid) / cell_km);
                let at = |t: f64| ((ax + dx * t) as f32, (ay + dy * t) as f32);
                let ((px, py), (qx, qy)) = (at(t0), at(t1));
                pieces.push((cell, [px, py, qx, qy]));
            }
        }
        pieces.sort_by_key(|&(cell, _)| cell); // stable: keeps the order given

        let mut grid = SegmentGrid { coords: Vec::with_capacity(pieces.len() * 4), ..Default::default() };
        for (cell, piece) in pieces {
            if grid.cells.last() != Some(&cell) {
                grid.cells.push(cell);
                grid.starts.push(grid.coords.len() as u32);
            }
            grid.coords.extend(piece);
        }
        grid.starts.push(grid.coords.len() as u32);
        grid
    }

    /// The buffers, for a renderer to index into.
    pub fn into_buffers(self) -> SegmentGridBuffers {
        let SegmentGrid { cells, starts, coords } = self;
        SegmentGridBuffers { cells, starts, coords }
    }
}

/// The key of the cell holding (`x`, `y`), in cells from the radar.
fn pack_cell(x: f64, y: f64) -> u32 {
    let index = |v: f64| u32::from((v.floor() as i32 + 0x8000) as u16);
    index(x) << 16 | index(y)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cell(ix: i32, iy: i32) -> u32 {
        pack_cell(f64::from(ix) + 0.5, f64::from(iy) + 0.5)
    }

    #[test]
    fn segments_are_filed_by_quadrant_in_the_order_given() {
        let b = SegmentGrid::new(
            &[
                200.0, 200.0, 201.0, 201.0, // NE
                -200.0, -200.0, -201.0, -201.0, // SW
                201.0, 201.0, 203.0, 201.0, // NE again
            ],
            20.0,
        )
        .into_buffers();
        assert_eq!(b.cells, [cell(-11, -11), cell(10, 10)]);
        assert_eq!(b.starts, [0, 4, 12]);
        assert_eq!(b.coords[4..], [200.0, 200.0, 201.0, 201.0, 201.0, 201.0, 203.0, 201.0]);
    }

    #[test]
    fn long_segments_are_split_without_moving() {
        let b = SegmentGrid::new(&[-200.0, 3.0, 200.0, 3.0], 20.0).into_buffers();
        assert_eq!(b.cells, (-10..10).map(|ix| cell(ix, 0)).collect::<Vec<_>>());
        let total: f32 = b.coords.as_chunks::<4>().0.iter().map(|[x1, y1, x2, y2]| (x2 - x1).hypot(y2 - y1)).sum();
        assert!((total - 400.0).abs() < 1e-2, "{total}");
    }

    #[test]
    fn nothing_makes_an_empty_grid() {
        assert_eq!(SegmentGrid::new(&[], 20.0).into_buffers(), SegmentGridBuffers { starts: vec![0], ..Default::default() });
    }
}
