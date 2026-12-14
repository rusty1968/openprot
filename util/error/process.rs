// Licensed under the Apache-2.0 license
// SPDX-License-Identifier: Apache-2.0

//! Error codes for the end of a process: a panic, and an end that a
//! supervisor saw. A process passes them to the `debug_shutdown` syscall.

use crate::{ErrorCode, ErrorModule};

/// The module of a panic in a process.
pub const PROCESS_PANIC: ErrorModule = ErrorModule::new(0x504e); // ascii `PN`

/// The code of a panic at `line` of a source file. The value of the code is
/// the line, 0 for a panic without a location, and 0xffff for a line above
/// that.
///
/// The panic handler that Pigweed generates for an app cannot use this
/// crate, so `third_party/pigweed/multi_process_app_panic.patch` has the
/// same computation.
pub const fn process_panic(line: u32) -> ErrorCode {
    PROCESS_PANIC.error(if line > 0xffff { 0xffff } else { line as u16 })
}

/// The module of a supervisor that saw a process end.
pub const SUPERVISOR: ErrorModule = ErrorModule::new(0x5356); // ascii `SV`

/// The reason in a [`SUPERVISOR`] code: the process returned from its entry
/// or called `process_exit`.
pub const SUPERVISOR_CHILD_EXITED: u8 = 1;

/// The reason in a [`SUPERVISOR`] code: the process ended in another way,
/// which is a fault or a termination by the kernel or by a syscall.
pub const SUPERVISOR_CHILD_FAULTED: u8 = 2;

/// The code of a supervisor whose child at `index` of its list ended for
/// `reason`. The value of the code has the reason in bits 15 to 8 and the
/// index in bits 7 to 0. An index above 255 is reported as 255.
pub const fn supervisor_child_ended(reason: u8, index: usize) -> ErrorCode {
    let index = if index > 0xff { 0xff } else { index as u16 };
    SUPERVISOR.error(((reason as u16) << 8) | index)
}
