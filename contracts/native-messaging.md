# Contract: browser extension <-> native host (L01, FR-046..052)

Types: `contracts/native-messaging.ts` (extension imports it; Rust mirror `crates/sb-core/src/handoff/`).
Next hop (host -> running app): `contracts/handoff-pipe.md`. Extension ID values: `contracts/extension-id.json`.
Fixtures: `fixtures/nm-handoff.json` (ExtToHost), `fixtures/nm-accepted.json` (HostToExt).

## Parts and where they live
| Part | Path in repo | Installed as |
|---|---|---|
| Extension (MV3, TypeScript) | `extension/` (`src/background.ts`, `src/popup/`, `manifest.chromium.json`; iteration 4 adds `manifest.firefox.json`) | `$INSTDIR\extension\chromium\` (built JS + manifest + icons; user loads it unpacked) |
| Native host | `crates/nmhost` -> `sb-nmhost.exe` (console subsystem, std + serde_json + sb-core + winnet; no tokio, no Tauri) | `$INSTDIR\sb-nmhost.exe` (bundle `externalBin`, like the helper) |
| Host manifest (Chrome + Edge) | generated at build from `contracts/extension-id.json` | `$INSTDIR\com.speedbalancer.host.chromium.json` |
| Host manifest (Firefox, iteration 4) | same | `$INSTDIR\com.speedbalancer.host.firefox.json` |

Host manifest (Chromium); `path` is relative to the manifest's folder (documented for Windows), so the file is static:
```json
{ "name": "com.speedbalancer.host", "description": "Speed Balancer download handoff",
  "path": "sb-nmhost.exe", "type": "stdio",
  "allowed_origins": ["chrome-extension://<chromium id>/"] }
```
Firefox (iteration 4): same, with `"allowed_extensions": ["<gecko id>"]` instead of `allowed_origins`.

## Fixed extension ID
- The built Chromium manifest carries `"key": "<base64 SubjectPublicKeyInfo>"` (copied from `chromiumKey` by the
  extension build); Chrome and Edge derive the same ID from it for an unpacked load. The private key is never committed
  (not needed for unpacked loading; store publishing is a later user decision).
- `contracts/extension-id.json` holds `chromiumKey`, `chromiumId` (32 chars a–p, derived from the key) and `geckoId`;
  the build fails while a value is null. The first L01 task generates the key pair, discards the private key and sends
  the two values as a CHANGE_REQUEST; the architect records them. The host's allow-list (`sb_core::handoff::origins`,
  `include_str!` at compile time), the generated host manifests and the extension build all read this one file.

## Installer registrations (NSIS hooks, perMachine; FR-048)
POSTINSTALL writes, and POSTUNINSTALL deletes **only if the default value still equals our manifest path** (same
pattern as `magnet:`), in the 64-bit view (`SetRegView 64`, restored after):
| Browser | Key (HKLM) | Default value |
|---|---|---|
| Chrome | `SOFTWARE\Google\Chrome\NativeMessagingHosts\com.speedbalancer.host` | `$INSTDIR\com.speedbalancer.host.chromium.json` |
| Edge | `SOFTWARE\Microsoft\Edge\NativeMessagingHosts\com.speedbalancer.host` | same file |
| Firefox (iter. 4) | `SOFTWARE\Mozilla\NativeMessagingHosts\com.speedbalancer.host` | `$INSTDIR\com.speedbalancer.host.firefox.json` |
Chrome documents searching the 32-bit view first, then the 64-bit view; Edge and Firefox read both. Human check: each
browser finds the host. Nothing else is written (no policies, no HKCU, no extension force-install).

## Host start and argv (both forms parsed now, so iteration 4 needs no rewrite)
- Chrome/Edge: `sb-nmhost.exe chrome-extension://<id>/ --parent-window=<n>` -> origin = argv[1].
- Firefox: `sb-nmhost.exe <path to manifest> <gecko id>` -> origin = argv[2].
- The origin must equal an allow-listed value exactly (`sb_core::handoff::origins::is_allowed`); anything else ->
  exit 2 without reading stdin. Unknown extra args are ignored (browsers may add more).

## Framing (stdio)
`u32` length in native byte order (little-endian on x64), then that many bytes of UTF-8 JSON. The host reads **one**
request, writes **one** reply, exits. Length 0 or > 65536 (FR-049) -> reply `refused/invalid` (id null) without
reading the body, exit. Read deadline 0.5 s (see Time budget). Reply size < 1 KiB (browser cap 1 MB).

## Validation (one function, `sb_core::handoff::validate`, used by host and app; critical tests)
- serde `deny_unknown_fields`, `v == 1`, `type` known.
- `id`: UUID v4. `url`: `sb_core::input` rules (http/https/magnet, <= 8192 bytes).
- `fileName`: <= 1024 chars, no control chars (Cc), no bidi controls (U+061C, U+200E, U+200F, U+202A..U+202E,
  U+2066..U+2069) (it is a hint; `names` sanitizes the real name later).
- `sizeBytes`: integer 0..=2^53.
- `referrer`: http/https URL <= 8192 bytes, without userinfo (`user:pass@` -> reject).
- `userAgent`: <= 512 bytes, printable ASCII (0x20..0x7E).
- `cookies`: <= 32768 bytes, printable ASCII + TAB only (no CR/LF/NUL -> no header injection), only with an http/https `url`.
- Any failure -> `refused/invalid`; the reply never echoes input.

