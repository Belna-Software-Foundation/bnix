#!/usr/bin/env bash
# SPDX-License-Identifier: MPL-2.0
#
# Move the base pin to the latest Arch Linux Archive snapshot, rebuild the
# test image from it, and show the package-level difference.
#
#   bump-base.sh MKOSI [MKOSI_ARGS...]
#
# Called by `make bump-base`, which passes the pinned mkosi and its
# arguments. On a failed build the pin is put back.

set -euo pipefail

here="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
pin="$here/mkosi.conf.d/snapshot.conf"
mkosi="$1"

shift

# Print a message to stderr and exit.
die() {
  echo "bump-base.sh: $*" >&2

  exit 1
}

# The output directory, from the --output-directory argument.
out=""

for a in "$@"; do
  case "$a" in
    --output-directory=*) out="${a#--output-directory=}" ;;
  esac
done

[[ -n "$out" ]] || die "no --output-directory in the mkosi arguments"

list="$out/bnix-test.packages"
old_pin="$(sed -n 's/^Snapshot=//p' "$pin")"
new_pin="$("$mkosi" "$@" latest-snapshot)"

[[ "$new_pin" =~ ^[0-9]{4}/[0-9]{2}/[0-9]{2}$ ]] ||
  die "unexpected snapshot id from mkosi: '$new_pin'"

if [[ "$new_pin" == "$old_pin" ]]; then
  echo "bump-base.sh: already at the latest snapshot, $old_pin"

  exit 0
fi

# The package list of the current pin, building it if there is none.
if [[ ! -f "$list" ]]; then
  "$mkosi" "$@" --profile=test --force build
fi

before="$(mktemp)"
trap 'rm -f "$before"' EXIT

cp "$list" "$before"

sed -i "s|^Snapshot=.*|Snapshot=$new_pin|" "$pin"

echo "bump-base.sh: $old_pin -> $new_pin; rebuilding the test image"

# -ff: drop the incremental cache, which holds the old snapshot's packages.
if ! "$mkosi" "$@" --profile=test --force --force build; then
  sed -i "s|^Snapshot=.*|Snapshot=$old_pin|" "$pin"

  die "build from $new_pin failed; pin restored to $old_pin"
fi

echo "bump-base.sh: package changes, $old_pin -> $new_pin:"

# `name version` lines; show added, removed and changed packages.
LC_ALL=C join -a1 -a2 -e '-' -o 0,1.2,2.2 "$before" "$list" |
  awk '
    $2 != $3 { printf "  %-32s %s -> %s\n", $1, $2, $3; n++ }
    END { if (n == 0) print "  none: the image'\''s packages are unchanged" }
  '

echo "bump-base.sh: run 'make test' before committing the new pin."
