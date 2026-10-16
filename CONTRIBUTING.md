# Contributing

## Development setup

You need [mise](https://mise.jdx.dev/getting-started.html).

```sh
curl https://mise.run | sh                          # install mise

git clone https://github.com/Hai-Fai-Solutions/infamous-audio-skills
cd infamous-audio-skills
mise install                # toolchain and tools
mise run precommit-install   # git hooks (once after clone)
```

The v0.11.0-era Claude Code skills in `skills/` still need Rubber Band: `brew install rubberband`
(macOS) or `apt install rubberband-cli` (Debian/Ubuntu).

### Optional: CodeGraph for AI assistants

The repo ships MCP and hook config for [CodeGraph](https://github.com/colbymchenry/codegraph)
(`.mcp.json`, `.vscode/mcp.json`, `opencode.jsonc`, `.claude/settings.json`). It is optional and
everything degrades gracefully without it:

```bash
mise run codegraph-install   # installs the CLI via npm if it is missing (needs node)
codegraph init               # builds the local index (.codegraph/, git-ignored)
```

Once the index exists, a `post-commit` hook runs `codegraph sync` after every commit to keep it
fresh. It does nothing when CodeGraph is not installed or the repo is not indexed. Existing
clones pick up the new hook by re-running `mise run precommit-install`.

If you use the Entire CLI, `pre-commit install` can leave a `<hook>.legacy` copy of Entire's
wrapper that loops with pre-commit (`bug: pre-commit's script is installed in migration mode`).
`mise run precommit-install` repairs this automatically (`scripts/repair-entire-hooks.sh`); run
`sh scripts/repair-entire-hooks.sh` on its own if you installed the hooks another way.

## Day-to-day commands

```sh
mise run rs-check   # fmt, clippy, tests, architecture rules, licence policy — run before pushing
```

## Commit messages

This project uses [Conventional Commits](https://www.conventionalcommits.org/), enforced by a
`commitizen` pre-commit hook. The format is:

```
<type>(<scope>): <short summary>
```

Common types: `feat`, `fix`, `docs`, `refactor`, `test`, `chore`. Scope is optional but
encouraged — use the layer or command it touches (e.g. `cli`, `domain`, `readme`, `skills`).

Examples:

```
feat(cli): add --md flag to tempo analyze
fix(domain): clamp beat times to track length
refactor(cli): rename the test helper to run_cli
```

## Branches and pull requests

Branch off `main` with a short, descriptive name prefixed by type:

```
feat/short-description
fix/short-description
docs/short-description
chore/short-description
```

Open a PR against `main`. CI runs `mise run rs-check`; it must be green before merging.

## Secret scanning

[gitleaks](https://github.com/gitleaks/gitleaks) runs in two places:

- **pre-commit** scans staged changes, and **pre-push** scans the commits being pushed.
  Both can be skipped with `--no-verify`.
- **CI** (`secrets` job) scans every commit in a PR and every push to `main`, and cannot be
  skipped. The repo is private on GitHub Free, which has no branch protection or rulesets, so
  a red check does not block merging: do not merge a PR with a failing `secrets` job. If the
  org moves to GitHub Team, mark `secrets` as required in a ruleset for `main`.

`mise run secrets-scan` scans the whole history. If a finding is a false positive, add the
path or a regex to `.gitleaks.toml`, or append the finding's fingerprint to `.gitleaksignore`.
If a real secret was committed, rotate it first; removing it from history is secondary.

If the repo is public or has GitHub Advanced Security, also enable *push protection*
(Settings → Code security) to reject pushes containing secrets server-side.
Direct commits to `main` are blocked by a pre-commit hook.

## Code style

- No comments that restate what the code says; only comments that explain *why* something
  non-obvious is done.
- Keep I/O out of the domain layer. See [ARCHITECTURE.md](ARCHITECTURE.md).
