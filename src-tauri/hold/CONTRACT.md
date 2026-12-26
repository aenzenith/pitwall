# pitwall-hold: the holder contract

A holder is a small process that owns one terminal tab's or one chat's child process, so that the
child outlives Pitwall: an update's restart, a quit with "Ajanlar çalışsın, kapat", a crash, a
`tauri dev` restart and a switch between the installed app and a dev build. Pitwall's core is a
client of its holders. This file is the contract between the two; a change to it is a change to
every holder still alive on users' machines, so it only grows (§12).

Terms: **holder** (the process), **child** (the shell, `claude -p`, `codex app-server`),
**controller** (the one core connection allowed to act), **epoch** (a counter that grows with each
controller), **client id** (`cid`, random per core process), **op** (a client operation id),
**seq** (a position in an output stream or a chat log), **checkpoint** (an opaque blob the core asks
the holder to keep), **intent** (what the holder does when no controller is left).

Revision 3 (8 Dec 2026), after two phase 0 reviews: launch is a two-step commit, ops are
deduplicated per client id with payload hashes, chat inputs carry a recovery note and are logged
before they are written with what was written, snapshots carry the parser's pending bytes, large
payloads are fragmented, liveness is three-valued, discovery is serialized across Pitwalls, and the
holder runs from an immutable copy.

## 1. What a holder does and does not do

Does: owns the child, its PTY (ConPTY on Windows) or its three pipes, and its containment (unix:
its session; Windows: a job of its own); drains the child's output always; keeps a terminal model
(`alacritty_terminal`) and a bounded history of logical lines, or a chat's two-way line log and its
checkpoint; answers terminal queries; keeps an op ledger; knows its intent; keeps a payload-free
trace.

Does not: understand Claude's or Codex's protocol; write anything to disk but its meta file; log;
change process-wide state when hosted in-process (working directory, environment, signal
dispositions, panic hook, resource limits); keep running silently when containment fails.

