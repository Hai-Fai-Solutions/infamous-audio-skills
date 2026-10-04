## v0.2.0 (2026-10-04)

### Feat

- **cli**: add --no-report and --md flags to tempo analyze
- **skills**: add `infamous-audio skills install` CLI command

### Fix

- **ci**: set relative_files = true in coverage config
- **ci**: add uv to mise tools so CI runner can install it
- **types**: resolve all mypy --strict errors (37 → 0)

### Refactor

- rename infrastructure → adapters with clean architecture
