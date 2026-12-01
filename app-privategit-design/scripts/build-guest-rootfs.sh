#!/usr/bin/env bash
# SPDX-License-Identifier: Apache-2.0
# SPDX-FileCopyrightText: 2026 Woodfine Capital Projects Inc.

# build-guest-rootfs.sh — Build app-privategit-design's seL4/libvmm guest
# rootfs (the design cartridge for os-privategit).
#
# Produces: build/guest-rootfs/rootfs.cpio.gz (aarch64, glibc — Ubuntu 24.04
#           "noble" minimal base via debootstrap, overlaid with
#           app-privategit-design + a seed copy of its vault content)
#
# Ported (2026-08-06) from project-totebox's
# app-orchestration-command/scripts/build-guest-rootfs.sh, which itself
# mirrors os-totebox's/app-orchestration-slm's own copies — same
# base OS -> install binary -> install init -> package shape. Includes the
# mkdir -p "${BUILD_DIR}" preflight fix project-totebox found missing from
# os-totebox's/SLM's own copies (fails clean on a truly fresh checkout
# otherwise).
#
# Real design decision made here, not present in the Command/SLM precedent
# (neither of those write to their own data disk from user-facing routes):
# app-privategit-design's PUT /vault/:section/:slug/:tab route (edit.rs)
# writes live edits directly into vault files. A seed-only bake would lose
# every edit on reboot. So this guest bakes a read-only vault SEED into the
# image (for a clean first boot with no data disk attached) but /init
# rsyncs that seed into /data/vault on first boot when a persistent disk IS
# attached, and serves from /data/vault (not the seed) on every boot after
# that — matching the same "ephemeral if no data disk, warn loudly" pattern
# Command's own /init already established for its audit ledger, applied
# here to vault content instead.
#
# Requires: debootstrap, qemu-user-static (for the aarch64 chroot second
#           stage), cpio.
#
# Usage:
#   BINARIES_DIR=/path/to/aarch64-unknown-linux-gnu/release \
#   VAULT_DIR=/srv/foundry/deployments/vault-privategit-design-1 \
#   bash scripts/build-guest-rootfs.sh
set -euo pipefail

ARCH="arm64"
RUST_TARGET="aarch64-unknown-linux-gnu"
UBUNTU_RELEASE="noble"  # 24.04 LTS
UBUNTU_MIRROR="http://ports.ubuntu.com/ubuntu-ports"
BUILD_DIR="build"
BASE_DIR="${BUILD_DIR}/guest-rootfs-base"
OVERLAY="${BUILD_DIR}/guest-rootfs-overlay"
_CARGO_RELEASE="${CARGO_TARGET_DIR:-../../target}/${RUST_TARGET}/release"
BINARIES_DIR="${BINARIES_DIR:-${_CARGO_RELEASE}}"
VAULT_DIR="${VAULT_DIR:-/srv/foundry/deployments/vault-privategit-design-1}"
OUTPUT_ROOTFS="${BUILD_DIR}/guest-rootfs/rootfs.cpio.gz"
LIBVMM_TOOLS="../vendor-libvmm/tools"

# ── 1. Preflight ─────────────────────────────────────────────────────────────
mkdir -p "${BUILD_DIR}"
for CMD in debootstrap cpio; do
    command -v "${CMD}" >/dev/null || { echo "error: ${CMD} not found on PATH"; exit 1; }
done
[ -x "${LIBVMM_TOOLS}/packrootfs" ] || {
    echo "error: ${LIBVMM_TOOLS}/packrootfs not found — run from app-privategit-design/ with vendor-libvmm as a sibling (via project-totebox's clone, or once project-design vendors its own copy)"
    exit 1
}
[ -f "${BINARIES_DIR}/app-privategit-design" ] || {
    echo "error: app-privategit-design binary not found in BINARIES_DIR=${BINARIES_DIR}"
    echo "  build it first: cargo build --release --target ${RUST_TARGET} -p app-privategit-design"
    exit 1
}
[ -d "${VAULT_DIR}" ] || {
    echo "error: VAULT_DIR=${VAULT_DIR} not found"
    exit 1
}

# ── 2. Debootstrap base (two-stage: foreign-arch extract, then qemu-user chroot) ──
if [ ! -f "${BASE_DIR}/.debootstrap-complete" ]; then
    echo "  debootstrapping ${UBUNTU_RELEASE} ${ARCH} base (stage 1: foreign)..."
    sudo debootstrap --arch="${ARCH}" --foreign "${UBUNTU_RELEASE}" "${BASE_DIR}" "${UBUNTU_MIRROR}"
    echo "  debootstrap stage 2 (qemu-user chroot)..."
    sudo cp "$(command -v qemu-aarch64-static)" "${BASE_DIR}/usr/bin/"
    sudo chroot "${BASE_DIR}" /debootstrap/debootstrap --second-stage
    sudo touch "${BASE_DIR}/.debootstrap-complete"
