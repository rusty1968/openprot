# Supervisor playbook

How to add a `pw_kernel` userspace supervisor, a process that restarts other
processes when they end, to an OpenPRoT system image. No image has one yet.
The page describes the pinned Pigweed's behaviour, read from
`pw_kernel/userspace/`, `pw_kernel/syscall/` and
`pw_kernel/examples/adventure/apps/supervisor/main.rs`; check it again when
the pin moves.

## Purpose and scope

This playbook lets a coding agent add a `pw_kernel` userspace supervisor to an OpenPRoT system image. It keeps the mechanism of `pw_kernel/examples/adventure/apps/supervisor/main.rs` and changes everything that the reference does and OpenPRoT's rules do not allow.

It is written for Caliptra MCU (`product/caliptra_mcu/`), where the runtime image lives. "Other chips" at the end lists what differs for AST10x0 and Earl Grey.

**Fixed.** An unprivileged supervisor process that holds only the handles `system.json5` grants it; one wait group and one blocking loop; `task_join` once per wake-up; exhaustive classification of `ExitStatus`.

**Variable (decide with the user).** The ten questions in the questionnaire.

**Restart is the exception.** The runtime image stops when a service fails: the service calls `debug_shutdown`, and the image reports a fatal firmware error to the SoC and stops. A stopped image is a state that the SoC can see. A supervisor restarts only a service that holds no security state, such as a transport, and only when the clients of that service call it with a deadline. A service that holds sessions, measurements or key handles stops the image.

**Not in OpenPRoT today.** No product image has a supervisor. Two test images use `process` objects: `target/ast10x0/tests/stress/process_termination/` and `product/caliptra_mcu/tests/supervisor/`. The second is the mechanism on VeeR with no policy: a supervisor that joins, terminates and restarts two servers and their client.

## What changes from the Pigweed reference

Each row is a place where the reference, or a supervisor copied from it, breaks a rule of this repository. The rule's source is in the last column.

| Pigweed reference | OpenPRoT version | Rule |
|---|---|---|
| `SystemClock::now() + TIMEOUT` | `now().checked_add_duration(d).unwrap_or(Instant::MAX)`. In the pinned Pigweed, `Instant + Duration` calls `pw_assert::panic!` on overflow. `product/caliptra_mcu/runtime/target.rs` uses the checked form. | Panic-free, checked arithmetic ([Coding Style](../coding-style.md)) |
| `wake.user_data as u32`, then use it as a handle | `user_data` is an index into a `CHILDREN` table, read with `CHILDREN.get(index)`. An index with no entry is logged and skipped. | No lossy casts, no unchecked indexing |
| `state[i]` | `state.get_mut(i)` | No `[]` indexing |
| `res => res?` on every syscall in the loop | Each error is matched. Only a wait-group failure leaves the loop. | Errors are handled, not propagated blindly (`.github/copilot-instructions.md`) |
| `#[panic_handler]` in `main.rs` | None. The process is a `rust_process` in a `multi_process_app`, whose generated entry supplies the handler. The handler is unreachable because the app has no panic path. | `rust_binary_no_panics_test` and `app_no_panics_test` |
| `rust_app` + `#[entry]` | `rust_process` + `#[process_entry("supervisor")]`, added to the image's `multi_process_app`, as the runtime's services are. | Use the directory's helpers ([Architecture](../architecture.md)) |
| `debug_shutdown` to leave | Not in a product image. See "Reset and watchdog". | It is a debug syscall; the runtime image does not use it |
| The wait timeout as the place to restart a watchdog | The supervisor does not touch the watchdog. The kernel's bootstrap thread restarts it. See "Reset and watchdog". | MMIO exclusivity ([MMIO policy](./mmio.md), `product/caliptra_mcu/MMIO.md`) |
| Policy written in the loop, on `ExitStatus` and `Instant` | `decide` lives in a chip-independent crate with its own `Exit` enum and `u64` milliseconds. The process converts. | Host tests do not import the kernel ([Architecture](../architecture.md)) |
| No thread priority | `priority` set in `system.json5`, chosen in Q10. | [Thread priorities](./thread-priorities.md) |
| A child ends with `loop {}`, `debug_shutdown` or exit code 0 on a fatal error | Supervised children call `syscall::process_exit(code)`. See "Children must exit". | Needed for the mechanism to work at all |

