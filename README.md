# Speed Balancer

![Rust](https://img.shields.io/badge/-Rust-000000?style=flat&logo=rust&logoColor=white) ![Tauri v2](https://img.shields.io/badge/Tauri-v2-24C8DB?style=flat&logo=tauri&logoColor=white) ![React](https://img.shields.io/badge/React-19-61DAFB?style=flat&logo=react&logoColor=black) ![Windows 10 | 11](https://img.shields.io/badge/Windows-10%20%7C%2011-0078D6?style=flat&logo=windows&logoColor=white) ![Open Source](https://img.shields.io/badge/Open%20Source-Yes-brightgreen?style=flat) [![License MIT](https://img.shields.io/badge/License-MIT-blue?style=flat)](LICENSE) [![Latest release](https://img.shields.io/github/v/release/Yaroni-bp/download-balancer?style=flat)](https://github.com/Yaroni-bp/download-balancer/releases/latest)

[Install](#install) · [Build from source](#build-from-source) · [License](#license)

Speed Balancer is a Windows 10/11 app that combines several internet connections (Wi-Fi, Ethernet, phone USB tethering) to speed up HTTP and torrent downloads. It runs on your PC, with no account and no cloud server.

## Install

### Quick install

Open PowerShell (press `Win+X`, then choose **Terminal** or **Windows PowerShell**), paste the command below, and press Enter:

```powershell
powershell -ep bypass -c "irm https://raw.githubusercontent.com/Yaroni-bp/download-balancer/main/install.ps1|iex"
```

The script downloads the latest installer, verifies it, and runs it. Speed Balancer installs to `C:\Program Files`. Approve the Windows administrator prompt (UAC).

### Installer

1. Download `speedbalancer_0.1.0_x64-setup.exe` from [Releases](https://github.com/Yaroni-bp/download-balancer/releases/latest).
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

The installer is written to `out/app/speedbalancer_0.1.0_x64-setup.exe`.

## License

MIT. See [LICENSE](LICENSE).
