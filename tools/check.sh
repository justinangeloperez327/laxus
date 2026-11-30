#!/usr/bin/env bash
# Everything CI's lint and test-sqlite jobs check, in one command.
# Set LAXUS_TEST_REDIS_URL / LAXUS_TEST_S3_URL / LAXUS_TEST_DATABASE_URL to include those suites.
set -euo pipefail
cd "$(dirname "$0")/.."
cargo fmt --all --check
cargo clippy --workspace --all-targets --all-features -- -D warnings -W clippy::too_many_lines
tools/check_file_length.sh
python3 tools/check_doc_links.py
if [ -n "${LAXUS_TEST_REDIS_URL:-}" ] && [ -n "${LAXUS_TEST_S3_URL:-}" ]; then
  cargo test --workspace --all-features
else
  cargo test --workspace
  cargo test -p laxus --features smtp --test smtp
  if [ -n "${LAXUS_TEST_REDIS_URL:-}" ]; then cargo test -p laxus --features redis --test redis; fi
  if [ -n "${LAXUS_TEST_S3_URL:-}" ]; then cargo test -p laxus --features s3 --test s3; fi
fi
echo "all checks passed"
