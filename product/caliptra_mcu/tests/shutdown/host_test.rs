// Licensed under the Apache-2.0 license
// SPDX-License-Identifier: Apache-2.0

//! Boots the image of the shutdown test, whose process calls
//! `debug_shutdown` with an error, and checks what the SoC can see: the
//! fatal firmware error code and the code of the process in the MCI, and a
//! stopped watchdog. The test then checks that the process does not run on.

use std::time::{Duration, Instant};

use caliptra_mcu_hw_model::{McuHwModel, McuManager};
use test_boot_files::BootFiles;

/// `SHUTDOWN_REQUESTED` in `product/caliptra_mcu/fatal_stop.rs`.
const SHUTDOWN_REQUESTED: u32 = 0xf000_0002;

/// The `pw_status` code of `Error::DataLoss`, which the process passes to
/// `debug_shutdown`.
const DATA_LOSS: u32 = 15;

/// Logged by the process before it asks for the shutdown.
const ASKING: &str = "stopper: asking for a shutdown";

/// Logged by the process if it runs after the shutdown.
const RUNNING_AFTER: &str = "stopper: running after the shutdown";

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
fn reports_a_requested_shutdown_and_stops() {
    let files = BootFiles::from_env();
    let mut hw =
        caliptra_mcu_hw_model::new(files.init_params()).expect("hardware model failed to boot");

    let log = run_until(&mut hw, |m, _| m.mci_fw_fatal_error().is_some());
    assert!(log.contains(ASKING), "the process did not run");
    assert_eq!(
        hw.mci_fw_fatal_error(),
        Some(SHUTDOWN_REQUESTED),
        "the image did not report the requested shutdown"
    );
    let info: Vec<u32> = hw.mcu_manager().with_mci(|mci| {
        let info = mci.fw_extended_error_info();
        (0..8).map(|word| info.at(word).read()).collect()
    });
    assert_eq!(
        info,
        [DATA_LOSS, 0, 0, 0, 0, 0, 0, 0],
        "the image reported other details"
    );
    let start = Instant::now();
    let log = run_until(&mut hw, |_, _| start.elapsed() > STOPPED_TIME);
    assert!(
        !log.contains(RUNNING_AFTER),
        "the process ran after the shutdown"
    );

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
