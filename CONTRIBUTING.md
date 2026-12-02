# Developing SDS Site Generator

These instructions are for changing the generator. To write documentation with
it, follow [Installation](docs-site/content/guides/start/installation.md).

## Prerequisites

- Stable Rust 1.89 or newer.
- The Node.js version in [`.nvmrc`](.nvmrc) and npm 12.2.1.
- A native compiler/linker: Xcode Command Line Tools on macOS, a C toolchain
  such as GCC on Linux, or Visual Studio C++ Build Tools and the Windows SDK
  for MSVC Rust on Windows.

Development supports macOS, Linux, and Windows on x64 or ARM64. The first
install/build needs network access unless dependencies are cached.

From the repository root:

```sh
npm ci
npm run dev
```

Preview at the printed address. Refresh after content edits; stop and restart
the command after changing Rust source.

## Commands

| Command | Purpose |
| --- | --- |
| `npm run dev` | Build the generator, then preview and watch the documentation site |
| `npm run build` | Build the generator and generate `docs-site/dist/` |
| `npm run check` | Build the generator and strictly validate the documentation site |
| `npm test` | Build the generator, then run Rust and package tests |
| `npm run build:generator` | Build and stage the current platform's executable |
| `npm run test:generator` | Run Rust tests |
| `npm run test:package` | Run packaging, launcher, and release tests without rebuilding |
| `npm run check:release` | Validate the complete six-platform release bundle |

Unqualified commands target the documentation site or core tests. Specialized
commands use `verb:target`.

Run the Rust checks before opening a pull request:

```sh
cargo fmt --all -- --check
cargo clippy --all-targets --locked -- -D warnings
cargo test --all-targets --locked
```

One compatibility test requires an external source checkout and is ignored by
default; see its `SITE_GENERATOR_COMPAT_SOURCE` diagnostic.

### Rust discovery

`build:generator` and `test:generator` find Cargo on `PATH`, in the standard
Cargo directory, or in an installed rustup toolchain. Without Rust proxies,
they use rustup's configured default or a single installed stable toolchain.
They configure subprocess paths without changing your shell.

Custom `CARGO_HOME`, `RUSTUP_HOME`, and `RUSTUP_TOOLCHAIN` settings are supported.
Missing or ambiguous installations produce setup instructions; the commands do
not install Rust. Expose nonstandard installations through `PATH` or those
settings.

Builds stage `target/release/` for the current Node.js platform and architecture.
Custom Cargo output directories and cross-compilation targets are not supported
by the npm build command.

## Browser and asset checks

Build the debug executable used by component checks, then install the tools and
Chromium:

```sh
cargo build --locked
npm ci --prefix tools
npm exec --prefix tools -- playwright install chromium
```

Run checks with `npm --prefix tools run <command>`:

| Command | Purpose |
| --- | --- |
| `build:highlight` | Rebuild bundled syntax highlighting |
| `test:search` | Test search queries |
| `test:search-ui` | Test search interaction in a browser |
| `test:components` | Test generated components, layout, and keyboard interaction |
| `test:highlight` | Test syntax highlighting |
| `audit:site` | Audit a served starter site's functionality and quality scores |
| `audit:cert` | Audit the retained CERT documentation site |

Component checks and the CERT browser audit manage their own static servers.
Search UI and site audits need a built starter site served over HTTP, using its
configured deployment prefix. `SITE_URL` defaults to
`http://127.0.0.1:4173/demo/`.
Use `CHROME_PATH` to select the Chromium executable for Lighthouse. See
[the check workflow](.github/workflows/check.yml) for the complete CI setup and
[the CERT audit guide](docs-site/content/guides/maintenance/importing.md#audit-the-cert-import)
for reference-build requirements.

CI requires the functional browser checks. Lighthouse accessibility, best
practices, and SEO must score 100 in every measurement. Performance is advisory:
a median below 95 across three measurements per route emits an Actions warning
but does not block publication. Reports are retained for review.

## Bundled assets

SDS Lite is pinned and bundled locally. Do not patch vendored code: fix it
upstream, then update the complete verified release bundle using the
[provenance and update instructions](vendor/sds-lite/PROVENANCE.md).

## CI and releases

CI runs native checks on six OS/architecture combinations, builds the
documentation through npm, verifies Rust discovery without Cargo on `PATH`,
and tests the staged packages. Browser checks run separately.
Portable distribution checks extract the tested release archives and exercise
Node-free launchers and offline vendoring on the supported native runners.
Windows checks use the system `tar.exe` explicitly because Git Bash's GNU tar
does not support ZIP archives.

Local builds stage only the current platform. Packaging requires all six
binaries; `npm pack` automatically runs `check:release` through `prepack`.
Package tests do not rebuild binaries, preserving the artifacts tested by CI.

The native `vendor` command validates checksums and the complete portable
manifest before installing or replacing a project-local bundle. Its focused
Rust tests cover offline formats, invalid archives, replacement safeguards,
and rollback. Local development versions may not have published portable assets;
use `vendor --archive` with a locally assembled archive and `SHA256SUMS`, or
select a published version with `--version`.

Releases use reviewed release PRs. Stable releases deploy the documentation to
Pages; ordinary pushes do not. Follow [RELEASING.md](RELEASING.md) for
preparation, publication, and recovery.
