#!/bin/sh
# Publish olang to crates.io as `olangc` (the `olang` name there belongs
# to someone else) with its numerical engine as `olangc-ods`, its
# patched copy of im as `olangc-im` (a [patch] does not reach crates.io),
# the extension API `olang-ext` with its macros (olangc depends on it)
# and the `olang-image` extension, all at olang's version. The
# committed tree is copied and renamed by tools/crates-package.py; the
# repository's own manifests stay `olang` and `olang-ods`. The command
# it installs is still `olang`. Pass --dry-run to check without uploading.
set -eu
cd "$(dirname "$0")/.."
out="${TMPDIR:-/tmp}/olangc-publish"
python3 tools/crates-package.py "$PWD" "$out"
cd "$out"
cargo publish -j 4 -p olangc-im -p olangc-ods -p olang-ext-macros -p olang-ext -p olangc -p olang-image --allow-dirty "$@"
