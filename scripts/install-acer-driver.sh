#!/usr/bin/env bash
set -euo pipefail

# PowerChord Acer Nitro 16 (Kernel 7.4+) WMI DKMS installer helper.
# Run manually by the user with: sudo ./scripts/install-acer-driver.sh

PKG_NAME="powerchord-acer-wmi"
PKG_VER="0.1.0"
REPO_ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
SRC_DIR="${REPO_ROOT}/drivers/${PKG_NAME}"
DEST_DIR="/usr/src/${PKG_NAME}-${PKG_VER}"
MODPROBE_SRC="${REPO_ROOT}/packaging/modprobe.d/powerchord-acer.conf"
MODPROBE_DEST="/etc/modprobe.d/powerchord-acer.conf"

if [[ "${EUID}" -ne 0 ]]; then
  echo "Hata: Bu betiği sudo ile çalıştırın: sudo $0" >&2
  exit 1
fi

if command -v systemctl >/dev/null 2>&1; then
  if systemctl list-unit-files damx-daemon.service >/dev/null 2>&1; then
    echo "Çakışan damx-daemon.service durduruluyor ve devre dışı bırakılıyor..."
    systemctl stop damx-daemon.service || true
    systemctl disable damx-daemon.service || true
  fi
fi

echo "DKMS kaynakları kopyalanıyor: ${DEST_DIR}"
rm -rf "${DEST_DIR}"
cp -a "${SRC_DIR}" "${DEST_DIR}"

echo "DKMS derleniyor ve kuruluyor (${PKG_NAME}/${PKG_VER})..."
dkms remove "${PKG_NAME}/${PKG_VER}" --all >/dev/null 2>&1 || true
dkms add -m "${PKG_NAME}" -v "${PKG_VER}"
dkms build -m "${PKG_NAME}" -v "${PKG_VER}"
dkms install -m "${PKG_NAME}" -v "${PKG_VER}"

echo "modprobe blacklist dosyası yükleniyor: ${MODPROBE_DEST}"
install -Dm644 "${MODPROBE_SRC}" "${MODPROBE_DEST}"

echo "Eski acer_wmi / linuwu_sense modülleri kaldırılıp powerchord_acer_wmi yükleniyor..."
modprobe -r acer_wmi linuwu_sense 2>/dev/null || true
modprobe powerchord_acer_wmi

echo "Tamamlandı! Yüklü sysfs uçları kontrol ediliyor:"
ls -la /sys/devices/platform/acer-wmi/ 2>/dev/null || true
