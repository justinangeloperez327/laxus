#!/usr/bin/env bash
# Fail if any non-test Rust source file is longer than 500 lines
# (docs/LESSONS_FROM_GUNGNIR.md, section 1). Aim for 300.
set -euo pipefail
limit=500
fail=0
while IFS= read -r f; do
  n=$(wc -l < "$f")
  if [ "$n" -gt "$limit" ]; then
    echo "too long ($n lines, limit $limit): $f"
    fail=1
  fi
done < <(find crates examples -name '*.rs' -path '*/src/*' -not -path '*/tests/*' -not -path '*/target/*')
exit $fail