## Children must exit

The supervisor learns of a failure only when a child becomes `JOINABLE`. A child that spins does not.

The three services of the runtime image, whose sources are in `product/caliptra_mcu/tests/mctp_i3c/`, each end differently on a fatal error:

| Process | On a fatal error | What a supervisor would see |
|---|---|---|
| `i3c_server` | Logs and returns from its entry, which exits with code 0. | A clean exit. |
| `mctp_server` | Calls `syscall::debug_shutdown`, which shuts down the whole image, then runs `loop {}`. | Nothing. The image has stopped. |
| `mctp_control` | Logs and runs `loop {}`. | Nothing. The process never exits. |

The panic handler that `multi_process_app` generates is also `loop {}`. At strict priority a spinning thread starves every thread below its level.

A process needs two changes before it is put under a supervisor. The first is to replace each terminal `loop {}` and each `debug_shutdown` with `syscall::process_exit(code)`, where `code` is a nonzero constant that names the failure. A `#[process_entry]` function that returns `u32` or `pw_status::Result<()>` exits with that value when it returns. A fault (`ExitStatus::UnhandledException`) needs no change, because the kernel ends the process.

The second is to give every IPC call a deadline. The kernel does not wake a caller when its server ends: a `channel_transact` to a server that exits with the call unanswered returns `DeadlineExceeded` when the caller's deadline passes, and a caller that passes `Instant::MAX` waits without end. The clients in `services/i3c/client-ipc` and `services/mctp/client-ipc` pass `Instant::MAX`.

A hung child that neither exits nor faults is outside what an exit-driven supervisor detects. Q2 decides whether a heartbeat covers it.

## Reset and watchdog

The runtime image fixes how the watchdog is restarted and how the MCU is reset. Q2, Q5 and Q7 of the questionnaire are answered within these limits.

The kernel restarts the watchdog. The bootstrap thread in `product/caliptra_mcu/runtime/target.rs` calls `wdt.restart()` every `WATCHDOG_RESTART_INTERVAL` (1 s), so the watchdog shows that the kernel schedules and shows nothing about userspace. A dead supervisor does not trip it. A watchdog timeout does not restart the image either: timer 2 raises an NMI, the ROM runs again and jumps to the image in MCU SRAM, and `stop_after_watchdog_nmi` in `product/caliptra_mcu/entry.rs` stops the MCU.

Reset and fatal stop are also kernel paths. `mci_interrupt_handler` calls `Mci::request_mcu_reset()` when Caliptra requests a reset. On a fatal hardware error it writes `FW_ERROR_FATAL`, stops the watchdog and spins. [MCI events and errors](./caliptra-mcu/mci-events.md) describes both. A process has one path to a fatal stop, the `debug_shutdown` syscall: the image then writes the code `0xf000_0002` to `FW_ERROR_FATAL`, stops the watchdog and spins. A process has no path to an MCU reset.

Mapping the MCI block into the supervisor would give it one. Do not do this without a design decision: the kernel's `Mci` and `Wdt` drivers already own those registers, and a second handle needs the alias justification and reviewer sign-off that invariant 7 of the [MMIO policy](./mmio.md) asks for.

So Q5 and Q7 have four answers that work today and one that needs new kernel or service code:

| Answer | What the supervisor does | New code outside the supervisor |
|---|---|---|
| Halt for host | Stops restarting, logs once, keeps waiting. The kernel keeps the watchdog fed and the MCI interrupt live. | None |
| Safe set | Stops the failing child, keeps the listed children running. | None |
| Exit | `process_exit(code)`. Nothing supervises the image afterwards. Acceptable in a test image only. | None |
| Report a fatal firmware error and stop | `debug_shutdown` with the error. The SoC reads the code from the MCI. | None |
| Reset the MCU | Asks the kernel. | A way to ask, which is its own change and likely an RFC ([Development Process](../development-process.md)) |

