# Contract: app <-> elevated helper (named pipe)

Normative Rust types: `crates/sb-core/src/ipc/` (shared by `src-tauri` client and `crates/helper` server).
This file is the spec they mirror. Fixtures: `contracts/fixtures/helper-*.json`.
**Protocol 2 is current** (iteration 3: L03 limits, L04 caps, L05 roles via `healthy`, L06 exclusions; ARCHITECTURE
§16.1–16.4, D25, D26, D31). Protocol 1 is retired: app and helper ship in one installer and flip together, so neither
side accepts 1.

## Launch
The app (unelevated) starts the helper with `ShellExecuteExW` verb `runas`, `SEE_MASK_NOCLOSEPROCESS`:

```
sb-helper.exe run --pipe <name> --parent-pid <u32> --token <64 hex> --session <uuid>
sb-helper.exe restore            # restore leftovers only, then exit (on-demand action, NSIS uninstall)
```
- `<name>` = `\\.\pipe\speedbalancer-<parentPid>-<16 random hex>`. `<token>` = 32 random bytes (OS CSPRNG), hex.
  `<session>` = the app's session UUID, used only as a log correlation id. Unknown or duplicate args -> exit 2.
- The helper exe carries a `requireAdministrator` manifest and refuses to run unelevated (exit 2).
- Startup order (both commands): elevation check (2) -> state dir check (13; so bad args on an unsafe dir give 13)
  -> argument parse (2) -> single-instance lock `helper.lock` (14 if held; nothing touched yet) -> `restore` or `run`.
