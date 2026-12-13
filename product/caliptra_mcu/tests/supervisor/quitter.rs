// Licensed under the Apache-2.0 license
// SPDX-License-Identifier: Apache-2.0

//! Server of the supervisor test that reads one request and exits without
//! answering it, so that its client is in a call when the server ends.
//!
//! When it starts, the server checks that no request is pending on its
//! channel, as `echo` does.

#![no_main]
#![no_std]

use pw_status::Error;
use quitter_codegen::handle;
use supervisor_test_ids::{QUITTER_EXIT, SERVER_CHANNEL_ERROR, SERVER_STALE_REQUEST};
use userspace::process_entry;
use userspace::syscall::{self, Signals};
use userspace::time::{Clock, Instant, SystemClock};

#[process_entry("quitter")]
fn entry() -> u32 {
    match syscall::object_wait(handle::CHANNEL, Signals::READABLE, SystemClock::now()) {
        Err(Error::DeadlineExceeded) => {}
        Ok(_) => {
            pw_log::error!("quitter: a request is pending at start");
            return SERVER_STALE_REQUEST;
        }
        Err(e) => {
            pw_log::error!("quitter: first wait failed: {}", e as u32);
            return SERVER_CHANNEL_ERROR;
        }
    }
    pw_log::info!("quitter: started");

    if let Err(e) = syscall::object_wait(handle::CHANNEL, Signals::READABLE, Instant::MAX) {
        pw_log::error!("quitter: wait failed: {}", e as u32);
        return SERVER_CHANNEL_ERROR;
    }
    let mut request = [0u8; 4];
    if let Err(e) = syscall::channel_read(handle::CHANNEL, 0, &mut request) {
        pw_log::error!("quitter: read failed: {}", e as u32);
        return SERVER_CHANNEL_ERROR;
    }
    pw_log::info!("quitter: exiting with a request unanswered");
    QUITTER_EXIT
}
