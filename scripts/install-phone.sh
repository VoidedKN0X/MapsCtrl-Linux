#!/bin/sh
# Build MapsCtrl for the phone here, then install it into the phone user's ~/.local
# (no root needed): binary, app-grid entry and icon.
#   PHONE=user@172.16.42.1 scripts/install-phone.sh
set -eu
cd "$(dirname "$0")/.."
PHONE="${PHONE:-user@172.16.42.1}"
SSH_OPTS="${SSH_OPTS:-}"
sh scripts/build-phone.sh --release
tar -cf - -C target/aarch64-unknown-linux-musl/release mapsctrl -C "$PWD/data" com.vknxworks.MapsCtrl.desktop -C "$PWD/data/icons" com.vknxworks.MapsCtrl.png |
ssh $SSH_OPTS "$PHONE" 'set -e
  d=$(mktemp -d); tar -xf - -C "$d"
  mkdir -p ~/.local/bin ~/.local/share/applications ~/.local/share/icons/hicolor/256x256/apps
  install -m 755 "$d/mapsctrl" ~/.local/bin/.mapsctrl.new && mv -f ~/.local/bin/.mapsctrl.new ~/.local/bin/mapsctrl
  sed "s#^Exec=mapsctrl#Exec=$HOME/.local/bin/mapsctrl#" "$d/com.vknxworks.MapsCtrl.desktop" > ~/.local/share/applications/com.vknxworks.MapsCtrl.desktop
  install -m 644 "$d/com.vknxworks.MapsCtrl.png" ~/.local/share/icons/hicolor/256x256/apps/
  # A running MapsCtrl keeps the old binary until it is next started (not stopped here).
  rm -rf "$d"
  gtk4-update-icon-cache -q -t -f ~/.local/share/icons/hicolor 2>/dev/null || true
  update-desktop-database -q ~/.local/share/applications 2>/dev/null || true
  for m in x-scheme-handler/geo; do xdg-mime default com.vknxworks.MapsCtrl.desktop $m 2>/dev/null || true; done
  echo "installed: ~/.local/bin/mapsctrl"'
