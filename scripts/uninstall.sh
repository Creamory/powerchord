#!/usr/bin/env bash
# Removes PowerChord and gives the services it replaced their original state back.
set -euo pipefail

usage() {
  cat <<USAGE
Usage: sudo $0 [--purge] [--no-init]

  --purge    Also delete the system configuration in /etc/powerchord.
  --no-init  Do not use systemd. For installations made with --no-init.
USAGE
}

purge=0 init=1
for argument; do
  case $argument in
    --purge) purge=1 ;;
    --no-init) init=0 ;;
    -h | --help) usage; exit 0 ;;
    *) usage >&2; exit 1 ;;
  esac
done

cd "$(dirname "${BASH_SOURCE[0]}")/.."
# shellcheck source=packaging/files.sh
source packaging/files.sh
# shellcheck source=scripts/lib/services.sh
source scripts/lib/services.sh
require_root

if ((init)); then
  require_systemd
  import_legacy_markers
  # Stopping lets the daemon hand the fans back to the firmware.
  if ! unit_missing powerchordd.service; then
    systemctl disable --now powerchordd.service
  fi
fi

remove_file() {
  # root comes from services.sh and is empty outside the tests.
  # shellcheck disable=SC2154
  rm -f -- "$root${3:?}" "$root${3:?}.powerchord-new"
}
powerchord_files remove_file

if ((init)); then
  reload_managers
  if ! restore_services_except /dev/null; then
    warn "Some services were not restored. Fix the cause and run $0 again."
    exit 1
  fi
fi
# state is set by services.sh.
# shellcheck disable=SC2154
rm -rf -- "${state:?}/services" "${state:?}/services.tmp" \
  "${state:?}/previous" "${state:?}/previous.tmp"
rmdir --ignore-fail-on-non-empty "$state" 2>/dev/null || true

config=$root/etc/powerchord
if ((purge)); then
  rm -rf -- "${config:?}"
elif [[ -d $config ]]; then
  echo "Kept the system configuration in $config (use --purge to delete it)."
fi
if [[ -e $root/etc/modprobe.d/powerchord-acer.conf ]]; then
  echo "The Acer kernel driver is still installed. Remove it with scripts/install-acer-driver.sh --rollback."
fi
echo "Per-user settings in ~/.config/powerchord are never touched."
echo "PowerChord is removed."
