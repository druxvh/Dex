#!/usr/bin/env bash
# Installs the Claude Code skills pinned in .claude/skills.lock into this checkout.
#
# Only the listed paths are copied. Upstream hooks, MCP server configs and setup
# scripts are never installed, so nothing here runs on its own.
set -euo pipefail

root="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
lock="$root/.claude/skills.lock"
stage="$(mktemp -d)"
trap 'rm -rf "$stage"' EXIT

entries() { grep -vE '^[[:space:]]*(#|$)' "$lock"; }

# Fetch each repository once, at the exact pinned commit, in parallel.
fetch() {
  local repo="$1" commit="$2" dir="$stage/src/${1//\//_}"
  mkdir -p "$dir"
  git -C "$dir" init -q
  git -C "$dir" -c core.hooksPath=/dev/null fetch -q --depth 1 "https://github.com/$repo" "$commit"
  git -C "$dir" -c core.hooksPath=/dev/null -c core.symlinks=false checkout -q FETCH_HEAD
}
pids=()
while IFS=$'\t' read -r repo commit; do
  fetch "$repo" "$commit" &
  pids+=("$!")
done < <(entries | cut -f1,2 | sort -u)
for pid in "${pids[@]}"; do wait "$pid"; done

# Stage everything first so a failure never leaves a half-installed set.
out="$stage/out"
place() {
  local from="$1" to="$2"
  if [[ -e "$to" ]]; then # two packs ship the same name: keep both
    to="$(dirname "$to")/$3-$(basename "$to")"
  fi
  mkdir -p "$(dirname "$to")"
  cp -R "$from" "$to"
}
while IFS=$'\t' read -r repo _ src dest; do
  base="$stage/src/${repo//\//_}"
  if [[ "$src" == *"/*" ]]; then
    for child in "$base/${src%/\*}"/*; do
      name="$(basename "$child")"
      # These two only drive a separate CLI and MCP server that Dex does not use.
      [[ "$name" == core-actionbook || "$name" == core-agent-browser ]] && continue
      place "$child" "$out/$dest/$name" "${repo%%/*}"
    done
  else
    place "$base/$src" "$out/$dest" "${repo%%/*}"
  fi
done < <(entries)

cat > "$out/skills/ms-rust-guidelines/SKILL.md" <<'SKILL'
---
name: ms-rust-guidelines
description: Microsoft's Pragmatic Rust Guidelines. Use when designing a crate's public API, writing unsafe or FFI code, or reviewing Rust for team conventions (rule ids start with M-).
---

# Pragmatic Rust Guidelines

Each folder in `guidelines/` is one topic, with one file per `M-` rule. Start with
`guidelines/checklist/README.md`, then open the rules that bear on the code at hand:

- `universal/`, `docs/`: every change
- `libs/`: public API of a library crate
- `apps/`: the `src-tauri` binary
- `safety/`, `ffi/`: any `unsafe` block or OS binding
- `performance/`, `correctness/`, `macros/`, `project/`, `ai/`: when relevant

Report findings with the rule id.
SKILL

# Replace only what this script installs, so skills you added yourself stay.
for item in "$out"/{skills,commands}/*; do
  dest="$root/.claude/${item#"$out/"}"
  mkdir -p "$(dirname "$dest")"
  rm -rf "${dest:?}"
  cp -R "$item" "$dest"
done
echo "Installed $(find "$out/skills" -name SKILL.md | wc -l | tr -d ' ') skills into .claude/"
