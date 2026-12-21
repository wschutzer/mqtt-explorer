#!/usr/bin/env bash
# Build (or, from a release archive, just install) MQTT Explorer for the current
# user, or system-wide with --system.
#   ./install.sh            -> ~/.local/bin, ~/.local/share/applications
#   sudo ./install.sh --system -> /usr/local/...
#   ./install.sh --uninstall [--system]
set -euo pipefail
cd "$(dirname "$(readlink -f "$0")")"

PREFIX="$HOME/.local"
UNINSTALL=0
for a in "$@"; do
  case "$a" in
    --system) PREFIX=/usr/local ;;
    --uninstall) UNINSTALL=1 ;;
    *) echo "usage: $0 [--system] [--uninstall]" >&2; exit 2 ;;
  esac
done
BIN="$PREFIX/bin"; APPS="$PREFIX/share/applications"; ICONS="$PREFIX/share/icons/hicolor/scalable/apps"
DOCS="$PREFIX/share/doc/mqtt-explorer"

if [ "$UNINSTALL" = 1 ]; then
  # The background recorder (History tab), if it was turned on.
  if [ "$PREFIX" = "$HOME/.local" ] && command -v systemctl >/dev/null; then
    systemctl --user disable --now mqtt-explorer-recorder.service 2>/dev/null || true
    rm -f "${XDG_CONFIG_HOME:-$HOME/.config}/systemd/user/mqtt-explorer-recorder.service"
    systemctl --user daemon-reload 2>/dev/null || true
  fi
  rm -f "$BIN/mqtt-explorer" "$APPS/mqtt-explorer.desktop" "$ICONS/mqtt-explorer.svg"
  rm -rf "$DOCS"
  echo "Removed MQTT Explorer from $PREFIX (settings in ~/.config/mqtt-explorer were kept)."
  exit 0
fi

# A release archive carries a prebuilt binary next to this script.
if [ -x ./mqtt-explorer ] && [ ! -d src ]; then
  EXE=./mqtt-explorer
elif [ ! -x target/release/mqtt-explorer ] || [ -n "$(find src Cargo.toml -newer target/release/mqtt-explorer 2>/dev/null)" ]; then
  EXE=target/release/mqtt-explorer
  CARGO=${CARGO:-$(command -v cargo || echo "$HOME/.cargo/bin/cargo")}
  [ -x "$CARGO" ] || { echo "cargo not found - install Rust from https://rustup.rs" >&2; exit 1; }
  # Few parallel jobs keep small boards (Raspberry Pi) from running out of memory.
  JOBS=${JOBS:-$(( $(nproc) > 2 ? 2 : $(nproc) ))}
  "$CARGO" build --release --locked -j "$JOBS"
else
  EXE=target/release/mqtt-explorer
fi

install -Dm755 "$EXE" "$BIN/mqtt-explorer"
install -Dm644 packaging/mqtt-explorer.desktop "$APPS/mqtt-explorer.desktop"
install -Dm644 packaging/mqtt-explorer.svg "$ICONS/mqtt-explorer.svg"
# The manual, read by the Help tab (and by any Markdown viewer).
rm -rf "$DOCS"
install -d "$DOCS"
install -m644 docs/*.md "$DOCS/"
# A running background recorder carries on with the new program.
[ "$PREFIX" = "$HOME/.local" ] && command -v systemctl >/dev/null && systemctl --user try-restart mqtt-explorer-recorder.service 2>/dev/null || true
command -v update-desktop-database >/dev/null && update-desktop-database -q "$APPS" 2>/dev/null || true
command -v gtk-update-icon-cache >/dev/null && gtk-update-icon-cache -q -t "$PREFIX/share/icons/hicolor" 2>/dev/null || true
echo "Installed $BIN/mqtt-explorer, the manual ($DOCS) and a menu entry (Internet / Programming)."
case ":$PATH:" in *":$BIN:"*) ;; *) echo "Note: $BIN is not in your PATH." ;; esac
