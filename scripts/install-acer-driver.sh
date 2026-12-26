#!/usr/bin/env bash
# Optional: builds the out-of-tree Acer WMI driver with DKMS and switches to it.
#
# The stock acer_wmi driver is only blacklisted after the new one was built and installed for
# the running kernel. Any failure returns to the previous modules, sources and services.
set -euo pipefail

usage() {
  cat <<USAGE
Usage: sudo $0 [--force]
       sudo $0 --rollback

  --force     Continue on a machine that does not identify itself as an Acer.
  --rollback  Remove the driver and go back to the modules used before it.
USAGE
}

force=0 mode=install
for argument; do
  case $argument in
    --force) force=1 ;;
    --rollback) mode=rollback ;;
    -h | --help) usage; exit 0 ;;
    *) usage >&2; exit 1 ;;
  esac
done

cd "$(dirname "${BASH_SOURCE[0]}")/.."
# shellcheck source=scripts/lib/services.sh
source scripts/lib/services.sh
require_root

name=powerchord-acer-wmi
version=0.1.0
module=powerchord_acer_wmi
damx="damx-daemon.service"
# root and state come from services.sh; root is empty outside the tests.
# shellcheck disable=SC2154
source_dir=$root/usr/src/$name-$version
blacklist=$root/etc/modprobe.d/powerchord-acer.conf
# shellcheck disable=SC2154
modules_file=$state/acer-modules
previous=$state/acer-previous

for tool in dkms modprobe make; do
  command -v "$tool" >/dev/null || { warn "$tool not found."; exit 1; }
done
has_systemd() {
  command -v systemctl >/dev/null
}
is_loaded() {
  [[ -d $root/sys/module/$1 ]]
}

remove_driver() {
  if is_loaded "$module"; then
    modprobe -r "$module" || return 1
  fi
  dkms remove "$name/$version" --all >/dev/null 2>&1 || true
  rm -rf -- "${source_dir:?}"
  rm -f -- "${blacklist:?}"
}

# Loads the modules that were in use before the first installation.
load_original_modules() {
  local original failed=0
  [[ -f $modules_file ]] || return 0
  while read -r original; do
    modprobe "$original" || failed=1
  done <"$modules_file"
  return "$failed"
}

restore_damx() {
  has_systemd && is_recorded "$damx" || return 0
  # While PowerChord is installed it replaces DAMX as well, and uninstall.sh restores it.
  local load enabled active
  query_unit powerchordd.service || return 1
  [[ $load == not-found ]] || return 0
  restore_service "$damx" "$(recorded_enabled "$damx")" \
    "$(awk -v unit="$damx" '$1 == unit { print $3; exit }' "$state/services")" || return 1
  grep -vF -- "$damx " "$state/services" >"$state/services.tmp" || true
  mv -f -- "$state/services.tmp" "$state/services"
  [[ -s $state/services ]] || rm -f -- "${state:?}/services"
}

if [[ $mode == rollback ]]; then
  remove_driver || { warn "$module is in use and could not be unloaded."; exit 1; }
  load_original_modules || warn "The original driver could not be loaded. Reboot to load it."
  restore_damx || { warn "$damx could not be restored."; exit 1; }
  rm -rf -- "${modules_file:?}" "${previous:?}"
  rmdir --ignore-fail-on-non-empty "$state" 2>/dev/null || true
  echo "The Acer driver is removed."
  exit 0
fi

vendor=$(cat "$root/sys/class/dmi/id/sys_vendor" 2>/dev/null || true)
if [[ ${vendor,,} != acer* ]]; then
  if ((!force)); then
    warn "This machine reports the vendor '${vendor:-unknown}', not Acer. The driver talks to"
    warn "Acer firmware only and replaces acer_wmi. Use --force if you are certain."
    exit 1
  fi
  warn "Continuing on '${vendor:-unknown}' because of --force."
fi

# Compile a copy first. Nothing on the system has changed if this fails.
trial=$(mktemp -d)
trap 'rm -rf -- "${trial:?}"' EXIT
cp -a -- "drivers/$name/." "$trial"
if ! make -C "$trial"; then
  warn "The driver does not build for kernel $(uname -r). Are its headers installed?"
  exit 1
fi

install -d -m755 "$state"
if [[ -d $previous ]]; then
  warn "An earlier installation was interrupted. Continuing from its original state."
else
  rm -rf -- "${previous:?}.tmp"
  mkdir "$previous.tmp"
  if [[ -d $source_dir ]]; then
    cp -a -- "$source_dir" "$previous.tmp/source"
  fi
  if [[ -f $blacklist ]]; then
    cp -a -- "$blacklist" "$previous.tmp/blacklist"
  fi
  mv -- "$previous.tmp" "$previous"
fi
if [[ ! -f $modules_file ]]; then
  for original in acer_wmi linuwu_sense; do
    if is_loaded "$original"; then echo "$original"; fi
  done | write_atomic "$modules_file"
fi

roll_back() {
  local code=$?
  trap - EXIT
  trap '' INT TERM HUP
  set +e
  rm -rf -- "${trial:?}"
  warn "Driver installation failed, restoring the previous state."
  remove_driver
  if [[ -d $previous/source ]]; then
    # An older build of this driver was installed. Bring it back instead.
    cp -a -- "$previous/source" "$source_dir"
    if [[ -f $previous/blacklist ]]; then
      cp -a -- "$previous/blacklist" "$blacklist"
    fi
    dkms install -m "$name" -v "$version" && modprobe "$module"
  else
    load_original_modules
    restore_damx
    rm -f -- "${modules_file:?}"
  fi || warn "Not everything could be restored. Reboot, then check: dkms status"
  rm -rf -- "${previous:?}"
  rmdir --ignore-fail-on-non-empty "$state" 2>/dev/null
  exit "$((code ? code : 1))"
}
trap roll_back EXIT
trap 'exit 130' INT
trap 'exit 143' TERM
trap 'exit 129' HUP

# DAMX drives linuwu_sense, which this driver replaces.
if has_systemd; then
  plan_services "$damx"
  record_services
  replace_services "$damx"
fi

dkms remove "$name/$version" --all >/dev/null 2>&1 || true
rm -rf -- "${source_dir:?}"
# DKMS rebuilds these as root later, so they must not stay owned by the checkout's user.
install -Dm644 -t "$source_dir" "drivers/$name"/{dkms.conf,Makefile,powerchord_acer_wmi.c}
dkms add -m "$name" -v "$version"
dkms build -m "$name" -v "$version"
dkms install -m "$name" -v "$version"

for loaded in "$module" acer_wmi linuwu_sense; do
  if is_loaded "$loaded"; then
    modprobe -r "$loaded"
  fi
done
modprobe "$module"
if ! is_loaded "$module"; then
  warn "$module was built but did not load."
  exit 1
fi
# Last step: from the next boot on, the stock driver must not claim the device first.
install -Dm644 packaging/modprobe.d/powerchord-acer.conf "$blacklist"

trap - EXIT INT TERM HUP
rm -rf -- "${trial:?}" "${previous:?}"
echo "Installed. Controls exposed by the firmware:"
ls "$root/sys/devices/platform/acer-wmi/" 2>/dev/null || echo "  none (this model is not supported)"
echo "Undo with: sudo $0 --rollback"
