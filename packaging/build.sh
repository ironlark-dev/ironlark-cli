#!/usr/bin/env bash
# Usage: packaging/build.sh <version> <dist holding the release binaries>; the packages land in <dist>.
set -euo pipefail

version=$1
dist=$(realpath "$2")
here=$(dirname "$(realpath "$0")")
shared=$(mktemp -d)
trap 'rm -rf "${shared}"' EXIT

binary() { printf '%s' "${dist}/ironlark-cli-${version}-$1-unknown-linux-musl"; }

host="${shared}/host"
install -m 0755 "$(binary x86_64)" "${host}"
mkdir -p "${shared}/man" "${shared}/completions"
"${host}" self manual "${shared}/man" > /dev/null
gzip -9n "${shared}"/man/*.1
"${host}" self completion bash > "${shared}/completions/ironlark-cli.bash"
"${host}" self completion zsh > "${shared}/completions/_ironlark-cli"
"${host}" self completion fish > "${shared}/completions/ironlark-cli.fish"
cp "${here}/../LICENSE" "${shared}/LICENSE"

for pair in amd64:x86_64 arm64:aarch64; do
  arch=${pair%%:*}
  install -m 0755 "$(binary "${pair##*:}")" "${shared}/ironlark-cli"
  for packager in deb rpm apk archlinux; do
    (cd "${shared}" && ARCH=${arch} VERSION=${version} \
      nfpm package --config "${here}/nfpm.yaml" --packager "${packager}" --target "${dist}/" > /dev/null)
  done
done
ls "${dist}"/*.deb "${dist}"/*.rpm "${dist}"/*.apk "${dist}"/*.pkg.tar.zst
