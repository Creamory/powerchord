# shellcheck shell=bash
# Records and restores the services PowerChord replaces. Sourced by install.sh and uninstall.sh.
#
# $state/services holds one "unit enabled-state active-state" line per service, captured before
# PowerChord first touched it. Later installs never overwrite an existing line, so the original
# state survives upgrades, reinstalls and interrupted runs.
#
# $state/previous exists only while an install is in progress. It is a complete snapshot made
# before the first change, so a rollback also works after a crash.

# They serve the same D-Bus names or write the same power and fan controls.
# shellcheck disable=SC2034 # used by install.sh
POWERCHORD_CONFLICTS=(
  power-profiles-daemon.service
  tuned-ppd.service
  tlp.service
  tlp-pd.service
  damx-daemon.service
)

# Lets the tests run unprivileged against fake systemctl and busctl commands.
root=${POWERCHORD_TEST_ROOT:-}
if [[ -n $root && $EUID == 0 ]]; then
  echo "POWERCHORD_TEST_ROOT must not be used as root" >&2
  exit 1
fi
state=$root/var/lib/powerchord

warn() {
  echo "$*" >&2
}

require_root() {
  if [[ $EUID != 0 && -z $root ]]; then
    warn "This needs root, for example: sudo $0"
    exit 1
  fi
}

require_systemd() {
  local tool
  for tool in systemctl busctl; do
    if ! command -v "$tool" >/dev/null; then
      warn "$tool not found. On systems without systemd use --no-init."
      exit 1
    fi
  done
}

reload_managers() {
  systemctl daemon-reload &&
    busctl --system call org.freedesktop.DBus /org/freedesktop/DBus org.freedesktop.DBus ReloadConfig
}

# Replaces a file in one step, so an interruption leaves the old or the new content.
write_atomic() {
  local target=$1
  cat >"$target.tmp"
  sync -- "$target.tmp"
  mv -f -- "$target.tmp" "$target"
}

# is-enabled and is-active print the state and fail for everything but "enabled" and "active".
unit_enabled() {
  systemctl is-enabled "$1" 2>/dev/null || true
}

unit_active() {
  systemctl is-active "$1" 2>/dev/null || true
}

unit_missing() {
  [[ $(systemctl show -p LoadState --value "$1") == not-found ]]
}

is_recorded() {
  [[ -f $state/services ]] && grep -qF -- "$1 " "$state/services"
}

recorded_enabled() {
  awk -v unit="$1" '$1 == unit { print $2; exit }' "$state/services"
}

