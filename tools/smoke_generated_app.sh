#!/usr/bin/env bash
# Builds the CLI, creates a new app with every generator, then builds and
# tests the generated app against this checkout of laxus.
set -euo pipefail
root="$(cd "$(dirname "$0")/.." && pwd)"
cargo build -p laxus-cli --manifest-path "$root/Cargo.toml"
laxus="$root/target/debug/laxus"
work="$(mktemp -d)"
trap 'rm -rf "$work"' EXIT
cd "$work"
"$laxus" new shop --laxus-path "$root" >/dev/null
cd shop
for cmd in \
  "make:auth" \
  "make:model Product -mfsc" \
  "make:model Widget -m" \
  "make:factory Widget" \
  "make:controller Admin/ProductController --resource" \
  "make:controller Api/ProductController --api --model Product" \
  "make:middleware Admin/EnsureAdmin" \
  "make:request StoreProduct" \
  "make:event Orders/Paid" \
  "make:listener Orders/NotifyBuyer --event Orders/Paid" \
  "make:job Ship" \
  "make:mail Receipt" \
  "make:policy ProductPolicy" \
  "make:provider Billing" \
  "make:command Sync --command=sync:run" \
  "make:notification InvoicePaid" \
  "make:resource ProductResource" \
  "make:test Smoke" \
  "make:queue-table" \
  "make:session-table" \
  "make:cache-table" \
  "make:notifications-table"; do
  # shellcheck disable=SC2086
  "$laxus" $cmd >/dev/null
done
CARGO_TARGET_DIR="$root/target" cargo test
echo "generated app OK"
