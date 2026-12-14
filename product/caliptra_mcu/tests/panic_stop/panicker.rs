// Licensed under the Apache-2.0 license
// SPDX-License-Identifier: Apache-2.0

//! Process of the panic-stop test. It panics, as firmware code must not, so
//! that the test can check what the panic handler of the app does.

#![no_main]
#![no_std]

use userspace::process_entry;

#[process_entry("panicker")]
fn entry() -> u32 {
    pw_log::info!("panicker: panicking");
    #[expect(clippy::panic)]
    {
        // `PANIC_LINE` in `host_test.rs` is the line of this panic.
        panic!("the panic-stop test panics");
    }
}
