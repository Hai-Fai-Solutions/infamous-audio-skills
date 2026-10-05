#!/bin/sh
# Repair git hooks that loop between pre-commit and the Entire CLI.
#
# Entire wraps a hook by putting its own script at <hook> and moving the previous one to
# <hook>.pre-entire, which its script chains to. When 'pre-commit install' later runs in
# "migration mode" it treats Entire's script as a legacy hook (<hook>.legacy) and runs it,
# so the two re-enter each other ("pre-commit's script is installed in migration mode").
# Restore Entire's script to <hook> and drop the .legacy copy. Idempotent; hooks without an
# Entire wrapper are left alone.
set -eu

hooks=$(git rev-parse --git-path hooks)
for legacy in "$hooks"/*.legacy; do
  [ -e "$legacy" ] || continue
  hook=${legacy%.legacy}
  [ -e "$hook.pre-entire" ] || continue
  grep -q "Entire CLI hooks" "$legacy" || continue
  if ! cmp -s "$legacy" "$hook"; then
    cp "$legacy" "$hook"
    chmod +x "$hook"
  fi
  rm "$legacy"
  echo "repaired $(basename "$hook")"
done
