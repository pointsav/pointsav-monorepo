#!/usr/bin/env bash
# SPDX-License-Identifier: Apache-2.0
# SPDX-FileCopyrightText: 2026 Woodfine Capital Projects Inc.
#
# deploy-loader-img.sh — transfer a built app-privategit-design loader.img
# to a dedicated appliance VM and (re)start it as a managed systemd service.
#
# Ported (2026-08-06) from project-totebox's
# app-orchestration-command/scripts/deploy-loader-img.sh — same gcloud-scp
# transfer, same self-match-safe pkill fix (-x exact-match, not a -f pattern
# that would match this very ssh command's own argv), same
# never-touch-blk_storage rule.
#
# Usage:
#   bash scripts/deploy-loader-img.sh <instance-name> [zone] [loader.img path]
#
# Example:
#   bash scripts/deploy-loader-img.sh app-privategit-design-1
#   bash scripts/deploy-loader-img.sh app-privategit-design-1 us-west1-a vendor-libvmm/examples/virtio/build/loader.img

set -euo pipefail

TARGET="${1:?usage: deploy-loader-img.sh <instance-name> [zone] [loader.img path]}"
ZONE="${2:-us-west1-a}"
ARCHIVE_ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)"
LOADER_IMG="${3:-${ARCHIVE_ROOT}/vendor-libvmm/examples/virtio/build/loader.img}"
QMP_SCRIPT="${ARCHIVE_ROOT}/app-privategit-design/scripts/qmp-shutdown.py"
UNIT_FILE="${ARCHIVE_ROOT}/app-privategit-design/systemd/app-privategit-design-guest.service"
REMOTE_DIR="/var/lib/app-privategit-design"
UNIT_NAME="app-privategit-design-guest.service"
HEALTH_PORT=9094

gssh() { gcloud compute ssh "${TARGET}" --zone="${ZONE}" --internal-ip --command "$1"; }
gscp() { gcloud compute scp "$1" "${TARGET}:$2" --zone="${ZONE}" --internal-ip; }

[ -f "${LOADER_IMG}" ] || { echo "error: ${LOADER_IMG} not found — build it first (vendor-libvmm/examples/virtio: INITRD=\$(pwd)/../../app-privategit-design/build/guest-rootfs/rootfs.cpio.gz make qemu, or the equivalent Microkit-link step)"; exit 1; }
[ -f "${QMP_SCRIPT}" ] || { echo "error: ${QMP_SCRIPT} not found"; exit 1; }
[ -f "${UNIT_FILE}" ] || { echo "error: ${UNIT_FILE} not found"; exit 1; }

LOCAL_SHA="$(sha256sum "${LOADER_IMG}" | cut -d' ' -f1)"
echo "== local loader.img: ${LOADER_IMG} (${LOCAL_SHA}) =="

echo "== ensuring ${REMOTE_DIR} exists on ${TARGET} =="
gssh "sudo mkdir -p ${REMOTE_DIR} && sudo chown \$(whoami):\$(whoami) ${REMOTE_DIR}"

echo "== checking remote blk_storage — never overwritten by this script =="
if ! gssh "test -f ${REMOTE_DIR}/blk_storage"; then
    echo "warning: ${REMOTE_DIR}/blk_storage does not exist yet on ${TARGET}."
    echo "  This script does not create it (block-storage provisioning is a"
    echo "  separate concern — see BRIEF-os-totebox-platform.md Session 24)."
    echo "  This is the persistent disk /init seeds /data/vault onto — without"
    echo "  it, vault content stays ephemeral (seed-only) every boot."
    echo "  If migrating from a prior hand-launched deployment, move its"
    echo "  existing blk_storage into place first, e.g.:"
    echo "    gcloud compute ssh ${TARGET} --zone=${ZONE} --internal-ip --command 'sudo mv /tmp/blk_storage ${REMOTE_DIR}/blk_storage'"
    exit 1
fi

echo "== transferring loader.img (sha256-verified) =="
gscp "${LOADER_IMG}" "${REMOTE_DIR}/loader.img"
REMOTE_SHA="$(gssh "sha256sum ${REMOTE_DIR}/loader.img | cut -d' ' -f1")"
if [ "${LOCAL_SHA}" != "${REMOTE_SHA}" ]; then
    echo "error: sha256 mismatch after transfer (local ${LOCAL_SHA} != remote ${REMOTE_SHA})"
    exit 1
fi
echo "   verified: ${REMOTE_SHA}"

echo "== transferring qmp-shutdown.py + systemd unit =="
gscp "${QMP_SCRIPT}" "${REMOTE_DIR}/qmp-shutdown.py"
gscp "${UNIT_FILE}" "/tmp/${UNIT_NAME}.new"
gssh "sudo mv /tmp/${UNIT_NAME}.new /etc/systemd/system/${UNIT_NAME} && sudo systemctl daemon-reload"

echo "== stopping any prior hand-launched instance (best-effort, not the new managed one) =="
gssh "MANAGED_PID=\$(systemctl show -p MainPID --value ${UNIT_NAME} 2>/dev/null || echo 0); for PID in \$(pgrep -x qemu-system-aar 2>/dev/null || true); do if [ \"\$PID\" != \"\$MANAGED_PID\" ]; then echo \"killing orphaned instance PID=\$PID\"; sudo kill -TERM \$PID; sleep 2; sudo kill -0 \$PID 2>/dev/null && sudo kill -KILL \$PID; fi; done; echo done"

echo "== enabling + (re)starting ${UNIT_NAME} =="
# Explicit is-active check + restart, not `enable --now || restart` — the
# latter never actually applies a new image to an already-running unit.
gssh "sudo systemctl enable ${UNIT_NAME}; if sudo systemctl is-active --quiet ${UNIT_NAME}; then sudo systemctl restart ${UNIT_NAME}; else sudo systemctl start ${UNIT_NAME}; fi"

echo "== waiting for guest to boot and answer /healthz =="
for i in $(seq 1 30); do
    if gssh "curl -sf -m 3 http://127.0.0.1:${HEALTH_PORT}/healthz >/dev/null 2>&1"; then
        echo "   healthy after ${i}s"
        break
    fi
    sleep 1
    if [ "${i}" -eq 30 ]; then
        echo "error: /healthz did not come up within 30s — check: gcloud compute ssh ${TARGET} --zone=${ZONE} --internal-ip --command 'sudo journalctl -u ${UNIT_NAME}'"
        exit 1
    fi
done

echo "== done. Managed via: gcloud compute ssh ${TARGET} --zone=${ZONE} --internal-ip --command 'sudo systemctl {status,stop,restart} ${UNIT_NAME}' =="
