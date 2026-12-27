# Сборка «Киры» для Windows (MSVC через cargo-xwin) и Linux-версия окна для проверок.
FROM rust:1-trixie
RUN apt-get update -qq && apt-get install -y -qq --no-install-recommends clang lld llvm nsis nodejs npm \
    libwebkit2gtk-4.1-dev librsvg2-dev libayatana-appindicator3-dev libasound2-dev libxdo-dev libssl-dev \
    xvfb xauth xdotool imagemagick x11-apps fonts-dejavu-core fonts-noto-core dbus-x11 file jq >/dev/null && rm -rf /var/lib/apt/lists/*
RUN rustup target add x86_64-pc-windows-msvc && rustup component add clippy rustfmt \
 && cargo install --locked cargo-xwin && cargo install --locked tauri-cli --version '^2' && rm -rf /usr/local/cargo/registry
RUN chmod -R a+rwX /usr/local/cargo /usr/local/rustup
