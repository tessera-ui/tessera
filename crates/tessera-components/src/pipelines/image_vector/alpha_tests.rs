use tessera_foundation::modifier::ModifierExt as _;
use tessera_ui::{
    Color, Dp, Modifier, State, remember, scaled_box, tessera,
    testing::{TestProbe, UiTest},
};

use crate::{
    alignment::Alignment,
    boxed::boxed,
    image::{ImageData, image},
    modifier::ModifierExt as _,
};

#[derive(Clone, Copy, Default, PartialEq)]
struct FixtureHandles {
    inverted: Option<State<bool>>,
    count: Option<State<usize>>,
    size: Option<State<f64>>,
}

#[tessera]
fn fixture(probe: TestProbe<FixtureHandles>) {
    let inverted = remember(|| false);
    let count = remember(|| 65_usize);
    let size = remember(|| 8.0);
    probe.set(FixtureHandles {
        inverted: Some(inverted),
        count: Some(count),
        size: Some(size),
    });
    let translucent = remember(|| {
        crate::image_vector::decode_vector(b"<svg xmlns='http://www.w3.org/2000/svg' width='32' height='32'><rect width='32' height='32' fill='#ff0000' fill-opacity='.5'/></svg>".as_slice()).expect("Inline translucent vector")
    });
    let opaque = remember(|| {
        crate::image_vector::decode_vector(b"<svg xmlns='http://www.w3.org/2000/svg' width='32' height='32'><rect width='32' height='32' fill='#ff0000'/></svg>".as_slice()).expect("Inline opaque vector")
    });
    boxed()
        .alignment(Alignment::TopStart)
        .modifier(Modifier::new().fill_max_size().background(Color::WHITE))
        .children(move || {
            image()
                .painter(ImageData::from_rgba(vec![255, 0, 0, 128], 1, 1))
                .modifier(
                    Modifier::new()
                        .offset(Dp(8.0), Dp(8.0))
                        .size(Dp(32.0), Dp(32.0)),
                );
            image().painter(translucent.get()).modifier(
                Modifier::new()
                    .offset(Dp(48.0), Dp(8.0))
                    .size(Dp(32.0), Dp(32.0)),
            );
            for index in 0..count.get() {
                let painter = if (index % 2 == 0) ^ inverted.get() {
                    opaque.get()
                } else {
                    translucent.get()
                };
                image().painter(painter).modifier(
                    Modifier::new()
                        .offset(
                            Dp(8.0 + (index % 13) as f64 * 12.0),
                            Dp(56.0 + (index / 13) as f64 * 12.0),
                        )
                        .required_size(Dp(size.get()), Dp(size.get())),
                );
            }
            image().painter(opaque.get()).modifier(
                Modifier::new()
                    .offset(Dp(88.0), Dp(8.0))
                    .size(Dp(32.0), Dp(32.0))
                    .alpha(0.5),
            );
            image().painter(translucent.get()).modifier(
                Modifier::new()
                    .offset(Dp(128.0), Dp(8.0))
                    .size(Dp(32.0), Dp(32.0))
                    .alpha(0.5),
            );
        });
}

