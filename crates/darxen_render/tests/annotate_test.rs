//! CPU annotation drawing: pixels change only inside the expected boxes.

use darxen_core::{
    annotation::{AnnotationBlock, AnnotationConfig, Corner, TimeDisplay, annotate, legend},
    radar::RadarRaster,
};
use darxen_render::annotate::{
    FONT_SIZE, LINE_HEIGHT, MARGIN, PADDING, Rect, block_rect, draw_annotations, legend_bar_height,
    legend_rect,
};

const W: u32 = 400;
const H: u32 = 300;
const BACKGROUND: [u8; 4] = [0x20, 0x40, 0x60, 0xFF];

fn blank(width: u32, height: u32) -> Vec<u8> {
    BACKGROUND.repeat((width * height) as usize)
}

fn changed(buffer: &[u8], width: u32) -> Vec<(u32, u32)> {
    buffer
        .as_chunks::<4>()
        .0
        .iter()
        .enumerate()
        .filter(|(_, px)| **px != BACKGROUND)
        .map(|(i, _)| (i as u32 % width, i as u32 / width))
        .collect()
}

#[test]
fn only_the_corner_and_legend_boxes_change() {
    let raster = RadarRaster::mock();
    let config = AnnotationConfig {
        time: TimeDisplay::Utc,
        ..Default::default()
    };
    let blocks = annotate(&raster.metadata, &config, None, None);
    let legend = legend(&raster.metadata, &config, &raster.palette_rgba).unwrap();
    let mut buffer = blank(W, H);
    draw_annotations(
        &mut buffer,
        W,
        H,
        &blocks,
        Some((&legend, &raster.palette_rgba)),
        1.0,
    );

    // Expected boxes from the documented metrics: Noto Sans Mono advances
    // 0.6 em (7.5 px at 12.5 px), lines are 1.3 em apart.
    let line = FONT_SIZE * LINE_HEIGHT;
    let expected_box = |block: &AnnotationBlock| {
        let chars = block.lines.iter().map(|l| l.chars().count()).max().unwrap() as f32;
        let (w, h) = (
            chars * 7.5 + 2.0 * PADDING,
            block.lines.len() as f32 * line + 2.0 * PADDING,
        );
        let (left, top) = match block.corner {
            Corner::TopLeft => (MARGIN, MARGIN),
            Corner::TopRight => (W as f32 - MARGIN - w, MARGIN),
            Corner::BottomLeft => (MARGIN, H as f32 - MARGIN - h),
            Corner::BottomRight => (W as f32 - MARGIN - w, H as f32 - MARGIN - h),
        };
        Rect {
            left,
            top,
            width: w,
            height: h,
        }
    };
    let mut rects = Vec::new();
    for block in &blocks {
        let rect = expected_box(block);
        let actual = block_rect(block, W, H, 1.0);
        for (a, b) in [
            (rect.left, actual.left),
            (rect.top, actual.top),
            (rect.width, actual.width),
            (rect.height, actual.height),
        ] {
            assert!(
                (a - b).abs() < 0.1,
                "{:?}: expected {rect:?}, laid out {actual:?}",
                block.corner
            );
        }
        rects.push(rect);
    }
    let top_left = expected_box(&blocks[0]);
    let legend_box = legend_rect(&legend, &blocks, W, H, 1.0);
    assert_eq!(legend_box.left, MARGIN);
    assert!(
        (legend_box.top - (top_left.bottom() + MARGIN)).abs() < 0.1,
        "legend below the top-left block"
    );
    assert_eq!(
        legend_bar_height(H, 1.0),
        120.0,
        "40 % of 300 px, under the 200 px maximum"
    );
    assert!(
        legend_box.bottom() < rects[2].top,
        "legend clears the bottom-left block"
    );
    rects.push(legend_box);

    let changed = changed(&buffer, W);
    assert!(changed.len() > 2000, "drew something: {} px", changed.len());
    for (x, y) in &changed {
        assert!(
            rects.iter().any(|r| r.contains_pixel(*x, *y)),
            "pixel ({x}, {y}) outside every box"
        );
    }
    for rect in &rects {
        let inside = changed
            .iter()
            .filter(|(x, y)| rect.contains_pixel(*x, *y))
            .count();
        assert!(
            inside as f32 > rect.width * rect.height * 0.8,
            "{rect:?} is mostly filled: {inside} px"
        );
    }

    // The bar shows palette colours: mock level 255 (94.5 dBZ) is white at the top.
    let bar_x = (legend_box.left + PADDING + 7.0) as u32;
    let bar_top = (legend_box.top + PADDING + line + 1.0) as u32;
    let i = ((bar_top * W + bar_x) * 4) as usize;
    assert_eq!(&buffer[i..i + 4], &[0xFD, 0xFD, 0xFD, 0xFF]);
}

#[test]
fn oversized_blocks_are_clipped() {
    let long = "VT 18:48:32Z  2:48:32 PM EDT ".repeat(10);
    let blocks: Vec<_> = [
        Corner::TopLeft,
        Corner::TopRight,
        Corner::BottomLeft,
        Corner::BottomRight,
    ]
    .into_iter()
    .map(|corner| AnnotationBlock {
        corner,
        lines: vec![long.clone(); 30],
    })
    .collect();
    let raster = RadarRaster::mock();
    let legend = legend(
        &raster.metadata,
        &AnnotationConfig::default(),
        &raster.palette_rgba,
    )
    .unwrap();
    for (w, h) in [(W, H), (10, 10), (1, 1)] {
        let mut buffer = blank(w, h);
        draw_annotations(
            &mut buffer,
            w,
            h,
            &blocks,
            Some((&legend, &raster.palette_rgba)),
            2.0,
        );
        assert_eq!(buffer.len(), (w * h * 4) as usize);
    }
}

#[test]
fn nothing_to_draw_leaves_the_frame_alone() {
    let mut buffer = blank(W, H);
    draw_annotations(&mut buffer, W, H, &[], None, 1.0);
    assert!(changed(&buffer, W).is_empty());
}