## Anatomy in OpenPRoT

| Artifact | Path | Role |
|---|---|---|
| Policy crate | `services/supervisor/policy/` (new) | `decide`, `ChildState`, `Policy`, `Exit`, `Action`. `no_std`, no kernel dependency, host `rust_test`. |
| Supervisor process | `product/caliptra_mcu/tests/supervisor/supervisor.rs` (new), later next to the image that uses it | The loop and the syscalls. `rust_process(codegen_crate_name = "supervisor_codegen")`. |
| System definition | the image's `system.json5.tmpl` | One `process` object per child (`linked_process` is the child's process name), one `wait_group`, one `thread` with a `priority`. Rendered by `veer_system_config`. |
| Image | the image's `BUILD.bazel` | `multi_process_app(processes = [...])` gains the supervisor; `veer_system_image` is unchanged. |
| Test | `product/caliptra_mcu/tests/supervisor/` (new) | `caliptra_test` with `host_test.rs`, which gives `supervisor_test_emulator` and `supervisor_test_fpga`. Plus `rust_binary_no_panics_test` and `app_no_panics_test`. |

The supervisor's `system.json5` entry, for the runtime's three services:

```json5
{
  name: "supervisor",
  ram_size_bytes: 0x4000,
  objects: [
    { name: "wg", type: "wait_group" },
    // linked_process is the name in the child's #[process_entry("...")].
    { name: "i3c_server_process",   type: "process", linked_process: "i3c_server" },
    { name: "mctp_server_process",  type: "process", linked_process: "mctp_server" },
    { name: "mctp_control_process", type: "process", linked_process: "mctp_control" },
    {
      type: "thread",
      name: "supervisor_thread",
      kernel_stack_size_bytes: 2048,
      priority: "Level18",   // Q10
    },
  ],
  // No channels, interrupts or memory_mappings.
},
```

## Procedure

Split the work so that each pull request stays under about 500 lines ([Pull Request Workflow](../pr-workflow.md)): step 2 is one pull request, steps 3 to 6 another.

1. **Check the mechanism on the product.** Run the test image in `product/caliptra_mcu/tests/supervisor/`: `supervisor_test_emulator`, then `supervisor_test_fpga`. If `process` objects, `task_terminate` or `process_start` misbehave, stop here and report it.
2. **Run the questionnaire** and write the policy crate. Answers become fields of a `Policy` constant. Write one host test per row of "From answers to code".
3. **Make the children exit.** Apply "Children must exit" to every process that will be supervised. This changes the services' sources and is reviewed by their owners.
4. **Declare the objects** in the image's `system.json5.tmpl`, with the Q10 priority.
5. **Write the process** from the template. Add it to the image's `multi_process_app`.
6. **Test.** Extend the image's `host_test.rs` with the acceptance checks. Add or keep `rust_binary_no_panics_test` and add `app_no_panics_test` for the image.
7. **Document.** State the image's policy and the questionnaire answers in the image's design page. If Q10 adds a priority rule, state it in [Thread priorities](./thread-priorities.md).

Commands:

```bash
bazelisk test //services/supervisor/...                                             # policy host tests
bazelisk test //product/caliptra_mcu/tests/supervisor:supervisor_test_emulator
bazelisk test --config=fpga --test_output=streamed //product/caliptra_mcu/tests/supervisor:supervisor_test_fpga
./pw presubmit
```

## Code template

Two files. The policy crate has no `unsafe`, no syscalls and no kernel types.

