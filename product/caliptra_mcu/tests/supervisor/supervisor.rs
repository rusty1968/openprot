// Licensed under the Apache-2.0 license
// SPDX-License-Identifier: Apache-2.0

//! Supervisor of the supervisor test. It holds a process object for each of
//! `echo`, `quitter` and `client`, waits for them to end, and starts them
//! again.
//!
//! The test has three rounds. In each round `client` calls `echo`, then calls
//! `quitter`, which exits with the call unanswered, and the supervisor joins
//! `quitter` and `client`.
//!
//! 1. The processes run as the kernel started them.
//! 2. The supervisor has started `quitter` and `client` again.
//! 3. The supervisor has terminated `echo`, which was waiting for a request,
//!    and started all three again.
//!
//! The supervisor logs how the call to `quitter` ended for `client` and
//! accepts any error. The test fails if a process ends in another way than
//! its round expects, or does not end within [`STEP_TIMEOUT`].

#![no_main]
#![no_std]

use pw_status::{Error, Result};
use supervisor_codegen::handle;
use supervisor_test_ids::{CLIENT_CALL_ERROR_BASE, QUITTER_EXIT};
use userspace::process_entry;
use userspace::syscall::{self, ExitStatus, Signals};
use userspace::time::{Clock, Duration, Instant, SystemClock};

struct Child {
    handle: u32,
    name: &'static str,
}

const ECHO: usize = 0;
const QUITTER: usize = 1;
const CLIENT: usize = 2;

/// The supervised processes. The index of a process is the `user_data` of
/// its entry in the wait group.
const CHILDREN: [Child; 3] = [
    Child {
        handle: handle::ECHO_PROCESS,
        name: "echo",
    },
    Child {
        handle: handle::QUITTER_PROCESS,
        name: "quitter",
    },
    Child {
        handle: handle::CLIENT_PROCESS,
        name: "client",
    },
];

/// How long the supervisor waits for the next process to end.
const STEP_TIMEOUT: Duration = Duration::from_secs(5);

fn child(index: usize) -> Result<&'static Child> {
    CHILDREN.get(index).ok_or(Error::OutOfRange)
}

fn log_status(name: &'static str, status: ExitStatus) {
    match status {
        ExitStatus::Success(code) => {
            pw_log::info!(
                "supervisor: {} exited with code {}",
                name as &str,
                code as u32
            )
        }
        ExitStatus::UnhandledException(exception) => pw_log::info!(
            "supervisor: {} ended with exception {}",
            name as &str,
            exception as usize
        ),
        ExitStatus::TerminatedBySyscall => {
            pw_log::info!("supervisor: {} was terminated by a syscall", name as &str)
        }
        ExitStatus::TerminatedByKernel => {
            pw_log::info!("supervisor: {} was terminated by the kernel", name as &str)
        }
        _ => pw_log::info!("supervisor: {} ended with another status", name as &str),
    }
}

/// Waits for a process to end and joins it. Returns its index in
/// [`CHILDREN`] and its exit status.
fn wait_exit() -> Result<(usize, ExitStatus)> {
    let deadline = SystemClock::now()
        .checked_add_duration(STEP_TIMEOUT)
        .unwrap_or(Instant::MAX);
    let wake = syscall::object_wait(handle::WG, Signals::READABLE, deadline).inspect_err(|e| {
        pw_log::error!("supervisor: wait for an exit failed: {}", *e as u32);
    })?;
    let index = wake.user_data;
    let child = child(index).inspect_err(|_| {
        pw_log::error!("supervisor: wake with user data {}", index as usize);
    })?;
    let status = syscall::task_join(child.handle).inspect_err(|e| {
        pw_log::error!(
            "supervisor: join of {} failed: {}",
            child.name as &str,
            *e as u32
        );
    })?;
    log_status(child.name, status);
    Ok((index, status))
}

fn start(index: usize) -> Result<()> {
    let child = child(index)?;
    syscall::process_start(child.handle).inspect_err(|e| {
        pw_log::error!(
            "supervisor: start of {} failed: {}",
            child.name as &str,
            *e as u32
        );
    })
}

/// Joins `quitter` and `client`, in the order in which they end, and checks
/// how each ended.
fn finish_round(round: u32) -> Result<()> {
    let mut quitter_done = false;
    let mut client_done = false;
    while !(quitter_done && client_done) {
        match wait_exit()? {
            (QUITTER, ExitStatus::Success(QUITTER_EXIT)) if !quitter_done => quitter_done = true,
            (CLIENT, ExitStatus::Success(code))
                if !client_done && code >= CLIENT_CALL_ERROR_BASE =>
            {
                pw_log::info!(
                    "supervisor: round {}: the call to quitter ended with status {}",
                    round as u32,
                    code.saturating_sub(CLIENT_CALL_ERROR_BASE) as u32
                );
                client_done = true;
            }
            _ => {
                pw_log::error!("supervisor: round {}: unexpected exit", round as u32);
                return Err(Error::Internal);
            }
        }
    }
    pw_log::info!("supervisor: round {} done", round as u32);
    Ok(())
}

fn run() -> Result<()> {
    for (index, child) in CHILDREN.iter().enumerate() {
        syscall::wait_group_add(handle::WG, child.handle, Signals::JOINABLE, index).inspect_err(
            |e| {
                pw_log::error!(
                    "supervisor: cannot watch {}: {}",
                    child.name as &str,
                    *e as u32
                );
            },
        )?;
    }

    finish_round(1)?;

    start(QUITTER)?;
    start(CLIENT)?;
    finish_round(2)?;

    let echo = child(ECHO)?;
    syscall::task_terminate(echo.handle).inspect_err(|e| {
        pw_log::error!("supervisor: terminate of echo failed: {}", *e as u32);
    })?;
    match wait_exit()? {
        (ECHO, ExitStatus::TerminatedBySyscall) => {}
        _ => {
            pw_log::error!("supervisor: echo did not end as terminated");
            return Err(Error::Internal);
        }
    }
    start(ECHO)?;
    start(QUITTER)?;
    start(CLIENT)?;
    finish_round(3)
}

#[process_entry("supervisor")]
fn entry() -> Result<()> {
    pw_log::info!("supervisor: started");
    let result = run();
    // Ends the test: the target's `shutdown` reports the result to the host.
    let _ = syscall::debug_shutdown(result);
    result
}
