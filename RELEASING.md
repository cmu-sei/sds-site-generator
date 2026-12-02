# Releasing SDS Site Generator

Releases use the same release-PR model as SDS Lite. Do not edit release versions
locally, push release tags, publish a draft yourself, or run `npm publish`.

## Repository setup

Before the first release:

1. Keep `main` as the default branch. If renaming it, update the branch filters
   in the release workflows.
2. Enable Actions, allow Actions to create pull requests, and permit the
   workflows' declared `GITHUB_TOKEN` permissions. No personal token is needed.
3. Require **Build and test** and normal review on `main`. Allow the bot to push
   `release/*` and `revert-release/*` branches, without bypassing review on `main`.
4. Configure `github-packages-production` and `github-packages-beta`
   environments. Restrict them to the intended release workflow/branches.
   Required reviewers add an optional publication approval; omit them if PR
   review should be the only routine approval.
5. Enable Pages with **GitHub Actions** as the source, and configure its
   `github-pages` environment.
6. If using a repository owner other than `cmu-sei`, update the npm scope,
   repository metadata, and installation links. The npm scope must match the
   repository owner.

The first package publication uses `GITHUB_TOKEN`; for an existing package,
grant this repository Actions access to it. Configure package visibility
separately. Public standalone downloads need a public repository; npm downloads
still require GitHub Packages authentication.

## Check timing

Feature and release PRs run the full **Check** workflow before merging. Pushes
to `main` do not start another check run; require PRs and **Build and test** on
`main` rather than allowing untested direct pushes. Manual checks and checks on
pushes to `hotfix/v*` remain available.

After a release PR merges, **Automatic - Publish Release** runs the full checks
once against the exact merged commit and builds the artifacts it will publish.
There is no separate `main` push check competing with that release build. A
feature PR followed by a release therefore needs three full runs: feature PR,
release PR, and publication build (plus any runs for PR updates).

Browser functionality, accessibility, best practices, and SEO remain release
gates. Lighthouse performance is advisory: a median below 95 emits an Actions
warning and retains the measurement reports, but does not block publication
because shared-runner timing varies.

## Normal release

1. From `main`, run **Release - Create Release PR** in Actions.
2. Choose `stable` or `beta` and a base version, such as `0.2.0`.
   Stable becomes `0.2.0` on npm `latest`; beta automatically becomes the next
   `0.2.0-beta.N` on npm `beta`. The initial `0.1.0` release is supported.
3. Follow the workflow summary to the release PR. Automation synchronizes
   `package.json`, `package-lock.json`, `Cargo.toml`, and `Cargo.lock`, creates
   draft release notes, and explicitly dispatches **Check** for the release
   branch. This does not depend on bot-created PR events triggering CI.
4. Review the version changes and draft notes, wait for **Build and test**,
   and merge normally. Release PRs may change only those four version files;
   merge source, documentation, and workflow changes before preparation.
5. **Automatic - Publish Release** validates the exact merged commit and
   repeats the six-platform and browser checks. Approve an environment
   deployment only if repository settings require it.

Publication verifies checksums, attaches six native archives, the npm tarball,
portable `.tar.gz` and `.zip` bundles, and `SHA256SUMS` to the prepared draft,
publishes the GitHub release/tag at the
merged commit, then publishes the exact tested npm tarball. Stable and beta use
separate npm tags and environments. No native binaries are committed.

Stable publication hands off its immutable commit to **Deploy documentation to
Pages**. Beta releases and ordinary pushes to `main` do not deploy production
documentation. Pages rechecks npm `latest` after any deployment approval, so an
older queued deployment cannot replace a newer release.

Only one release may be in preparation or incompletely published at a time.
This includes orphan drafts and release branches left by failed preparation,
even when the next attempt requests a different version. Discard that partial
preparation before starting another release.
Use a newer base version if development has already advanced past the desired
version. Latest-only hotfix branching is not currently automated; this release
flow publishes reviewed default-branch source.

## Retrying failures

Use **Re-run failed jobs** on the original publication run. Do not rerun
successful build jobs: publication resumes with their retained, tested bundle.
Already-uploaded assets and already-published npm versions must match the exact
tested bytes. Conflicting assets, tags, or npm integrity stop publication rather
than being overwritten. Distribution tags cannot move backward.

