// Licensed under the Apache-2.0 license
// SPDX-License-Identifier: Apache-2.0

//! The loop of a supervisor that stops the image when a process ends.
//!
//! The processes of an image are not meant to end. A process that detects an
//! error which it cannot handle calls `debug_shutdown` itself. A process that
//! faults cannot: the kernel ends it and the other processes run on. The
//! supervisor is the process that sees this. It waits for any of its children
//! to end, logs how the child ended and calls `debug_shutdown`, so that the
//! `shutdown` function of the image runs. It starts no process again.
//!
//! The supervisor process has a wait group and a `process` object for each
//! child in its system config. Its thread has the highest priority of the
//! image, so that it runs as soon as a child ends.

#![no_std]

use pw_status::{Error, Result};
use userspace::syscall::{self, ExitStatus, Signals};
use userspace::time::Instant;

/// A process that the supervisor watches.
pub struct Child {
    /// The handle of the `process` object of the child.
    pub handle: u32,
    /// The name of the child in the log.
    pub name: &'static str,
}

/// The error passed to `debug_shutdown` when a child returned from its entry
/// or called `process_exit`.
pub const CHILD_EXITED: Error = Error::Aborted;

/// The error passed to `debug_shutdown` when a child ended in another way: a
/// fault, or a termination by the kernel or by a syscall.
pub const CHILD_FAULTED: Error = Error::Unknown;

fn log_end(name: &'static str, status: ExitStatus) -> Error {
    match status {
        ExitStatus::Success(code) => {
            pw_log::error!(
                "supervisor: {} exited with code {}",
                name as &str,
                code as u32
            );
            CHILD_EXITED
        }
        ExitStatus::UnhandledException(exception) => {
            pw_log::error!(
                "supervisor: {} ended with exception {}",
                name as &str,
                exception as usize
            );
            CHILD_FAULTED
        }
        _ => {
            pw_log::error!("supervisor: {} was terminated", name as &str);
            CHILD_FAULTED
        }
    }
}

/// Waits for one of `children` to end and returns the error that describes
/// the end. An error of a syscall of the supervisor is returned as it is.
fn wait_for_end(wait_group: u32, children: &[Child]) -> Error {
    for (index, child) in children.iter().enumerate() {
        if let Err(e) = syscall::wait_group_add(wait_group, child.handle, Signals::JOINABLE, index)
        {
            pw_log::error!(
                "supervisor: cannot watch {}: {}",
                child.name as &str,
                e as u32
            );
            return e;
        }
    }
    let wake = match syscall::object_wait(wait_group, Signals::READABLE, Instant::MAX) {
        Ok(wake) => wake,
        Err(e) => {
            pw_log::error!("supervisor: wait failed: {}", e as u32);
            return e;
        }
    };
    let Some(child) = children.get(wake.user_data) else {
        pw_log::error!(
            "supervisor: wake with user data {}",
            wake.user_data as usize
        );
        return Error::Internal;
    };
    match syscall::task_join(child.handle) {
        Ok(status) => log_end(child.name, status),
        Err(e) => {
            pw_log::error!(
                "supervisor: join of {} failed: {}",
                child.name as &str,
                e as u32
            );
            e
        }
    }
}

/// Watches `children` through `wait_group` and asks the kernel to shut down
/// when one of them ends, or when the supervisor cannot watch them.
///
/// Returns only if the `shutdown` function of the image returns, with the
/// error that was passed to `debug_shutdown`.
pub fn run(wait_group: u32, children: &[Child]) -> Result<()> {
    let result = Err(wait_for_end(wait_group, children));
    let _ = syscall::debug_shutdown(result);
    result
}
