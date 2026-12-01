//! Animated GIF encoding: round-trips through the `gif` decoder.

use std::{path::Path, time::Duration};

use darxen_core::radar::RadarRaster;
use darxen_render::{
    FrameOptions, RenderError, Renderer,
    animation::{AnimationEncoder, GifEncoder, encoder_for, render_animation},
};

const SIDE: usize = 64;

/// A grey map with a red square at (`x`, 10), 8 px wide, and a blue marker.
fn frame(x: usize) -> Vec<u8> {
    let mut rgba = [0x30, 0x30, 0x30, 0xFF].repeat(SIDE * SIDE);
    let mut set =
        |px: usize, py: usize, c: [u8; 4]| rgba[(py * SIDE + px) * 4..][..4].copy_from_slice(&c);
    for y in 10..18 {
        for dx in 0..8 {
            set(x + dx, y, [0xE0, 0x10, 0x10, 0xFF]);
        }
    }
    set(50, 50, [0x10, 0x10, 0xE0, 0xFF]);
    rgba
}

struct Decoded {
    frames: Vec<gif::Frame<'static>>,
    palette: Vec<u8>,
    repeat: gif::Repeat,
}

fn decode(bytes: &[u8]) -> Decoded {
    let mut options = gif::DecodeOptions::new();
    options.set_color_output(gif::ColorOutput::Indexed);
    let mut decoder = options.read_info(bytes).unwrap();
    let palette = decoder.global_palette().unwrap().to_vec();
    let mut frames = Vec::new();
    while let Some(frame) = decoder.read_next_frame().unwrap() {
        frames.push(frame.clone());
    }
    Decoded {
        frames,
        palette,
        repeat: decoder.repeat(),
    }
}

/// Composes indexed frames onto a canvas (disposal Keep, index 0 transparent).
fn compose(decoded: &Decoded, side: usize) -> Vec<Vec<[u8; 3]>> {
    let mut canvas = vec![[0u8; 3]; side * side];
    let mut out = Vec::new();
    for f in &decoded.frames {
        for row in 0..usize::from(f.height) {
            for col in 0..usize::from(f.width) {
                let index = f.buffer[row * usize::from(f.width) + col];
                if Some(index) == f.transparent {
                    continue;
                }
                let p = &decoded.palette[usize::from(index) * 3..][..3];
                canvas[(usize::from(f.top) + row) * side + usize::from(f.left) + col] =
                    [p[0], p[1], p[2]];
            }
        }
        out.push(canvas.clone());
    }
    out
}

#[test]
fn three_frames_round_trip() {
    let inputs = [frame(4), frame(12), frame(12)];
    let mut encoder = GifEncoder::new(Vec::new(), SIDE as u32, SIDE as u32, &inputs[..]).unwrap();
    assert_eq!(
        encoder.palette_len(),
        4,
        "transparent + grey, red, blue: exact colours"
    );
    let delays = [250, 250, 1500].map(Duration::from_millis);
    for (rgba, delay) in inputs.iter().zip(delays) {
        encoder.add_frame(rgba, delay).unwrap();
    }
    let decoded = decode(&encoder.into_inner().unwrap());

    assert_eq!(decoded.frames.len(), 3);
    assert_eq!(
        decoded.frames.iter().map(|f| f.delay).collect::<Vec<_>>(),
        [25, 25, 150]
    );
    assert_eq!(decoded.repeat, gif::Repeat::Infinite);
    assert!(decoded.palette.len() / 3 <= 256);

    let first = &decoded.frames[0];
    assert_eq!(
        (first.left, first.top, first.width, first.height),
        (0, 0, 64, 64)
    );
    // The square moved from x 4..12 to 12..20: only x 4..20, y 10..18 changed.
    let second = &decoded.frames[1];
    assert_eq!(
        (second.left, second.top, second.width, second.height),
        (4, 10, 16, 8)
    );
    // Nothing changed: a 1 × 1 transparent placeholder carries the delay.
    let third = &decoded.frames[2];
    assert_eq!((third.width, third.height), (1, 1));
    assert_eq!(third.buffer[0], third.transparent.unwrap());

    for (composed, input) in compose(&decoded, SIDE).iter().zip(&inputs) {
        for (got, want) in composed.iter().zip(input.as_chunks::<4>().0) {
            for c in 0..3 {
                assert!(got[c].abs_diff(want[c]) <= 2, "{got:?} vs {want:?}");
            }
        }
    }
}