else
    echo "  cached: ${BASE_DIR} (debootstrap already complete)"
fi

# ── 3. Assemble overlay (copy base, don't mutate it — keep it re-usable/cached) ──
sudo rm -rf "${OVERLAY}"
sudo cp -a "${BASE_DIR}" "${OVERLAY}"
sudo rm -f "${OVERLAY}/.debootstrap-complete" "${OVERLAY}/usr/bin/qemu-aarch64-static"

# ── 4. Install the binary (cross-compiled for aarch64-unknown-linux-gnu) ───────
# Templates/static are embedded in the binary itself (2026-08-06 fix) — no
# separate asset copy needed for those.
echo "  installing app-privategit-design..."
sudo install -D -m 0755 "${BINARIES_DIR}/app-privategit-design" "${OVERLAY}/usr/bin/app-privategit-design"

# ── 4b. Install the vault content seed ──────────────────────────────────────
# See header comment: this is a read-only seed for first boot / no-data-disk
# fallback, not the live serving copy once a persistent disk is attached.
echo "  installing vault seed (${VAULT_DIR}, $(du -sh "${VAULT_DIR}" | cut -f1))..."
sudo mkdir -p "${OVERLAY}/srv/vault-seed"
sudo cp -a "${VAULT_DIR}/." "${OVERLAY}/srv/vault-seed/"

# ── 5. Install /init — a direct appliance-style PID 1, not full systemd ────────
INIT_TMP="$(mktemp)"
cat > "${INIT_TMP}" << 'INIT_EOF'
#!/bin/sh
mount -t proc proc /proc
mount -t sysfs sysfs /sys
mount -t devtmpfs devtmpfs /dev 2>/dev/null || true
mkdir -p /dev/pts && mount -t devpts devpts /dev/pts 2>/dev/null || true
echo "app-privategit-design appliance init starting..."
ip link set lo up 2>/dev/null || ifconfig lo up 2>/dev/null || true
ip link set eth0 up 2>/dev/null || ifconfig eth0 up 2>/dev/null || true
udhcpc -i eth0 -q -t 3 -T 1 2>/dev/null || dhclient -1 eth0 2>/dev/null || true
# Same DHCP-fallback fix as os-totebox's/SLM's/Command's own /init: this
# minimal debootstrap base ships neither udhcpc nor dhclient.
if ! ip addr show eth0 2>/dev/null | grep -q "inet "; then
    echo "no DHCP client / no lease obtained — falling back to static QEMU usermode-networking address"
    ip addr add 10.0.2.15/24 dev eth0 2>/dev/null || true
    ip route add default via 10.0.2.2 2>/dev/null || true
fi

# ── Boot-time config injection via kernel cmdline (foundry.* params) ───────
# app-privategit-design reads all of this from the environment already
# (config.rs::Config::from_env) — confirmed by reading it directly, not
# guessed.
CMDLINE="$(cat /proc/cmdline 2>/dev/null || true)"
cmdline_param() {
    printf '%s\n' "${CMDLINE}" | tr ' ' '\n' | grep "^foundry\\.$1=" | tail -1 | cut -d= -f2-
}
export_if_set() {
    local val
    val="$(cmdline_param "$2")"
    [ -n "${val}" ] && export "$1=${val}"
}
FOUNDRY_MODE="$(cmdline_param mode)"  # "smoketest" or empty (default: production appliance)

export RUST_BACKTRACE=full
export DESIGN_BIND=0.0.0.0:9094
export_if_set DESIGN_TENANT tenant
export_if_set DESIGN_PUBLIC_URL public_url
# Deliberately NOT setting DESIGN_TEMPLATES_DIR/DESIGN_STATIC_DIR — leaving
# them unset means the binary serves its embedded copies (2026-08-06 fix),
# which is exactly the guest-appropriate default (no source checkout exists
# in this rootfs to point a disk override at).

# ── Persistent data disk — same mount/mkfs/fallback logic as os-totebox's/
# SLM's/Command's own /init (identical real bugs already found and fixed
# there: no /dev/vda1 partition device ever appears in this guest
# environment, only the whole-disk /dev/vda; mount needs an explicit -t
# ext4; mke2fs's destructive-confirmation prompt reads /dev/tty directly so
# it must be pre-wiped, not answered).
DATA_DEV=""
if [ -b /dev/vda1 ]; then
    DATA_DEV=/dev/vda1
elif [ -b /dev/vda ]; then
    DATA_DEV=/dev/vda