#[test]
#[ignore = "requires a native GPU adapter for real raster/vector alpha comparison"]
fn vector_images_preserve_alpha_when_content_changes() {
    crate::test_utils::run_isolated_test(
        "pipelines::image_vector::alpha_tests::vector_images_preserve_alpha_when_content_changes",
        || {
            for samples in [1, 4] {
                let probe = TestProbe::default();
                let observed = probe.clone();
                let mut renderer = UiTest::new()
                    .viewport(176, 128)
                    .samples(samples)
                    .rendered(crate::TesseraComponents)
                    .render_every_frame()
                    .content(move || fixture(probe.clone()));
                renderer.frames(4);
                let initial = renderer.read_pixels();
                for (x, expected) in [
                    (24, [255_u8, 187, 187]),
                    (64, [255, 187, 187]),
                    (104, [255, 188, 188]),
                    (144, [255, 225, 225]),
                ] {
                    let actual: [u8; 3] = initial[(24 * 176 + x) * 4..][..3].try_into().unwrap();
                    assert!(
                        actual
                            .into_iter()
                            .zip(expected)
                            .all(|(a, b)| a.abs_diff(b) <= 1),
                        "MSAA{samples} pixel{x}: {actual:?}, expected {expected:?}"
                    );
                }
                renderer.frames(3);
                assert_eq!(
                    renderer.read_pixels(),
                    initial,
                    "Unchanged images must keep the same pixels"
                );
                for inverted in [true, false] {
                    observed.get().inverted.unwrap().set(inverted);
                    renderer.frames(1);
                    let pixels = renderer.read_pixels();
                    for index in 0..65 {
                        let x = 12 + (index % 13) * 12;
                        let y = 60 + (index / 13) * 12;
                        let pixel = &pixels[(y * 176 + x) * 4..][..4];
                        let expected = if (index % 2 == 0) ^ inverted {
                            [255_u8, 0, 0, 255]
                        } else {
                            [255_u8, 187, 187, 255]
                        };
                        assert!(
                            pixel
                                .iter()
                                .zip(expected)
                                .all(|(&actual, expected)| actual.abs_diff(expected) <= 1),
                            "MSAA{samples} vector {index} after inversion {inverted}: {pixel:?}"
                        );
                    }
                }
                observed.get().count.unwrap().set(1);
                renderer.frames(1);
                let shrunk = renderer.read_pixels();
                assert_eq!(&shrunk[(108 * 176 + 156) * 4..][..4], &[255, 255, 255, 255]);
                observed.get().count.unwrap().set(65);
                renderer.frames(1);
                assert_eq!(renderer.read_pixels(), initial);

                let texture_bytes = |renderer: &UiTest| {
                    renderer.resource_snapshot().unwrap()["texture_bytes"]
                        .as_u64()
                        .unwrap()
                };
                let baseline = texture_bytes(&renderer);
                let size = observed.get().size.unwrap();
                for index in 0..24 {
                    size.set(512.0 + index as f64 * 16.0);
                    renderer.frames(3);
                }
                size.set(8.0);
                // Let the scratch pool's 60-frame retention expire while staying
                // well within RETAINED_FRAMES so this checks vector atlas memory.
                renderer.frames(64);
                assert_eq!(renderer.read_pixels(), initial);
                assert!(texture_bytes(&renderer) <= baseline + super::pipeline::ATLAS_CACHE_BYTES);
                renderer.frames(super::pipeline::RETAINED_FRAMES as u32);
                assert!(texture_bytes(&renderer) <= baseline);
            }
        },
    );
}

#[tessera]
fn fractional_origin_sharpness_fixture() {
    let bar = remember(|| {
        crate::image_vector::decode_vector(
            b"<svg xmlns='http://www.w3.org/2000/svg' width='24' height='24'><rect x='4' y='11' width='16' height='2' fill='#000000'/></svg>"
                .as_slice(),
        )
        .expect("Inline bar vector")
    });
    boxed()
        .alignment(Alignment::TopStart)
        .modifier(Modifier::new().fill_max_size().background(Color::WHITE))
        .children(move || {
            scaled_box(1.5).child(move || {
                image().painter(bar.get()).modifier(
                    Modifier::new()
                        .offset(Dp(7.0), Dp(7.0))
                        .size(Dp(16.0), Dp(16.0)),
                );
            });
        });
}

#[test]
#[ignore = "requires a native GPU adapter for vector sharpness verification"]
fn unrotated_vector_images_snap_to_physical_pixels_without_bilinear_blur() {
    let mut renderer = UiTest::new()
        .viewport(64, 64)
        .rendered(crate::TesseraComponents)
        .content(fractional_origin_sharpness_fixture);
    renderer.frames(2);
    let pixels = renderer.read_pixels();
    // 10.5 rounds to 11, so the 2px horizontal bar (y=11..13 in the 24x24 SVG)
    // lands on exact physical rows y=22 and y=23 with crisp white neighbors.
    let sample_luma = |x: usize, y: usize| -> u8 {
        let idx = (y * 64 + x) * 4;
        pixels[idx]
    };
    assert_eq!(
        sample_luma(22, 21),
        255,
        "row above bar must stay crisp white"
    );
    assert_eq!(
        sample_luma(22, 22),
        0,
        "first bar row must stay solid black"
    );
    assert_eq!(
        sample_luma(22, 23),
        0,
        "second bar row must stay solid black"
    );
    assert_eq!(
        sample_luma(22, 24),
        255,
        "row below bar must stay crisp white"
    );
}