#[test]
fn many_colours_still_compose_closely() {
    // A smooth 64 × 64-step gradient (4096 colours) tiled over a frame-sized
    // canvas: more than 255 colours, so NeuQuant takes over.
    const BIG: usize = 512;
    let gradient: Vec<u8> = (0..BIG * BIG)
        .flat_map(|i| [(i % 64 * 4) as u8, (i / BIG % 64 * 4) as u8, 0x80, 0xFF])
        .collect();
    let mut encoder = GifEncoder::new(
        Vec::new(),
        BIG as u32,
        BIG as u32,
        std::slice::from_ref(&gradient),
    )
    .unwrap();
    assert!(encoder.palette_len() <= 256);
    encoder
        .add_frame(&gradient, Duration::from_millis(100))
        .unwrap();
    let decoded = decode(&encoder.into_inner().unwrap());
    let composed = &compose(&decoded, BIG)[0];
    let errors: Vec<u32> = composed
        .iter()
        .zip(gradient.as_chunks::<4>().0)
        .map(|(got, want)| {
            (0..3)
                .map(|c| u32::from(got[c].abs_diff(want[c])))
                .max()
                .unwrap()
        })
        .collect();
    let mean = errors.iter().sum::<u32>() as f32 / errors.len() as f32;
    let worst = *errors.iter().max().unwrap();
    // 255 undithered colours for 4096: close on average, never wildly off.
    assert!(mean <= 8.0 && worst <= 48, "mean {mean}, worst {worst}");
}

#[test]
fn unsupported_extensions_are_errors() {
    for name in ["loop.png", "loop.mp4", "loop"] {
        let err = encoder_for(Path::new(name), 8, 8, &[]).err().unwrap();
        let RenderError::Encode(message) = err else {
            panic!("{err}")
        };
        assert!(message.contains(".gif"), "{message}");
    }
    assert!(
        GifEncoder::new(Vec::new(), 70_000, 8, &[]).is_err(),
        "too wide for GIF"
    );
}

#[test]
fn renders_the_mock_sweep_as_a_loop() {
    let renderer = match Renderer::new() {
        Ok(renderer) => renderer,
        Err(RenderError::NoAdapter(e)) => {
            eprintln!("skipping: no GPU adapter ({e})");
            return;
        }
        Err(e) => panic!("{e}"),
    };
    let dir = std::env::temp_dir().join(format!("darxen-anim-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let output = dir.join("mock.gif");
    let mut decorated = Vec::new();
    let report = render_animation(
        &renderer,
        &output,
        2,
        |_| Ok(RadarRaster::mock()),
        &[],
        &FrameOptions::new(96, 96),
        &[Duration::from_millis(250), Duration::from_millis(1500)],
        |_, _| Vec::new(),
        |i, raster, rgba| {
            decorated.push(i);
            assert_eq!(raster.site_id, "MOCK");
            rgba[..4].copy_from_slice(&[255, 255, 255, 255]);
        },
    )
    .unwrap();
    assert_eq!(report.frames, 2);
    assert!(report.palette_len.unwrap() <= 256);
    assert_eq!(
        decorated,
        [0, 1, 0, 1],
        "palette sample pass, then the encode pass"
    );

    let decoded = decode(&std::fs::read(&output).unwrap());
    assert_eq!(decoded.frames.len(), 2);
    assert_eq!(
        (decoded.frames[1].width, decoded.frames[1].height),
        (1, 1),
        "identical frames"
    );
    assert_eq!(
        decoded.frames.iter().map(|f| f.delay).collect::<Vec<_>>(),
        [25, 150]
    );
    std::fs::remove_dir_all(&dir).unwrap();
}
