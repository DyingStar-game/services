# CLAUDE.md — services

Conventions for anyone (human or AI) changing this repository. Keep this file short: rules that hold
for every change, not the state of a feature.

## Pull requests

- The `CHANGELOG_EN` / `CHANGELOG_FR` blocks of a PR description follow the skill
  `changelog-entry` (types, areas, wording); the PR check "Check Changelog Entry" enforces it.

## Releases

Each service has its own version and its own release. `develop` is what preprod runs, `main` holds
what has been released.

1. Branch `release/<service>-vX.Y.Z` from `develop`, PR to `main`, merged with **"Create a merge
   commit"** (never squash or rebase).
2. Tag `<service>-vX.Y.Z` on `main` (e.g. `resourcesdynamic-v0.1.0-alpha.1`). Only the tag builds the
   production image (`build-prod-<service>.yaml`); pushing to `main` builds nothing.
3. Set the new tag in `values-prod.yaml` of the `kubernetes` repository.

- **What runs in production is the tag in `values-prod.yaml`, not `main`.** Merging the release of one
  service also brings the others' code into `main`, untagged.
- **Before tagging, read what is going out** and check it was validated in preprod:
  `git log <service>-v<previous>..origin/main -- <folder>/`.
- **Urgent production fix:** branch from the service's tag in production, not from `main`; tag that
  branch, then bring the fix back to `develop`.
- **`weather` embeds `resourcesDynamic/data/system`:** when it changes, release both services, or
  their planets differ.
