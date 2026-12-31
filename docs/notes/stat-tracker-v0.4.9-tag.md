# Tag `stat-tracker-v0.4.9` (author tags after merge)

> **ARCHIVED.** Runbook for `stat-tracker-v0.4.9`, which is tagged and released. Do not follow these steps for a new release; see `.github/workflows/stat-tracker-release.yml`.

Operator runbook; it is not the GitHub Release body. This bump PR
covers #80 + #81 already on `main`. Author will tag
`stat-tracker-v0.4.9` after merge. Do not create the tag from this PR.
Merge + tag only if CI is fully green. Do not merge or tag if this
bump PR is not fully green.

Proposed tag: **`stat-tracker-v0.4.9`**
Trigger: push of that tag runs `.github/workflows/stat-tracker-release.yml`
(builds daemon + Iced `stat-tracker-gui`, packages the tarball, creates the
GitHub Release).

This ships the feature PRs already on `main`:

- #80 On-hit poll Victory/Defeat debug PNGs (when debug OCR is on,
  the normal poll path saves confirm / first-streak frames under
  `debug/poll/`; mid-match ticks stay silent)
- #81 POTG / end-reel slow-mode wake (Play of the Game or highlight
  end-reel holds full ~4s poll cadence for 45s so the short
  Victory/Defeat window is sampled; confirm rules unchanged)

In-app Update now (0.4.8), Settings Maps-level polish (0.4.7),
Maps-grammar Seasons grid (0.4.6), Settings/Maps/Games polish (0.4.5),
Companion overlay hotkey (0.4.4), desktop-launcher absolute Exec (0.4.3),
optional-tray (0.4.2), and OpenSSL packaging (0.4.1) are unchanged.
Daemon OCR / capture / sync / store schema are unchanged.

Prefer **merge the release PR to `main`, then tag that merge commit**.
That keeps `CARGO_PKG_VERSION` on `main` aligned with the tag. Same
pattern as v0.4.8 (`docs/notes/stat-tracker-v0.4.8-tag.md`).

## 0. Confirm

- [ ] Author will tag `stat-tracker-v0.4.9` after this PR merges
- [ ] Author will merge the release PR into `main`
- [ ] Release PR is against `main` and CI is green
- [ ] `git ls-remote --tags origin 'stat-tracker-v0.4.9'` is empty

## 1. Merge the release PR

Merge via GitHub when CI is green. Match #79 / #80 / #81: a merge
commit (`Merge pull request #N from FrozenTear/<branch>`), not squash/rebase.

```sh
git fetch origin main
git log -1 --oneline origin/main
# expect the merge commit of the v0.4.9 bump PR
```

## 2. Tag that commit

From a throwaway clone or worktree — do not move HEAD in the shared checkout.

```sh
git fetch origin main
SHA="$(git rev-parse origin/main)"
git show -s --oneline "$SHA"

# Annotated tag on origin/main. Do not push until this looks right.
git tag -a stat-tracker-v0.4.9 "$SHA" -m "Stat Tracker v0.4.9"
git show --no-patch stat-tracker-v0.4.9
```

Check that the tagged tree has `crates/stat-tracker` **0.4.9**:

```sh
git show stat-tracker-v0.4.9:crates/stat-tracker/Cargo.toml | head -6
# version = "0.4.9"
```

If `stat-tracker-v0.4.9` already exists locally or on `origin`, **stop**.
Do not force-push or retag.

## 3. Push the tag (triggers artifacts)

```sh
git push origin stat-tracker-v0.4.9
```

Watch:

- Actions: https://github.com/FrozenTear/scuffed-crew/actions/workflows/stat-tracker-release.yml
- Release: https://github.com/FrozenTear/scuffed-crew/releases/tag/stat-tracker-v0.4.9

The job injects `SST_RELEASE_VERSION=0.4.9` so
`scuffed-stat-tracker --version` is `scuffed-stat-tracker 0.4.9`.

Release notes are `crates/stat-tracker/CHANGELOG.md` section `## 0.4.9`, then
the usual git-log since the previous `stat-tracker-v*` tag (0.4.8), then
install requirements.

## 4. Laptop install test (AerynOS / FrozenTear)

After the GitHub Release has the tarball:

```sh
STAT_TRACKER_TAG=stat-tracker-v0.4.9 \
  bash -c 'curl -fsSL https://raw.githubusercontent.com/FrozenTear/scuffed-crew/main/crates/stat-tracker/dist/bootstrap.sh | bash'
scuffed-stat-tracker --version   # expect: scuffed-stat-tracker 0.4.9
# Debug OCR on: poll confirm / first-streak frames under debug/poll/
# POTG / end-reel wakes slow poll to full ~4s cadence for 45s
```

## Do not

- Do **not** use **workflow_dispatch** if you want the production tag name.
  Dispatch publishes a **draft** release tagged `stat-tracker-manual-<sha>`
  and can mint that tag itself (`--target`).
- Do **not** `gh release create` by hand — the workflow owns the tarball,
  sha256, and notes.
- Do **not** push `stat-tracker-v0.4.9` onto a commit that is not on `main`
  after the merge.
- Do **not** force-push or move the tag if the name already exists.
- Do **not** merge or tag unless this bump PR's CI is fully green.
- Do **not** create the tag from the bump PR — author tags after merge.

## If the tag was pushed by mistake

Human-only (agent-protocol §5): delete a published tag / GitHub Release only
with an explicit current instruction from FrozenTear. Do not improvise.
