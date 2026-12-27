# Speed Balancer

![Rust](https://img.shields.io/badge/-Rust-000000?style=flat&logo=rust&logoColor=white) ![Tauri v2](https://img.shields.io/badge/Tauri-v2-24C8DB?style=flat&logo=tauri&logoColor=white) ![React](https://img.shields.io/badge/React-19-61DAFB?style=flat&logo=react&logoColor=black) ![Windows 10 | 11](https://img.shields.io/badge/Windows-10%20%7C%2011-0078D6?style=flat&logo=windows&logoColor=white) ![Open Source](https://img.shields.io/badge/Open%20Source-Yes-brightgreen?style=flat) [![License MIT](https://img.shields.io/badge/License-MIT-blue?style=flat)](LICENSE) [![Latest release](https://img.shields.io/github/v/release/Yaroni-bp/speed-balancer?style=flat)](https://github.com/Yaroni-bp/speed-balancer/releases/latest)

[Features](#features) · [Install](#install) · [Use cases](#use-cases) · [Similar to](#similar-to) · [Build from source](#build-from-source) · [License](#license)

Speed Balancer is a Windows 10/11 app that combines several internet connections (Wi-Fi, Ethernet, phone USB tethering) to speed up HTTP and torrent downloads. It runs on your PC, with no account and no cloud server.

## Features

- **Combined channels.** Downloads use several internet connections at the same time.
- **Files in parts.** If the server allows it, each file is downloaded in parts, with up to 16 connections per channel (8 by default). **Segments** in the download details shows which parts are done and which are in progress.
- **Slow connections replaced.** A connection that stays much slower than the others on its channel is replaced automatically.
- **Resume.** A download continues after a pause. If a channel drops, the others take over.
- **Torrents.** Magnet links and `.torrent` files, with optional seeding after the download finishes.
- **Limits per channel.** Set a data cap and a speed limit for each channel.

Optional settings under **Settings → Downloads → Advanced**, all off by default:

- **Spread over servers**: if a site has several IP addresses, connections are spread over them.
- **Auto-tune connections**: adds connections while the speed keeps growing, up to your **Connections per channel** value.
- **Mirrors**: add up to 5 more links to the same file. Equal size does not prove equal content, so prefer `https://` links from sources you trust.
- **Incoming torrent connections**: opens a port on this PC so other peers can connect to you. You may need to forward the port on your router. Paused in system-wide mode.

## Use cases

- **Faster home downloads.** Games, disk images, videos and torrents finish sooner when the cable line and a second provider (or a phone) carry data at the same time.
- **More speed from several Wi-Fi networks.** Each network needs its own Wi-Fi adapter or Ethernet link. Networks behind the same router add no speed, and the app warns about this.
- **Home labs and server rooms.** One Windows machine with several uplinks pulls large files over every available link, managed from one window.
- **Smart home and NAS.** A Windows mini-PC or home server downloads big files for the whole house over all its links. Other devices do not get faster.

One connection never runs faster than one channel. Speed adds up when a download is split into parts or when several downloads run at once.

## Similar to

- **Speedify**: commercial app that combines Wi-Fi, cellular and Ethernet through its own servers. Speed Balancer needs no server and is free and MIT-licensed.
- **OpenMPTCProuter**: open-source Multipath TCP setup for routers that needs a VPS at the other end. Speed Balancer runs on one Windows PC.
- **net-merge**: system-wide connection balancing that lives in the tray. Speed Balancer adds a download manager and a main window.
- **plexo**: app-level segmented download manager. Speed Balancer adds channel combining and system-wide mode.
- **Internet Download Manager (IDM)**: multi-connection download manager for one link. Speed Balancer spreads one download over several internet connections.

## Install

### Quick install

Open PowerShell (press `Win+X`, then choose **Terminal** or **Windows PowerShell**), paste the command below, and press Enter:

```powershell
powershell -ep bypass -c "irm https://raw.githubusercontent.com/Yaroni-bp/speed-balancer/main/install.ps1|iex"
```

The script downloads the latest installer, verifies it, and runs it. Speed Balancer installs to `C:\Program Files`. Approve the Windows administrator prompt (UAC).

### Installer

1. Download `speedbalancer_<version>_x64-setup.exe` from [Releases](https://github.com/Yaroni-bp/speed-balancer/releases/latest).
2. Run the file and follow the steps.

Requires Windows 10 or 11, 64-bit.

Windows asks for administrator approval (UAC). The installer is not code-signed, so SmartScreen may show "Windows protected your PC". Click **More info**, then **Run anyway**.

## Build from source

You need [Docker Desktop](https://www.docker.com/products/docker-desktop/) (running) and Git Bash. Run these commands from the repository root:

```bash
docker compose build toolchain        # first time only
scripts/tc.sh scripts/install.sh      # fetch dependencies
scripts/tc.sh scripts/build.sh app    # build the installer
```

The installer is written to `out/app/speedbalancer_<version>_x64-setup.exe`.

## License

MIT. See [LICENSE](LICENSE).
