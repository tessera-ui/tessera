use std::{env, process::Command};

use tessera_ui::State;

use crate::md3::{
    bottom_sheet::BottomSheetController, dialog::DialogController, side_sheet::SideSheetController,
};

#[derive(Clone, Copy, PartialEq)]
pub(crate) enum OverlayController {
    Dialog(State<DialogController>),
    Bottom(State<BottomSheetController>),
    Side(State<SideSheetController>),
}

impl OverlayController {
    pub(crate) fn get(self) -> bool {
        match self {
            Self::Dialog(controller) => controller.with(DialogController::is_open),
            Self::Bottom(controller) => controller.with(BottomSheetController::is_open),
            Self::Side(controller) => controller.with(SideSheetController::is_open),
        }
    }

    pub(crate) fn set(self, open: bool) {
        match self {
            Self::Dialog(controller) => controller.with_mut(|controller| {
                if open {
                    controller.open()
                } else {
                    controller.close()
                }
            }),
            Self::Bottom(controller) => controller.with_mut(|controller| {
                if open {
                    controller.open()
                } else {
                    controller.close()
                }
            }),
            Self::Side(controller) => controller.with_mut(|controller| {
                if open {
                    controller.open()
                } else {
                    controller.close()
                }
            }),
        }
    }
}

pub(crate) fn pixel_near(before: &[u8], after: &[u8]) -> bool {
    let linearized = |channel: u8| {
        let normalized = f64::from(channel) / 255.0;
        if normalized <= 0.040_449_936 {
            normalized / 12.92 * 100.0
        } else {
            ((normalized + 0.055) / 1.055).powf(2.4) * 100.0
        }
    };

    // Compare rounding in encoded and linear light; atlas coverage adds a step.
    let opaque = before.get(3).is_none_or(|a| *a == 255) && after.get(3).is_none_or(|a| *a == 255);
    let tolerance = if opaque { 1 } else { 2 };
    before
        .iter()
        .zip(after)
        .enumerate()
        .all(|(channel, (a, b))| {
            a.abs_diff(*b) <= tolerance
                || channel < 3 && (linearized(*a) - linearized(*b)).abs() <= 100.0 / 255.0
        })
}

pub(crate) fn assert_pixels_near(before: &[u8], after: &[u8], width: usize) {
    assert_eq!(before.len(), after.len());
    for (index, (before, after)) in before
        .as_chunks::<4>()
        .0
        .iter()
        .zip(after.as_chunks::<4>().0.iter())
        .enumerate()
    {
        assert!(
            pixel_near(before.as_slice(), after.as_slice()),
            "pixel at ({}, {}): {before:?} != {after:?}",
            index % width,
            index / width
        );
    }
}

pub(crate) fn run_isolated_test(name: &str, test: impl FnOnce()) {
    if env::var("TESSERA_ISOLATED_TEST").as_deref() == Ok(name) {
        test();
        return;
    }

    let output = Command::new(env::current_exe().expect("test executable"))
        .args([
            "--exact",
            name,
            "--include-ignored",
            "--test-threads=1",
            "--nocapture",
        ])
        .env("TESSERA_ISOLATED_TEST", name)
        .output()
        .expect("isolated test should start");
    assert!(
        output.status.success(),
        "isolated test {name} failed:\n{}\n{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    assert!(
        String::from_utf8_lossy(&output.stdout).contains("test result: ok. 1 passed;"),
        "isolated test {name} must execute exactly one test:\n{}\n{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
}
