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
//! The code that the supervisor asks for the shutdown with is in the module
//! `SUPERVISOR` of `util_error`. It has the reason and the index of the child
//! in the list, so that the `shutdown` function of the image can report
//! which child ended. An error of a syscall of the supervisor is reported in
//! the module `KERNEL_ERROR`.

#![no_std]

use pw_status::Error;
use userspace::syscall::{self, ExitStatus, Signals};
use userspace::time::Instant;
use util_error::{
    supervisor_child_ended, ErrorCode, SUPERVISOR_CHILD_EXITED, SUPERVISOR_CHILD_FAULTED,
};

/// A process that the supervisor watches.
pub struct Child {
    /// The handle of the `process` object of the child.
    pub handle: u32,
    /// The name of the child in the log.
    pub name: &'static str,
}

/// Logs how the child ended and returns the reason for the code.
fn log_end(name: &'static str, status: ExitStatus) -> u8 {
    match status {
        ExitStatus::Success(code) => {
            pw_log::error!(
                "supervisor: {} exited with code {}",
                name as &str,
                code as u32
            );
            SUPERVISOR_CHILD_EXITED
        }
        ExitStatus::UnhandledException(exception) => {
            pw_log::error!(
                "supervisor: {} ended with exception {}",
                name as &str,
                exception as usize
            );
            SUPERVISOR_CHILD_FAULTED
        }
        _ => {
            pw_log::error!("supervisor: {} was terminated", name as &str);
            SUPERVISOR_CHILD_FAULTED
        }
    }
}

/// Waits for one of `children` to end and returns the code that describes
/// the end, or the error of a syscall of the supervisor.
fn wait_for_end(wait_group: u32, children: &[Child]) -> ErrorCode {
    for (index, child) in children.iter().enumerate() {
        if let Err(e) = syscall::wait_group_add(wait_group, child.handle, Signals::JOINABLE, index)
        {
            pw_log::error!(
                "supervisor: cannot watch {}: {}",
                child.name as &str,
                e as u32
            );
            return ErrorCode::kernel_error(e);
        }
    }
    let wake = match syscall::object_wait(wait_group, Signals::READABLE, Instant::MAX) {
        Ok(wake) => wake,
        Err(e) => {
            pw_log::error!("supervisor: wait failed: {}", e as u32);
            return ErrorCode::kernel_error(e);
        }
    };
    let Some(child) = children.get(wake.user_data) else {
        pw_log::error!(
            "supervisor: wake with user data {}",
            wake.user_data as usize
        );
        return ErrorCode::kernel_error(Error::Internal);
    };
    match syscall::task_join(child.handle) {
        Ok(status) => supervisor_child_ended(log_end(child.name, status), wake.user_data),
        Err(e) => {
            pw_log::error!(
                "supervisor: join of {} failed: {}",
                child.name as &str,
                e as u32
            );
            ErrorCode::kernel_error(e)
        }
    }
}

/// Watches `children` through `wait_group` and asks the kernel to shut down
/// when one of them ends, or when the supervisor cannot watch them.
///
/// Returns only if the `shutdown` function of the image returns, with the
/// value of the code that it asked for the shutdown with.
pub fn run(wait_group: u32, children: &[Child]) -> u32 {
    util_shutdown::shutdown(wait_for_end(wait_group, children))
}
