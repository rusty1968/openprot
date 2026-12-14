// Licensed under the Apache-2.0 license
// SPDX-License-Identifier: Apache-2.0

//! Stops the image after a process has asked the kernel to shut down.
//!
//! A process asks with the `debug_shutdown` syscall, and the kernel calls
//! the `shutdown` function of the image's target. Pigweed's default for
//! that function panics. A target calls [`stop_after_shutdown`] from its
//! `shutdown` to report a fatal firmware error to the SoC and stop, as the
//! runtime image does for a fatal hardware error.

#![no_std]

use arch_riscv::Arch;
use kernel::interrupt_controller::InterruptController as _;
use kernel::Kernel as _;
use kernel_config::MCI_BASE;
use veer_mci::Mci;
use veer_wdt::Wdt;

/// The code that [`stop_after_shutdown`] writes to `FW_ERROR_FATAL`. The
/// code is in the range that caliptra-mcu-sw keeps for vendors
/// (`McuError::new_vendor`). Word 0 of `FW_EXTENDED_ERROR_INFO` holds the
/// code that the process passed to the syscall, which is an error code of
/// `util_error` when the process asked through `util_shutdown`. Words 1 to 4 hold the first
/// [`NAME_BYTES`] bytes of the name of the thread that made the syscall, and
/// the other words are 0.
pub const SHUTDOWN_REQUESTED: u32 = 0xf000_0002;

/// The number of words of the details that hold the name of the thread.
const NAME_WORDS: usize = 4;

/// The number of bytes of the name of the thread in the details.
pub const NAME_BYTES: usize = NAME_WORDS * 4;

/// Packs the first [`NAME_BYTES`] bytes of `name` into words, the first byte
/// in the low byte of the first word. A shorter name is followed by zeros.
fn name_words(name: &str) -> [u32; NAME_WORDS] {
    let mut words = [0u32; NAME_WORDS];
    for (word, chunk) in words.iter_mut().zip(name.as_bytes().chunks(4)) {
        let mut bytes = [0u8; 4];
        for (byte, source) in bytes.iter_mut().zip(chunk) {
            *byte = *source;
        }
        *word = u32::from_le_bytes(bytes);
    }
    words
}

/// Reports [`SHUTDOWN_REQUESTED`] to the SoC, stops the watchdog and stops
/// the MCU. `code` is the code that the process passed to `debug_shutdown`.
///
/// No other code of the image runs after the call, because the function
/// turns interrupts off and does not return.
pub fn stop_after_shutdown(code: u32) -> ! {
    // The kernel calls `shutdown` in the syscall of the thread and does not
    // hold the lock of the scheduler there.
    let name = Arch.get_scheduler().lock(Arch).current_thread_name();
    <Arch as kernel::Arch>::InterruptController::disable_interrupts();
    // SAFETY: this code runs in the kernel, which can access the MCI
    // registers. Interrupts are off and this function does not return, so no
    // thread and no interrupt handler of the image uses the registers of the
    // driver from here on.
    let mut mci = unsafe { Mci::new(MCI_BASE) };
    // SAFETY: as for the MCI driver.
    let mut wdt = unsafe { Wdt::new(MCI_BASE) };

    // The details are written first, so that they are in place when the
    // code is.
    let [name0, name1, name2, name3] = name_words(name);
    mci.set_fw_extended_error_info(&[code, name0, name1, name2, name3, 0, 0, 0]);
    mci.set_fw_error_fatal(SHUTDOWN_REQUESTED);
    // Nothing restarts the watchdog from here on. With the watchdog stopped,
    // its NMI does not make the ROM start the image again.
    wdt.stop();
    loop {
        core::hint::spin_loop();
    }
}
