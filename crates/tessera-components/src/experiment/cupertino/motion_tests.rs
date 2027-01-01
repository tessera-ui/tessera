use std::time::Duration;

use crate::animation::{Motion as _, test_instant};

use super::{Eased, LensLiftMotion};

fn ms(value: u64) -> tessera_ui::time::Instant {
    test_instant(value * 1_000_000)
}

#[test]
fn reversing_midway_continues_from_the_current_value_for_the_remaining_distance() {
    let mut eased = Eased::new(0.0, Duration::from_millis(200));
    eased.retarget(1.0, ms(0));
    eased.advance(ms(100));
    assert!((eased.value() - 0.5).abs() < 1.0e-3);
    eased.retarget(0.0, ms(100));
    assert!((eased.value() - 0.5).abs() < 1.0e-3, "no jump on reversal");
    assert!(eased.advance(ms(150)));
    let midway = eased.value();
    assert!(0.0 < midway && midway < 0.5);
    assert!(
        !eased.advance(ms(200)),
        "half the distance takes half the time"
    );
    assert_eq!(eased.value(), 0.0);
    assert!(eased.is_settled_at(&0.0));
}

#[test]
fn lens_lift_spring_overshoots_preserves_release_velocity_and_settles_to_rest() {
    let mut lift = LensLiftMotion::new(false);
    lift.retarget(true, ms(0));
    let mut peak_scale = 0.0f32;
    let mut t = 0u64;
    while t < 400 {
        t += 16;
        lift.advance(ms(t));
        peak_scale = peak_scale.max(lift.scale_value());
    }
    assert!(
        peak_scale > 1.03,
        "underdamped lift spring should overshoot 1.0: peak_scale={peak_scale}"
    );
    assert!((lift.value() - 1.0).abs() < 0.05);

    // Release mid-rise from rest and ensure continuity and convergence to 0.0.
    let mut mid = LensLiftMotion::new(false);
    mid.retarget(true, ms(0));
    mid.advance(ms(32));
    let before_release = mid.scale_value();
    assert!(before_release > 0.0 && before_release < 1.0);
    mid.retarget(false, ms(32));
    assert!((mid.scale_value() - before_release).abs() < 1.0e-4);
    let mut running = true;
    let mut release_t = 32u64;
    while running && release_t < 2000 {
        release_t += 16;
        running = mid.advance(ms(release_t));
    }
    assert!(!running, "lens lift must settle within 2s");
    assert_eq!(mid.value(), 0.0);
    assert_eq!(mid.scale_value(), 0.0);
}