The same server code runs either detached (its own process, the `pitwall-hold` binary, built with
`panic = "unwind"`) or in-process on threads inside Pitwall (`Host::InProcess`). The in-process host
is used for tests, for the migration phase and for sessions deliberately tied to Pitwall (a Windows
administrator tab). Pitwall's release build aborts on panic, so the in-process host runs without the
model there (no snapshot, no query answers: today's behaviour); it is never offered a session that
asked to be detached. A session that asked to be detached and could not be is reported as tied
(`tied: true`) and shown as such; it is never silently downgraded.

## 2. The binary

The holder never runs from the app bundle, the AppImage's mount or cargo's target folder, which an
update, the end of the app or a rebuild replace under it. Before a launch the core copies the bundled
`pitwall-hold` (and on Windows `conpty.dll` and `OpenConsole.exe`) into
`<app data>/hold/bin/<first 16 hex digits of the SHA-256 of those files, one after the other>/`,
through a temporary folder renamed into place, and launches it from there; the holder loads its ConPTY files by full path from
its own folder. Each meta names its folder (`bin`); at a start, under the discovery lock (§5), a
folder that no meta names (alive, unknown or pending) and that is older than a minute is removed.

## 3. Launch: a two-step commit

The core never puts a secret, an argument of the child or an environment variable on the holder's
command line, and the child is never started without a controller that asked for it.

1. The core starts `<bin> launch` with stdin and stdout piped. unix: the launcher is a fresh,
   single-threaded process (never a fork of Pitwall's); on Linux it runs under
   `systemd-run --user --scope --collect --quiet` when `systemd-run` exists and the user manager
   answers. Windows: the core starts `<bin> serve` itself with `DETACHED_PROCESS |
   CREATE_NEW_PROCESS_GROUP | CREATE_NO_WINDOW | CREATE_BREAKAWAY_FROM_JOB`, retried without
   breakaway when Pitwall's job refuses it. The holder undoes what that start hands down: it takes
   Ctrl+C again (a new process group ignores it, and so would every child), and makes its own
   folder its working folder, so that it keeps none of Pitwall's or the project's locked.
2. The core writes one JSON line, the **boot**, and closes stdin: `{ "v": 1, "id": "<uuid>",
   "dir": "<hold dir>", "token": "<64 hex>", "kind": "pty"|"pipe", "spawn": { "argv": [...],
   "env": [[k, v], ...], "cwd", "cols", "rows" }, "intent", "tab": {...} }`. `env` is the child's
   whole environment, in order.
3. unix: the launcher forks; the child calls `setsid`, sets `RLIMIT_CORE` to 0 and becomes the
   holder; the launcher exits 0 at once and the core reaps it.
4. The holder checks containment (Windows: §9), binds its endpoint (§6), writes its meta with
   `state: "pending"` and no child (§5), then writes **ready** on stdout and closes it: `{ "v": 1,
   "ok": true, "pid", "endpoint", "tied", "scope" }` or `{ "v": 1, "ok": false, "error": "<code>" }`.
5. The core connects, authenticates as controller (§6) and sends `Start{op}`. The holder spawns the
   child, rewrites its meta with `state: "running"` and the child's pid, and answers
   `Done{op, result: {child}}`. A lost answer is asked again with the same op (§8).
6. No ready within 10 s, or no `Start` within 30 s of ready: the holder removes its own meta and
   exits, no child ever started. The core never removes a meta for a launch that went quiet; it
   leaves it to discovery (§5), which finds either a pending holder that will end itself or a running
   one it can attach to.

## 4. Lifetime and intent

Intent is one of `end`, `keep`, `handover`. The core sets it at attach from Settings › General
(Kapansın: `end`; Sürsün: `keep`) and changes it with `SetIntent`; `Detach{intent}` carries the last
one.

| What happened | What the holder does without a controller |
|---|---|
| "Hepsini kapat", a quit under Kapansın | (the core sends `Kill`) ends the child's tree, then exits |
| "Ajanlar çalışsın, kapat", a quit under Sürsün | intent `keep`: waits, the child runs |
| An update's restart, installed ⇄ dev hand-over | intent `handover`: waits, the child runs |
| The controller's connection drops without `Detach` | under `end`: a 10-minute grace for a restarted Pitwall to attach, then as `Kill`; under `keep`/`handover`: waits |

A page or a core that stops answering is not a lost controller; only the connection's end is.

**Planned detach** (a quit with keep, an update, a hand-over), per session, each step acknowledged
before the next: `SetIntent` → (chats) the core's final `Checkpoint` covering the last seq it
processed → `Detach{intent}`. Only after every held session has detached does the core run its
shutdown, which leaves held sessions out of everything it ends (`dispose`, the quit's process
sweep, `hang_up_terminals`, chats' stdin) and out of both records (`restore.json` and the quit's
`resume`), so a Pitwall without holders neither resumes nor kills them. An update that fails to
install changes nothing: the next Pitwall finds the holders as at any start.

**Exit.** When the child exits and its output is drained, or 1 s after its exit when a process
left in its session still holds the output open, the holder sends `Exited{code, signal, seq}`,
`seq` being the end of the output (pty) or the last log seq (pipe) at that moment: the client holds
everything the child wrote once it has seen that far. What a process left behind writes later still
comes, after `seq`. A pipe holder's `Exited` never overtakes a line of the log being written when
it is sent: it waits until that line is written. A controller that attaches to an exited holder is
sent the same `Exited`, with the same `seq`, after the replay (§11). The holder keeps the final screen or log until a controller
sends `Release{op}` (or `Kill`), or until no controller has come for 10 minutes under `end`, 24
hours under `keep`/`handover`; then it removes its meta and exits. At that end, what the child left
running in its session is hung up (`SIGHUP` to each process of it, as a terminal closing does; one
that ignores it runs on, but for a holder in the app's own process, whose threads would wait on what
it holds open: there, what is left 1 s after the hang-up gets `SIGKILL`, as a tab closing ends its
tree); on Windows the job ends with the holder.

**The login session** bounds a holder: macOS ends it with the GUI session, Windows with the logoff.
On Linux the holder notes `XDG_SESSION_ID` at launch and, while it has no controller, looks every 5
minutes at logind's record of it: only a session logind once listed and now lists as gone or
`closing` ends the child; a missing variable, no logind or an unreadable record leaves the holder as
it is. No other periodic wake-up exists.

## 5. Meta file, liveness and discovery

`<config>/hold/` is made 0700, owned by the user and not a link (checked with `lstat` before every
use; on Windows it is no link or junction, another account's is refused, and its DACL, set again at
every use, is protected and grants the user alone, which every file made in it inherits). Each holder writes
`<config>/hold/<id>.json`, 0600, opened without following links, atomically (a temporary file in
the same folder, then rename):

```json
{ "schema": 1, "id": "<uuid>", "proto": [1, 1], "build": "1.36.0+<sha>",
  "pid": 123, "stamp": "<process identity>", "state": "pending|running|exited",
  "child": 456, "endpoint": "<socket path | pipe name>", "token": "<64 hex>", "kind": "pty|pipe",
  "intent": "end|keep|handover", "tied": false, "bin": "<sha16>", "tab": { ... } }
```

The token is the one secret on disk, kept like `radio.json`'s: the boundary is the user's own
account; whatever runs as the user can read it. `tab` is the core's own (`SetMeta`), read back at a
start and never interpreted by the holder: project, kind, agent, account, session id, name, pinned,
lap. Never in it: argv, environment, a prompt, output, a line or a checkpoint.

**Liveness** has three answers. `stamp` is the holder's own identity as the OS gives it: macOS the
start time from `proc_pidinfo` in µs; Linux the boot id and the start ticks of `/proc/<pid>/stat`;
Windows the creation time from `GetProcessTimes`. *Dead*: no process has `pid`, or one with another
stamp. *Alive*: the stamp matches. *Unknown*: the stamp can't be read (permissions, a failing call).

**Discovery** at a start runs before anything else of the terminals or chats, and before any cleanup
of processes, holding an exclusive lock on `<config>/hold/discovery.lock` (`flock`, `LockFileEx`;
the OS lets it go if the core dies) from its first look until the core's records were put back, so
two Pitwalls (an installed one and a dev build) never both take or replace one session. For each meta,
liveness, then a connection (2 s). *Alive and answering*: attached as its `tab` says, with `take:
false`; a holder another live core controls (`Refused{busy}`) shows as open in another Pitwall.
`take: true` is used only after a hand-over the old core announced (it detached first) or when the
user asks. *Alive but not answering, unknown, or speaking only a protocol this core lacks*: left
alone; its session is neither resumed elsewhere nor killed, its pid and its child's are excluded from
every cleanup, and its tab shows as unavailable. *Dead*: its meta (and its socket) is removed. Its
tab comes back only as the core's records say (the quit's, an update's: a listed project, a session
id alone), as a tab whose holder is gone; one no record names (the core crashed, then the holder
went: a logout, a restart of the machine) is not opened again from its meta, as before holders a
crash left nothing to open. *Alive, its child ended*: let go, and no record opens it again.

## 6. Endpoint and authentication

unix: a socket `<config>/hold/<id>.sock` when that path fits (≤ 100 bytes), else
`<per-user runtime dir>/pwh/<id>.sock` (macOS `confstr(_CS_DARWIN_USER_TEMP_DIR)`, Linux
`$XDG_RUNTIME_DIR`), its folder 0700 and checked as above, the socket 0600. Windows:
`\\.\pipe\pitwall-hold-<128-bit random hex>`, made with `FILE_FLAG_FIRST_PIPE_INSTANCE`,
`PIPE_REJECT_REMOTE_CLIENTS`, overlapped I/O and a protected DACL that grants the current user
alone; the client opens it with `SECURITY_IDENTIFICATION`, so the holder can't act as it. Against
a squatter under the same account, the handshake's mutual proof is what counts.

Handshake (control frames, §7), mutual; the token is never sent:

1. holder → `ServerHello { magic: "pitwall-hold", proto: [min, max], id, build, nonce }`
2. client → `ClientHello { proto, cid, nonce, take, intent, mac }`
3. holder → `Welcome { proto, epoch, kind, state, child, cols, rows, exited, tied, features, mac }`,
   or `Refused { reason: "auth" | "proto" | "busy" }` and the connection closes.

Each `mac` is HMAC-SHA256 under the token of a transcript: the client's over `"client" ‖ id ‖ server
nonce ‖ client nonce ‖ proto ‖ cid ‖ take ‖ intent`, the holder's over `"server" ‖ id ‖ client nonce ‖
server nonce ‖ proto ‖ epoch ‖ features`, each field length-prefixed. Macs are compared in constant
time. A wrong mac gets `Refused{auth}` no earlier than 200 ms after the hello. A client id the
holder has seen before but no longer keeps in its ledger (§8) gets `Refused{stale}`: a core never
reuses a client id, so only a lost straggler can send one. A holder on its way out (its session
ending, or its end begun) answers every hello with `Refused{ending}`, and a `Start` it gets then
with `Failed{ending}`: it starts nothing it would leave behind. A connection whose handshake isn't over
within 2 s of its start is closed, however its bytes trickle in, and a handshake's message is 64 KiB
at most; at most 4 connections may be in the handshake at once. The handshake commits (admits the
client, fences the controller before it) only within those 2 s: one past its time takes nothing.

**One controller.** `take: false` while another controller is attached is `Refused{busy}`, before
the ledger is asked: a client turned away takes no room in it. `take: true` fences the old one: the
epoch grows, the old connection gets `Evicted` and is closed (by force after 1 s when it doesn't
read), its queued inputs are dropped before they reach the child (each answered `fenced` in the
ledger), and nothing of it reaches the child again. Only a takeover fences: what a controller that
detached, or whose connection went, queued still reaches the child, whoever attaches next. Every op checks its controller's epoch under
the lock it begins under, so one read before a takeover and begun after it is dropped unanswered.
A terminal's input is written in steps of 4 KiB, the epoch checked before each: a takeover stops
an old input at the next step. A chat's line, once its write began, goes whole (half a line would
be the child's to misread); it is in the log as written, with its count, for the new controller.

**Input with an owner** (the `owned-input` feature). A terminal's input may name the program it is
for: its note is JSON, `{"pid", "stamp"?}`, `pid` being the terminal's foreground process group on
unix, the program's process and its stamp (§5) on Windows. It goes in steps of 256 bytes, and before
each the holder looks whether that program still holds the terminal and waits (10 ms a look) for room
in the terminal's queue rather than in the write. Once another program holds it (the shell again), or
that can't be told, the rest is dropped and on unix what the terminal still held unread with it:
`Done{written, whole: false}`, as for an input a takeover cut. A note that is no such JSON is
`Failed{malformed}`. A holder without the feature leaves the note unread, so its client sends small
pieces, looking itself before each. What stays open is the last look's own moment: bytes the terminal
took right before the program ended, once the whole input was written, are the next reader's.

## 7. Framing

A frame is `len: u32 LE` (of what follows), `kind: u8`, `flags: u8`, `body`. `len` is at most
1 MiB + 2; a larger `len`, or a frame cut by EOF, closes the connection. Reads and writes loop over
partial transfers. Flags bit 0 (`more`): the frame is a part and the next frame of the same kind
continues it; parts are joined up to 64 MiB (`JOIN_CAP`), beyond which the connection closes.

| kind | name | body |
|---|---|---|
| 0x01 | Output | `seq: u64 LE` (byte offset in the child's output stream), bytes |
| 0x02 | Input | `op: u64 LE`, bytes; for a pipe, one line without its newline, then (flags bit 1) the note and its length, `note_len: u32 LE`, last; a terminal's note is its owner (§6) |
| 0x03 | Line | `seq: u64 LE`, `dir: u8` (0 stdout, 1 stderr, 2 written to the child), `lflags: u8` (bit 0 cut at `LINE_CAP`, bit 1 no newline at EOF), bytes, then for dir 2 the note, `note_len: u32 LE`, `op: u64 LE` and `written: u64 LE` (bytes of the line and its newline handed to the child) last |
| 0x10 | Control | UTF-8 JSON, `{"t": "<Name>", …}` |

For a PTY with `feed`, Output's byte offset also counts the synthetic bytes admitted by `Feed`;
it is the byte offset of the combined stream (§10).

`JOIN_CAP` bounds a joined body; a line's bytes are bounded by `LINE_CAP` (62 MiB) and a note by
1 MiB, so a line, its note and its envelope always fit. Output frames are never parts: each is
whole and starts at its seq. Unknown kinds from the holder are
skipped; from the client they get `Unsupported{kind}`.

Control frames with an `op` get exactly one `Done{op, result}` or `Failed{op, code}`. Identity,
ownership and sequence fields have no default (missing: `Failed{code: "malformed"}`); other fields
may. An unknown `t` with an op gets `Failed{code: "unsupported"}`, without one it is skipped. A
required capability the other side lacks ends the handshake with `Refused{proto}`.

## 8. Operations and the ledger

Client → holder: `Start`, `Resize{cols, rows}`, `Snapshot`, `History{before, max_lines}`,
`Checkpoint{schema, covers, blob}` (blob base64), `SetIntent{intent}`, `SetMeta{tab}`,
`Signal{signal}` (unix `INT|TERM|HUP|KILL|WINCH` to the PTY's foreground group or the pipe child's
group; Windows `INT` to a PTY only, typed into its console as Ctrl+C, which ConPTY makes the
console's event: a holder shares no console with its child, and a pipe child takes no signal,
`Failed{unsupported}`), `Kill{grace_ms}`, `CloseInput`, `Release`, `Detach{intent}`, `Status`,
`Trace`; each with an `op`. The optional `feed` feature adds `Feed{op, data}` (base64), PTY
only (`Failed{unsupported}` for a pipe); it appends synthetic terminal output exactly once through
the same model, history and output path as a PTY read (§10). Holder → client: `Output`, `Line`, `Gap`, `Exited`, `Fg{pgid}`,
`Evicted`, `Degraded{what}`, `Checkpoint` (no op), `LogLost{through}`.

**Ops** are u64s that grow by one per op within a client id; a core starts its first op at a random
value. The ledger keys each op by `(cid, op)` and keeps the SHA-256 of its payload and its
disposition: `accepted` (queued), `written` (handed to the child in full), `partial{n}` (n bytes
written before an error), `fenced` (dropped by a takeover) or `failed{code}`. An op seen again is
never done again: the same payload gets its recorded disposition, another payload `Failed{code:
"conflict"}`. Per client id the ledger keeps a watermark (every op at or below it is settled) and the
records above it, the last 4096, each with its answer (`Done`'s result or `Failed`'s code); an op at
or below the watermark with no record left gets `Failed{code: "settled"}`. Requests without side
effects (`Snapshot`, `History`, `Status`, `Trace`) are not recorded and are simply answered again.
Records are kept for the last 8 client ids; every client id the holder ever saw is remembered (8
bytes each, the last 65 536), so a forgotten one is refused at the handshake rather than taken as
new. `written` is not "the child did it": the
core never sends a chat's line again because an answer was lost; it reconciles from the log (§11).

**Bounds.** Nothing a client or the child does grows the holder without end. At most 1024 ops of a
client are pending at once; past that a new one gets `Failed{full}`, unrecorded, so it may be sent
again later. `Kill`, `Release` and `Detach` have 64 more of their own, so that a client whose input
stands still can still end its session. Input waiting for the child (its bytes and notes, a
Windows `Signal{INT}` too) is 16 MiB at most: past it a new input gets `Failed{full}`, unrecorded,
but one larger than the bound alone is taken when nothing waits; the holder's own answers to the
child's queries count too (dropped past it, as a terminal that isn't read does). A client that gets
`full` sends the same input again a moment later: nothing typed is lost. The other way, a client's
write the holder doesn't take within 10 s ends the connection (a frame may be cut by then): a
holder that reads nothing for that long is stopped or hung, and no writer of the core waits on it.
`Feed` counts its decoded bytes against this same 16 MiB bound while they are processed; a larger
feed alone is admitted when nothing waits. A refused `Feed` is unrecorded and may retry the same
op. Capacity refusals of input and Windows `Signal{INT}` likewise leave no ledger record.
Control frames queued for a controller that doesn't read them are 64 MiB at most: past that it is
let go, its connection ended at once. This includes pipe controls parked behind an unfinished
input log entry and controls whose connection write has not completed. A note is 1 MiB at most (`Failed{too-large}`). A terminal is
2048 columns, 1024 rows and 2^20 cells at most, at boot and at `Resize` (`Failed{malformed}`).

`Kill{grace_ms}`: unix `SIGHUP` to the child (a shell hangs up its jobs, as a closed tab does today),
then `SIGTERM` and after `grace_ms` (≤ 10 s) `SIGKILL` to every process of the child's session (the
child's process group and each process whose session id is the child's). A number is signalled only
while it can't name another process. The child's own (its group's) only before it is reaped: the
holder sees the child's end without reaping it (`waitid` with `WNOWAIT`), then reaps it under the
same lock its signals take, so a zombie keeps the number while one is sent. The session's other
processes by the numbers just found, each looked at again right before (on Linux through a pidfd,
so that a number handed out again meanwhile is never signalled). None once the session was found
empty after the reap, or once a process bears the child's number again (handed out only once the
session had no member left). The reaped flag is read afresh after scanning session members, so
reaping during that scan cannot disable the check for a reused session number. Windows: the job is terminated. The answer comes once the child and every process of its session or job are gone
(`Done{result: {stragglers: 0}}`), or 2 s after `SIGKILL` with the number still there. The holder
then waits for the connection to close (≤ 5 s) and exits; a `Kill` sent again after that finds no
holder, which the client takes as done.

For `Host::InProcess`, the core also owns a local `server::Handle`: its end operation fences a
late `Start`, ends the child's session with the same signal escalation and stops the holder,
without requiring a working client connection. Failed opens use it before returning an error;
closing or dropping a held session uses it too. An exited holder can be released locally. A
future detached host needs a reconnect/reconcile hook for lost `Start` answers before replacing a
session; this local handle is not a detached cleanup protocol.

## 9. Containment

unix: the child is a session leader (`setsid`) and every process it starts stays in its session
unless it leaves it itself, as a daemon does; `Kill`, the `end` grace and the holder's own end act on
that session. Signal dispositions the holder changed are restored to their defaults in the child
before `exec`. If the holder dies, a PTY child gets `SIGHUP` from its terminal closing; a pipe child
sees its stdin and stdout close, at which Claude's CLI and Codex's app server end (a pipe child is
expected to; on Linux the holder also sets `PR_SET_PDEATHSIG` to `SIGTERM` for it, from the thread
that then waits for the child: Linux ties the signal to the thread that started the child, not its
process, so a child started from a connection's thread would end with that connection).

Windows: the holder makes a job with `KILL_ON_JOB_CLOSE` and starts the child suspended (ConPTY made
first, then `CreateProcessW` with the pseudoconsole attribute and `CREATE_SUSPENDED`, then
`AssignProcessToJobObject`, then `ResumeThread`); a failed assignment ends the child and fails the
start. The job's handle is the holder's alone, so the holder's death ends the tree. A pipe child
inherits its three pipe ends alone (`PROC_THREAD_ATTRIBUTE_HANDLE_LIST`), never another child's
started at the same moment. A holder that still sits in a job (breakaway was refused, or a job around
the one it left keeps it), or that can't tell, reports `tied: true`: only the innermost job's limits
can be read, so any job may end it with what started Pitwall.

The core believes none of this of a Windows computer until it saw it (`Holds::apart`,
`src-tauri/src/core/hold.rs`): once per copy of the binary (§2) it runs a holder with a shell in
`<config>/hold/trial-run/`, lets it go as a quit does, takes it back with its screen and ends it.
What came of it is in `<config>/hold/trial` (`<sha16> passed` or `failed`; a failed one is tried
again at the next start). Until it passes every session is in-process, and nothing offers more.

## 10. Terminal (kind `pty`)

**Output.** The holder reads the PTY in a thread of its own, feeds every byte to the model, keeps the
lines that scroll off the primary screen in a history ring (logical lines with their SGR, 1 MiB),
and queues the bytes for the controller. Queued output is coalesced into as few frames as the socket
takes, so a flood batches and a lone echo goes at once. The child is never blocked by the
controller: past 4 MiB queued, the queued output is dropped and `Gap{from, to, screen}` is sent,
`screen` being a snapshot (below) at `to`; with the model degraded `screen` is null and the client
resets its terminal and shows the output from `to` on. Detached, output only feeds the model and the
ring.

With the `feed` feature, `Feed{op, data}` appends decoded synthetic output under the very same
lock as PTY reads. Its bytes advance the output byte offset, feed the model and history, queue
normal `Output` (or `Gap` at the usual bound), and affect subsequent query answers, snapshots and
reattachment. `Done{result: {seq}}` follows that output and names its end. Retries use the ledger,
so a lost answer never duplicates the bytes. The core uses this for synthetic output, including
rest's mode reset and an elevation refusal message before forwarding `Exited`; only a holder
without the feature uses the window fallback.

**Snapshot.** `Snapshot` answers `Done{result: {seq, cols, rows, alt, data, pending}}`. `data` is
UTF-8 escape sequences that rebuild, on a reset terminal of that size, the primary screen, the
alternate screen and which one shows, the cursor (position, shape, visibility, saved cursor), the
pending wrap, the scrolling region, the tab stops, the character sets, the SGR state and the modes
listed below. A set in use that no G-set names (a restored cursor put it back) can be put back only
by a restore: when the buffer that shows saved another set, its saved cursor is rebuilt holding the
set in use, which only a later restore in that buffer tells apart. `pending` (base64) is the bytes of a sequence the model has begun and not finished
(an escape, CSI, OSC, DCS or string sequence, or a partial UTF-8 character), less the C0 controls the
model already carried out inside it, at most 64 KiB. Beyond that `pending` is empty and marked
cut, and once the sequence ends the holder sends the controller `Gap{from: to, to, screen}` with a
fresh snapshot, so the client is put right as soon as the model is again in its ground state. The snapshot and its seq are taken in one step under the model's
lock, between two reads, and it is queued in order with the output: every Output frame queued before
it ends at or before `seq`, every one after starts at `seq` or later.

The client applies a snapshot to a reset terminal, writes `pending`, and then takes Output frames:
one ending at or before the next expected seq is skipped, one overlapping it is cut, one starting
after it is a gap (the client asks for a snapshot). Before the snapshot arrives it takes none.

Modes carried: DECCKM, DECKPAM, DECAWM, DECTCEM, DECOM, IRM, LNM, alternate screen (1049, 1047, 47),
bracketed paste (2004), focus events (1004), mouse (9, 1000, 1002, 1003, 1005, 1006, 1015),
synchronized output (2026), cursor blink (12), reverse wraparound (45), mouse encodings (1006,
1016), as xterm.js 6 keeps them (one mouse protocol, the last set; 1005 and 1015 it doesn't know).
The kitty keyboard flags are not carried: xterm.js 6 neither answers nor keeps them.

**History.** `History{before, max_lines}` answers logical lines older than the screen, newest last,
each text with its SGR and no cursor or mode sequence, and the seq-like index of the oldest one for
the next page. A snapshot carries the history's end at its moment (`history_end`): asked with it as
`before`, the history holds no line that scrolled off after the snapshot, which the output after
it brings again. The start of a line that had scrolled off while its rest was on the screen is not
in it, since output after the snapshot may add to it: the snapshot carries it as it stood
(`history_open`), and it goes below the history. The client puts them above the snapshot, through a terminal of its own, never through
the live parser; its width wraps them.

**Queries.** The holder is the one responder, attached or not, and answers as xterm.js 6 does (`screen/mod.rs` and `screen/xstate.rs`, tested against `tests/fixtures/xterm6-replies.json`, a
recording of xterm.js; `features` names its version,
`replies-xterm6`): CPR (`CSI 6n`, `CSI ?6n`), `CSI 5n`, DA1 `CSI ?1;2c`, DA2 `CSI >0;276;0c`,
DECRQM for the modes above, DECRQSS for `m` and `"q`. It answers nothing else: kitty keyboard
queries, OSC 4/10/11/12, XTWINOPS, XTGETTCAP and DA3 get no answer from it. The client's xterm
swallows the queries the holder answers (its handlers for those sequences), so no answer is ever
doubled; the colour queries it answers itself while it is attached, as before. The model follows
xterm.js where alacritty doesn't: each buffer's own tab stops and scrolling region (alacritty keeps
one of each), the character set a restored cursor puts back, LS2 and LS3, and DECSCA's protection
for DECRQSS `"q`; `tests/fixtures/xterm6-screens.json`, recorded from xterm.js 6 by the script
beside it, holds the model to it.

**Resize** is applied to the model and the PTY in one step under the model's lock; its `Done` is
queued in order with the output and carries the seq it took effect at. The client resizes its own
terminal at once; where its reflow and the model's differ, the model is the truth at the next
snapshot.

**Foreground.** unix: after a read the holder compares the PTY's foreground process group with the
last one sent and sends `Fg{pgid}` on a change.

**Program status.** unix, with the `program-status` feature (`status.rs`): OSC 7501, the program
status protocol, is cut out of the PTY's output before the model, the history or the controller
sees a byte of it, a sequence cut between reads carried over (the bytes that might begin one at the
end of a read wait for the next). The question (`ESC ] 7501 ; ?…`) is answered `ESC ] 7501 ; ? ESC \`
where it was asked, queued for the child before the answers the model gives to what came after it:
Claude Code takes the terminal for one that speaks it only when that answer comes before its DA1's,
so it is given with the model degraded too (the window answering DA1 then). Of a report
(`field=value:…`, ended by BEL or ST) only `state` (`idle`, `working`, `blocked`, `done`, `clear`),
`kind` (with `blocked`: `permission`, `question`), `app` (lower-case letters, digits and `-`) and
whether it has an `id` are read; `msg`, `title` and every other field stream past, never stored or
decoded. A report with an `id` (a background task's), one of another state or one longer than
4 KiB is none. The holder keeps the latest and sends `Program{state, kind, app}` on a change (a
`clear` as `state: "clear"`), and again to each controller that attaches, right after `Welcome`; it
is dropped, told as a clear, once the PTY's foreground group is the child's own again (the shell
holds the terminal: a program that ended without a clear), and silently at the child's end. The
recording of `xterm6-replies` doesn't hold it: xterm.js 6 drops OSC 7501 unanswered, and the
answer is the scanner's, not the model's. An older holder answers nothing and cuts nothing, and its
tab is as before; on Windows nothing is cut or answered.

**Degraded.** A panic in the model (caught: the holder unwinds) drops the model; the bytes keep
flowing, `Degraded{what: "model"}` is sent, and from then on `Snapshot` gets `Failed{code:
"degraded"}` and no query is answered: the client's xterm answers them again from then on (the core
marks the output it hands the window so, `answers`).

## 11. Chat (kind `pipe`)

The holder reads the child's stdout and stderr in threads of their own and splits each on `\n`;
each stream's lines keep their order, and every line gets the next seq of one log in the order the
holder saw it (stdout and stderr are ordered between them only as the holder saw them). A line that
reaches `LINE_CAP` is cut and flagged, and goes as soon as it reaches the cap (a child that wrote that
much and waits is never waited on); the rest up to the next newline is dropped. Bytes without a newline
at EOF become a last line flagged so. A holder told to end by `SIGTERM` (a core that couldn't reach
it) ends its child's whole session as `Kill` does, then itself.

**Input.** A pipe's `Input` is one line without its newline, and may carry a **note**: opaque bytes
(≤ 1 MiB) the core needs to replay its own state for that line (for Codex, which JSON-RPC id is
which call and why). The input thread appends the line, its note and its op to the log, then writes the
line and its newline, and records in that entry how many bytes the child took (`written`), so a
response is always logged after its request and the replay tells a line written whole from one cut
short. Lines from a fenced controller never reach the log or the child. A line over `LINE_CAP` is
refused (`Failed{code: "too-large"}`).

**Checkpoint.** `Checkpoint{schema, covers, blob}` replaces the previous one; `covers` must be at
least the previous one's and at most the last seq (else `Failed{code: "stale"}`). The holder then
drops log entries at or below `covers`. On attach the holder sends the checkpoint (`Checkpoint`
without op), then every log entry above `covers`, from the log itself as the socket takes them, so
replay never drops a line. The core rebuilds its state from the checkpoint and the entries after it,
its own lines with their notes included, sending nothing while it does; a chat's Codex app-server is
then resumed over the same stdio (`thread/resume`). The core writes a checkpoint whenever state that
the log can't give back changes (a message queued behind a turn, an answered card) and every 256
lines.

**Bounds.** Past 64 MiB of log after the last checkpoint, the holder drops the oldest entries, sends
`LogLost{through}` to the controller, and on the next attach sends `LogLost{through}` before the
checkpoint: the checkpoint is then unusable, and the core recovers what the agent can tell it again
(Claude's session log, Codex's `thread/turns/list`). A request of the lost span may still be
waiting for an answer the core can't give (a permission, an approval), so the core ends that child
(`Kill`) and opens the session again by its id in a new holder, as after a crash. The child is never
blocked by the log.

**stdin** stays open for the child's whole life; only `CloseInput`, `Kill` or the child's exit
closes it.

## 12. Versions

Four contracts are versioned apart: the wire protocol (`proto`), the meta schema (`schema`), the
checkpoint schema (the core's, `Checkpoint.schema`) and the terminal replies (`replies-*` in
`features`).

- Frozen at proto 1 and schema 1, so that every later Pitwall can find, read and end every holder:
  the frame header, the handshake (§6), `Start`, `Kill`, `Release`, `Detach`, `SetIntent`, `Exited`,
  `Done`, `Failed`, and the meta fields above.
- Everything else grows only by adding: new controls, new optional fields, new notification kinds,
  each announced in `features`; a holder never needs a newer client to be ended.
- A core speaks every proto version it ever shipped and picks the highest both sides name.
  Behaviour fixtures per shipped version (handshake, takeover, op retry, `Kill`, snapshot) are tests
  in this crate.
- A checkpoint whose schema the core doesn't know is treated as `LogLost` (recover from the agent).
- A holder speaking only a newer proto is unreachable (§5), never killed.
- The first Pitwall that knows holders is the minimum client; an older one never sees them (§4).

### Phase 2 regression checks

The crate tests also cover a reap during a session scan, capacity refusal followed by a retry of
the same input op, local cleanup after a lost Start connection, Feed retry/model/query/reattach
ordering, pipe Feed refusal, and the control cap while pipe controls wait behind blocked input.
The window tests use xterm's asynchronous parser to cover a queued query across degradation and
quiet history replay. The core applies even a zero-width Gap, since it repairs snapshot pending
bytes rather than representing lost output alone.

## 13. Diagnostics and privacy

The holder writes no log and no crash dump (unix `RLIMIT_CORE = 0`; Windows `SetErrorMode` without
the fault box and `WerSetFlags(WER_FAULT_REPORTING_NO_UI)`; a panic hook that prints nothing, a
panic being caught and never a fault). It keeps a ring of the last 512 trace
events: a code, a time, an op or seq, a platform error number, queue high-water marks; never bytes of
input, output, a line, a note or a checkpoint. `Status` answers counters (bytes in and out, lines,
ring fill, queue high-water, uptime, memory, proto, build, epoch, intent, tied, degraded). `Trace`
answers the ring; the core writes it to a file only when the user exports a diagnostic. Of a
program's OSC 7501 report the holder keeps its state, kind and name alone, in memory (§10).

## 14. Platform checks that need a person or another OS

- macOS session: the holder is never a launch agent of its own; it stays in the GUI session's
  launchd domain, which logout tears down. Phase 4 verifies it with a logout.
- Linux without a user manager, or `systemd-run` failing: the launch is retried without it and ready
  says `scope: false`; the holder then lives in the desktop's own scope for Pitwall and ends as that
  scope ends. Nothing else changes.
- macOS TCC: which process a protected-folder prompt names, and whether access keeps working for a
  held child after Pitwall quits (signed installed app; `launchctl procinfo` shows the responsible
  pid). Phase 4 gate; if access is lost, the holder disclaims responsibility at spawn and becomes
  its own identity, and the guide says so.
- Windows: `tests/hold_win.rs` runs the whole of it on CI's Windows (ConPTY through the suspended
  path, the access lists, a crash, jobs with and without breakaway). Defender's view of
  `pitwall-hold.exe` and breakaway under Windows Terminal and VS Code need the user's machines;
  where either holds a holder back, the trial (§9) fails and tabs stay in-process. Linux:
  `systemd-run --scope` placement, logind states, on CI runners or the user's machines.

## 15. Crash windows

| Moment | The core dies | The holder dies |
|---|---|---|
| After ready, before `Start` | the holder ends itself after 30 s; no child ran | the core gets no `Start` answer; discovery finds a dead meta with no child |
| `Start` answer lost | the next core finds `running` and attaches | the child dies with it (PTY hang-up, closed pipes, job) |
| Attached, idle | `end` → 10-minute grace; `keep`/`handover` → waits | the tab ends; nothing of it is opened again from its meta |
| An `Input` in flight | its op is `accepted`/`written` or unknown to the holder; the same core retries with the same op, a new core doesn't | lost with the child |
| A chat line in flight | logged with its note before it was written, or never written | lost with the child |
| A `Checkpoint` in flight | the previous checkpoint and the log after it stand | lost with the child |
| Takeover | the newest epoch wins; queued inputs of the old one are fenced | — |
| Planned detach | each session is detached or still attached; an attached one falls under its intent | — |
| An update fails to install | the old Pitwall, started again, discovers the holders | — |