```rust
// services/supervisor/policy/src/lib.rs
#![no_std]

/// How a child ended. The process converts `ExitStatus` to this.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Exit {
    /// The child called `process_exit` or returned from its entry.
    Exited(u32),
    /// The kernel ended the child after an exception.
    Faulted,
    /// The supervisor terminated the child to restart it after a dependency.
    TerminatedBySupervisor,
    /// Any other status, including ones a later kernel adds.
    Other,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Action {
    /// Restart the child and its dependents after `after_ms`.
    Restart { after_ms: u64 },
    /// Restart the child at once and count no failure.
    RestartNoCharge,
    /// The failure budget is used up. Q5 says what follows.
    Escalate,
}

/// The answers to Q3 and Q4.
#[derive(Clone, Copy, Debug)]
pub struct Policy {
    pub backoff_initial_ms: u64,
    pub backoff_max_ms: u64,
    pub max_restarts_in_window: u32,
    pub window_ms: u64,
}

#[derive(Clone, Copy, Debug)]
pub struct ChildState {
    restarts_in_window: u32,
    window_start_ms: u64,
    backoff_ms: u64,
}

impl ChildState {
    pub const fn new(policy: &Policy) -> Self {
        Self { restarts_in_window: 0, window_start_ms: 0, backoff_ms: policy.backoff_initial_ms }
    }
}

/// Decides what follows the exit of one child at `now_ms`.
pub fn decide(policy: &Policy, state: &mut ChildState, exit: Exit, now_ms: u64) -> Action {
    if exit == Exit::TerminatedBySupervisor {
        return Action::RestartNoCharge;
    }
    if now_ms.saturating_sub(state.window_start_ms) >= policy.window_ms {
        state.window_start_ms = now_ms;
        state.restarts_in_window = 0;
        state.backoff_ms = policy.backoff_initial_ms;
    }
    if state.restarts_in_window >= policy.max_restarts_in_window {
        return Action::Escalate;
    }
    state.restarts_in_window = state.restarts_in_window.saturating_add(1);
    let after_ms = state.backoff_ms;
    state.backoff_ms = state.backoff_ms.saturating_mul(2).min(policy.backoff_max_ms);
    Action::Restart { after_ms }
}
```

The process. `// SLOT` marks what a questionnaire answer fills.

```rust
// supervisor.rs
#![no_main]
#![no_std]

use pw_status::Error;
use supervisor_codegen::handle;
use supervisor_policy::{decide, Action, ChildState, Exit, Policy};
use userspace::process_entry;
use userspace::syscall::{self, ExitStatus, Signals};
use userspace::time::{Clock, Duration, Instant, SystemClock};

struct Child {
    handle: u32,
    name: &'static str,
    /// Indexes into `CHILDREN` of the children to restart after this one.
    dependents: &'static [usize],
}

// SLOT Q1: a server comes before its clients.
const CHILDREN: [Child; 3] = [
    Child { handle: handle::I3C_SERVER_PROCESS, name: "i3c_server", dependents: &[1, 2] },
    Child { handle: handle::MCTP_SERVER_PROCESS, name: "mctp_server", dependents: &[2] },
    Child { handle: handle::MCTP_CONTROL_PROCESS, name: "mctp_control", dependents: &[] },
];

// SLOT Q3, Q4.
const POLICY: Policy = Policy {
    backoff_initial_ms: 100,
    backoff_max_ms: 10_000,
    max_restarts_in_window: 5,
    window_ms: 60_000,
};
// SLOT Q2.
const TICK: Duration = Duration::from_secs(15);

/// Exit code of the supervisor when its wait group fails.
const EXIT_WAIT_GROUP_FAILED: u32 = 1;

fn after(duration: Duration) -> Instant {
    SystemClock::now().checked_add_duration(duration).unwrap_or(Instant::MAX)
}

fn classify(status: ExitStatus) -> Exit {
    match status {
        ExitStatus::Success(code) => Exit::Exited(code),
        ExitStatus::UnhandledException(_) => Exit::Faulted,
        ExitStatus::TerminatedBySyscall => Exit::TerminatedBySupervisor,
        // `ExitStatus` is `#[non_exhaustive]`.
        _ => Exit::Other,
    }
}

