// Licensed under the Apache-2.0 license
// SPDX-License-Identifier: Apache-2.0

//! Supervisor of the runtime image. When a service ends, the supervisor asks
//! the kernel to shut down, and the image reports a fatal firmware error to
//! the SoC and stops. The supervisor starts no service again.

#![no_main]
#![no_std]

use pw_status::Result;
use supervisor_codegen::handle;
use supervisor_fail_stop::Child;
use userspace::process_entry;

const SERVICES: [Child; 3] = [
    Child {
        handle: handle::I3C_SERVER_PROCESS,
        name: "i3c_server",
    },
    Child {
        handle: handle::MCTP_SERVER_PROCESS,
        name: "mctp_server",
    },
    Child {
        handle: handle::MCTP_CONTROL_PROCESS,
        name: "mctp_control",
    },
];

#[process_entry("supervisor")]
fn entry() -> Result<()> {
    supervisor_fail_stop::run(handle::WG, &SERVICES)
}
