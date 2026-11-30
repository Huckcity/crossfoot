#!/usr/bin/env bash
# Build the browser validator into a static directory (the site serves it at /app/).
#   app/web/build.sh [OUT_DIR]          default OUT_DIR: $CROSSFOOT_SITE/public/app
# Steps: cargo build crossfoot-wasm for wasm32-unknown-unknown (release), wasm-bindgen --target web, wasm-opt when
# installed, then copy the page sources with __V__ replaced by a content hash (cache busting for the long-cached
# assets). Needs: rustup target wasm32-unknown-unknown, wasm-bindgen-cli 0.2.130 (same as the crate's pin).
set -euo pipefail
here="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
root="$(cd "$here/../.." && pwd)"
out="${1:-${CROSSFOOT_SITE:+$CROSSFOOT_SITE/public/app}}"
[ -n "$out" ] || { echo "usage: $0 OUT_DIR   (or set CROSSFOOT_SITE to the site repo)" >&2; exit 2; }
target="${CARGO_TARGET_DIR:-$root/target}"
bindgen="${WASM_BINDGEN:-$(command -v wasm-bindgen || echo "$HOME/.cargo/bin/wasm-bindgen")}"

(cd "$root" && cargo build --release -p crossfoot-wasm --target wasm32-unknown-unknown)

stage="$(mktemp -d)"
trap 'rm -rf "$stage"' EXIT
"$bindgen" --target web --no-typescript --out-dir "$stage/pkg" "$target/wasm32-unknown-unknown/release/crossfoot_wasm.wasm"
if command -v wasm-opt >/dev/null; then
  wasm-opt -O2 --enable-bulk-memory --enable-nontrapping-float-to-int -o "$stage/pkg/opt.wasm" "$stage/pkg/crossfoot_wasm_bg.wasm"
  mv "$stage/pkg/opt.wasm" "$stage/pkg/crossfoot_wasm_bg.wasm"
fi

v="$(cat "$stage/pkg/crossfoot_wasm_bg.wasm" "$here"/*.js "$here"/*.css "$here"/index.html | sha256sum | cut -c1-10)"
mkdir -p "$out/pkg"
rm -f "$out"/pkg/*
for f in index.html app.js app.css worker.js frame.js explain.js; do
  sed "s/__V__/$v/g" "$here/$f" > "$out/$f"
done
cp "$stage/pkg/crossfoot_wasm_bg.wasm" "$out/pkg/"
sed "s/__V__/$v/g" "$stage/pkg/crossfoot_wasm.js" > "$out/pkg/crossfoot_wasm.js"
echo "built $out (v=$v, wasm $(du -h "$out/pkg/crossfoot_wasm_bg.wasm" | cut -f1))"
