#!/bin/bash
# Gate de revisión de un módulo: scripts/gate.sh <worktree-name>
# Compila, testea, clippy, fmt y lista los archivos tocados frente a main.
set -u
name=$1
dir=$HOME/orca/workspaces/basstab/$name
cd "$dir" || exit 2
echo "== $name: $(git log --oneline main..HEAD | wc -l) commits"
git diff --stat main...HEAD | tail -12
fail=0
nice -n 19 cargo build --release --quiet 2>&1 | tail -5 || fail=1
out=$(nice -n 19 cargo test --quiet 2>&1)
echo "$out" | grep -E "test result|error|FAILED" | head -8
echo "$out" | grep -qE "FAILED|error(\[|:)" && fail=1
cl=$(nice -n 19 cargo clippy --quiet -- -D warnings 2>&1); echo "$cl" | grep -E "^(warning|error)" | sort | uniq -c | head -5; echo "$cl" | grep -q "^error" && fail=1
cargo fmt --check >/dev/null 2>&1 || echo "fmt: diferencias"
(( fail )) && echo "GATE: FAIL" || echo "GATE: OK"
