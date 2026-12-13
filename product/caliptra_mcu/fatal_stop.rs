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
use kernel_config::MCI_BASE;
use veer_mci::Mci;
use veer_wdt::Wdt;

/// The code that [`stop_after_shutdown`] writes to `FW_ERROR_FATAL`. The
/// code is in the range that caliptra-mcu-sw keeps for vendors
/// (`McuError::new_vendor`). Word 0 of `FW_EXTENDED_ERROR_INFO` holds the
/// code that the process passed to the syscall, and the other words are 0.
pub const SHUTDOWN_REQUESTED: u32 = 0xf000_0002;

/// Reports [`SHUTDOWN_REQUESTED`] to the SoC, stops the watchdog and stops
/// the MCU. `code` is the code that the process passed to `debug_shutdown`.
///
/// No other code of the image runs after the call, because the function
/// turns interrupts off and does not return.
pub fn stop_after_shutdown(code: u32) -> ! {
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
    mci.set_fw_extended_error_info(&[code, 0, 0, 0, 0, 0, 0, 0]);
    mci.set_fw_error_fatal(SHUTDOWN_REQUESTED);
    // Nothing restarts the watchdog from here on. With the watchdog stopped,
    // its NMI does not make the ROM start the image again.
    wdt.stop();
    loop {
        core::hint::spin_loop();
    }
}