GitHub and npm cannot publish atomically. If GitHub publication succeeds but npm
fails, retry publication; do not cancel or delete the published release. If GitHub
refuses automatic tag creation because of workflow-file permission rules, create
the release/tag in the GitHub UI at the exact reviewed merge commit reported by
the run, then rerun the failed job. Never retarget an existing tag.

Build artifacts are retained for seven days. Resolve failed publication before
they expire. If they have expired, do not manufacture a replacement for an
already-published version; investigate recovery before rebuilding.

For a failed Pages handoff or deployment, run **Deploy documentation to Pages**
manually from `main` with the published stable tag. It verifies the tag, package
integrity, checksums, and current npm `latest` before deployment.

If publication reports an integrity mismatch, do not delete or replace the
published version. npm 12 returns `npm view --json` results in a single-element
array; the release scripts accept both that shape and older object responses.
Older scripts can falsely report a mismatch even after successful publication.
Rerunning an old publication uses its original release commit, not fixes on
`main`. If both GitHub and npm publication completed and their package hashes
match, merge the script fix and use the manual Pages deployment above to finish
the documentation handoff. The original failed run remains in Actions history.

## Discarding or cancelling

Run **Recovery - Discard or Cancel Release** from `main`. Enter the exact
prepared version twice to confirm.

- **discard**: for an unmerged release or partial preparation. Closes the release
  PR if present, removes only its draft, and deletes its verified release branch.
- **cancel**: for a merged but completely unpublished release. Pauses publication
  with a `release-cancel-requested` label, stops publication jobs, and acquires
  the publication lock. After rechecking that nothing was published, records a
  permanent `release-cancelled` marker, removes the draft, and opens a reviewed
  revert PR. Merge that recovery PR before preparing a newer release.

Recovery refuses any version with a published GitHub release, tag, or npm
package. It never deletes published versions or rewrites history. Do not remove
the cancellation label: publication checks it again before writes, including
after deployment approval. Repeated recovery runs resume existing recovery PRs.
If creating or reopening a recovery PR succeeds but starting CI fails, rerun
recovery; it restarts the required checks for the existing unmerged PR.
If publication wins a race with cancellation, recovery refuses cleanup and removes
only the temporary request label so the partially published release can resume.

## Local validation

```sh
npm run test:package
```

The release tests exercise version synchronization with LF and CRLF line endings,
channel ordering, release
identity, artifact checksums, publication retries, and cancellation safeguards.
Fixtures model GitHub's distinct PR list/detail responses, paginated run history,
object and array npm responses, and races between cancellation and a run finishing.
The six-platform and browser builds remain required in GitHub Actions.

Portable bundles contain the same tested six binaries as the npm package,
Node-free Unix and Windows launchers, version information, licenses, and a
per-file SHA-256 ownership manifest. CI extracts the release archives and
exercises the portable distribution across all six targets. Do not rebuild
binaries during archive assembly or publication. Both portable assets are
covered by `SHA256SUMS`, exact artifact-set checks, and publication retry
verification.

Historical releases do not need portable assets retroactively. Preparation
accepts the previous exact seven archives (npm plus six platform archives) and
`SHA256SUMS` only when the published tag matches the merged release commit,
the npm publication and channel are complete, and that commit's complete Git
tree contains the three `scripts/{package,platforms,release}.mjs` files but no
`portable/` directory or `src/vendor.rs`. Its checksum list must contain exactly
those seven filenames, in sorted order, with valid SHA-256 entries. Unavailable
or truncated commit trees fail closed. No version-number cutoff is used.
Missing legacy assets, mismatched checksum lists, and partial portable sets block
preparation; a portable-feature commit missing both portable assets cannot
qualify as legacy. This exception is historical only: new builds and publication
still require all nine archives plus `SHA256SUMS`. Published legacy releases
remain immutable and cannot be discarded or cancelled through recovery.

The native `vendor` command fetches the portable `.tar.gz` for an exact release
version, or accepts either format offline with its checksum file. Older releases
without portable assets cannot be vendored through this command. Publishing
portable assets is therefore required for new releases, not an optional
post-publication upload.
