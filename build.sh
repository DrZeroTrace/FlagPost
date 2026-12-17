#!/usr/bin/env bash
# FlagPost unter Linux bauen: ./build.sh        → Programm ./flagpost
#                              ./build.sh deb    → zusätzlich .deb-Paket (Mint/Ubuntu/Debian)
set -euo pipefail
cd "$(dirname "$0")"

if ! command -v cargo >/dev/null 2>&1; then
    [ -f "$HOME/.cargo/env" ] && . "$HOME/.cargo/env"
fi
if ! command -v cargo >/dev/null 2>&1; then
    echo "[Fehler] Rust wurde nicht gefunden. Installieren mit:"
    echo "  curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs | sh -s -- -y"
    exit 1
fi
if ! pkg-config --exists dbus-1 2>/dev/null; then
    echo "[Fehler] Es fehlen Entwicklerpakete. Installieren mit:"
    echo "  sudo apt install -y build-essential pkg-config libdbus-1-dev"
    exit 1
fi

# Lokale Pfade (Benutzername, Projektordner) nicht ins Programm schreiben.
export RUSTFLAGS="${RUSTFLAGS:-} --remap-path-prefix=$HOME=~ --remap-path-prefix=$PWD=flagpost"

echo
echo " FlagPost wird gebaut ... beim ersten Mal dauert das einige Minuten."
echo
cargo build --release --locked
install -m 755 target/release/FlagPost ./flagpost

if [ "${1:-}" = "deb" ]; then
    if ! command -v cargo-deb >/dev/null 2>&1; then
        echo " cargo-deb wird einmalig installiert ..."
        cargo install cargo-deb --locked
    fi
    cargo deb --no-build --no-strip
    deb=$(ls -t target/debian/flagpost_*.deb | head -1)
    cp "$deb" .
    echo
    echo " Fertig: $(basename "$deb")"
    echo " Installieren mit:  sudo apt install ./$(basename "$deb")"
else
    echo
    echo " Fertig: $PWD/flagpost"
    echo " Starten mit:  ./flagpost"
    echo " Installierbares Paket:  ./build.sh deb"
fi
echo
