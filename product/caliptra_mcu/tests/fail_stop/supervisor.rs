// Licensed under the Apache-2.0 license
// SPDX-License-Identifier: Apache-2.0

//! Supervisor of the fail-stop test. It watches `faulter` as the supervisor
//! of the runtime image watches the services.

#![no_main]
#![no_std]

use pw_status::Result;
use supervisor_codegen::handle;
use supervisor_fail_stop::Child;
use userspace::process_entry;

const CHILDREN: [Child; 1] = [Child {
    handle: handle::FAULTER_PROCESS,
    name: "faulter",
}];

#[process_entry("supervisor")]
fn entry() -> Result<()> {
    pw_log::info!("supervisor: started");
    supervisor_fail_stop::run(handle::WG, &CHILDREN)
}
