#!/usr/bin/env bash
# SPDX-License-Identifier: MPL-2.0
#
# Boot a bnix disk image in QEMU under UEFI.
#
#   run.sh --test IMAGE         headless; the serial console goes to a log.
#                               Exits 0 only if bootcheck printed
#                               BNIX-BOOT-OK and QEMU exited cleanly in time.
#   run.sh --interactive IMAGE  serial console on this terminal; quit QEMU
#                               with Ctrl-a x.
#
# Environment overrides:
#   OVMF_CODE, OVMF_VARS  firmware code and variable-store templates
#                         (default: found with `dpkg -S`, then known paths)
#   BOOT_TIMEOUT          seconds --test waits (default 120; 600 on TCG)
#   BOOT_LOG              serial log (default build/boot/serial.log)
#
# Writes go to a QEMU snapshot; the image file is never modified.

set -euo pipefail

repo="$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)"
state="$repo/build/boot"
log="${BOOT_LOG:-$state/serial.log}"

# Print a message to stderr and exit.
die() {
  echo "run.sh: $*" >&2

  exit 1
}

# Print the usage block at the top of this file.
usage() {
  sed -n '4,18p' "${BASH_SOURCE[0]}" | sed 's/^# \{0,1\}//'
}

# Print the first of the given files that exists.
first_file() {
  local f

  for f in "$@"; do
    if [[ -f "$f" ]]; then
      echo "$f"

      return 0
    fi
  done

  return 1
}

# Find the 4 MiB, non-Secure-Boot OVMF images and set $code and $vars.
# Debian/Ubuntu: ask dpkg which installed file has the name, since the
# package name differs between releases (ovmf, ovmf-generic). Otherwise
# try the Arch and Fedora layouts.
find_firmware() {
  local files=""

  if command -v dpkg >/dev/null; then
    files="$(dpkg -S '*/OVMF_CODE_4M.fd' '*/OVMF_VARS_4M.fd' 2>/dev/null |
      sed 's/^[^:]*: //' || true)"
  fi

  code="${OVMF_CODE:-$(first_file \
    $(grep -E '/OVMF_CODE_4M\.fd$' <<<"$files") \
    /usr/share/edk2/x64/OVMF_CODE.4m.fd \
    /usr/share/edk2/ovmf/OVMF_CODE.fd || true)}"
  vars="${OVMF_VARS:-$(first_file \
    $(grep -E '/OVMF_VARS_4M\.fd$' <<<"$files") \
    /usr/share/edk2/x64/OVMF_VARS.4m.fd \
    /usr/share/edk2/ovmf/OVMF_VARS.fd || true)}"

  [[ -f "$code" ]] || die "no OVMF code image; install OVMF or set OVMF_CODE"
  [[ -f "$vars" ]] || die "no OVMF vars image; install OVMF or set OVMF_VARS"
}

mode=""
image=""

while [[ $# -gt 0 ]]; do
  case "$1" in
    --test) mode=test ;;
    --interactive) mode=interactive ;;
    -h | --help)
      usage

      exit 0
      ;;
    -*) die "unknown option: $1" ;;
    *) image="$1" ;;
  esac

  shift
done

[[ -n "$mode" ]] || die "give --test or --interactive"
[[ -f "$image" ]] || die "no image at '$image'; run 'make image'"

find_firmware

mkdir -p "$state"

# A fresh variable store every boot, so no boot entry state carries over.
cp "$vars" "$state/OVMF_VARS.fd"

if [[ -r /dev/kvm && -w /dev/kvm ]]; then
  accel=kvm
  cpu=host
  timeout="${BOOT_TIMEOUT:-120}"
else
  accel=tcg
  cpu=max
  timeout="${BOOT_TIMEOUT:-600}"

  echo "run.sh: /dev/kvm is not usable; falling back to TCG" \
    "(slow, timeout ${timeout}s)" >&2
fi

qemu=(
  qemu-system-x86_64
  -machine "q35,accel=$accel"
  -cpu "$cpu"
  -smp 2
  -m 2G
  -drive "if=pflash,format=raw,unit=0,readonly=on,file=$code"
  -drive "if=pflash,format=raw,unit=1,file=$state/OVMF_VARS.fd"
  -drive "if=virtio,format=raw,snapshot=on,file=$image"
  -nic none
  -no-reboot
)

if [[ "$mode" == interactive ]]; then
  echo "run.sh: booting $image ($accel); quit with Ctrl-a x" >&2

  exec "${qemu[@]}" -nographic
fi

: >"$log"

start="$(date +%s.%N)"

"${qemu[@]}" -display none -monitor none -serial "file:$log" &

pid=$!
verdict_s=""
timed_out=0

# Poll the log while QEMU runs: note when the verdict line appears, and
# kill QEMU if it outlives the timeout.
while kill -0 "$pid" 2>/dev/null; do
  now="$(date +%s.%N)"
  elapsed="$(awk -v a="$start" -v b="$now" 'BEGIN { print b - a }')"

  if [[ -z "$verdict_s" ]] &&
    grep -aqE 'BNIX-BOOT-(OK|FAIL).?$' "$log"; then
    verdict_s="$elapsed"
  fi

  if awk -v e="$elapsed" -v t="$timeout" 'BEGIN { exit !(e > t) }'; then
    timed_out=1

    kill "$pid" 2>/dev/null || true

    break
  fi

  sleep 0.1
done

qemu_status=0
wait "$pid" || qemu_status=$?
total="$(awk -v a="$start" -v b="$(date +%s.%N)" 'BEGIN { print b - a }')"

grep -a 'bootcheck: ' "$log" | tr -d '\r' || true

ok=0

if grep -aqE 'BNIX-BOOT-OK.?$' "$log"; then
  ok=1
fi

if [[ $ok -eq 1 && $timed_out -eq 0 && $qemu_status -eq 0 ]]; then
  printf 'run.sh: BNIX-BOOT-OK after %.2f s, QEMU exited after %.2f s (%s)\n' \
    "$verdict_s" "$total" "$accel"

  exit 0
fi

echo >&2
echo "run.sh: boot test failed:" >&2

if [[ $timed_out -eq 1 ]]; then
  echo "  timed out after ${timeout}s" >&2
fi

if [[ $ok -eq 0 ]]; then
  echo "  no BNIX-BOOT-OK in $log" >&2
fi

if [[ $qemu_status -ne 0 && $timed_out -eq 0 ]]; then
  echo "  QEMU exited with status $qemu_status" >&2
fi

echo "--- last 50 lines of $log ---" >&2
tail -n 50 "$log" | tr -d '\r' >&2

exit 1
