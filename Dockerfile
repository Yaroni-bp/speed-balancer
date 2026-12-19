# Toolchain image: cross-builds the Windows app (x86_64-pc-windows-msvc) and runs all checks. Nothing is copied from the repo.

# Node runtime source (copied, not used as a base)
FROM mirror.gcr.io/library/node:26.13.1-trixie-slim AS node

# Shared base: Rust 1.100.0 on Debian trixie (nsis 3.11)
FROM mirror.gcr.io/library/rust:1.100.0-trixie AS base
# Windows cross-link (clang-cl, lld-link, llvm-rc), NSIS bundler, nasm for aws-lc-sys, unzip for wintun
RUN apt-get update \
 && apt-get install -y --no-install-recommends nsis lld llvm clang nasm unzip \
 && rm -rf /var/lib/apt/lists/*
# Windows target and components named in rust-toolchain.toml, so rustup never writes at runtime
RUN rustup target add x86_64-pc-windows-msvc \
 && rustup component add clippy rustfmt llvm-tools

# Cargo tools compiled in a throwaway stage; only the binaries move on
FROM base AS cargo-tools
RUN cargo install --locked --root /tools cargo-xwin@0.23.1 cargo-deny@0.21.0

FROM base AS toolchain
# cmake for aws-lc-sys fallback; pkg-config + ayatana-appindicator for tauri-cli's Linux-host tray-icon probe
RUN apt-get update \
 && apt-get install -y --no-install-recommends cmake pkg-config libayatana-appindicator3-dev \
 && rm -rf /var/lib/apt/lists/*
COPY --from=cargo-tools /tools/bin/ /usr/local/cargo/bin/
# Node 26.13.1 + npm from the official image, then pnpm 12.22.0 (Node 25+ has no corepack)
COPY --from=node /usr/local/bin/node /usr/local/bin/node
COPY --from=node /usr/local/lib/node_modules/npm /usr/local/lib/node_modules/npm
RUN ln -s ../lib/node_modules/npm/bin/npm-cli.js /usr/local/bin/npm \
 && ln -s ../lib/node_modules/npm/bin/npx-cli.js /usr/local/bin/npx \
 && npm install -g pnpm@12.22.0 \
 && npm cache clean --force
# Non-root user; every named-volume mount point pre-created so new volumes inherit this owner
RUN useradd --create-home --uid 1000 --shell /bin/bash dev \
 && mkdir -p /app/target /app/node_modules /app/docker/hello-tauri/node_modules \
      /home/dev/.cargo/registry /home/dev/.cargo/git /home/dev/.cache /home/dev/.local/share/pnpm /xwin-cache \
 && chown -R dev:dev /app /home/dev /xwin-cache
# cargo shim: build scripts' `cargo metadata` (ipstack) must not inherit the Windows-target rustflags
COPY --chmod=755 <<'EOF' /usr/local/lib/cargo-shim/cargo
#!/bin/sh
[ "$1" = metadata ] && unset CARGO_ENCODED_RUSTFLAGS
exec /usr/local/cargo/bin/cargo "$@"
EOF
ENV PATH=/usr/local/lib/cargo-shim:$PATH \
    CARGO_HOME=/home/dev/.cargo \
    CARGO_TARGET_DIR=/app/target \
    XWIN_CACHE_DIR=/xwin-cache \
    CI=true
USER dev
WORKDIR /app
