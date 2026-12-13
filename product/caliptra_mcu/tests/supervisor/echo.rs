// Licensed under the Apache-2.0 license
// SPDX-License-Identifier: Apache-2.0

//! Server of the supervisor test that answers each request with the bytes of
//! the request.
//!
//! When it starts, the server checks that no request is pending on its
//! channel. The supervisor starts it before the client, and the client has a
//! lower priority, so a request that is pending then is left from an earlier
//! run of the process.

#![no_main]
#![no_std]

use echo_codegen::handle;
use pw_status::Error;
use supervisor_test_ids::{SERVER_CHANNEL_ERROR, SERVER_STALE_REQUEST};
use userspace::process_entry;
use userspace::syscall::{self, Signals};
use userspace::time::{Clock, Instant, SystemClock};

#[process_entry("echo")]
fn entry() -> u32 {
    match syscall::object_wait(handle::CHANNEL, Signals::READABLE, SystemClock::now()) {
        Err(Error::DeadlineExceeded) => {}
        Ok(_) => {
            pw_log::error!("echo: a request is pending at start");
            return SERVER_STALE_REQUEST;
        }
        Err(e) => {
            pw_log::error!("echo: first wait failed: {}", e as u32);
            return SERVER_CHANNEL_ERROR;
        }
    }
    pw_log::info!("echo: started");

    loop {
        if let Err(e) = syscall::object_wait(handle::CHANNEL, Signals::READABLE, Instant::MAX) {
            pw_log::error!("echo: wait failed: {}", e as u32);
            return SERVER_CHANNEL_ERROR;
        }
        let mut request = [0u8; 4];
        match syscall::channel_read(handle::CHANNEL, 0, &mut request) {
            Ok(len) if len == request.len() => {}
            Ok(len) => {
                pw_log::error!("echo: request of {} bytes", len as usize);
                return SERVER_CHANNEL_ERROR;
            }
            Err(e) => {
                pw_log::error!("echo: read failed: {}", e as u32);
                return SERVER_CHANNEL_ERROR;
            }
        }
        if let Err(e) = syscall::channel_respond(handle::CHANNEL, &request) {
            pw_log::error!("echo: respond failed: {}", e as u32);
            return SERVER_CHANNEL_ERROR;
        }
    }
}
