# contracts/ (owner: architect · frozen after approval · changes via CHANGE_REQUEST)

| File | Boundary | Mirrors |
|---|---|---|
| `tauri-ipc.ts` | UI <-> core: Tauri commands + events | `crates/sb-core/src/api/` (serde, camelCase) |
| `helper-pipe.md` | app <-> elevated helper (named pipe), snapshot file | `crates/sb-core/src/ipc/` |
| `socks5-internal.md` | librqbit -> in-process SOCKS5 -> channel | `crates/sb-core/src/socks/`, `crates/sb-engine/src/socks/` |
| `native-messaging.ts` + `.md` | browser extension <-> native host (stdio), installer registrations | `crates/sb-core/src/handoff/` · `extension/src/` imports the TS |
| `handoff-pipe.md` | native host -> running app (named pipe) | `crates/sb-core/src/handoff/` |
| `extension-id.json` | fixed extension ID + public key (host allow-list, host manifests, extension build) | read at build/compile time |
| `outline-iter3-4.md` | history: the iteration-3/4 outlines, both moved into v3 / v4 | — |
| `fixtures/*.json` | example payloads | see below |

Drift guard (no codegen dependency):
- Rust: `crates/sb-core/tests/contract_fixtures.rs` deserializes every fixture into its type
  (`deny_unknown_fields`) and re-serializes it; runs in `test:critical`.
- TS: no fixture typecheck (JSON imports widen string literals, so `satisfies` would fail); the frontend imports
  types only from `tauri-ipc.ts`, and `src/shared/ipc/preview.ts` casts fixtures to those types.
New command/event/message = new fixture in the same change (fixtures are the Rust drift guard and the preview data).

Fixture -> Rust type (for the drift test; v4 = **18 fixtures**): `bootstrap.json` Bootstrap · `stats-tick.json` StatsTick ·
`helper-start.json` ipc::AppMsg (protocol 2 `start`) · `helper-set-exclusions.json` ipc::AppMsg ·
`helper-pong.json` ipc::HelperMsg · `excluded-apps.json` Vec<ExcludedApp> · `download-details.json` DownloadDetails ·
`bulk-result.json` BulkResult · `nm-handoff.json` handoff::ExtToHost · `nm-accepted.json` handoff::HostToExt ·
`pipe-handoff.json` handoff::HostMsg · `pipe-refused.json` handoff::AppReply · v4: `link-probe.json` LinkProbeResult ·
`torrent-meta.json` TorrentMeta · `usage-history-7d.json`, `usage-history-30d.json`, `usage-history-12m.json`,
`usage-history-empty.json` UsageHistory.

## Changelog
- v4.3 (iteration 6, FR-078; ARCHITECTURE §18.9). **New required fields** (drift test red until the sb-core mirror T097):
  `Settings.torrentIncoming` (default false), `Bootstrap.torrentIncoming` (`TorrentIncoming {state, port}`,
  `TorrentIncomingState`). New event `torrentIncoming:changed`. No new command or error code. Fixtures: `bootstrap.json`
  only (switch off, state `off`, port `null`). Still 18 fixtures. `socks5-internal.md`: incoming peers do not use the proxy.
- v4.2 (iteration 6, FR-074..077; ARCHITECTURE §18). **New required fields** (drift test red until the sb-core mirror
  T092): `Settings.{spreadOverServers, autoTuneConnections, useMirrors}` (default false), `DownloadSummary.mirrors`
  (`MirrorStatus {host, skip}`, `MirrorSkipReason`; `[]` = none). Optional: `AddSource` http `mirrors` (<= 5 links); doc
  type `MirrorReject` for `invalid_input` params. No new command, event or error code. Fixtures: `bootstrap.json` only
  (`useMirrors: true` and one item with two mirrors, for the preview). Still 18 fixtures.
- v4.1 (iteration 5, FR-072/073; ARCHITECTURE §17). **New required fields** (drift test red until the sb-core mirror
  T088): `Settings.connectionsPerChannel` (1..16, default 8), `SegmentCounts.{doneRanges, activeParts}`,
  `DownloadDetails.doneRanges` (`null` for torrents and single-stream items); types `ByteRange`, `ActivePart`. No new
  command, event or error code. Fixtures: `bootstrap.json` (setting), `download-details.json` (`doneRanges: null`),
  `stats-tick.json` (the focused HTTP item now runs: live entry + parts). Still 18 fixtures.
