#!/usr/bin/env bash
set -euo pipefail

if [[ $EUID != 0 ]]; then
  echo "Kullanım: sudo $0" >&2
  exit 1
fi
cd "$(dirname "${BASH_SOURCE[0]}")/.."
source packaging/files.sh
if [[ -f /usr/lib/systemd/system/powerchordd.service ]]; then
  systemctl disable --now powerchordd.service
fi
remove_file() {
  rm -f -- "$3"
}
powerchord_files remove_file
systemctl daemon-reload
busctl --system call org.freedesktop.DBus /org/freedesktop/DBus org.freedesktop.DBus ReloadConfig
# Keep masks that already existed before installation.
state=/var/lib/powerchord
for unit in power-profiles-daemon.service damx-daemon.service; do
  if [[ -f $state/$unit.masked ]]; then
    systemctl unmask "$unit"
    rm -f -- "$state/$unit.masked"
  fi
done
rmdir --ignore-fail-on-non-empty "$state" 2>/dev/null || true
