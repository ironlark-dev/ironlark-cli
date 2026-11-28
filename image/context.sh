#!/usr/bin/env bash
# Usage: image/context.sh <dir> <amd64 binary> [<arm64 binary>]
set -euo pipefail
context=$1
rm -rf "${context}"
mkdir -p "${context}/rootfs/config/ironlark" "${context}/rootfs/cache" "${context}/rootfs/work"
cp image/Dockerfile "${context}/"
install -D -m 0755 "$2" "${context}/amd64/ironlark-cli"
if [ $# -ge 3 ]; then
  install -D -m 0755 "$3" "${context}/arm64/ironlark-cli"
fi