## Derived display fields (CR-3; app only, no wire change)
The UI's source line ("Надіслано з Chrome · site") needs the browser and the page's site. Both are derived by the app
from fields already validated above, by pure functions in `sb_core::handoff::source` (critical tests); the host and
the extension are unchanged, so there is no version skew between them.
- `source_browser(userAgent) -> Option<SourceBrowser>`: token match on the UA (Microsoft documents `Edg/<ver>` as the
  desktop Edge token; reduced UAs keep it): contains ` Edg/` -> `edge`; else contains ` OPR/`, ` YaBrowser/` or
  ` Vivaldi/` -> `None`; else contains ` Chrome/` -> `chrome`; else / null UA -> `None`. Brave sends Chrome's UA and shows as
  Chrome (cosmetic, accepted). Iteration 4 adds ` Firefox/` -> `firefox`. Chrome and Edge share one extension id and
  origin, so the origin can't tell them apart.
- `site_host(referrer) -> Option<String>`: `Url::host_str()` of the validated referrer (lowercase, IDN as punycode,
  IPv6 in brackets), no port; `None` when there is no referrer or the host is longer than 253 bytes. Only this
  host leaves the engine (in `HandoffOffer`); the full referrer stays in `HandoffCtx` (SECURITY R22 minimization).

## Behaviour
- `ping`: host tries the app pipe (handoff-pipe.md); reachable -> forwards `ping` (the app records contact) and replies
  `pong/running`; no app -> `pong/notRunning` (a ping never starts the app).
- `handoff`: pipe reachable -> forward, relay the app's `accepted`/`refused`. No app -> start it (below), retry the pipe
  every 100 ms for up to 5 s, then forward; still nothing -> `refused/appUnavailable`.
- **Time budget (CR T033)**: the host's whole run, from process start to its reply, is ≤ 7 s, always below the
  extension's `NM_REPLY_TIMEOUT_MS` (10 s; FR-047 fixes the fallback at 10 s) with ≥ 3 s margin for the browser
  spawning the host. Split: stdin read ≤ 0.5 s, app start + pipe connect ≤ 5 s, pipe write + reply read ≤ 1.5 s (the app
  answers within 1 s). The host forwards a `handoff` only if ≥ 1.5 s of the budget remain, else `refused/appUnavailable`
  without contacting the app; on any deadline it replies `refused/appUnavailable` and exits. So an `accepted` can never
  arrive after the extension has fallen back (no double download); the only residue is a reply lost after the app
  accepted, which shows in the app as an extra offer the user can cancel.
- Starting the app: `CreateProcessW("$INSTDIR\speedbalancer.exe --from-browser")` with `CREATE_BREAKAWAY_FROM_JOB`
  (browsers run hosts in a job object that kills its processes when the host exits; Firefox documents breakaway as
  allowed). If breakaway is refused (`ERROR_ACCESS_DENIED`), start again without it. **Human-check reliance**: the app
  started from Chrome and from Edge keeps running after the host exits. No handoff data on the command line, ever.
- Rate limit (10 accepted / 60 s) and queue cap (20) are enforced **in the app**: each message is a new host process.
- The host logs nothing about content: at most `type`, result and timing, to `%LOCALAPPDATA%\com.speedbalancer.app\logs\nmhost.log` (rotated 1 MB × 2).

## Extension behaviour (Chromium build; frontend owns `extension/`)
- Permissions: `nativeMessaging`, `downloads`, `contextMenus`, `cookies`, `storage`, `alarms`; host permissions
  `<all_urls>` (cookies for the downloaded URL). No content scripts, no remote code, CSP default.
- Catching (switch "Catch browser downloads" in `chrome.storage.local`, default on): `downloads.onDeterminingFilename`
  (headers known): http/https `finalUrl`, `totalBytes` unknown (<= 0) or >= `NM_CATCH_MIN_BYTES` -> cancel + erase the
  browser item, send `handoff` with `url = finalUrl`, `cookies` for that URL, `referrer`, `userAgent`, `via: "download"`.
  blob:, data:, file:, smaller files, URLs in the 60 s bypass set and **incognito downloads (`item.incognito`)** stay in
  the browser.
- Cookie selection: `chrome.cookies.getAll({ url })`; cookies with `sameSite: "strict"` are included only when the
  referrer's host equals the URL's host (no referrer = cross-site, so excluded); `lax`/`no_restriction` as returned.
- Fallback for the download being handed over: no `accepted` within `NM_REPLY_TIMEOUT_MS`, `refused`, or a
  native-messaging error -> `downloads.download({ url })` with the URL put in the bypass set (`chrome.storage.session`)
  so it is not caught again; popup shows "Speed Balancer not found — downloaded in the browser" (or the refuse reason).
- **App-not-found pause** (T040): after a native-messaging error (host missing) or `refused/appUnavailable`, the
  extension sets `catchPaused` in `chrome.storage.session` and stops catching: browser downloads are left untouched (no
  cancel, no restart). `pong/notRunning` does not pause (a handoff can start the app). The pause clears on the next
  `pong/running` or `accepted` (ping at startup, popup open, hourly alarm). The popup shows the paused state.
- Context menu "Download with Speed Balancer" on **links only** (`contexts: ["link"]`, no media `srcUrl`, no
  `targetUrlPatterns`, so `magnet:` links are offered too; the handler accepts only http/https/magnet `linkUrl`):
  `handoff` with `via: "contextMenu"`, `sizeBytes: null`; magnet sends no cookies/referrer.
- Popup "recent handoffs" list: `chrome.storage.session` only, entries `{ fileName, host, at, result }` — never the
  URL, cookies or referrer; cleared with the browser session.
- Locale: `default_locale: "en"` with `_locales/en` and `_locales/uk`.
- Status: `ping` on `runtime.onStartup`, on popup open and hourly (`alarms`, 60 min). Popup shows `pong.app`.
- Incognito: never caught, even if the user allows the extension in incognito; the context menu item is also not
  offered there (`info`/tab `incognito` -> no handoff).
