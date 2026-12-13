#!/bin/bash
# Chequeo de agentes de Orca del repo basstab: scripts/check-agents.sh
# Muestra estado, minutos sin actividad, commits y ficheros sin commitear de cada worktree,
# y la RAM libre. Un agente 'working' con idle > 15 min y sin cambios está atascado.
set -u
now=$(date +%s)
repo=$HOME/orca/workspaces/basstab
orca-ide agent list --json | jq -r --argjson now "$now" '
  [.result | (.agents // .sessions // .)[]]
  | group_by(.workspace)
  | map(sort_by(.updatedAt) | last)
  | .[]
  | select(.workspace | test("^(build|cal|lib|design|nv|oc)-"))
  | "\(.workspace)\t\(.agent)\t\(.state)\t\((($now * 1000) - .updatedAt) / 60000 | floor)"' |
while IFS=$'\t' read -r ws agent state idle; do
  [[ -d "$repo/$ws" ]] || continue
  commits=$(cd "$repo/$ws" && git log --oneline main..HEAD 2>/dev/null | wc -l)
  dirty=$(cd "$repo/$ws" && git status --short 2>/dev/null | wc -l)
  printf '%-18s %-9s %-8s idle=%3sm commits=%s dirty=%s\n' "$ws" "$agent" "$state" "$idle" "$commits" "$dirty"
done | sort
free -h | sed -n 2p
