// Licensed under the Apache-2.0 license
// SPDX-License-Identifier: Apache-2.0

//! Exit codes and message bytes that the processes of the supervisor test
//! share.

#![no_std]

/// The request that `client` sends to `echo` and expects back.
pub const ECHO_REQUEST: [u8; 4] = *b"ping";

/// The request that `client` sends to `quitter`.
pub const QUIT_REQUEST: [u8; 4] = *b"quit";

/// `quitter` exits with this code when it has read a request. It does not
/// answer the request.
pub const QUITTER_EXIT: u32 = 0x51;

/// A server exits with this code when a request is pending on its channel
/// before any client of this run can have sent one.
pub const SERVER_STALE_REQUEST: u32 = 0x52;

/// A server exits with this code when a syscall on its channel fails.
pub const SERVER_CHANNEL_ERROR: u32 = 0x53;

/// `client` exits with this code when its call to `echo` fails or returns
/// other bytes than it sent.
pub const CLIENT_ECHO_FAILED: u32 = 1;

/// `client` exits with this code when `quitter` answers its call.
pub const CLIENT_QUITTER_ANSWERED: u32 = 2;

/// `client` exits with this value plus the `pw_status` code of the error
/// that its call to `quitter` returned.
pub const CLIENT_CALL_ERROR_BASE: u32 = 0x100;
