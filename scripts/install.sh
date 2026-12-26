#!/usr/bin/env bash
set -euo pipefail

if [[ $EUID != 0 || -z ${SUDO_USER:-} || ${SUDO_UID:-0} == 0 ]]; then
  echo "Kullanım: sudo $0 [--prebuilt]" >&2
  exit 1
fi
cd "$(dirname "${BASH_SOURCE[0]}")/.."
source packaging/files.sh
command -v systemctl >/dev/null
command -v busctl >/dev/null
case "$*" in
  "")
    runuser -u "$SUDO_USER" -- bash -ec '
      export PATH="$HOME/.cargo/bin:$HOME/.local/bin:$PATH"
      export CARGO_TARGET_DIR="$PWD/target"
      cd apps/powerchord-gui
      npm ci
      npm run build
      cd ../..
      cargo build --release --workspace --locked
    '
    ;;
  --prebuilt) ;;
  *) echo "Kullanım: sudo $0 [--prebuilt]" >&2; exit 1 ;;
esac

check_source() {
  [[ -f $2 && -s $2 ]] || { echo "Eksik dosya: $2" >&2; exit 1; }
}
powerchord_files check_source
powerchord_dest=
powerchord_files powerchord_install_file
systemctl daemon-reload
busctl --system call org.freedesktop.DBus /org/freedesktop/DBus org.freedesktop.DBus ReloadConfig
state=/var/lib/powerchord
install -d -m755 "$state"
for unit in damx-daemon.service power-profiles-daemon.service; do
  load=$(systemctl show -p LoadState --value "$unit")
  if systemctl is-active --quiet "$unit"; then
    systemctl stop "$unit"
  fi
  if [[ $load != masked ]]; then
    systemctl mask "$unit"
    touch "$state/$unit.masked"
  fi
done
# Restart an existing installation to load the new binary and reclaim both bus names.
systemctl try-restart powerchordd.service
systemctl enable --now powerchordd.service
