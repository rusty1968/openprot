// Licensed under the Apache-2.0 license
// SPDX-License-Identifier: Apache-2.0

//! Boots the image of the fail-stop test, in which a process faults, and
//! checks that the supervisor stops the image: the fatal firmware error code
//! and the code of the supervisor are in the MCI, and the watchdog is
//! stopped. The test then checks that the faulted process does not run on.

use std::time::{Duration, Instant};

use caliptra_mcu_hw_model::{McuHwModel, McuManager};
use test_boot_files::BootFiles;

/// `SHUTDOWN_REQUESTED` in `product/caliptra_mcu/fatal_stop.rs`.
const SHUTDOWN_REQUESTED: u32 = 0xf000_0002;

/// The code that the supervisor asks for the shutdown with, for the child at
/// index 0, which faulted: `supervisor_child_ended(SUPERVISOR_CHILD_FAULTED,
/// 0)` in `util/error`, which is the module `SV`, the reason 2 and the index.
const CHILD_FAULTED: u32 = 0x5356_0200;

/// Logged by the process before it faults.
const FAULTING: &str = "faulter: executing an illegal instruction";

/// Logged by the supervisor when it has joined the process.
const JOINED: &str = "supervisor: faulter ended with exception";

/// Logged by the process if it runs after the fault.
const RUNNING_AFTER: &str = "faulter: running after the fault";

const TIMEOUT: Duration = Duration::from_secs(120);

/// How long the test lets the stopped image run.
const STOPPED_TIME: Duration = Duration::from_secs(2);

/// The words of the details that hold `name`, as `stop_after_shutdown` in
/// `product/caliptra_mcu/fatal_stop.rs` packs the name of the thread that
/// asked for the shutdown: 16 bytes, the first in the low byte of word 1.
fn name_words(name: &str) -> [u32; 4] {
    let mut bytes = [0u8; 16];
    for (byte, source) in bytes.iter_mut().zip(name.bytes()) {
        *byte = source;
    }
    std::array::from_fn(|word| {
        u32::from_le_bytes(bytes[word * 4..word * 4 + 4].try_into().unwrap())
    })
}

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
fn stops_the_image_when_a_process_faults() {
    let files = BootFiles::from_env();
    let mut hw =
        caliptra_mcu_hw_model::new(files.init_params()).expect("hardware model failed to boot");

    let log = run_until(&mut hw, |m, _| m.mci_fw_fatal_error().is_some());
    assert!(log.contains(FAULTING), "the process did not run");
    assert!(
        log.contains(JOINED),
        "the supervisor did not join the process"
    );
    assert_eq!(
        hw.mci_fw_fatal_error(),
        Some(SHUTDOWN_REQUESTED),
        "the image did not report a shutdown"
    );
    let info: Vec<u32> = hw.mcu_manager().with_mci(|mci| {
        let info = mci.fw_extended_error_info();
        (0..8).map(|word| info.at(word).read()).collect()
    });
    let [name0, name1, name2, name3] = name_words("supervisor_thread");
    assert_eq!(
        info,
        [CHILD_FAULTED, name0, name1, name2, name3, 0, 0, 0],
        "the image reported other details"
    );
    let start = Instant::now();
    let log = run_until(&mut hw, |_, _| start.elapsed() > STOPPED_TIME);
    assert!(
        !log.contains(RUNNING_AFTER),
        "the process ran after the fault"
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
