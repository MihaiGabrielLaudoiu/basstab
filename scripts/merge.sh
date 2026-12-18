#!/bin/bash
# Fusiona un módulo revisado: scripts/merge.sh <worktree-name>
# Renombra su NOTES.md, aplica fmt, commitea en su rama y fusiona en main.
set -eu
name=$1
dir=$HOME/orca/workspaces/basstab/$name
(
  cd "$dir"
  if [[ -f NOTES.md ]] && ! git diff --quiet main -- NOTES.md && [[ ! -e "NOTES-${name#build-}.md" ]]; then git mv NOTES.md "NOTES-${name#build-}.md"; fi
  cargo fmt
  git add -A
  git commit -q -m "chore: notes rename and fmt" || true
)
cd "$(dirname "$0")/.." || exit 2
git merge --no-edit "$name" 2>&1 | tail -3
nice -n 19 cargo test --quiet 2>&1 | grep -E "test result|error|FAILED"