/// The earlier of the next tick and the first restart that is due.
fn earliest(tick: Instant, due: &[Option<Instant>; 3]) -> Instant {
    due.iter()
        .flatten()
        .fold(tick, |first, &at| if at.ticks() < first.ticks() { at } else { first })
}

/// Starts each child whose restart is due, then terminates its dependents,
/// which come back through the loop. A child that does not start is tried
/// again after `backoff_max_ms`.
fn start_due(now: Instant, due: &mut [Option<Instant>; 3]) {
    for (child, child_due) in CHILDREN.iter().zip(due.iter_mut()) {
        let Some(at) = *child_due else { continue };
        if at.ticks() > now.ticks() {
            continue;
        }
        match syscall::process_start(child.handle) {
            Ok(()) => {
                *child_due = None;
                terminate_dependents(child);
            }
            Err(e) => {
                pw_log::error!("supervisor: start of {} failed: {}", child.name as &str, e as u32);
                *child_due = Some(after(Duration::from_millis(POLICY.backoff_max_ms)));
            }
        }
    }
}

#[process_entry("supervisor")]
fn entry() -> u32 {
    pw_log::info!("supervisor: started");
    let mut state = [ChildState::new(&POLICY); 3];
    // When each child is started again. `None`: it runs, or it stays stopped.
    let mut due = [None::<Instant>; 3];
    let mut escalated = false;
    for (index, child) in CHILDREN.iter().enumerate() {
        if let Err(e) = syscall::wait_group_add(handle::WG, child.handle, Signals::JOINABLE, index) {
            pw_log::error!("supervisor: cannot watch {}: {}", child.name as &str, e as u32);
            escalated = true; // SLOT Q5
        }
    }
    let mut next_tick = after(TICK);

    loop {
        match syscall::object_wait(handle::WG, Signals::READABLE, earliest(next_tick, &due)) {
            Ok(wake) => {
                let (Some(child), Some(child_state), Some(child_due)) = (
                    CHILDREN.get(wake.user_data),
                    state.get_mut(wake.user_data),
                    due.get_mut(wake.user_data),
                ) else {
                    // The wait group holds an entry that this process did not add.
                    pw_log::error!("supervisor: wake for unknown child {}", wake.user_data as usize);
                    return EXIT_WAIT_GROUP_FAILED; // SLOT Q7
                };
                match syscall::task_join(child.handle) {
                    Ok(status) => {
                        log_exit(child, status); // SLOT Q9
                        if !escalated {
                            match decide(&POLICY, child_state, classify(status), now_ms()) {
                                Action::Restart { after_ms } => {
                                    *child_due = Some(after(Duration::from_millis(after_ms)));
                                }
                                Action::RestartNoCharge => *child_due = Some(SystemClock::now()),
                                Action::Escalate => {
                                    pw_log::error!("supervisor: {} failed too often", child.name as &str);
                                    escalated = true; // SLOT Q5
                                }
                            }
                        }
                    }
                    Err(e) => {
                        // The child stays joinable, so every later wait would
                        // return at once. Stop watching it.
                        pw_log::error!("supervisor: join of {} failed: {}", child.name as &str, e as u32);
                        if syscall::wait_group_remove(handle::WG, child.handle).is_err() {
                            return EXIT_WAIT_GROUP_FAILED; // SLOT Q7
                        }
                        escalated = true; // SLOT Q5
                    }
                }
            }
            Err(Error::DeadlineExceeded) => {}
            Err(e) => {
                pw_log::error!("supervisor: wait failed: {}", e as u32);
                return EXIT_WAIT_GROUP_FAILED; // SLOT Q7
            }
        }

        let now = SystemClock::now();
        if now.ticks() >= next_tick.ticks() {
            on_tick(); // SLOT Q2
            next_tick = after(TICK);
        }
        if !escalated {
            start_due(now, &mut due); // SLOT Q5: halt for host starts nothing more
        }
    }
}
```

The template halts for the host when it escalates: it stops restarting and keeps waiting. With the Q5 default the `Escalate` arm calls `debug_shutdown` in its place.

The loop has one blocking call, the wait. A restart delay is a deadline of that wait and not a sleep, so the supervisor joins other children and runs its tick while a restart is pending. Each path that could make the wait return at once without progress leaves the loop or removes its cause: a wake for an entry that the process did not add, a join that fails, and a failure of the wait itself.

`terminate_dependents` calls `task_terminate` on each dependent and logs an error. A terminated dependent becomes `JOINABLE` with `TerminatedBySyscall`, so the loop joins it and `decide` returns `RestartNoCharge`. `now_ms` converts `SystemClock::now().ticks()` with checked arithmetic. `log_exit` has one arm per `ExitStatus` variant and a wildcard arm.

A `[ChildState; 3]` repeats the child count. Derive both from one constant in real code.

The host tests of the policy crate have one case for each row of this table. A situation that is not in the table is not policy and does not belong in `decide`.

| Situation | `decide` returns |
|---|---|
| First failure of a child | `Restart { after_ms: backoff_initial_ms }` |
| Second failure inside the window | `Restart` with twice the delay |
| Delay would pass `backoff_max_ms` | `Restart { after_ms: backoff_max_ms }` |
| Failure number `max_restarts_in_window + 1` inside the window | `Escalate` |
| Failure after `window_ms` with no failure | `Restart { after_ms: backoff_initial_ms }`, count back to 1 |
| `Exit::TerminatedBySupervisor` | `RestartNoCharge`, count and delay unchanged |
| `now_ms` earlier than `window_start_ms` | No overflow; treated as inside the window |
| `backoff_ms` near `u64::MAX` | No overflow; clamped to `backoff_max_ms` |

## Policy questionnaire

Ask in order. Offer the default first and mark it recommended.

| # | Question | Fills | Default for OpenPRoT |
|---|---|---|---|
| Q1 | Which processes does the supervisor own, and who calls whom? Can a client recover when its server restarts under it? | `CHILDREN` order and `dependents` | Read the `channel_initiator` objects in `system.json5`: each names its `handler_process`. Restart a server, then every client of it. For the runtime: `i3c_server`, then `mctp_server`, then `mctp_control`. |
| Q2 | Should a hung child, one that neither exits nor faults, be detected? What else runs periodically? | `TICK`, `on_tick` | No heartbeat; 15 s tick that does nothing. The supervisor does not touch the watchdog. A heartbeat needs a channel per child and is a larger design. |
| Q3 | How soon may a failed process restart, and do repeated failures slow down? | `backoff_initial_ms`, `backoff_max_ms` | 100 ms, doubling to 10 s |
| Q4 | How many failures in what window before restarts stop? | `max_restarts_in_window`, `window_ms` | 5 in 60 s |
| Q5 | When the budget is used up: halt for the host, keep a safe set running, or reset? | The `Escalate` arm | Report a fatal firmware error and stop. Reset needs the new kernel path in "Reset and watchdog". |
| Q6 | Does any process ending mean the image is done? | Extra arm in `decide` | No. A PRoT image does not end. Test images may end on a named child's clean exit. |
| Q7 | What happens if the supervisor's own wait group fails? | The `Err` arm of `object_wait` | Exit with a named code in a test image. In the runtime image, report a fatal firmware error and stop. |
| Q8 | Is a drain delay needed before the supervisor exits? | A sleep before `return` | None. The console is the kernel's, not a child's. |
| Q9 | What is recorded about each failure, and must it survive a reset? | `log_exit`, extra `system.json5` objects | Log every exit. Nothing persists. Persistence needs a memory region and an owner, and is a separate change. |
| Q10 | What priority does the supervisor's thread get? | `priority` in `system.json5` | Above every application and service, below the interrupt-driven servers. For the runtime that is `Level18`, between `mctp_server` (15) and `i3c_server` (20). |

Q10 has no rule in [Thread priorities](./thread-priorities.md), which covers servers and their clients. The trade-off: a supervisor below a spinning child never runs, and a supervisor above an interrupt-driven server delays that server's FIFO drain while it logs. The default keeps the existing rule that the interrupt-driven server has the highest level of the image.

## Acceptance checks

On-device checks are assertions on log lines in `host_test.rs`, as `product/caliptra_mcu/runtime/host_test.rs` does. The test image has a child built to fail on request.

- [ ] **Policy host tests pass.** `bazelisk test //services/supervisor/...`.
- [ ] **One exit, one restart.** The child calls `process_exit`; the log shows one exit and one restart after the initial delay.
- [ ] **A failure loop is bounded.** A child that exits at start is restarted `max_restarts_in_window` times with growing gaps, then the escalation line appears once.
- [ ] **Escalation does what Q5 chose.** For halt: the other children still answer, and the failing child is not restarted.
- [ ] **Dependents follow their server.** End the server while its client waits. The client is terminated, restarted after the server, and completes a transaction.
- [ ] **A fault is caught.** A child takes an exception; the log shows `Faulted` and a restart. Run this on `_fpga`. The emulator does not fault a user-mode access to an address that no PMP entry covers ([Pull Request Workflow](../pr-workflow.md)), so a stray pointer is not a usable injection there.
- [ ] **No panic paths.** `rust_binary_no_panics_test` and `app_no_panics_test` pass for the image.
- [ ] **Presubmit passes.** `./pw presubmit`.
- [ ] **Both products were run.** The pull request names the `_emulator` and `_fpga` targets that were run, or says that the FPGA tests were not run.

