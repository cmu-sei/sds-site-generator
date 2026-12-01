---
order: 1
---
# Installation

The standalone executable needs no Node.js, npm, Rust, or account.

## Choose your download

Download `SHA256SUMS` and your platform's archive from
[GitHub Releases](https://github.com/cmu-sei/sds-site-generator/releases).

| Operating system | Processor | Archive name |
| --- | --- | --- |
| macOS | Apple silicon (ARM64) | `sds-site-generator-darwin-arm64-vVERSION.tar.gz` |
| macOS | Intel (x64) | `sds-site-generator-darwin-x64-vVERSION.tar.gz` |
| Linux | ARM64 | `sds-site-generator-linux-arm64-vVERSION.tar.gz` |
| Linux | x64 | `sds-site-generator-linux-x64-vVERSION.tar.gz` |
| Windows | ARM64 | `sds-site-generator-win32-arm64-vVERSION.zip` |
| Windows | x64 | `sds-site-generator-win32-x64-vVERSION.zip` |

`VERSION` stands for the release number, such as `0.1.0`. On macOS/Linux,
`uname -m` commonly reports `arm64`/`aarch64` for ARM64 or `x86_64` for x64.
On Windows, check **Settings > System > About > System type**.

Before extracting, verify the checksum; replace `ARCHIVE` with your filename:

- macOS: `shasum -a 256 ARCHIVE`
- Linux: `sha256sum ARCHIVE`
- PowerShell: `Get-FileHash ARCHIVE -Algorithm SHA256`

Compare it with the archive's entry in `SHA256SUMS`. Do not run the executable
if the checksums differ.

## macOS and Linux

Extract the archive, open a terminal there, and verify the executable:

::code-block
```sh
chmod u+x ./sds-site-generator
./sds-site-generator --version
```
::

Install for your user account:

::code-block
```sh
mkdir -p "$HOME/.local/bin"
cp ./sds-site-generator "$HOME/.local/bin/sds-site-generator"
export PATH="$HOME/.local/bin:$PATH"
sds-site-generator --version
```
::

Add the same `export PATH` line to your shell's startup file, such as
`.zprofile` for login zsh or `.bashrc` for interactive bash. Open a new terminal
and run `sds-site-generator --version`, or use the executable's full path.

## Windows PowerShell

Use **Extract All** to unpack the ZIP into `$HOME\Tools\sds-site-generator`,
then run:

::code-block
```powershell
cd "$HOME\Tools\sds-site-generator"
.\sds-site-generator.exe --version
```
::

To run it anywhere, open **Edit environment variables for your account** in
Windows Settings. Add the executable's folder to your user **Path**, open a new
PowerShell window, and run `sds-site-generator --version`.

You can instead use a full path with PowerShell's call operator:
`& "$HOME\Tools\sds-site-generator\sds-site-generator.exe" --version`.

## Verify and create a site

Verify installation:

::code-block
```sh
sds-site-generator --version
sds-site-generator --help
```
::

Continue to [Create your first site](getting-started.md). In PowerShell, put
multiline `sh` examples on one line instead of using backslash continuations.

## Project-local portable bundle

Keep the generator in your project without a package manager. The portable
bundle contains all six supported platform executables, launchers that select
the correct executable, version information, and licenses. Contributors need
no Node.js, npm, Rust, account, or network access to run the installed bundle.

### Install with the generator

First obtain a standalone executable using the instructions above. From your
project directory, run:

::code-block
```sh
sds-site-generator vendor tools/site-generator
./tools/site-generator/sds-site-generator --version
./tools/site-generator/sds-site-generator preview .
```
::

On Windows, use the command launcher:

::code-block
```powershell
sds-site-generator vendor tools/site-generator
.\tools\site-generator\sds-site-generator.cmd --version
.\tools\site-generator\sds-site-generator.cmd preview .
```
::

The `vendor` command requires an explicit target directory; it has no default
directory and does not install into the current directory when omitted.
It defaults to the **running generator's exact version**, not the latest
release. It downloads that version's portable `.tar.gz` and
`SHA256SUMS` from this repository's GitHub Release over HTTPS, verifies the
archive checksum, and validates every bundled file before installing. Choose
another published release with `--version VERSION` (without a leading `v`).
Stable and `beta.N` versions are supported. The chosen release must include
portable assets; older releases may not.

The target must not already exist. Use a dedicated subdirectory, not your
project root. The command stages files beside the target and does not change
your site, PATH, npm manifests, or shell configuration. It creates parent
directories and a persistent `.site-generator-vendor.lock` in the parent to
coordinate installations; ignore that lock in version control.

Commit the **entire installed directory**, including hidden
`.site-generator-portable.json` and `.gitattributes`, all six executables, and
licenses. The bundled Git attributes disable line-ending conversion so
checkouts preserve the exact bytes required for safe replacement, including
with `core.autocrlf=true`. Keep these attributes unchanged. Record Unix
executable permissions in Git. For a bundle in `tools/site-generator`, ignore
`/tools/.site-generator-vendor.lock`, not the installed directory.

### Manual or offline installation

Download either portable asset and `SHA256SUMS` from the same
[GitHub Release](https://github.com/cmu-sei/sds-site-generator/releases):

- `sds-site-generator-portable-vVERSION.tar.gz`: recommended for macOS/Linux.
- `sds-site-generator-portable-vVERSION.zip`: convenient for Windows.

For manual installation, verify the archive using the checksum instructions
above, then extract **all** contents into a dedicated project directory.
The launchers live at the archive root; keep the adjacent `native/` directory.
On Unix, preserve executable permissions or run `chmod u+x` on the shell
launcher and the four macOS/Linux executables if your extraction tool loses
them. The Windows launcher requires no PowerShell execution-policy changes.

To install without network access using the generator, transfer an approved
archive and `SHA256SUMS` to the machine, then run:

::code-block
```sh
sds-site-generator vendor tools/site-generator --version VERSION --archive /approved/sds-site-generator-portable-vVERSION.tar.gz
```
::

Both archive formats are supported by `--archive`, regardless of the host.
Keep the original versioned archive filename. Checksums default to the
archive's sibling `SHA256SUMS`; use `--checksum-file PATH` to select another
approved checksum file. This mode performs no network requests. Checksums
detect corruption, not a compromised source: obtain both files through your
organization's approved process.

Archive metadata, entry counts, and extracted sizes are bounded. The complete
gzip stream is checked for truncation and corruption before installation.
Portable tarballs must contain one gzip member with no trailing data; appended
bytes and additional gzip members are rejected before installation or replacement.
Use the published portable assets without repacking: GNU long-name/link records,
PAX path/size overrides, and ZIP64 central directories or split ZIP archives
are unsupported.
Ordinary tar timestamps and extended attributes are ignored.

### Upgrade or replace

Review the release notes and use a **separate standalone executable**, outside
the directory being replaced:

::code-block
```sh
sds-site-generator vendor tools/site-generator --version VERSION --replace
```
::

`--replace` accepts only a complete, unmodified portable installation with its
ownership manifest. It refuses unrelated directories, extra or changed files,
missing files, and symbolic links. Keep project-specific scripts outside the
bundle. If validation fails, move the old directory aside manually and install
into a new directory; do not remove files you have not inspected.

The replacement is validated before the old directory moves. A failed
publication attempts to restore the previous installation. If restoration or
backup cleanup fails, the error reports where the previous files are preserved.
Forced termination between directory moves can leave a
`.site-generator-vendor-*` directory beside the target: inspect its `previous/`
backup before retrying or cleaning it up. Do not run builds or previews from a
bundle while replacing it, especially on Windows.

After upgrading, run the project checks, preview, and build, then commit the
complete bundle replacement. All contributors and CI use the same pinned
version. Bundling six executables increases repository size; use a
platform-specific standalone download instead if cross-platform portability is
unnecessary.

## Optional npm installation

Install Node.js 22.19+ and
[authenticate to GitHub Packages](https://docs.github.com/en/packages/working-with-a-github-packages-registry/working-with-the-npm-registry#authenticating-to-github-packages),
even for public packages. Use a personal access token (classic) with
`read:packages` and package access; never commit it.

::code-block
```sh
npm config set @cmu-sei:registry https://npm.pkg.github.com
npm login --scope=@cmu-sei --auth-type=legacy --registry=https://npm.pkg.github.com
```
::

Choose a project-local installation below for shared sites, or install globally
to use the command anywhere:

::code-block
```sh
npm install --global @cmu-sei/sds-site-generator
sds-site-generator --version
```
::

Installing the package does not create a site. Follow the shared-project steps
below, or [create a site](getting-started.md#create-your-site) with the global
executable.

### Shared npm project

After configuring the registry and authenticating above, initialize an npm
project and install the generator locally. No global installation is required:

::code-block
```sh
mkdir my-docs
cd my-docs
npm init -y
npm pkg set private=true --json
npm install --save-dev --save-exact @cmu-sei/sds-site-generator
npx sds-site-generator new . --name "My documentation" --url "https://example.org/docs/"
npm pkg set "scripts.dev=sds-site-generator preview ." "scripts.check=sds-site-generator check . --strict" "scripts.build=sds-site-generator build ."
npm run dev
```
::

Add `/node_modules/` to the generated `.gitignore` before committing; the
generated rules cover build files, not npm dependencies.
`--save-exact` pins the installed version in `package.json`. Open the printed
preview address, including the publishing URL's subdirectory and trailing slash
(`http://127.0.0.1:4173/docs/` in this example).

For an existing npm project, skip `mkdir`, `cd`, and `npm init`; install the
dependency and run `npx sds-site-generator new .` in your project directory.
See [scaffolding an existing directory](getting-started.md#scaffolding-an-existing-directory)
for collision handling and recovery.

Contributors authenticate and run
`npm ci --ignore-scripts`, then `npm run dev`, `npm run check`, or `npm run build`.
See [Team workflows](../publishing/team-workflows.md#what-belongs-in-the-repository)
for files to commit and ignore.

## Build from source

Install stable Rust 1.89 or newer and a native compiler/linker: Xcode Command
Line Tools on macOS, a C toolchain on Linux, or Visual Studio C++ Build Tools
and the Windows SDK for MSVC Rust on Windows. From a local source checkout:

::code-block
```sh
cargo build --release --locked
```
::

The executable is `target/release/sds-site-generator` on macOS/Linux or
`target\release\sds-site-generator.exe` on Windows. Use its full path or
install it using the platform instructions above.

## Installation problems

| Symptom | Check |
| --- | --- |
| Download or package not found | Use the linked GitHub Releases page for archives; for npm, configure the `@cmu-sei` registry and authenticate to GitHub Packages |
| Command not found / not recognized | Try the executable's full path; add its folder, not the executable itself, to PATH and open a new terminal |
| Permission denied on macOS/Linux | Check file permissions and that the filesystem permits execution |
| Wrong executable format / incompatible application | Download the correct operating-system and architecture archive |
| `vendor` download fails | Check the requested exact version and that its GitHub Release includes portable assets, or use `--archive` and approved checksums |
| `vendor --replace` refuses the target | Use a separate bootstrap executable; preserve and inspect modified, incomplete, or unrelated target directories |
| OS blocks an unsigned download | Verify the source and follow your organization's approval process |
| npm returns an authentication or permission error | Check the scope registry, GitHub Packages authentication, and package access |

If installation still fails, collect the details listed in
[Getting help](../maintenance/importing.md#getting-help).
