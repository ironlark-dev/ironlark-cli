#!/usr/bin/env bash
# Usage: packaging/render.sh <version> <SHA256SUMS> <out>; fills every recipe for that release.
set -euo pipefail

version=$1
sums=$2
out=$3
here=$(dirname "$(realpath "$0")")

sum() {
  local file="ironlark-cli-${version}-$1"
  local hash
  hash=$(awk -v f="${file}" '$2 == f || $2 == "*" f { print $1 }' "${sums}")
  if [ -z "${hash}" ]; then
    echo "SHA256SUMS lists no ${file}" >&2
    exit 1
  fi
  printf '%s' "${hash}"
}

linux_x86_64=$(sum x86_64-unknown-linux-musl.tar.gz)
linux_aarch64=$(sum aarch64-unknown-linux-musl.tar.gz)
macos_x86_64=$(sum x86_64-apple-darwin.tar.gz)
macos_aarch64=$(sum aarch64-apple-darwin.tar.gz)
windows_x86_64=$(sum x86_64-pc-windows-msvc.zip)
windows_aarch64=$(sum aarch64-pc-windows-msvc.zip)

for recipe in aur/PKGBUILD homebrew/ironlark-cli.rb scoop/ironlark-cli.json; do
  mkdir -p "${out}/$(dirname "${recipe}")"
  sed -e "s/@VERSION@/${version}/g" \
    -e "s/@SHA256_LINUX_X86_64@/${linux_x86_64}/g" \
    -e "s/@SHA256_LINUX_AARCH64@/${linux_aarch64}/g" \
    -e "s/@SHA256_MACOS_X86_64@/${macos_x86_64}/g" \
    -e "s/@SHA256_MACOS_AARCH64@/${macos_aarch64}/g" \
    -e "s/@SHA256_WINDOWS_X86_64@/${windows_x86_64}/g" \
    -e "s/@SHA256_WINDOWS_AARCH64@/${windows_aarch64}/g" \
    "${here}/${recipe}" > "${out}/${recipe}"
  if grep -q '@[A-Z0-9_]*@' "${out}/${recipe}"; then
    echo "${recipe} keeps a placeholder" >&2
    exit 1
  fi
done