- v4 (CR-2, iteration 4; ARCHITECTURE §16.5–16.7, D33–D36; T065 on held branch `cr-i4`). **New required fields**
  (drift test and Rust literals red until the sb-core mirror T067 + frontend T068 land together — PLAN MERGE GATE):
  - L10 statistics: types `StatsRange` (`"7d" | "30d" | "12m"`), `UsageHistory {range, channels, buckets, totals}`,
    `UsageChannel {id, name, connected, colorIndex}`, `UsageBucket {start, values}`, `UsageValue {id, downBytes,
    upBytes}`, request `StatsHistoryReq {range}`; commands `stats_history` -> UsageHistory, `stats_clear` -> void. No
    event, no new error code. Empty state = `channels: []` (buckets keep the range length with `values: []`).
  - L09 categories: `CategoryId` (7 ids), `Categories {sortByType, items: Record<CategoryId, CategorySettings>}`,
    `CategorySettings {extensions, folder}`, `Settings.categories` (replaced whole by `settings_update`),
    `DownloadSummary.category`, `LinkProbeResult` + `TorrentMeta` `.{category, suggestedDir, dirFallback}`,
    `CategoryRejectReason` (`invalid_extension | duplicate | too_many | invalid_folder`) and doc type
    `CategoryReject` for `invalid_input` params (field `categories`, never a path).
  - L01b Firefox: `SourceBrowser` += `firefox`; `ExtensionFolderReq.browser` += `firefox`;
    `BrowserIntegration.extensionDirs.firefox` (required key, `string | null`). Host protocol, `native-messaging.*`,
    `handoff-pipe.md`, `helper-pipe.md` unchanged.
  - Fixtures: `bootstrap.json` (categories with sort on + a video folder override and the built-in lists; every
    download has `category`; one item renamed to `.mp4` (video); `extensionDirs.firefox`; a second handoff from
    Firefox); new `link-probe.json` (video, override folder), `torrent-meta.json` (largest file `.mkv` -> video,
    `dirFallback: true`), `usage-history-{7d,30d,12m,empty}.json` (same 4 channels incl. a disconnected one with
    zeros in 7d; totals equal the bucket sums). `download-details.json` carries no DownloadSummary, so it is unchanged.
- v3.1 (CR-I3-1, SEC-T049 L1, SECURITY R43; ARCHITECTURE §16.3, D32). `tauri-ipc.ts`: new **required**
  `Channel.capInvalid: boolean` (stored cap unreadable -> `cap: null` + `capInvalid: true`, counts as capped and
  reached); `channel_cap_reset` accepts it (removes the cap) instead of `invalid_state`; `channel_set_cap` clears it;
  `Session.activeChannelIds`, `WaitReason.dataCap`, `channels:changed` docs name it. No new command, event or error
  code; helper protocol unchanged. Fixture `bootstrap.json`: `capInvalid: false` on the three channels + a 4th main
  channel "Ethernet 4" with `capInvalid: true` (not in `activeChannelIds`; `usingBackup` stays true). The drift test is
  red until the sb-core mirror (`crates/sb-core/src/api/channel.rs`, T054) gains the field.
- v3 (CR-2, iteration 3; ARCHITECTURE §16.1–16.4, D31; D30 = no-go, no DNS wire). Additive for the UI, **new required fields** (drift
  test and Rust literals red until the sb-core mirror T049 + frontend T050 land together — PLAN MERGE GATE):
  - `tauri-ipc.ts`: `Channel.{limitBps, role, cap}` (+ `ChannelRole`, `DataCap`), `Session.{usingBackup,
    noMainChannel}`, `Settings.speedLimit` (+ `SpeedLimit`), `WaitReason` += `dataCap` (breaking for exhaustive
    switches), `ExcludedApp`, `ExclusionRejectReason` (`invalid_input` `params.reason`: `self | not_exe | not_local | too_long | limit | duplicate`, the DES-3 set); requests `ChannelLimitReq`,
    `ChannelRoleReq`, `ChannelCapReq` (+ `DataCapSetting`), `ChannelIdReq`, `ExclusionPathReq`; commands
    `channel_set_limit`, `channel_set_role`, `channel_set_cap`, `channel_cap_reset`, `exclusions_list`,
    `exclusion_add`, `exclusion_remove`, `apps_with_connections`; `channels:changed` carries cap usage (≤ 1 per 5 s
    while counting). `ErrorCode` unchanged. CR-3 shapes kept.
  - `helper-pipe.md` **protocol 2** (protocol 1 retired, both sides flip in one installer): `hello`/`helloOk`
    `protocol: 2` (app refuses 1 -> `helper_failed` reason `protocol`); `ChannelSpec.{limitBps, closeFlows}`;
    `pong.channelBytes`; new `setExclusions {keys}` (D31 keys, 0..=200, rejected set leaves the previous one in
    force); new error code `invalid_exclusions`; decode error (disconnect) vs value error (`error` reply) split;
    update classification (weight/limit/health changes keep flows; only `closeFlows` closes them).
  - Fixtures: `bootstrap.json` (speed limit on; Ethernet main down, Wi-Fi main with 1 000 000 B/s limit and cap reached,
    phone backup at 91 % of its cap -> session `usingBackup`; a `waiting`/`dataCap` item); `helper-start.json`
    rewritten as protocol 2 (kept its name: protocol 1 is gone, so no v1/v2 pair); new `helper-pong.json`,
    `helper-set-exclusions.json` (shape only; the keys are not real hashes), `excluded-apps.json`.
