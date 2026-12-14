# Supervision

This page says what the OpenPRoT runtime image for the Caliptra MCU does when
one of its processes fails, and why. The image is
[`product/caliptra_mcu/runtime/`](https://github.com/OpenPRoT/openprot/tree/main/product/caliptra_mcu/runtime),
the OpenPRoT firmware for the MCU of a Caliptra Subsystem. It provides what
the specification of
[caliptra-mcu-sw](https://github.com/chipsalliance/caliptra-mcu-sw) asks of
that firmware, as a set of `pw_kernel` processes. caliptra-mcu-sw is the
CHIPS Alliance repository that holds the MCU's specification, a reference
runtime on Tock, the MCU ROM and a software emulator; OpenPRoT replaces the
runtime and keeps the rest. The design on this page applies to every process
the image will have. Its first three processes, the services that carry MCTP
over I3C, are the worked example throughout.

In short: when a process fails, the image reports a fatal firmware error to
the SoC through the MCI, with a code that says which process failed and why,
stops the watchdog and halts. It does not restart the process or run on
without it. A process that stops making progress without failing is detected
by a gated restart of the watchdog, described under [Watchdog](#watchdog).
[Status](#status) says which parts of the design the image has.

The page is for the engineers who integrate the MCU into an SoC and need to
know what they will see and when, for reviewers of the firmware's security,
and for developers who add a process to the image or build a supervisor for
another OpenPRoT product.

[MCI events and errors](./mci-events.md) covers what this page leaves out:
what the image does about a hardware error and about Caliptra's request for
an MCU reset.

## Terms

The terms of the Caliptra Subsystem are in
[Terminology](../../architecture.md#terminology). This page also uses:

- **Runtime image.** The firmware that the MCU runs after its ROM, a system
  image for `pw_kernel`: a kernel and a set of userspace processes.
- **Process and service.** A `pw_kernel` process has its own memory and one
  or more threads. Most processes of the runtime image are services, which
  answer requests from other processes or from outside the MCU, and the page
  uses "process" for the general case. The kernel ends a process that faults,
  and a process can exit on its own.
- **Kernel thread.** A thread that runs in the kernel and not in a process.
  The bootstrap thread, which starts the processes and then restarts the
  watchdog, is one.
- **`system.json5`.** The file that declares the processes of an image, and
  for each process its memory, its threads and the kernel objects it holds.
  Pigweed's system generator turns it into the code that creates them. The
  runtime image keeps the file as a template, `system.json5.tmpl`, in which
  the build substitutes the addresses and interrupt numbers of the product.
- **Supervisor.** The process of the image whose job is to notice that another
  process has ended. The kernel provides the objects it is built from, and
  the image gives them to this process alone.
- **Wait group and process object.** Kernel objects declared in
  `system.json5`. A process object stands for another process and can be
  waited on until that process has ended, then joined to learn how it ended.
  A wait group lets one thread wait on several objects at once. A process can
  wait on, join or terminate only the processes for which its entry declares
  a process object.
- **Process ID.** The number by which the SoC learns which process failed:
  the position of the process in the image's `system.json5`, counted from 0.
  Each image publishes its table of process IDs on this page; see
  [Process IDs](#process-ids).
- **App.** The one binary that Pigweed's system generator builds from the
  processes of an image, a `multi_process_app`. The processes share its entry
  point and its panic handler.
- **Target.** The crate of an image that the kernel calls for what is
  specific to the product: `Target::main`, which the bootstrap thread runs,
  and `Target::shutdown(code: u32) -> !`, which the kernel calls when a
  process asks for a shutdown. In the runtime image it is
  [`product/caliptra_mcu/runtime/target.rs`](https://github.com/OpenPRoT/openprot/blob/main/product/caliptra_mcu/runtime/target.rs).
- **`debug_shutdown`.** The `pw_kernel` syscall by which a process asks the
  kernel to shut the image down, with a 32-bit code. The kernel passes the
  code to the target's `shutdown` function, and the image decides what a
  shutdown means. The kernel compiles the syscall into every build; the name
  does not mark a debug-only build.
- **Transport.** A service that carries messages for other services and
  holds no keys, sessions or measurements.
- **Level.** A thread's scheduling priority, `Level0` to `Level31`, higher
  being more important. [Thread priorities](../thread-priorities.md) has the
  rules the image follows.
- **MCI.** The Manufacturer Control Interface, the register block through
  which the MCU reports errors to the SoC. `FW_ERROR_FATAL` holds one error
  code and `FW_EXTENDED_ERROR_INFO` holds eight words of details. The block
  is mapped in the kernel and in no process.
  [MCI events and errors](./mci-events.md) describes it.
- **Watchdog.** A timer in the MCI that resets the MCU through a non-maskable
  interrupt unless firmware restarts it before it expires. To restart the
  watchdog is to set its timer back to the start; the page uses the word in
  that sense for the watchdog and in the ordinary sense for a process. The
  ROM starts the watchdog before the runtime image runs.
- **Emulator and FPGA.** The two products on which the image runs: the
  software emulator of caliptra-mcu-sw, and a Caliptra Subsystem bitstream on
  a VCK190 board. [Caliptra MCU](./README.md) describes both.

## The processes of the image

caliptra-mcu-sw's specification lists what the MCU firmware provides: the
MCTP, PLDM, PLDM firmware update, OCP streaming boot and SPDM attestation
stacks, and services for image loading, attestation, firmware update,
certificate storage, life cycle, secure debug unlock, anti-rollback, key
management, cryptography and logging
([MCU SDK features](https://github.com/chipsalliance/caliptra-mcu-sw/blob/main/docs/src/mcu.md#sdk-features)).
In caliptra-mcu-sw's reference runtime
([Runtime Specification](https://github.com/chipsalliance/caliptra-mcu-sw/blob/main/docs/src/runtime.md))
the hardware is served inside the Tock kernel, and the flows run as
asynchronous tasks of one user-mode app: image loading, SPDM, the MCU
mailbox, firmware update, the certificate store, measurements and
vendor-defined messages are modules of that app.

The OpenPRoT runtime image provides the same things as processes of
`pw_kernel`, each with its own memory and only the device mappings and
channels its `system.json5` entry declares. The processes fall into classes,
and the class says what the image loses when the process fails:

| Class | What a process of the class holds | Processes |
|---|---|---|
| Hardware server | A mapping of a device, which no other process has, and the state of the device | `i3c_server`; the flash partition service, which owns both flash controllers ([Flash partition service](./flash-partition-service.md)); the server for the MCU mailbox; the client of Caliptra's mailbox, through which the image reaches Caliptra's cryptography, key management and attestation |
| Transport | Routing state: endpoint IDs, in-flight messages, the signals it uses with its hardware server | `mctp_server` |
| Protocol responder | The state of the requests it is answering | `mctp_control`; the SPDM responder; the PLDM responder; the responder for vendor-defined messages |
| Holder of security state | Sessions, keys, certificates or measurements that the trust of the platform depends on | The SPDM responder, for its sessions; the certificate store; the process that holds measurements |
| Platform flow | A sequence with side effects outside the MCU, such as a flash write, a fuse write or a reset release | The image loader, with its anti-rollback check; the firmware update, which carries PLDM firmware update; the OCP recovery agent, which carries OCP streaming boot ([OCP Recovery](../ocp-recovery-agent.md)); the orchestrator ([Orchestrator](../orchestrator/orchestrator-overview.md)); life cycle, secure debug unlock and ownership transfer |
| Telemetry and logging | A record that is only useful if it is complete | The logger |

A process can be in more than one class: the SPDM responder answers requests
and holds sessions. Which of these are processes of their own and which are
parts of another is decided as each is built; the class of a process follows
from what it holds, whatever the split.

The orchestrator supervises platform components outside the MCU: it releases
them from reset, waits for them to report ready, and recovers them. The
image's supervisor watches the processes inside the MCU, the orchestrator's
process among them. The two watch different things and do not overlap.

## Requirements

The image is the firmware of a platform root of trust, and the SoC that
contains it depends on its services. The design follows from four
requirements:

1. A failure of any process is visible to the SoC.
2. The image does not run on with a process missing.
3. The SoC can tell which process failed and why.
4. The image does not hide a failure by repairing it.

## Policy: fail-stop

When a process fails, the image reports a fatal firmware error to the SoC and
stops. It starts no process again, whatever its class.

A stopped image is a state that the SoC can see and act on. An image that has
started a process again looks healthy, and every class in the table above
holds something that a restart loses or leaves half done: a device in an
unknown state, routing that the peers still assume, a request half answered,
a session or a measurement, a flash write in flight, a log with a gap. An
image that runs on without the process looks healthy too and does not
answer.

A restart would also strand the process's clients. The kernel does not wake a
caller when the server it is waiting for exits; the caller learns of it only
when its own deadline passes, and the clients of the image's services pass no
deadline. A restarted server would therefore come up with its old clients
still blocked on the old one. Under fail-stop that case does not arise,
because the whole image stops when a process ends.

caliptra-mcu-sw's reference runtime has the same policy at a coarser grain.
Its board, the code that starts the Tock kernel, gives the kernel Tock's
`PanicFaultPolicy`, under which a fault in any process panics the kernel,
and its user app's panic handler ends the app, with the same effect. Because that app runs
every flow as a task on one executor, a failure in any flow takes the whole
app and then the kernel. The kernel's panic handler writes to the console and
not to the MCI, and the board turns the watchdog off before the kernel loop
starts. The OpenPRoT image keeps the policy, applies it per process, reports
the failure to the SoC through the MCI, and keeps the watchdog running until
the stop path stops it.

## Failure model

A process can fail in six ways. The image detects four of them with the
supervisor and the stop path, and the other two with the watchdog.

| Failure | Detected by | What follows |
|---|---|---|
| The process detects an error that it cannot handle | The process | It asks for a shutdown with the code of the error. |
| The process panics | The panic handler of the app | It asks for a shutdown with the line of the panic. |
| The process faults, for example on an access outside its memory | The supervisor | The kernel ends the process. The supervisor asks for a shutdown with the ID of the process. |
| The process returns from its entry or exits | The supervisor | The supervisor asks for a shutdown with the ID of the process. |
| The process stops making progress and does not end | The watchdog | The bootstrap thread stops restarting the watchdog and stops the image. See [Watchdog](#watchdog). |
| The supervisor faults or stops making progress | The watchdog | The same. |

The supervisor is a process too, and the first row covers it: when one of
its own syscalls fails, it asks for a shutdown with the error of that
syscall.

The kernel also ends a process when another process asks it to, with the
`task_terminate` syscall. A process can terminate only a process for which
it holds a process object, so in the runtime image only the supervisor could,
and it does not. The supervisor reports a process that was terminated the
same way as one that faulted.

## Mechanism

### The stop path

Every detected failure ends in the same function. A process asks the kernel
to shut down with the `debug_shutdown` syscall, and the kernel calls the
`shutdown` function of the image's target. In the runtime image that function
is `stop_after_shutdown` in
[`product/caliptra_mcu/fatal_stop.rs`](https://github.com/OpenPRoT/openprot/blob/main/product/caliptra_mcu/fatal_stop.rs).
It reads the ID of the process that made the syscall, turns interrupts off,
writes the details and then the code `0xf000_0002` to the MCI, stops the
watchdog and spins. With the watchdog stopped, its non-maskable interrupt
does not make the ROM start the image again and overwrite what the image
reported. The MCI is mapped in the kernel only, so the stop path is the one
place that writes these registers for a process, and no process can write or
clear them itself. `0xf000_0002` is the code that
[Fatal error codes](./mci-events.md#fatal-error-codes) lists for a shutdown
that a process asked for, next to the code for a hardware error and the codes
that the ROM writes to the same register.

A process of the image asks through the crate `util/shutdown`, which takes
an error code of `util/error`, so that word 0 of the details is always a
`util/error` code. Pigweed's own wrapper, `userspace::syscall::debug_shutdown`,
makes the same syscall and takes a `pw_status` code only; the processes do
not use it.

### What ends a process

Each process asks for a shutdown on an error that ends it, and what counts as
such an error is the process's own decision, by its class. A hardware server
ends on an error of its device that it cannot clear. A transport or a
responder ends on an error of its own channels or its own state, and not on
a malformed or unexpected message from a peer, which it answers or drops; see
[Security considerations](#security-considerations). A platform flow ends on
an error that leaves its sequence in a state it cannot finish or undo. A
holder of security state ends on any error that could have touched that
state. In the worked example, the I3C and MCTP servers end when their serving
loop returns an error, and the MCTP control responder ends when its endpoint
ID is refused, when it cannot get a listener, and when a receive fails.

### The supervisor

The kernel ends a process that faults and lets the others run on. It tells no
process of the image unless one waits for it. The `supervisor` process is the
one that waits. Its entry in `system.json5` has a wait group and a `process`
object for each other process of the image. It adds the objects to the wait
group, waits without a deadline until one of the processes can be joined,
joins it, logs its name and how it ended to the console, and asks for a
shutdown. The loop is the crate
[`services/supervisor/fail-stop`](https://github.com/OpenPRoT/openprot/tree/main/services/supervisor/fail-stop).

The supervisor keeps no state, serves no channel and maps no device, so it
has little that can fail. Its thread is at `Level25`, above every other
process, so that it runs as soon as one ends. It calls no process and no
process calls it, so the rule that a server is above its clients
([Thread priorities](../thread-priorities.md)) does not bind it.

The supervisor costs the image one process with 4 KiB of RAM and a 2 KiB
kernel stack, and one process object in its entry for each process it
watches.

### The panic handler

A process that panics does not end, so the supervisor does not see it.
Pigweed generates the entry point of a `multi_process_app`, and with it one
panic handler that the processes of the app share. The handler asks for a
shutdown with the line of the panic. This is a local patch to Pigweed,
[`third_party/pigweed/multi_process_app_panic.patch`](https://github.com/OpenPRoT/openprot/blob/main/third_party/pigweed/multi_process_app_panic.patch),
because the generated handler only loops.

The patch applies to every image of the repository that has a
`multi_process_app`. In an image whose target does not define `shutdown`,
Pigweed's default `shutdown` panics in the kernel with the code, and the
kernel's panic handler logs the location of that panic and loops forever.
Such an image halts with the code in its console and nothing in the MCI.

Firmware code must not have a panic path
([Coding Style](../../coding-style.md)), and the handler is the backstop for
a path that is there all the same.

### Adding a process

A process that joins the runtime image takes part in the design through
these points, each stated above:

- Its entry in `system.json5.tmpl` gives its thread a level below `Level25`
  that follows [Thread priorities](../thread-priorities.md). Its position in
  the file is its process ID; a new process goes at the end, so that the IDs
  before it do not change.
- The supervisor's entry gets a `process` object for it, and the supervisor's
  table of children in
  [`product/caliptra_mcu/runtime/supervisor.rs`](https://github.com/OpenPRoT/openprot/blob/main/product/caliptra_mcu/runtime/supervisor.rs)
  gets a row with that object's handle, the process's name and its ID. The
  entry and the table look like this:

  ```json5
  {
    name: "supervisor",
    ram_size_bytes: 0x1000,
    objects: [
      { name: "wg", type: "wait_group" },
      // linked_process is the name in the #[process_entry] of the process.
      { name: "i3c_server_process", type: "process", linked_process: "i3c_server" },
      { name: "mctp_server_process", type: "process", linked_process: "mctp_server" },
      { name: "mctp_control_process", type: "process", linked_process: "mctp_control" },
      { type: "thread", name: "supervisor_thread", kernel_stack_size_bytes: 2048, priority: "Level25" },
    ],
  },
  ```

  ```rust
  const SERVICES: [Child; 3] = [
      Child { handle: handle::I3C_SERVER_PROCESS, name: "i3c_server", id: 1 },
      Child { handle: handle::MCTP_SERVER_PROCESS, name: "mctp_server", id: 2 },
      Child { handle: handle::MCTP_CONTROL_PROCESS, name: "mctp_control", id: 3 },
  ];
  ```

- The row joins the table in [Process IDs](#process-ids), which is part of
  the contract with the SoC.
- On an error it cannot handle, the process calls `util/shutdown` with a
  `util/error` code. A process with errors of its own declares a two-letter
  module for them, a `pub const ErrorModule` in the crate that owns the
  errors, as `services/mctp/control` declares `MC`. `util/error` holds the
  generic modules (`KE`, `PN`, `SV` and others). There is no central list of
  modules, so a new one is checked against the existing declarations for a
  clash, and `util/error`'s README asks for ASCII letters.
- It has no panic path, per [Coding Style](../../coding-style.md); the panic
  handler is a backstop and reports less than a code of the process's own.
- It decides, by its class, which of its errors end it, and handles the
  rest.
- Once the gated watchdog restart is built, it shows progress to the
  supervisor at the interval of its class ([Watchdog](#watchdog)).

Another product that wants the same behaviour needs a target whose
`shutdown` reports to its own platform as `stop_after_shutdown` does to the
MCI, and a supervisor process built as the runtime image's is, from the
crate `services/supervisor/fail-stop`.

## What the SoC sees

After a shutdown that a process asked for, the SoC reads the code
`0xf000_0002` in the `FW_ERROR_FATAL` register of the MCI and the details in
the eight words of `FW_EXTENDED_ERROR_INFO`. The registers keep their values
until the subsystem is reset. How the MCI signals a fatal error to the SoC
is in [The error outputs to the SoC](./mci-events.md#the-error-outputs-to-the-soc).

| Word | Content |
|---|---|
| 0 | An error code of `util/error`, which says why the image stopped. |
| 1 | The ID of the process that asked for the shutdown, written by the kernel. |
| 2 to 7 | 0 |

The kernel writes word 1 from the process that made the syscall, so a process
cannot claim to be another. Word 0 comes from the process; see
[How far the details can be trusted](#how-far-the-details-can-be-trusted).

An error code of `util/error` has a module in its upper 16 bits, which reads
as two ASCII letters, and a value of the module in its lower 16 bits.

| Word 0 | Who asked | Value |
|---|---|---|
| `0x4b45_....` (`KE`) | A process that detected an error for which it has no module of its own, or the supervisor when one of its syscalls failed | The [`pw_status`](https://pigweed.dev/pw_status/) code of the error, 1 to 16. |
| `0x4d43_....` (`MC`) | `mctp_control` | A code of [`services/mctp/control`](https://github.com/OpenPRoT/openprot/blob/main/services/mctp/control/src/lib.rs), for example a refused endpoint ID. |
| `0x5356_....` (`SV`) | The supervisor | A process that it watches ended. Bits 15 to 8: 1 if the process exited, 2 if it faulted or was terminated. Bits 7 to 0: the ID of that process. |
| `0x504e_....` (`PN`) | The panic handler of an app | The line of the panic in its source file: 0 if the panic has no location, and `0xffff` if the line is `0xffff` or above. |

A process that declares a module of its own adds a row to this table.

### Process IDs

The process ID is the position of the process in the image's `system.json5`,
counted from 0, which is also the index that Pigweed's system generator gives
the process. The table is part of the contract with the SoC: a new process
goes at the end of the file and takes the next ID, and an ID is never reused
or reassigned.

| Image | ID | Process |
|---|---|---|
| Runtime image | 0 | `supervisor` |
| Runtime image | 1 | `i3c_server` |
| Runtime image | 2 | `mctp_server` |
| Runtime image | 3 | `mctp_control` |

Three examples:

| Failure | Word 0 | Word 1 |
|---|---|---|
| `mctp_server` faults | `0x5356_0202` | 0, the supervisor |
| `mctp_server` panics at line 212 of a source file | `0x504e_00d4` | 2 |
| The serving loop of `i3c_server` ends with `Unavailable` | `0x4b45_000e` | 1 |

The details have these limits. A panic is reported with its line and not its
file, so the process and the sources of the image narrow it down and may not
settle it. A process that reports in the module `KE` gives a `pw_status`
code, where one value can have several causes. The log of the image has the
cause in every case, for a SoC that records the console.

### How far the details can be trusted

The stop path writes the eight words of details and then the code
`0xf000_0002`, with interrupts off, on the MCU's single core, and does not
return. Neither a second process nor the interrupt handler for a hardware
error can write the registers in the middle of the sequence. The design rests
on four assumptions. The first three are about the hardware and have not
been confirmed against it; the fourth is about the software:

- The writes reach the MCI in the order of the source, and the SoC cannot
  read the registers between two of them.
- Neither Caliptra nor the SoC writes `FW_ERROR_FATAL` or
  `FW_EXTENDED_ERROR_INFO` while the MCU is stopped.
- The watchdog does not expire between the start of the stop path and the
  point where the stop path stops it. If it did, the ROM would start the
  image again and overwrite the registers. See [Watchdog](#watchdog).
- The code in word 0 is honest. It comes from the process, and any process
  can call `debug_shutdown` with any code, so a compromised process can report
  a code that does not match its failure. Word 1 is the kernel's and says
  which process it was. See
  [Security considerations](#security-considerations).

## Watchdog

The ROM starts the watchdog, and the kernel's bootstrap thread restarts it
once a second
([MCI events and errors](./mci-events.md#watchdog-and-non-maskable-interrupt)).
The bootstrap thread runs `Target::main` in
[`product/caliptra_mcu/runtime/target.rs`](https://github.com/OpenPRoT/openprot/blob/main/product/caliptra_mcu/runtime/target.rs):
after it starts the processes it loops forever, restarting the watchdog and
sleeping for the restart interval. It never returns, and nothing it does
depends on a process. The supervisor cannot see it either: the supervisor's
wait group holds process objects, and the bootstrap thread is a kernel
thread.

Two kinds of failure therefore leave the watchdog restarted and the image
apparently healthy, if the restart is left as it is:

- A process that stops making progress. A process that waits forever on a
  receive, or that spins at a level that does not keep the bootstrap thread
  from running, is not detected. A spin above the bootstrap thread's level
  lets the watchdog expire, which resets the MCU and starts the image again
  through the ROM, with no code written to the MCI.
- The supervisor itself. If it hangs, nothing notices. If it faults, the
  kernel ends it and nothing joins it.

The watchdog is the only mechanism that can detect a hang, so the question is
which part of the image decides that it is restarted, and which part writes
the register.

### The options

1. **Leave the restart as it is.** The bootstrap thread restarts the watchdog
   on its timer, and a hang is not detected.
2. **The supervisor restarts the watchdog.** The supervisor maps the watchdog
   and restarts it from a timed wait. This detects a supervisor that dies,
   because the restarts stop. It puts the MCI block, which also holds the
   fatal-error registers, in a userspace process, and it does not report the
   failure: when the supervisor dies the watchdog expires, its non-maskable
   interrupt makes the ROM start the image again, and no code is written. The
   SoC sees a reset with no cause. It also detects a hung process only if
   processes report progress to the supervisor.
3. **The supervisor decides, the bootstrap thread restarts.** Each process
   shows progress to the supervisor at an interval. The supervisor reports to
   the bootstrap thread that every process did and that it is itself running.
   The bootstrap thread restarts the watchdog only while the report is
   recent. When the report is late, the bootstrap thread writes a fatal code
   and the details to the MCI, stops the watchdog and stops the MCU, as
   `stop_after_shutdown` does.

### The decision

Option 3 is the design. The reasons:

- The MCI stays in the kernel. No userspace process gets a mapping of the
  block that holds the watchdog and the fatal-error registers, so a
  compromised process can neither stop the watchdog nor forge a report. The
  stop path has this property, and the restart keeps it.
- A hang becomes a visible stop. The SoC reads a code and the details
  instead of seeing a reset through the NMI and the ROM. The fail-stop policy
  gives faults, exits and panics the same property, and a hang should not be
  the one failure that is reported differently.
- A dead supervisor is detected. A supervisor that hangs or faults stops
  reporting, the bootstrap thread stops restarting the watchdog, and the
  image stops with a code. This closes the second gap without a second
  supervisor.
- The decision stays in one place. The supervisor already learns when a
  process ends; it is the process that should learn when one stops making
  progress. It collects the reports of the processes so that the bootstrap
  thread waits on one source, however many processes the image has.
- The change to the bootstrap thread is small. The loop already wakes at the
  restart interval; the change gates the restart on the time of the last
  report and adds the stop when the report is late.

The costs that were accepted:

- The supervisor gains a channel in from each process and a report out, and
  state: the time of the last report from each. The argument that it has
  little that can fail weakens. Its level, `Level25`, keeps it above its
  clients as the rule for servers requires.
- Each process loop gets a wait with a deadline and a report on each wake.
  A process that blocks on a receive with no deadline has to wake on a timer
  to show progress.
- A report that is late on a loaded system is a false stop, which is a
  denial of service. The intervals have to be chosen with margin, and the
  emulator cannot validate them, because its timing differs from the FPGA.
- The bootstrap thread becomes a second stop path. It has no asking process,
  so the details for a late report need a shape of their own, which says
  which process was late.

Option 3 depends on a way for a kernel thread to receive a report from a
process. The objects of `system.json5` connect processes with each other; a
kernel object that a kernel thread waits on from userspace would be new, and
is a change to `pw_kernel`. If that change cannot be made, option 2 is the
design instead, with its costs.

Option 3 does not cover a hang in the bootstrap thread itself or a fault in
the kernel. Those end in the watchdog expiring and the ROM starting the image
again with no code, under option 3 as under option 1. For the SoC, a reset
of the MCU with `FW_ERROR_FATAL` clear is the signature of such a hang, and
of every hang until option 3 is built.

### What the design leaves to its implementation

- How a process that waits for a request shows progress without being
  called, and what interval each class of process uses. A platform flow in
  the middle of a long flash erase and a responder idle between requests
  have different notions of progress.
- How the heartbeat interval, the report interval, the bootstrap thread's
  tolerance and the ROM's timer 1 period nest. The ROM sets the period from
  its straps or to 800 million cycles, and the image does not change it. If
  the tolerance is too wide a hang is detected late; if it is too narrow the
  watchdog fires before the fatal code is written.
- The code and the layout of the details for a late report.
- The level of the bootstrap thread, which decides which spinning threads
  keep it from restarting the watchdog. It is not set in `target.rs`. The
  scheduler's default for a thread with no level set is `Level15`, and
  whether the bootstrap thread takes that default has not been confirmed.

## What the SoC does next

The image does not decide what follows a stop. It leaves the MCU stopped with
the code and the details in the MCI and the watchdog off, and it runs again
only after the SoC resets or power-cycles the subsystem.

What the SoC should do with `0xf000_0002` is the SoC's design: reset the
MCU, start a recovery flow, or hold the platform. A failure that repeats on
every boot gives a loop of resets if the SoC resets without a limit, and the
image keeps no count of earlier stops that the SoC could use.

## Readiness

Failure has a mirror, readiness, which this page does not design. The MCI's
firmware flow status has a milestone bit for each service the SoC waits for:
`FIRMWARE_MAILBOX_READY`, `FIRMWARE_SPDM_MCTP_READY`,
`FIRMWARE_SPDM_DOE_READY` and `FIRMWARE_PLDM_READY`, after
`FIRMWARE_OS_INITIALIZED`. caliptra-mcu-sw's runtime sets them as each of its
services comes up. The OpenPRoT runtime image sets `FIRMWARE_OS_INITIALIZED`
when its kernel starts. A process of the image cannot set a milestone itself,
because the MCI is mapped in the kernel only, so a readiness design needs a
path from a process to the kernel, as the watchdog design does.

## Security considerations

Any process of the image can stop it, because `pw_kernel` offers
`debug_shutdown` to every process and the image does not restrict it. A
compromised process can therefore take the root of trust down at will, and
can do so with a code that blames another cause; the kernel-written process
ID in word 1 says which process did it.

A failure that a peer can cause from outside the MCU, such as a packet that a
service does not handle, stops the root of trust for the whole platform. With
the fail-stop policy an error in the handling of input is a denial of
service. The bound on this is in the processes and not in the policy: a
transport or a responder treats a malformed or unexpected message as input to
answer or drop, and ends only on an error of its own state or channels.

The stop path turns interrupts off and spins. It does not clear the RAM of
the processes, so whatever keys, sessions and measurements the image held
stay in RAM until the subsystem is reset or power-cycled.

Nothing about a failure survives a reset of the subsystem. A verifier cannot
tell a first boot from a boot that follows a stop, unless the SoC reads the
registers before it resets.

## Status

The runtime image has the stop path, the supervisor and the panic handler,
and the three MCTP over I3C processes ask for a shutdown on the errors that
end them. Each of the three mechanisms is tested in an image of its own on
the emulator, where a process asks for a shutdown, panics, or executes an
illegal instruction, and the test reads the code and the details from the
MCI and checks that the watchdog is stopped. No test makes a process of the
runtime image itself fail, no test makes a supervised process exit, and the
`_fpga` targets of the tests have not been run.

The image differs from this page in these points:

- Words 1 to 4 of the details hold the first 16 bytes of the name of the
  thread that asked, in ASCII, the first byte in the low byte of word 1:
  `i3c_server_thread`, `mctp_server_thread`, `mctp_control_thread` or
  `supervisor_thread`, whose first 16 bytes differ. The `SV` code's low byte
  is the position of the process in the supervisor's table, counted from 0
  without the supervisor: 0 for `i3c_server`, 1 for `mctp_server`, 2 for
  `mctp_control`. The kernel does not keep the generator's process index, so
  writing the process ID needs a change to `pw_kernel`: an index on each
  process and an accessor for the current one.
- The gated watchdog restart of option 3 is not built; the bootstrap thread
  restarts the watchdog on its timer. The process-to-kernel path it needs is
  the same one that a readiness design needs.
- The processes' binary contains the panic that the compiler emits for an
  array index out of bounds, so a panic path exists and the panic handler is
  reachable.
- The first three processes report their errors in the module `KE`, except
  for `mctp_control`'s refused endpoint ID, which has a code in `MC`.

The watchdog decision answers
[openprot#1025](https://github.com/OpenPRoT/openprot/issues/1025).

## Open items

- The `pw_kernel` change for the process ID and for the report from a
  process to a kernel thread, and whether it can land upstream or stays a
  local patch like the ones `MODULE.bazel` lists.
- The reaction of the SoC to `0xf000_0002`, and a limit on resets.
- A readiness design ([Readiness](#readiness)).
- Removal of the panic paths from the processes.
- Modules of their own for the errors of `i3c_server` and `mctp_server`.
- A limit on which processes can ask for a shutdown.
- A record of a failure that survives a reset.
- Whether the stop path clears the RAM of the processes before it spins.