append_services() {
  (($#)) || return 0
  { cat -- "$state/services" 2>/dev/null || true; printf '%s\n' "$@"; } |
    write_atomic "$state/services"
}

# Earlier installers only left "<unit>.masked" markers for the units they had masked.
import_legacy_markers() {
  local unit lines=()
  local legacy=(power-profiles-daemon.service damx-daemon.service)
  for unit in "${legacy[@]}"; do
    if [[ -e $state/$unit.masked ]] && ! is_recorded "$unit"; then
      lines+=("$unit unknown unknown")
    fi
  done
  append_services "${lines[@]}"
  for unit in "${legacy[@]}"; do
    rm -f -- "${state:?}/${unit:?}.masked"
  done
}

# Records the given units unless an earlier run already did.
record_services() {
  local unit enabled active lines=()
  for unit; do
    # Services that are not installed need no mask. A later reinstall picks up new ones.
    if is_recorded "$unit" || unit_missing "$unit"; then
      continue
    fi
    enabled=$(unit_enabled "$unit")
    active=$(unit_active "$unit")
    lines+=("$unit ${enabled:-unknown} ${active:-unknown}")
  done
  append_services "${lines[@]}"
}

# Units that were already masked belong to the administrator and stay that way.
was_masked() {
  [[ $1 == masked || $1 == masked-runtime ]]
}

# Stops and masks the recorded ones among the given units.
replace_services() {
  local unit
  for unit; do
    if ! is_recorded "$unit" || was_masked "$(recorded_enabled "$unit")"; then
      continue
    fi
    systemctl stop "$unit"
    if ! systemctl mask "$unit"; then
      # A unit file in /etc/systemd/system cannot be masked.
      warn "$unit could not be masked, disabling it instead"
      systemctl disable "$unit"
    fi
  done
}

restore_service() {
  local unit=$1 enabled=$2 active=$3
  was_masked "$enabled" && return 0
  systemctl unmask "$unit" || return 1
  # The service may have been uninstalled in the meantime. Only our mask was left.
  unit_missing "$unit" && return 0
  if [[ $enabled == enabled && $(unit_enabled "$unit") != enabled ]]; then
    systemctl enable "$unit" || return 1
  fi
  if [[ $active == unknown && $(unit_enabled "$unit") == enabled ]]; then
    active=active
  fi
  case $active in
    active | activating | reloading) systemctl start "$unit" || return 1 ;;
  esac
}

# Restores every recorded service that is not listed in the file $1. Keeps going after errors.
restore_services_except() {
  local keep=$1 unit enabled active failed=0
  [[ -f $state/services ]] || return 0
  while read -r unit enabled active; do
    if [[ -f $keep ]] && grep -qF -- "$unit " "$keep"; then
      continue
    fi
    if ! restore_service "$unit" "$enabled" "$active"; then
      warn "Could not restore $unit (was $enabled, $active)"
      failed=1
    fi
  done <"$state/services"
  return "$failed"
}

# Snapshot of installed files and recorded services, made visible in one step.
begin_transaction() {
  install -d -m755 "$state"
  import_legacy_markers
  if [[ -d $state/previous ]]; then
    warn "An earlier installation was interrupted. Continuing from its original state."
    return
  fi
  rm -rf -- "${state:?}/previous.tmp"
  mkdir -p "$state/previous.tmp/files"
  save_previous() {
    [[ -e $root$3 ]] || return 0
    mkdir -p "$state/previous.tmp/files${3%/*}"
    cp -a -- "$root$3" "$state/previous.tmp/files$3"
  }
  powerchord_files save_previous
  if [[ -f $state/services ]]; then
    cp -a -- "$state/services" "$state/previous.tmp/services"
  fi
  echo "$(unit_enabled powerchordd.service) $(unit_active powerchordd.service)" \
    >"$state/previous.tmp/daemon"
  sync
  mv -- "$state/previous.tmp" "$state/previous"
}

commit_transaction() {
  # Renaming first keeps a half-deleted snapshot from being mistaken for a complete one.
  mv -- "$state/previous" "$state/previous.tmp"
  rm -rf -- "${state:?}/previous.tmp"
}

rollback_transaction() {
  local enabled='' active='' failed=0
  read -r enabled active <"$state/previous/daemon" || true
  systemctl stop powerchordd.service 2>/dev/null || true
  if [[ $enabled != enabled ]]; then
    systemctl disable powerchordd.service 2>/dev/null || true
  fi
  restore_previous() {
    local saved=$state/previous/files$3
    if [[ -e $saved ]]; then
      cp -a -- "$saved" "$root$3.powerchord-new" && mv -f -- "$root$3.powerchord-new" "$root$3"
    else
      rm -f -- "$root${3:?}" "$root${3:?}.powerchord-new"
    fi || failed=1
  }
  powerchord_files restore_previous
  reload_managers >/dev/null || failed=1
  restore_services_except "$state/previous/services" || failed=1
  if ((failed)); then
    warn "Rollback is incomplete. State is kept in $state. Run install.sh or uninstall.sh again."
    return 1
  fi
  if [[ -f $state/previous/services ]]; then
    write_atomic "$state/services" <"$state/previous/services"
  else
    rm -f -- "${state:?}/services"
  fi
  if [[ $active == active ]]; then
    systemctl start powerchordd.service || warn "powerchordd could not be started again"
  fi
  commit_transaction
  rmdir --ignore-fail-on-non-empty "$state" 2>/dev/null || true
}