- v2 + CR-3 (handoff gaps found by T042; additive, no protocol change; ARCHITECTURE D29). `tauri-ipc.ts`: new required
  `HandoffOffer.{sourceBrowser, siteHost}` (+ type `SourceBrowser`), `BrowserIntegration.extensionDirs`; new event
  `app:handoff-expired`; `extension_open_folder` rejects `file_missing`; `handoff_discard` ids are single-use.
  `native-messaging.ts/.md`: comments + §Derived display fields only (no type change). `handoff-pipe.md`: tombstones,
  TTL sweep. Fixture `bootstrap.json` updated. The drift test is red until the sb-core mirror lands (planner: widen T034's zone to
  `crates/sb-core/src/{api,handoff}/` or add a small sb-core task before T034).
- v2 (CR-2, iteration 2; **draft until SPEC-CR-2 is approved**). `tauri-ipc.ts`:
  - **Breaking for exhaustive switches**: `DownloadState` += `waiting`, `checking`; `DownloadNotice` +=
    `filesChangedSeedingStopped`; `ErrorCode` += `browser_auth_required`, `files_changed`, `autostart_failed`.
  - New required fields: `TorrentInfo.{uploadedBytes, seedWanted, seedPause}`, `DownloadSummary.{waitReason, startNow,
    fromBrowser}`, `Settings.schedule`, `Bootstrap.{scheduleStatus, autostart, browser, handoffs}`.
  - New optional: `DownloadLive.{upBps, checkedBytes}`, `StatsTick.focus`, `LinkProbeReq.handoffId`.
  - `Settings.keepSeeding` keeps its name and meaning (default for new completions), now real (L12).
  - New commands: `download_details`, `download_focus`, `download_bulk`, `download_start_now`, `torrent_seed_start`,
    `torrent_seed_stop`, `autostart_get`, `autostart_set`, `system_open`, `extension_open_folder`, `handoff_discard`.
    New events: `schedule:changed`, `browser:changed`, `app:handoff`.
  - New files: `native-messaging.ts/.md`, `handoff-pipe.md`, `extension-id.json`, `outline-iter3-4.md`; fixtures
    `download-details`, `bulk-result`, `nm-handoff`, `nm-accepted`, `pipe-handoff`, `pipe-refused`; `bootstrap` and
    `stats-tick` updated. `helper-pipe.md` and `socks5-internal.md`: socks gets the seed-session username (below).
  - The fixture drift test is red until the sb-core mirror lands: the planner schedules the mirror task first.
  - `helper-pipe.md` (protocol stays 1, no field change): §Weights rule + resend cadence (fix SW-W); IPv6 reject
    routes `::/1`, `8000::/1` + TUN ULA in snapshot/restore/leftover rules (fix SW-6, needs SPEC A7 CR).
- v1.1 (CR from frontend T016, approved): `Session.startedAt: number | null` · `Channel.colorIndex: number` (0..7,
  persisted in channels.json by adapter GUID) · `ChannelShare.rxBytes: number` (in `StatsTick.channels` and
  `DownloadLive.channels`). Additive fields only; no field renamed or removed. Fixtures updated.
  Implemented by: sb-core `api` DTOs + fixture test (backend, next sb-core task: T008/T010) · engine session
  `startedAt` (T010) · channel registry/store `colorIndex` (T010) · stats `rxBytes` (T007/T008).
- v1.1, doc-only clarification (CR batch, iteration 1; no type, fixture or version change):
  `tauri-ipc.ts` `network_restore`: any Ok clears restore-needed; `restored: false` = nothing needed restoring, not a
  failure; rejection codes listed. `helper-pipe.md` (pipe `protocol: 1` unchanged): restore puts back `weakHostSend`
  only, never `forwarding`; startup order; full exit-code table incl. new `14` (another helper holds the lock, nothing
  touched; also from `restore` while a helper runs); `helper.lock` with DACL `O:BAD:P(A;;FA;;;SY)(A;;FA;;;BA)`;
  liveness and leftover-check predicates aligned with `sb_core::netplan`.