fi
if [ -n "${DATA_DEV}" ]; then
    mkdir -p /data
    FIRST_MOUNT_OUT="$(mount -t ext4 "${DATA_DEV}" /data 2>&1)"
    if [ $? -ne 0 ]; then
        echo "first mount attempt failed: ${FIRST_MOUNT_OUT}"
        if command -v mkfs.ext4 >/dev/null 2>&1; then
            echo "${DATA_DEV} has no usable filesystem — formatting (first boot)"
            dd if=/dev/zero of="${DATA_DEV}" bs=1M count=4 conv=fsync 2>&1
            DEV_SIZE_MB="$(($(blockdev --getsize64 "${DATA_DEV}" 2>/dev/null || echo 0) / 1048576))"
            if [ "${DEV_SIZE_MB}" -gt 4 ]; then
                dd if=/dev/zero of="${DATA_DEV}" bs=1M count=4 seek=$((DEV_SIZE_MB - 4)) conv=fsync 2>&1
            fi
            MKFS_OUT="$(mkfs.ext4 -F "${DATA_DEV}" 2>&1)"
            MKFS_RC=$?
            echo "mkfs.ext4 exit=${MKFS_RC}: ${MKFS_OUT}"
            if [ "${MKFS_RC}" -eq 0 ]; then
                MOUNT_OUT="$(mount -t ext4 "${DATA_DEV}" /data 2>&1)"
                MOUNT_RC=$?
                echo "post-format mount exit=${MOUNT_RC}: ${MOUNT_OUT}"
            fi
        fi
    fi
fi

# ── Vault: serve from persistent /data/vault (survives live edits across
# reboots) when a data disk mounted; seed it from the baked-in read-only
# copy on first boot. Fall back to running the seed in place (ephemeral —
# live edits via PUT /vault/... will NOT survive a restart) when no data
# disk is attached at all.
if mountpoint -q /data 2>/dev/null; then
    if [ ! -d /data/vault ]; then
        echo "first boot with a persistent data disk — seeding /data/vault from /srv/vault-seed"
        cp -a /srv/vault-seed /data/vault
    else
        echo "persistent /data/vault found — using it as-is (preserves prior live edits)"
    fi
    export DESIGN_VAULT_DIR=/data/vault
else
    echo "WARNING: no attached data disk (/dev/vda or /dev/vda1) found — serving vault SEED directly from /srv/vault-seed. Live edits via PUT /vault/... will NOT survive a restart."
    export DESIGN_VAULT_DIR=/srv/vault-seed
fi

echo "starting app-privategit-design..."
/usr/bin/app-privategit-design &
DESIGN_PID=$!
echo "app-privategit-design started (pid ${DESIGN_PID})"

# ── Production appliance mode (default) — start the service and stay up. ──
if [ "${FOUNDRY_MODE}" != "smoketest" ]; then
    echo "production appliance mode — service will stay running (pass foundry.mode=smoketest on the kernel cmdline for the dev smoke-test+self-shutdown path)"
    wait "${DESIGN_PID}"
    echo "app-privategit-design exited (unexpected in production mode) — dropping to a shell"
    exec /bin/sh
fi

echo "foundry.mode=smoketest — running dev verification path (smoke test + SIGTERM self-test, then shell)"

# ── smoke test (dev/CI verification only, opt-in) — same shape as
# os-totebox's/SLM's/Command's ──
echo "waiting for the chassis to come up before smoke test..."
python3 - << 'SMOKETEST_EOF'
import time
import urllib.error
import urllib.request

def get(url, timeout=3):
    try:
        resp = urllib.request.urlopen(url, timeout=timeout)
        return resp.status, resp.read().decode("utf-8", errors="replace")
    except urllib.error.HTTPError as e:
        return e.code, e.read().decode("utf-8", errors="replace")

def check(name, url, expect_status=None, retries=20, delay=1.5):
    last_exc = None
    for attempt in range(1, retries + 1):
        try:
            status, body = get(url)
            ok = expect_status is None or status == expect_status
            marker = "PASS" if ok else "FAIL"
            print(f"[D-SMOKE] {marker} {name}: HTTP {status} (attempt {attempt}) — {body[:200]}")
            return ok
        except Exception as e:
            last_exc = e
            time.sleep(delay)
    print(f"[D-SMOKE] FAIL {name}: unreachable after {retries} attempts — {type(last_exc).__name__}: {last_exc}")
    return False

