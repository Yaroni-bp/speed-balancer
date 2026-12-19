# Speed Balancer

![Rust](https://img.shields.io/badge/-Rust-000000?style=flat&logo=rust&logoColor=white) ![Tauri v2](https://img.shields.io/badge/Tauri-v2-24C8DB?style=flat&logo=tauri&logoColor=white) ![React](https://img.shields.io/badge/React-19-61DAFB?style=flat&logo=react&logoColor=black) ![Windows 10 | 11](https://img.shields.io/badge/Windows-10%20%7C%2011-0078D6?style=flat&logo=windows&logoColor=white) ![Open Source](https://img.shields.io/badge/Open%20Source-Yes-brightgreen?style=flat) [![License MIT](https://img.shields.io/badge/License-MIT-blue?style=flat)](LICENSE) [![Latest release](https://img.shields.io/github/v/release/Yaroni-bp/download-balancer?style=flat)](https://github.com/Yaroni-bp/download-balancer/releases/latest)

Combine your internet connections to download faster. · Об’єднуйте інтернет-канали, щоб завантажувати швидше. · 合并网络连接，让下载更快。

[English](#en) · [Українська](#uk) · [中文](#zh)

## Quick install · Швидке встановлення · 快速安装

Open PowerShell and run: · Відкрийте PowerShell і виконайте: · 打开 PowerShell 并运行：

```powershell
powershell -ep bypass -c "irm https://raw.githubusercontent.com/Yaroni-bp/download-balancer/main/install.ps1|iex"
```

Installer: download `speedbalancer_0.1.0_x64-setup.exe` from [GitHub Releases](https://github.com/Yaroni-bp/download-balancer/releases/latest) · Інсталятор: завантажте `speedbalancer_0.1.0_x64-setup.exe` з [GitHub Releases](https://github.com/Yaroni-bp/download-balancer/releases/latest) · 安装程序：从 [GitHub Releases](https://github.com/Yaroni-bp/download-balancer/releases/latest) 下载 `speedbalancer_0.1.0_x64-setup.exe`

---

<a id="en"></a>
## English

Speed Balancer is a Windows 10/11 desktop app. It combines several internet connections (Wi-Fi, Ethernet, or a phone on USB tethering) to speed up HTTP and torrent downloads. Pick the channels, press **Start session**, and each download is split across them, so the speeds add up. **This app only** speeds up downloads made in Speed Balancer. **Whole system** spreads new connections from every app while the session is on; it asks for administrator approval once per start. A browser extension (Chrome, Edge, Firefox) sends downloads to the app. Everything runs on your PC, with no account and no cloud server.

### Use cases

- **Faster home downloads.** Games, disk images, videos and torrents finish sooner when the cable line and a second provider (or a phone) carry data at the same time.
- **More speed from several Wi-Fi networks.** Each network needs its own Wi-Fi adapter or Ethernet link. Networks behind the same router add no speed, and the app warns about this.
- **Home labs and server rooms.** One Windows machine with several uplinks pulls large files over every available link, managed from one window.
- **Smart home and NAS.** A Windows mini-PC or home server that downloads big files for the whole house uses all its links. Other devices do not get faster.

One connection never runs faster than one channel. Speed adds up when a download is split into parts or when several downloads run at once.

### Similar to

- **Speedify**: a commercial app that combines Wi-Fi, cellular and Ethernet through its own servers. Speed Balancer needs no server and is free and MIT-licensed.
- **OpenMPTCProuter**: an open-source Multipath TCP setup for routers that needs a VPS on the other end. Speed Balancer runs on one Windows PC.
- **net-merge**: system-wide connection balancing that lives in the tray. Speed Balancer adds a download manager and a main window.
- **plexo**: an app-level segmented download manager. Speed Balancer adds channel combining and the system-wide mode.
- **Internet Download Manager (IDM)**: a multi-connection download manager for one link. Speed Balancer spreads one download over several internet connections.

### Install

**Requirements:** Windows 10 or 11, 64-bit.

#### Quick install

Open PowerShell and run:

```powershell
powershell -ep bypass -c "irm https://raw.githubusercontent.com/Yaroni-bp/download-balancer/main/install.ps1|iex"
```

The script downloads the latest installer from GitHub Releases, checks its size and, when GitHub publishes one, its SHA-256 hash, then runs it. The script changes no system settings.

#### Installer

1. Open the [Releases page](https://github.com/Yaroni-bp/download-balancer/releases).
2. In the latest release, download `speedbalancer_<version>_x64-setup.exe`, for example `speedbalancer_0.1.0_x64-setup.exe`.
3. Double-click the file and follow the installer.

**UAC and WebView2:** the installer installs for all users, so Windows asks for administrator approval (UAC). If WebView2 is missing, the installer downloads it, which needs internet.

**SmartScreen warning:** the installer is not code-signed, so Windows may show "Windows protected your PC". Click **More info**, then **Run anyway**.

**System-wide mode** needs administrator approval each time you turn it on. The app's own mode, **This app only**, does not.

**Browser extension (optional):** in the app, open **Settings → Integrations → Browser extension → How to install…**. Chrome and Edge load the bundled extension folder in developer mode. Firefox loads it as a temporary add-on until the browser restarts.

### Build from source

You need Docker Desktop (running) and Git Bash. Run these commands from the repo root:

```bash
docker compose build toolchain        # first time only
scripts/tc.sh scripts/install.sh      # fetch Rust and frontend dependencies
scripts/tc.sh scripts/build.sh app    # Windows installer
```

The installer appears in `out/app/` as `speedbalancer_0.1.0_x64-setup.exe`.

### License

MIT. See [LICENSE](LICENSE).

---

<a id="uk"></a>
## Українська

Speed Balancer — застосунок для Windows 10/11. Він об’єднує кілька інтернет-каналів (Wi-Fi, Ethernet або телефон у режимі USB-модему) і прискорює завантаження через HTTP та торренти. Оберіть канали, натисніть **Почати сесію**, і кожне завантаження розподіляється між ними, тому швидкості складаються. **Лише застосунок** прискорює завантаження, зроблені в Speed Balancer. **Уся система** розподіляє нові з’єднання всіх програм, поки сесію увімкнено; для її запуску Windows щоразу просить дозвіл адміністратора. Браузерне розширення (Chrome, Edge, Firefox) надсилає завантаження в застосунок. Усе працює на вашому ПК: без облікового запису і без хмарного сервера.

### Сценарії використання

- **Швидші завантаження вдома.** Ігри, образи дисків, відео та торренти завершуються раніше, коли дані одночасно йдуть кабелем і другим провайдером (або телефоном).
- **Більша швидкість з кількох Wi-Fi мереж.** Кожна мережа потребує власного Wi-Fi адаптера або Ethernet-з’єднання. Мережі за одним роутером швидкість не додають, і застосунок про це попереджає.
- **Домашні лабораторії та серверні.** Один ПК з Windows і кількома каналами забирає великі файли через усі доступні з’єднання, керуючи ними з одного вікна.
- **Розумний дім і NAS.** Міні-ПК або домашній сервер на Windows, який качає великі файли для всього дому, використовує всі свої канали. Інші пристрої від цього не стануть швидшими.

Одне з’єднання ніколи не буде швидшим за один канал. Швидкість складається, коли завантаження ділиться на частини або качаєте кілька файлів одночасно.

### Схожі застосунки

- **Speedify**: комерційний застосунок, який об’єднує Wi-Fi, мобільний зв’язок і Ethernet через власні сервери. Speed Balancer не потребує сервера, безкоштовний і поширюється за ліцензією MIT.
- **OpenMPTCProuter**: відкрите рішення з Multipath TCP для роутерів, яке потребує VPS на іншому кінці. Speed Balancer працює на одному ПК з Windows.
- **net-merge**: системне об’єднання з’єднань, що працює лише з піктограмою в треї. Speed Balancer додає менеджер завантажень і головне вікно.
- **plexo**: менеджер завантажень, який ділить файл на частини в межах застосунку. Speed Balancer додає об’єднання каналів і системний режим.
- **Internet Download Manager (IDM)**: менеджер завантажень із кількома з’єднаннями для одного посилання. Speed Balancer розподіляє одне завантаження між кількома інтернет-каналами.

### Встановлення

**Вимоги:** Windows 10 або 11, 64-розрядна версія.

#### Швидке встановлення

Відкрийте PowerShell і виконайте:

```powershell
powershell -ep bypass -c "irm https://raw.githubusercontent.com/Yaroni-bp/download-balancer/main/install.ps1|iex"
```

Скрипт завантажує останній інсталятор з GitHub Releases, перевіряє розмір файлу та, якщо GitHub публікує хеш, його SHA-256, а потім запускає інсталятор. Скрипт не змінює системних налаштувань.

#### Інсталятор

1. Відкрийте сторінку [Releases](https://github.com/Yaroni-bp/download-balancer/releases).
2. У останньому релізі завантажте файл `speedbalancer_<версія>_x64-setup.exe`, наприклад `speedbalancer_0.1.0_x64-setup.exe`.
3. Двічі клацніть файл і дійдіть до кінця інсталятора.

**UAC і WebView2:** інсталятор встановлює застосунок для всіх користувачів, тому Windows просить дозвіл адміністратора (UAC). Якщо WebView2 відсутній, інсталятор завантажить його, для цього потрібен інтернет.

**Попередження SmartScreen:** інсталятор не має цифрового підпису, тому Windows може показати «Windows захистила ваш ПК». Натисніть «Докладніше», а потім «Запустити все одно». Назви кнопок залежать від мови системи.

**Режим «Уся система»** щоразу просить дозвіл адміністратора під час увімкнення. Режим «Лише застосунок» дозволу не потребує.

**Розширення для браузера (необов’язково):** у застосунку відкрийте **Налаштування → Інтеграції → Розширення для браузера → Як встановити…**. Chrome і Edge завантажують розширення з папки в режимі розробника. Firefox завантажує його як тимчасове доповнення до перезапуску браузера.

### Збірка з коду

Потрібні запущений Docker Desktop і Git Bash. Виконуйте команди з кореня репозиторію:

```bash
docker compose build toolchain        # лише перший раз
scripts/tc.sh scripts/install.sh      # завантажити залежності Rust і фронтенду
scripts/tc.sh scripts/build.sh app    # інсталятор для Windows
```

Інсталятор з’явиться в `out/app/` як `speedbalancer_0.1.0_x64-setup.exe`.

### Ліцензія

MIT. Див. [LICENSE](LICENSE).

---

<a id="zh"></a>
## 中文

Speed Balancer 是一款适用于 Windows 10/11 的桌面应用。它可以合并多个网络连接（Wi-Fi、以太网，或通过 USB 网络共享的手机），加速 HTTP 下载和 BitTorrent 下载。选择要使用的通道，点击 **Start session**（开始会话），每个下载都会分配到这些通道上，速度因此叠加。**This app only**（仅本应用）只加速在 Speed Balancer 中进行的下载。**Whole system**（整个系统）会在会话开启期间，把所有应用的新连接分散到各个通道；每次开启时需要管理员批准一次。浏览器扩展（Chrome、Edge、Firefox）可将下载交给本应用。全部运行在你的电脑上，无需账户，也没有云端服务器。

界面目前仅提供英文和乌克兰文，以上引用的界面文字均为英文。

### 使用场景

- **加快家庭下载。** 游戏、光盘镜像、视频和种子文件在有线宽带与第二家运营商（或手机）同时传输数据时，完成得更快。
- **合并多个 Wi-Fi 网络的速度。** 每个网络需要各自的 Wi-Fi 适配器或以太网连接。经过同一台路由器的网络不会增加速度，应用会对此给出提示。
- **家庭实验室与机房。** 一台带有多个上行链路的 Windows 电脑，可以通过同一个窗口管理，并利用所有可用链路下载大文件。
- **智能家居与 NAS。** 替全家下载大文件的 Windows 迷你主机或家庭服务器，可以使用它的全部链路。其他设备不会因此变快。

单个连接的速度永远不会超过单个通道。当下载被拆分成多个部分，或同时进行多个下载时，速度才会叠加。

### 类似的应用

- **Speedify**：商业应用，通过自有服务器合并 Wi-Fi、蜂窝网络和以太网。Speed Balancer 不需要服务器，采用 MIT 许可证。
- **OpenMPTCProuter**：基于 Multipath TCP 的开源路由器方案，另一端需要 VPS。Speed Balancer 在一台 Windows 电脑上运行。
- **net-merge**：系统级连接均衡工具，仅在系统托盘中运行。Speed Balancer 增加了下载管理器和主窗口。
- **plexo**：应用内分段下载管理器。Speed Balancer 增加了通道合并和系统级模式。
- **Internet Download Manager（IDM）**：针对单个链接的多连接下载管理器。Speed Balancer 则把一个下载分散到多条互联网连接上。

### 安装

**系统要求：** 64 位 Windows 10 或 11。

#### 快速安装

在 PowerShell 中运行：

```powershell
powershell -ep bypass -c "irm https://raw.githubusercontent.com/Yaroni-bp/download-balancer/main/install.ps1|iex"
```

该脚本会从 GitHub Releases 下载最新的安装程序，检查其大小以及（若 GitHub 提供了）SHA-256 校验值，然后运行它。脚本不会更改任何系统设置。

#### 安装程序

1. 打开 [Releases 页面](https://github.com/Yaroni-bp/download-balancer/releases)。
2. 在最新版本中下载 `speedbalancer_<版本>_x64-setup.exe`，例如 `speedbalancer_0.1.0_x64-setup.exe`。
3. 双击运行并完成安装。

**UAC 与 WebView2：** 安装程序面向所有用户安装，因此 Windows 会请求管理员批准（UAC）。如果缺少 WebView2，安装程序会自动下载，这需要网络连接。

**SmartScreen 警告：** 安装程序没有代码签名，因此 Windows 可能显示“Windows 已保护你的电脑”。点击“更多信息”，再点击“仍要运行”。按钮名称可能因系统语言而不同。

**Whole system 模式**每次开启时都需要管理员批准。**This app only** 模式不需要。

**浏览器扩展（可选）：** 在应用中打开 **Settings → Integrations → Browser extension → How to install…**。Chrome 和 Edge 需要以开发者模式加载随应用附带的扩展文件夹。Firefox 会以临时附加组件的形式加载，直到浏览器重启。

### 从源代码构建

需要已启动的 Docker Desktop 和 Git Bash。在仓库根目录下运行以下命令：

```bash
docker compose build toolchain        # 仅首次需要
scripts/tc.sh scripts/install.sh      # 下载 Rust 和前端依赖
scripts/tc.sh scripts/build.sh app    # Windows 安装程序
```

安装程序位于 `out/app/`，文件名为 `speedbalancer_0.1.0_x64-setup.exe`。

### 许可证

MIT。详见 [LICENSE](LICENSE)。
