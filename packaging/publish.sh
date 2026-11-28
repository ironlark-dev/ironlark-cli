#!/usr/bin/env bash
# Usage: packaging/publish.sh <clone> <message>; commits what changed and pushes it.
set -euo pipefail

cd "$1"
git add -A
if git diff --cached --quiet; then
  echo "nothing changed"
  exit 0
fi
git -c user.name="ironlark-release[bot]" \
  -c user.email="325445386+ironlark-release[bot]@users.noreply.github.com" \
  commit -q -m "$2"
git push -q origin HEAD
