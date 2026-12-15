#!/bin/sh
# Builds the phone release tarball: MapsCtrl-Linux-<version>-aarch64-alpine.tar.gz
# (mapsctrl, icon, desktop entry, install.sh).
set -eu
cd "$(dirname "$0")/.."
V=$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -1)
sh scripts/build-phone.sh --release
R=target/release-pkg/MapsCtrl-Linux-$V-aarch64-alpine
rm -rf "$R"; mkdir -p "$R"
cp target/aarch64-unknown-linux-musl/release/mapsctrl "$R/"
cp data/com.vknxworks.MapsCtrl.desktop data/com.vknxworks.MapsCtrl.metainfo.xml data/icons/com.vknxworks.MapsCtrl.png LICENSE "$R/"
cat > "$R/install.sh" <<'INST'
#!/bin/sh
# Installs MapsCtrl for the current user (no root). Run on the phone:  sh install.sh
# Needs: gtk4.0 libadwaita libshumate sqlite-libs gnome-keyring geoclue (and espeak-ng for spoken directions in your language)
#   sudo apk add gtk4.0 libadwaita libshumate sqlite-libs gnome-keyring geoclue espeak-ng
set -eu
cd "$(dirname "$0")"
mkdir -p ~/.local/bin ~/.local/share/applications ~/.local/share/icons/hicolor/256x256/apps
install -m 755 mapsctrl ~/.local/bin/
sed "s#^Exec=mapsctrl#Exec=$HOME/.local/bin/mapsctrl#" com.vknxworks.MapsCtrl.desktop > ~/.local/share/applications/com.vknxworks.MapsCtrl.desktop
install -m 644 com.vknxworks.MapsCtrl.png ~/.local/share/icons/hicolor/256x256/apps/
pkill -x mapsctrl 2>/dev/null || true
for m in x-scheme-handler/geo; do xdg-mime default com.vknxworks.MapsCtrl.desktop $m 2>/dev/null || true; done
echo "MapsCtrl installed. Open it from the app grid."
INST
chmod +x "$R/install.sh"
tar -czf "$R.tar.gz" -C target/release-pkg "$(basename "$R")"
sha256sum "$R.tar.gz" | sed 's# .*/#  #' > "$R.tar.gz.sha256"
echo "$R.tar.gz"
