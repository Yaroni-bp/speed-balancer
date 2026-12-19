# Contract: native host -> running app (handoff pipe, L01)

Normative Rust types: `crates/sb-core/src/handoff/` (shared by `crates/nmhost` client and `src-tauri` server).
Fixtures: `fixtures/pipe-handoff.json` (HostMsg), `fixtures/pipe-refused.json` (AppReply).
Why a new pipe: the single-instance path forwards argv, and handoff data (cookies, referrer, URL) must never be on a
command line, in a file or in a log (SPEC A14, FR-051).

## Pipe
- Name: `\\.\pipe\speedbalancer-handoff-<user SID string>` (e.g. `...-S-1-5-21-…-1001`). Pipe names are machine-wide;
  the SID keeps two signed-in users apart (fast user switching).
- Server = the app (`src-tauri/src/handoff_pipe.rs`), created at startup after the single-instance plugin, with
  `winnet::pipe_security::create_server` semantics: `FILE_FLAG_FIRST_PIPE_INSTANCE` on the first instance,
  `PIPE_REJECT_REMOTE_CLIENTS`, byte mode, DACL = the current user SID only (+ SYSTEM), up to 4 instances, one request
  per connection. Creation fails (name squatted) -> log, integration stays "Not connected"; no retry storm (retry at
  next app start).
- **App checks the client** on connect: `GetNamedPipeClientProcessId` -> `QueryFullProcessImageNameW` equals
  `sb-nmhost.exe` in the app's own install directory (case-insensitive, full path) and the client token's user SID equals
  ours. Mismatch -> disconnect, no reply.
- **Host checks the server** before writing a byte: `GetNamedPipeServerProcessId` -> image equals `speedbalancer.exe`
  in the host's own directory and the server token's user SID equals the host's. Mismatch -> treat as "no app"
  (handoff -> `refused/appUnavailable`; it never starts a second app over a squatter). This blocks a squatting process
  from receiving cookies.
- Timeouts (CR T033, inside the host's 7 s budget in native-messaging.md): host connect retry 100 ms up to 5 s (only
  when it started the app; else one try), request write + reply read 1.5 s; app read deadline 1 s, app replies within 1 s.

## Framing
Same codec as the helper pipe (`sb_core::ipc` frame codec): `u32` little-endian length 1..=65536 + UTF-8 JSON.
Bad frame -> the app disconnects without reply.

## Messages host -> app (`#[serde(tag = "type", rename_all = "camelCase", deny_unknown_fields)]`)
| type | fields |
|---|---|
| `ping` | — |
| `handoff` | `id`, `url`, `fileName`, `sizeBytes`, `referrer`, `userAgent`, `cookies`, `via` — exactly the validated fields of `ExtToHost.handoff` (no `v`) |

## Replies app -> host
| type | fields |
|---|---|
| `pong` | — |
| `accepted` | `id` |
| `refused` | `id: string \| null`, `reason: "invalid" \| "rateLimited" \| "queueFull"` |

## App handling (`sb-engine/src/handoff/`)
1. Re-validate with `sb_core::handoff::validate` (the app does not trust the host's checks).
2. Any valid message -> `lastContactAt = now` (persisted, at most once per minute), `browser:changed` if `connected` flips.
3. `handoff`: rate limit = at most 10 accepted in any 60 s window (`rateLimited`); pending offers <= 20 (`queueFull`);
   a known `id` -> `accepted` again (idempotent). Accepted -> store `HandoffCtx { cookies, referrer, userAgent, url }`
   in memory keyed by id (TTL 30 min), emit `app:handoff` (offer without cookies/referrer/UA; with the derived
   `sourceBrowser` + `siteHost`, native-messaging.md §Derived display fields), show the window.
   **Ids are single-use (CR-3)**: an id whose offer ended (consumed by `download_add`, `handoff_discard`, TTL) stays
   in a tombstone set for 30 min after it ended (bounded by the rate limit: ≤ ~600 ids live + tombstoned; evict
   only by age, never by count) -> `accepted` again, no new offer,
   no new ctx, no window. The check runs before the rate/queue checks, like a known id.
4. Reply within 1 s; the user's later Start/Cancel is not awaited (receipt only, FR-047).
5. TTL sweep (with the existing 1-minute `connected` check): an unanswered offer older than 30 min -> drop offer + ctx,
   tombstone the id, invalidate every `SourceToken` probed with that `handoffId` (a later `download_add` with it ->
   `not_found`, so no cookies outlive the TTL), emit `app:handoff-expired {id}`.

`HandoffCtx` has no `Serialize`, a redacting `Debug`, and is dropped on: `handoff_discard`, TTL, download completed,
removed, or app quit. See ARCHITECTURE.md §15.7 for how the context follows the probe and the download.
