// Licensed under the Apache-2.0 license
// SPDX-License-Identifier: Apache-2.0

//! Client of the supervisor test. It calls `echo` and checks the answer, then
//! calls `quitter`, which exits without answering. The exit code of the
//! client tells the supervisor how the second call ended.

#![no_main]
#![no_std]

use client_codegen::handle;
use supervisor_test_ids::{
    CLIENT_CALL_ERROR_BASE, CLIENT_ECHO_FAILED, CLIENT_QUITTER_ANSWERED, ECHO_REQUEST, QUIT_REQUEST,
};
use userspace::process_entry;
use userspace::syscall;
use userspace::time::{Clock, Duration, Instant, SystemClock};

/// How long the client waits for an answer.
const CALL_TIMEOUT: Duration = Duration::from_millis(500);

fn deadline() -> Instant {
    SystemClock::now()
        .checked_add_duration(CALL_TIMEOUT)
        .unwrap_or(Instant::MAX)
}

#[process_entry("client")]
fn entry() -> u32 {
    pw_log::info!("client: started");

    let mut response = [0u8; 4];
    match syscall::channel_transact(handle::ECHO, &ECHO_REQUEST, &mut response, deadline()) {
        Ok(len) if len == response.len() && response == ECHO_REQUEST => {}
        Ok(_) => {
            pw_log::error!("client: echo returned other bytes");
            return CLIENT_ECHO_FAILED;
        }
        Err(e) => {
            pw_log::error!("client: call to echo failed: {}", e as u32);
            return CLIENT_ECHO_FAILED;
        }
    }

    match syscall::channel_transact(handle::QUITTER, &QUIT_REQUEST, &mut response, deadline()) {
        Ok(_) => {
            pw_log::error!("client: quitter answered");
            CLIENT_QUITTER_ANSWERED
        }
        Err(e) => {
            pw_log::info!("client: call to quitter ended with status {}", e as u32);
            CLIENT_CALL_ERROR_BASE.saturating_add(e as u32)
        }
    }
}