results = [
    check("design /healthz", "http://127.0.0.1:9094/healthz", expect_status=200),
    check("design / (homepage)", "http://127.0.0.1:9094/", expect_status=200),
    check("design /tokens", "http://127.0.0.1:9094/tokens", expect_status=200),
    check("design /static/ (embedded asset)", "http://127.0.0.1:9094/robots.txt", expect_status=200),
]
print(f"[D-SMOKE] SUMMARY: {sum(results)}/{len(results)} reachable and returned an HTTP response")
SMOKETEST_EOF

# ── SIGTERM graceful-shutdown self-test — same pattern as os-totebox's/SLM's/Command's ─────
echo "[SIGTERM-TEST] sending SIGTERM to app-privategit-design (pid ${DESIGN_PID})..."
kill -TERM "${DESIGN_PID}"
for i in $(seq 1 20); do
    if ! kill -0 "${DESIGN_PID}" 2>/dev/null; then
        echo "[SIGTERM-TEST] PASS process exited (confirmed via kill -0) after ${i}s"
        break
    fi
    sleep 1
done
if kill -0 "${DESIGN_PID}" 2>/dev/null; then
    echo "[SIGTERM-TEST] FAIL process still running 20s after SIGTERM"
fi
python3 - << 'PORTCHECK_EOF'
import urllib.error
import urllib.request

def port_closed(name, url):
    try:
        urllib.request.urlopen(url, timeout=3)
        print(f"[SIGTERM-TEST] FAIL {name}: still answering after shutdown")
        return False
    except urllib.error.URLError:
        print(f"[SIGTERM-TEST] PASS {name}: no longer answering (connection refused/reset)")
        return True
    except Exception as e:
        print(f"[SIGTERM-TEST] FAIL {name}: unexpected {type(e).__name__}: {e}")
        return False

results = [port_closed("design :9094", "http://127.0.0.1:9094/healthz")]
print(f"[SIGTERM-TEST] SUMMARY: {sum(results)}/{len(results)} ports confirmed closed after shutdown")
PORTCHECK_EOF

echo "smoke test complete — dropping to a shell"
exec /bin/sh
INIT_EOF
sudo cp "${INIT_TMP}" "${OVERLAY}/init"
rm -f "${INIT_TMP}"
sudo chmod +x "${OVERLAY}/init"

# ── 5b. Prune non-server content (matches os-totebox's/SLM's/Command's own pruning) ──
echo "  pruning non-server content..."
sudo rm -rf "${OVERLAY}/var/cache/apt/archives" \
    "${OVERLAY}/var/lib/apt/lists" \
    "${OVERLAY}/usr/share/doc" \
    "${OVERLAY}/usr/share/man" \
    "${OVERLAY}/usr/share/locale" \
    "${OVERLAY}/usr/share/i18n" \
    "${OVERLAY}/usr/share/lintian" \
    "${OVERLAY}/usr/share/zoneinfo"
sudo find "${OVERLAY}/usr/share/locale-langpack" -mindepth 1 -maxdepth 1 ! -name "en*" -exec rm -rf {} \; 2>/dev/null || true

# ── 6. Package via packrootfs ────────────────────────────────────────────────
echo "  converting overlay directory to cpio.gz..."
mkdir -p "$(dirname "${OUTPUT_ROOTFS}")"
BASE_CPIO="${BUILD_DIR}/guest-rootfs-overlay.cpio.gz"
( cd "${OVERLAY}" && sudo find . | sudo cpio -o -H newc 2>/dev/null | gzip -9 ) > "${BASE_CPIO}"

echo "  packing final rootfs..."
mkdir -p "${BUILD_DIR}/packrootfs-tmp"
"${LIBVMM_TOOLS}/packrootfs" "${BASE_CPIO}" "${BUILD_DIR}/packrootfs-tmp" \
    -o "${OUTPUT_ROOTFS}"

echo ""
echo "  done: ${OUTPUT_ROOTFS}"
echo "  $(du -sh "${OUTPUT_ROOTFS}" | cut -f1)"
echo ""
echo "  boots as a real, running production appliance by default (no self-test,"
echo "  no self-shutdown), serving app-privategit-design. Vault content is"
echo "  seeded from ${VAULT_DIR} at build time; served from /data/vault once a"
echo "  persistent disk is attached (survives live edits across reboots),"
echo "  otherwise from the read-only seed. Runtime config is injected via the"
echo "  kernel cmdline (foundry.* params)."
echo "  Pass foundry.mode=smoketest to run the dev/CI smoke test + SIGTERM"
echo "  self-test instead (drops to a shell after, does not stay up)."
echo ""
echo "  use with vendor-libvmm's examples/virtio build via:"
echo "    make MICROKIT_BOARD=qemu_virt_aarch64 MICROKIT_SDK=/opt/microkit-sdk-2.2.0 \\"
echo "      INITRD=$(pwd)/${OUTPUT_ROOTFS} qemu"