- `run` then checks its own install dir and the parent process (2), performs **restore** if a snapshot exists (crash
  recovery; exit 12 on failure or if the snapshot's writer still runs), then creates the pipe and waits up to 15 s for
  the client; no client -> exit 0.

Exit codes (`crates/helper/src/main.rs` `mod exit`):

| code | meaning |
|---|---|
| `0` | ok: session ended and restored; `run` saw no client within 15 s; `restore` found nothing or restored everything |
| `2` | not elevated, DLL search-order setup failed, bad/duplicate arguments, unsafe install dir, parent pid/image mismatch, pipe create/connect failed, handshake failed (client check, token), runtime start failed |
| `10` | driver failed: Wintun adapter setup (network untouched) |
| `11` | apply failed: routes/flags could not be applied, or the packet loop stopped mid-session |
| `12` | restore failed (at `run` start, at session end, or via `restore`; snapshot kept), or the helper that wrote the snapshot still runs |
| `13` | unsafe state dir: owner/DACL/reparse/object-type check failed, or `helper.lock` could not be opened (network untouched) |
| `14` | another helper holds the single-instance lock; nothing touched. `restore` returns 14 while a helper runs |

The app maps a helper that exits before `helloOk` (and a failed `restore`) to `helper_failed` (`params.reason` = exit
code) or `driver_failed` (10). UAC declined (`ERROR_CANCELLED` from ShellExecuteExW) -> `elevation_declined`.

## Pipe security (FR-021)
- Created by the helper with `FILE_FLAG_FIRST_PIPE_INSTANCE`, `PIPE_REJECT_REMOTE_CLIENTS`, max instances = 1, byte mode.
- Explicit DACL: full access for the interactive user's SID (taken from the parent process token) and SYSTEM only. No Everyone, no network.
- On connect the helper checks `GetNamedPipeClientProcessId` == `--parent-pid` **and** that process's image path
  (`QueryFullProcessImageNameW`) == `speedbalancer.exe` in the helper's own install directory. Mismatch -> disconnect, exit.
- First message must be `hello` with the exact token within 5 s; wrong/missing -> disconnect without reply, exit.
- Exactly one client per helper lifetime. Client disconnect -> restore network -> exit.

## Framing
`u32` little-endian payload length N, 1 <= N <= 65536, then N bytes of UTF-8 JSON (one message).
Bigger or zero length, invalid UTF-8/JSON, unknown `type`, unknown fields, a missing required field or a wrong type
(**decode errors**) -> helper sends nothing, disconnects, restores, exits. A message that decodes but breaks a
**value rule** below gets an `error` reply and changes nothing (the previous state stays in force).
JSON objects use serde `#[serde(tag = "type", rename_all = "camelCase", deny_unknown_fields)]`.

## Messages app -> helper (each has `id: u32`, echoed as `re`)
| type | fields | helper reply |
|---|---|---|
| `hello` | `protocol: 2`, `token: string` | `helloOk` (any other `protocol` -> handshake failed: no reply, disconnect, exit 2; nothing was applied yet) |
| `start` | `balancing: "compatible"\|"maxSpeed"`, `channels: ChannelSpec[]` | `ok` after TUN + routes are up, or `error` |
| `update` | `channels: ChannelSpec[]` (full replacement set) | `ok` / `error` (`invalid_channels`; previous set stays) |
| `setBalancing` | `balancing` | `ok` |
| `setExclusions` | `keys: string[]` (whole replacement set, see §Exclusions) | `ok` / `error` (`invalid_exclusions`, or `bad_state` outside a running session; previous set stays) |
| `ping` | — (sent every 2 s) | `pong` |
| `stop` | — | `stopped` (after restore), then the helper exits |

`ChannelSpec` (protocol 2) — every field is always serialized by the app:

| field | type | rule |
|---|---|---|
| `luid` | u64 | non-zero, unique in the set, a present physical adapter (not the helper's TUN, loopback or virtual) at the time of the message |
| `ifIndex` | u32 | non-zero, unique, belongs to that LUID |
| `weight` | u32 | 1..=1_000_000, relative capacity (§Weights) |
| `healthy` | bool | eligible for **new** flows; computed by the app from `sb_core::channel::eligible` (selected + health + bind + role + cap; ARCHITECTURE D26). The helper does no role/cap logic |
| `isDefault` | bool | exactly one per set: the channel that held the Windows default route before the session |
| `limitBps` | u64 \| null | download direction (remote -> TUN) rate for all flows of this channel together, 100_000..=10_000_000_000 bytes/s; `null` = no limit. A missing field decodes as `null` (serde `Option`) — harmless |
| `closeFlows` | bool | required. `true` = the channel's cap is reached or unreadable (`capInvalid`, ARCHITECTURE D32): close every open flow on it within 2 s. `true` requires `healthy: false` |

Value rules (`sb_core::ipc::validate_specs`, then the live-adapter check in the helper): 1..=16 channels; ids as
above; weight and `limitBps` bounds; exactly one `isDefault`; `closeFlows: true` with `healthy: true` -> `invalid_channels`.

**`closeFlows` first, on every `start`/`update`, whatever the classification below**: for each LUID whose new spec
has `closeFlows: true` while its previous spec had `false` or did not exist, the helper closes that channel's open
flows within 2 s (TCP: the outbound socket is dropped and the app side gets a FIN, waited for at most 200 ms — not an
RST: the TUN stack (ipstack) cannot send one, accepted SEC-T052 L1; UDP: flow entry dropped) and removes sticky entries
pointing at it. No new balanced flows go to it (`healthy: false`; only the all-unhealthy pass-through on `isDefault`
below may still use it), and a flow still connecting on it when the close fires is dropped. The helper keeps the previous flag per LUID across structural rebuilds. A
repeated `true` closes nothing more (edge-triggered); the app keeps sending `true` while the cap stays reached or
unreadable. **Only `closeFlows` ever closes open flows.**

**Update classification** (`sb_core::flow::classify_update(old, new)`; the helper applies an `update` like this):
- **Structural** — a LUID added or removed, an `ifIndex` changed, or `isDefault` moved: handled as in protocol 1
  (assigner rebuilt from the new set; live re-check and flag handling unchanged), after the `closeFlows` step above.
- Otherwise, per channel, open flows **and** the Compatible sticky table are kept:
  - `weight` changed -> new flows only (§Weights).
  - `limitBps` changed -> the channel's gate is swapped within 2 s; open flows keep running under the new rate.
  - `healthy` true -> false (e.g. a main channel came back so a backup is no longer eligible, FR-056) -> no new flows
    go to it; **open flows are never closed** by this; sticky entries pointing at it fail over on next use (existing rule).
  - `healthy` false -> true -> eligible for new flows again.
  - `closeFlows` changes: the step above (open flows closed on false -> true; true -> false just re-allows the channel
    once `healthy` is true again).
- With no channel `healthy` (e.g. every channel capped) the assigner is `paused` and new flows use the `isDefault`
  channel — pass-through, never blocked (SPEC §8: a cap stops balancing, never the PC's internet; FR-019).

## Exclusions (protocol 2, FR-062..064; ARCHITECTURE D31)
- `setExclusions { id, keys }`: `keys` = the **whole** set; each key = `sb_core::exclusions::key(path)` of one
  excluded exe — exactly 64 characters `[0-9a-f]` (lowercase hex SHA-256, D31). The app sends it after `start` is
  answered `ok` and again on every list change, only while a System-wide session runs; an empty array clears the set.
- Value rules (`sb_core::ipc::validate_exclusion_keys`): 0..=200 keys; each exactly 64 lowercase hex characters
  (uppercase, other length or other characters -> rejected); no duplicates. Rejected -> `error invalid_exclusions`
  and **the previous set stays in force**. Sent before `start` was answered `ok` -> `error bad_state`.
- Size: 200 keys = 200 × 67 bytes (`"…",`) + envelope ≈ 13.5 KB, well inside one 64 KiB frame.
- Use: on a new flow's first packet the helper finds the owning process (local port -> PID via the TCP/UDP owner
  tables -> image path via `QueryFullProcessImageNameW`, flag 0), converts the UTF-16 path to UTF-8 (invalid UTF-16
  -> not excluded) and computes **the same** `sb_core::exclusions::key`; a key in the set -> `flow::assign_excluded`,
  else the normal rule. Owner not found within 10 ms, process gone, access denied or `key` = none (not a local drive
  path) -> the normal rule; never blocked (FR-063). A new set applies to new flows only.
- The set lives in memory only, is never logged (count only), and is dropped when the session ends (`stop`, client
  disconnect, watchdog, helper exit). The helper never opens, runs or modifies the excluded files.
- Excluded flows still pass the channel's `limitBps` gate, count in `channelBytes` and are closed by `closeFlows`.

**Weights (CR-2 fix SW-W, no field or protocol change)** — computed by the app with `sb_core::flow::weights`
(ARCHITECTURE.md D28): `start` always sends **equal** weights (1000 each; pre-session counters are ignored). Once every
healthy channel has ≥ 10 loaded one-second samples in this session (loaded = adapter rx ≥ 256 KiB/s), weight =
EWMA (half-life 30 s) of that channel's loaded samples in KiB/s, floored at 1/10 of the largest weight so no channel
starves. The app resends `update` when a weight differs from the last sent one by > 25 % (relative), at most once per
10 s, and on the equal→measured switch. The helper applies an `update` whose only change is weights **to new flows
only**: open flows and the Compatible sticky table are kept.

## Messages helper -> app
| type | fields |
|---|---|
| `helloOk` | `re`, `protocol: 2`, `helperVersion: string`, `recovered: bool` (a crash snapshot was restored at start) |
| `ok` | `re` |
| `pong` | `re`, `state: "active"\|"paused"`, `flows: u32` (open flows), `channelBytes: ChannelBytes[]` |
| `stopped` | `re`, `restored: bool` |
| `error` | `re: u32 \| null`, `code: "invalid_channels"\|"invalid_exclusions"\|"driver_failed"\|"apply_failed"\|"restore_failed"\|"bad_state"`, `detail: string` (<= 200 chars, no secrets, never a key or path) |

The app refuses a `helloOk` whose `protocol` is not 2: it closes the pipe (the helper restores and exits) and the
session fails with `helper_failed`, `params.reason = "protocol"`.

`ChannelBytes` = `{ luid: u64, rx: u64, tx: u64 }` — relayed payload bytes (L4, both directions: `rx` remote -> TUN,
`tx` TUN -> remote) of this channel, **cumulative since `start`**, never decreasing within a session. Entries: one per
LUID of the current set (0..=16, unique; `[]` before any traffic is allowed). A channel removed by `update` loses its
entry (its last delta came with the previous `pong`: ≤ 2 s of traffic, inside the NFR); a channel that comes back
starts again at 0. The app (`sb-engine` ledger) turns pongs into deltas: it clears all previous values at each
`start` and drops a LUID's previous value whenever a `pong` omits that LUID (so a removed-then-re-added channel is
counted from 0, never against a stale value); no previous value -> delta = the new value; a smaller value in either
direction -> treated as a re-add: the new value becomes the baseline and the delta is 0 (never negative or huge); a
list longer than 16 or a duplicate LUID -> the pong is a decode/value error on the app side
(`helper_lost` path). Feeds caps (FR-058) and, in iteration 4, statistics.

## Timers
- App sends `ping` every 2 s. Helper watchdog: no message for 10 s -> restore, exit (P1-5).
- App: no `pong` for 6 s -> treats helper as lost, emits `session:changed` (state `error`, `helper_lost`).

## Snapshot file (written by helper, read-only for the app)
`%ProgramData%\SpeedBalancer\netstate.json`. The directory is created by the NSIS POSTINSTALL hook with an explicit
DACL (SYSTEM + Administrators full, Users read, inheritance off). Before reading or writing, the helper verifies owner
(Administrators or SYSTEM), DACL and that neither dir nor file is a reparse point; failure -> exit 13. If the dir is
missing, the helper creates it with that DACL.

**`helper.lock`** (same dir): single-instance lock, created `OPEN_ALWAYS` with its own non-inherited DACL
`O:BAD:P(A;;FA;;;SY)(A;;FA;;;BA)` (a user who could open it first with share 0 would block every helper), opened with
share mode 0 and held for the helper's whole lifetime; the kernel releases it on any exit. Taken before any restore;
the panic hook restores only while this process holds it. Contains no data; the app never opens it.

Snapshot written (temp file + `MoveFileEx` replace + flush) **before** each change; deleted after a successful restore.
```json
{ "version": 1, "createdAt": 1764921600000, "helperPid": 4242,
  "tun": { "guid": "{fixed product GUID}", "luid": 123456789 },
  "routes": [ { "prefix": "0.0.0.0/1", "luid": 123456789 }, { "prefix": "128.0.0.0/1", "luid": 123456789 },
              { "prefix": "::/1", "luid": 123456789 }, { "prefix": "8000::/1", "luid": 123456789 } ],
  "ifSettings": [ { "luid": 987654321, "family": "ipv4", "weakHostSend": true, "forwarding": false } ] }
```
`forwarding` is recorded for diagnostics only; restore never reads it back onto an adapter.

Restore rules (elevated input = untrusted input; `sb_core::netplan::restore_plan`):
- Routes: delete only when the recorded TUN GUID is the fixed product GUID, the recorded TUN LUID equals the LUID of the
  present product-GUID adapter, the prefix is exactly one of the four `/1` capture prefixes (`0.0.0.0/1`,
  `128.0.0.0/1`, and since CR-2 fix SW-6 the IPv6 reject prefixes `::/1`, `8000::/1`), and that route is still live
  on that LUID. A v1 snapshot with only the IPv4 pair stays valid.

**IPv6 during a session (CR-2 fix SW-6, ARCHITECTURE.md D27)**: after the IPv4 routes, the helper adds the ULA address
`fd53:4241::1/128` to the TUN (removed with the adapter) and `::/1` + `8000::/1` on the TUN, journaled first like the
IPv4 pair. Nothing IPv6 is relayed: a TCP SYN gets an immediate RST, any other IPv6 packet an ICMPv6
destination-unreachable (code 1, rate-limited), built before ipstack, so apps fall back to IPv4 at once. On-link IPv6
(LAN /64, link-local, multicast) is more specific and untouched. The app's leftover check counts these routes with the
same predicates.
- Adapter: only the fixed product GUID is ever considered (found by GUID, not by the recorded LUID). Restore does not
  delete it; Wintun removes it when its owning helper closes it or exits.
- Flags: put back **`weakHostSend` only**, only on a LUID that is a present physical adapter (not loopback, virtual or
  the TUN), only when the snapshot says it was on and it is off now. `forwarding` is never turned back on: a forged
  snapshot could otherwise make the elevated helper route the LAN through this PC; off fails safe.
- Anything else in the file is ignored. A snapshot whose writer still runs (see liveness below) is not touched.

Liveness of `helperPid` (`netplan::owner_alive`): alive only if a process with that PID runs, its image file name is
`sb-helper.exe`, and it was created no later than `createdAt` (a reused PID belongs to a newer process). Access denied
counts as not alive; `helper.lock` is the real guard.

The app (unelevated, read-only) uses the file for the leftover check (`netplan::leftovers`, same predicates as the
restore plan, so "restore needed" always means Restore has work to do): writer not alive -> product-GUID adapter
present, capture routes still live, or `weakHostSend` steps pending -> notice `networkRestoreNeeded`; none ->
`networkRestoredAfterCrash` (ARCHITECTURE.md §5).
