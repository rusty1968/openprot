// Licensed under the Apache-2.0 license
// SPDX-License-Identifier: Apache-2.0

//! Boots the image of the panic-stop test, whose process panics, and checks
//! that the panic handler of the app stops the image: the fatal firmware
//! error code and the code of the handler are in the MCI, and the watchdog
//! is stopped.

use std::time::{Duration, Instant};

use caliptra_mcu_hw_model::{McuHwModel, McuManager};
use test_boot_files::BootFiles;

/// `SHUTDOWN_REQUESTED` in `product/caliptra_mcu/fatal_stop.rs`.
const SHUTDOWN_REQUESTED: u32 = 0xf000_0002;

/// The `pw_status` code of `Error::Internal`, which the panic handler
/// generated for a `multi_process_app` passes to `debug_shutdown`. The
/// handler is in `third_party/pigweed/multi_process_app_panic.patch`.
const INTERNAL: u32 = 13;

/// Logged by the process before it panics.
const PANICKING: &str = "panicker: panicking";

const TIMEOUT: Duration = Duration::from_secs(120);

/// How long the test lets the stopped image run.
const STOPPED_TIME: Duration = Duration::from_secs(2);

/// Runs the model until `done` returns true or [`TIMEOUT`] passes, and
/// returns what the MCU logged.
fn run_until<M: McuHwModel>(hw: &mut M, mut done: impl FnMut(&mut M, &str) -> bool) -> String {
    let start = Instant::now();
    let mut log = String::new();
    hw.step_until(|m| {
        let out = m.output().take(usize::MAX);
        print!("{out}");
        log.push_str(&out);
        done(m, &log) || start.elapsed() > TIMEOUT
    });
    log
}

#[test]
fn stops_the_image_when_a_process_panics() {
    let files = BootFiles::from_env();
    let mut hw =
        caliptra_mcu_hw_model::new(files.init_params()).expect("hardware model failed to boot");

    let log = run_until(&mut hw, |m, _| m.mci_fw_fatal_error().is_some());
    assert!(log.contains(PANICKING), "the process did not run");
    assert_eq!(
        hw.mci_fw_fatal_error(),
        Some(SHUTDOWN_REQUESTED),
        "the image did not report a shutdown"
    );
    let info: Vec<u32> = hw.mcu_manager().with_mci(|mci| {
        let info = mci.fw_extended_error_info();
        (0..8).map(|word| info.at(word).read()).collect()
    });
    assert_eq!(
        info,
        [INTERNAL, 0, 0, 0, 0, 0, 0, 0],
        "the image reported other details"
    );
    let start = Instant::now();
    run_until(&mut hw, |_, _| start.elapsed() > STOPPED_TIME);

    // The image writes the code before it stops the watchdog, so the
    // watchdog is read after the image has had time to stop.
    let enabled = hw
        .mcu_manager()
        .with_mci(|mci| mci.wdt_timer1_en().read().timer1_en());
    assert!(
        !enabled,
        "the image left the watchdog running when it stopped"
    );
}
