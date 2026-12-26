#!/usr/bin/env bash
# Acer driver installer scenarios with fake dkms, modprobe, make and systemctl commands.
# Runs unprivileged, loads no module and touches nothing outside its temporary directory.
set -euo pipefail

if [[ $EUID == 0 ]]; then
  echo "Run this test as a regular user." >&2
  exit 1
fi
repo=$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)
tmp=$(mktemp -d)
trap 'rm -rf -- "${tmp:?}"' EXIT
mkdir -p "$tmp/path"

cat >"$tmp/path/fake" <<'FAKE'
#!/usr/bin/env bash
set -u
command="${0##*/} $*"
echo "$command" >>"$LOG"
modules=$POWERCHORD_TEST_ROOT/sys/module
# The stock driver must stay usable until the replacement is installed.
if [[ $command == "dkms build"* && -e $POWERCHORD_TEST_ROOT/etc/modprobe.d/powerchord-acer.conf ]]; then
  echo "blacklisted too early" >>"$LOG"
fi
# shellcheck disable=SC2053
[[ -n ${FAIL_ON:-} && $command == $FAIL_ON ]] && exit 1
case $command in
  "modprobe -r "*) rmdir "$modules/$2" ;;
  "modprobe "*) mkdir -p "$modules/$1" ;;
  "systemctl show"*damx*)
    if [[ -n ${DAMX:-} ]]; then
      printf '%s\n' LoadState=loaded UnitFileState=enabled ActiveState=active
    else
      printf '%s\n' LoadState=not-found UnitFileState= ActiveState=inactive
    fi
    ;;
  "systemctl show"*) printf '%s\n' LoadState=not-found UnitFileState= ActiveState=inactive ;;
esac
exit 0
FAKE
chmod +x "$tmp/path/fake"
for command in dkms modprobe make systemctl; do
  ln -s fake "$tmp/path/$command"
done
export PATH="$tmp/path:$PATH"

fail() {
  echo "FAILED: $scenario: $*" >&2
  cat "$tmp/output" "$LOG" >&2 || true
  exit 1
}
run() { "$repo/scripts/install-acer-driver.sh" "$@" >"$tmp/output" 2>&1; }
begin() {
  scenario=$1
  export POWERCHORD_TEST_ROOT="$tmp/$1" LOG="$tmp/$1.log"
  mkdir -p "$POWERCHORD_TEST_ROOT/sys/class/dmi/id" "$POWERCHORD_TEST_ROOT/sys/module/acer_wmi"
  echo "$2" >"$POWERCHORD_TEST_ROOT/sys/class/dmi/id/sys_vendor"
  : >"$LOG"
}
loaded() { ls "$POWERCHORD_TEST_ROOT/sys/module"; }
blacklisted() { [[ -e $POWERCHORD_TEST_ROOT/etc/modprobe.d/powerchord-acer.conf ]]; }
source_copy() { echo "$POWERCHORD_TEST_ROOT/usr/src/powerchord-acer-wmi-0.1.0"; }
expect_original() {
  [[ $(loaded) == acer_wmi ]] || fail "loaded: $(loaded)"
  ! blacklisted || fail "still blacklisted"
  [[ ! -e $(source_copy) ]] || fail "sources left behind"
  [[ ! -e $POWERCHORD_TEST_ROOT/var/lib/powerchord ]] || fail "state left behind"
}

begin other-vendor LENOVO
run && fail "installed on another vendor"
[[ ! -s $LOG ]] || fail "ran commands"
expect_original
run --force || fail "--force"
[[ $(loaded) == powerchord_acer_wmi ]] || fail "not loaded"

begin install-and-rollback Acer
run || fail "install"
[[ $(loaded) == powerchord_acer_wmi ]] || fail "loaded: $(loaded)"
blacklisted || fail "not blacklisted"
if grep -q "too early" "$LOG"; then fail "blacklisted before the build"; fi
run || fail "reinstall"
run --rollback || fail "rollback"
expect_original

begin failures-are-undone Acer
for point in "make *" "dkms add*" "dkms build*" "dkms install*" "modprobe -r acer_wmi" \
  "modprobe powerchord_acer_wmi"; do
  FAIL_ON=$point run && fail "succeeded despite failing: $point"
  expect_original
done

begin damx-is-replaced-and-restored Acer
export DAMX=1
run || fail "install"
grep -q "systemctl mask damx-daemon.service" "$LOG" || fail "DAMX not stopped"
run --rollback || fail "rollback"
[[ $(tail -n 1 "$LOG") == "systemctl start damx-daemon.service" ]] || fail "DAMX not restored"
expect_original
FAIL_ON="modprobe powerchord_acer_wmi" run && fail "succeeded"
[[ $(tail -n 1 "$LOG") == "systemctl start damx-daemon.service" ]] || fail "DAMX not restored"
expect_original
unset DAMX

begin failed-upgrade-keeps-the-old-driver Acer
run || fail "install"
touch "$(source_copy)/old"
FAIL_ON="dkms build*" run && fail "upgrade succeeded"
[[ -e $(source_copy)/old ]] || fail "old sources lost"
[[ $(loaded) == powerchord_acer_wmi ]] || fail "old driver not loaded"
blacklisted || fail "blacklist lost"
run --rollback || fail "rollback"
expect_original

echo "Acer driver scenarios passed."