## Invariants

These hold for every answer to the questionnaire. A change that breaks one is rejected in review.

- The supervisor's `system.json5` entry has no `channel_*`, `interrupt` or `memory_mappings`.
- One wait group, one loop, one thread. `user_data` is an index into `CHILDREN` and is checked before use.
- `task_join` once per wake-up, before `process_start`.
- The wait is the only blocking call of the loop. A restart delay is a deadline of the wait.
- A child whose join fails is removed from the wait group.
- A child whose start fails is tried again.
- No `unwrap`, `expect`, `[]`, `Instant + Duration`, or unchecked integer arithmetic. No `unsafe`.
- The classification of `ExitStatus` has a wildcard arm.
- `decide` calls no syscall and is tested on the host.
- A dependent is restarted through the loop, never by a nested wait.
- `process_start` returns when the process is runnable, before its server loop is ready. A client's first call after a restart can fail and is retried by the client.

## Other chips

| | Caliptra MCU | AST10x0 | Earl Grey |
|---|---|---|---|
| Directory | `product/caliptra_mcu/` | `target/ast10x0/` | `product/earlgrey/` |
| System file | `system.json5.tmpl` through `veer_system_config` | `system.json5` | `system.json5` |
| Image rule | `veer_system_image` | `system_image` with `platform = "//target/ast10x0"` | see `product/earlgrey/defs.bzl` |
| Run | `<name>_emulator`, `<name>_fpga` | `--config=virt_ast10x0`, pass or fail by UART sentinel | `--test_tag_filters=+qemu` |
| `process` objects used today | Yes, in `tests/supervisor/` | Yes, in the process termination stress test | No |

"Reset and watchdog" is about Caliptra MCU only. Read the chip's target sources for the same facts before answering Q5 and Q7 elsewhere.

## Known gaps

`pw_kernel` is experimental (`pw_kernel/design.rst`). The policy crate and the process of the code template have not been compiled. The syscalls of the template, and the `handle::` names formed from the object names in upper case, are the ones that the test image in `product/caliptra_mcu/tests/supervisor/` uses.

A restarted process was checked for a request left on its channel, and none was found. Its interrupt objects and wait groups were not checked. With the Q2 default a hung child is not detected, and with the Q5 default one service that keeps failing stops the whole image.
