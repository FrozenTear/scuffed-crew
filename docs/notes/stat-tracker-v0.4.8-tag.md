# Tag `stat-tracker-v0.4.8` (FrozenTear authorized 2026-09-04)

> **ARCHIVED.** Runbook for `stat-tracker-v0.4.8`, which is tagged and released. Do not follow these steps for a new release; see `.github/workflows/stat-tracker-release.yml`.

Operator runbook; it is not the GitHub Release body. FrozenTear authorized
**merge + tag only if CI is fully green**: bump PR, merge when CI is green,
annotated tag, and `git push origin stat-tracker-v0.4.8`. Do not merge or
tag if this bump PR is not fully green.

Proposed tag: **`stat-tracker-v0.4.8`**
Trigger: push of that tag runs `.github/workflows/stat-tracker-release.yml`
(builds daemon + Iced `stat-tracker-gui`, packages the tarball, creates the
GitHub Release).

This ships the feature PR already on `main`:

- #78 In-app Update now + Wayland Copy for the install curl (preflight
  then bootstrap with pinned `STAT_TRACKER_TAG`; clear blocked reasons;
  Wayland prefers `wl-copy`, toast if wl-clipboard is missing)

Settings Maps-level polish (0.4.7), Maps-grammar Seasons grid (0.4.6),
Settings/Maps/Games polish (0.4.5), Companion overlay hotkey (0.4.4),
desktop-launcher absolute Exec (0.4.3), optional-tray (0.4.2), and
OpenSSL packaging (0.4.1) are unchanged. Daemon OCR / capture / sync /
store schema are unchanged.

Prefer **merge the release PR to `main`, then tag that merge commit**.
That keeps `CARGO_PKG_VERSION` on `main` aligned with the tag. Same
pattern as v0.4.7 (`docs/notes/stat-tracker-v0.4.7-tag.md`).

## 0. Confirm

- [x] FrozenTear has said **yes** to tagging `stat-tracker-v0.4.8`
- [x] FrozenTear has said **yes** to merging the release PR into `main`
- [ ] Release PR is against `main` and CI is green
- [ ] `git ls-remote --tags origin 'stat-tracker-v0.4.8'` is empty

## 1. Merge the release PR

Merge via GitHub when CI is green. Match #77 / #78: a merge
commit (`Merge pull request #N from FrozenTear/<branch>`), not squash/rebase.

```sh
git fetch origin main
git log -1 --oneline origin/main
# expect the merge commit of the v0.4.8 bump PR
```

## 2. Tag that commit

From a throwaway clone or worktree — do not move HEAD in the shared checkout.

```sh
git fetch origin main
SHA="$(git rev-parse origin/main)"
git show -s --oneline "$SHA"

# Annotated tag on origin/main. Do not push until this looks right.
git tag -a stat-tracker-v0.4.8 "$SHA" -m "Stat Tracker v0.4.8"
git show --no-patch stat-tracker-v0.4.8
```

Check that the tagged tree has `crates/stat-tracker` **0.4.8**:

```sh
git show stat-tracker-v0.4.8:crates/stat-tracker/Cargo.toml | head -6
# version = "0.4.8"
```

If `stat-tracker-v0.4.8` already exists locally or on `origin`, **stop**.
Do not force-push or retag.

## 3. Push the tag (triggers artifacts)

```sh
git push origin stat-tracker-v0.4.8
```

Watch:

- Actions: https://github.com/FrozenTear/scuffed-crew/actions/workflows/stat-tracker-release.yml
- Release: https://github.com/FrozenTear/scuffed-crew/releases/tag/stat-tracker-v0.4.8

The job injects `SST_RELEASE_VERSION=0.4.8` so
`scuffed-stat-tracker --version` is `scuffed-stat-tracker 0.4.8`.

Release notes are `crates/stat-tracker/CHANGELOG.md` section `## 0.4.8`, then
the usual git-log since the previous `stat-tracker-v*` tag (0.4.7), then
install requirements.

## 4. Laptop install test (AerynOS / FrozenTear)

After the GitHub Release has the tarball:

```sh
STAT_TRACKER_TAG=stat-tracker-v0.4.8 \
  bash -c 'curl -fsSL https://raw.githubusercontent.com/FrozenTear/scuffed-crew/main/crates/stat-tracker/dist/bootstrap.sh | bash'
scuffed-stat-tracker --version   # expect: scuffed-stat-tracker 0.4.8
# Settings: Update now (preflight then pinned-tag bootstrap); Copy command
# prefers wl-copy on Wayland; toast if wl-clipboard is missing.
```

## Do not

- Do **not** use **workflow_dispatch** if you want the production tag name.
  Dispatch publishes a **draft** release tagged `stat-tracker-manual-<sha>`
  and can mint that tag itself (`--target`).
- Do **not** `gh release create` by hand — the workflow owns the tarball,
  sha256, and notes.
- Do **not** push `stat-tracker-v0.4.8` onto a commit that is not on `main`
  after the merge.
- Do **not** force-push or move the tag if the name already exists.
- Do **not** merge or tag unless this bump PR's CI is fully green.

## If the tag was pushed by mistake

Human-only (agent-protocol §5): delete a published tag / GitHub Release only
with an explicit current instruction from FrozenTear. Do not improvise.
