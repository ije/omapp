#!/usr/bin/env bash
# Downloads the pinned commit of LightJS to target/lightjs, where Cargo builds it. Does nothing if it is there.
# Set OMAPP_LIGHTJS_DIR to build from another checkout.
set -euo pipefail

commit=cf6ad867902d440f7e2d251dc42fce321e1d0661
root=$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")/.." && pwd -P)/target/lightjs

[[ $(git -C "$root" --git-dir=.git rev-parse HEAD 2>/dev/null) != "$commit" ]] || exit 0
git init --quiet "$root"
git -C "$root" cat-file -e "$commit^{commit}" 2>/dev/null ||
  git -C "$root" fetch --quiet --depth 1 https://github.com/ije/lightjs "$commit"
git -C "$root" checkout --quiet --detach "$commit"
