# Contract: internal SOCKS5 (librqbit -> per-channel dialer)

Purpose: librqbit cannot bind peers to an adapter on Windows (STACK R1). The engine runs an in-process SOCKS5
server; librqbit gets `ConnectionOptions.proxy_url = socks5://<user>:<pass>@127.0.0.1:<port>`
(format `socks5://[username:password@]host:port`, verified in librqbit 9.1 source). Every peer TCP connection
arrives here and is dialed out through one channel. uTP is skipped by librqbit when a proxy is set (TCP peers only).

Code: `crates/sb-engine/src/socks/` (server) + `crates/sb-core/src/socks/` (pure request parser, critical tests).

## Listener
- Bind `127.0.0.1:0` only (OS-assigned port), never `0.0.0.0`. Started with the first librqbit session (download or
  seeding), stopped after the last one stops (v2).
- Credentials: password = 16 random bytes hex, new on every app start; RFC 1929 auth is mandatory.
  Method negotiation without `0x02` (user/pass) -> reply `0xFF`, close.
- v2 (L12): two usernames, one per librqbit session, same password: `sb` = download session, `seed` = seeding
  session. The username selects the tunnel policy (below); any other username -> auth failure (`0x01`), close.
- Max 512 concurrent tunnels; handshake must finish within 10 s.

## Accepted requests (RFC 1928 subset)
- `VER=5`, `CMD=CONNECT (1)` only. `BIND`, `UDP ASSOCIATE` -> reply `0x07` (command not supported).
- `ATYP` IPv4 (1) or IPv6 (4). Domain (3) -> resolved with the system resolver, then treated like an IP
  (trackers may arrive this way; R1 says it is unconfirmed).
- Destination rejected with `0x02` (not allowed): loopback, unspecified, multicast, link-local, and port 0.
  Private LAN ranges are allowed (LAN peers).

## Channel choice (FR-014/FR-015)
`sb_core::peers::pick_channel(channels, open_counts, speeds, ctx)`:
- candidates = selected + healthy channels.
- v2: `ctx.purpose = Seed` (username `seed`): metered channels are removed (FR-038; iteration 3 also removes capped
  ones through `sb_core::channel::eligible`). `Download` (username `sb`) keeps them. The v1 `all_seeding` rule is
  removed: the download session never seeds (finished torrents leave it, T020).
- pick the channel with the fewest open tunnels weighted by measured speed (`open / max(speed, floor)`); ties -> lowest id.
- no candidate -> reply `0x01` (general failure).
The dialer binds the socket with `IP_UNICAST_IF` (index in network byte order, set before `connect`) for IPv4,
`IPV6_UNICAST_IF` (host order) for IPv6. Connect failure -> reply `0x05` (refused) or `0x04` (unreachable).

## Accounting
Each tunnel counts bytes per channel (rx and tx) and per session (username) into the stats service. The proxy cannot
tell torrents of one session apart, so the per-channel split is known per session: `DownloadLive.channels` and
`DownloadFocusLive.peersByChannel` of a torrent are filled only while it is the only torrent transferring in its
session, otherwise empty/null and the UI hides the split (no estimated numbers).
Incoming peers (FR-078, ARCHITECTURE §18.9) are off by default: no listen port, no UPnP, so all peer TCP traffic passes this
proxy. With the switch on they do not pass it: the front listener hands them to librqbit on `127.0.0.1` through the same
relay, so bytes, data caps and speed limits count as for a download tunnel. Seeding stays outgoing-only.
