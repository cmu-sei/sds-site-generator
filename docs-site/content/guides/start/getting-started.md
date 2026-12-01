---
order: 2
navigation:
  title: Create your first site
---
# Getting started

Create a site and preview your first edit.

## Get the generator

Follow [Installation](installation.md) for standalone or npm setup.

## Create your site

With a standalone or globally installed executable:

::code-block
```sh
sds-site-generator new my-docs --name "My documentation" --url "https://example.org/docs/"
cd my-docs
sds-site-generator preview .
```
::

`new` creates `site.toml`, starter pages in `content/`, `public/`, a README,
and ignore rules. Omit the directory to create the starter in the current
directory instead. For project-local npm use, follow the
[shared npm project steps](installation.md#shared-npm-project) instead.

Open the printed address: `http://127.0.0.1:4173/docs/` for this example.
Preview uses the publishing URL's subdirectory. To change the port:

::code-block
```sh
sds-site-generator preview . --port 8080
```
::

Edit `content/index.md`, save, and refresh after a successful rebuild.
Preview watches `content/`, `public/`, and `site.toml`. Stop it with Ctrl+C
before running a separate build.

## Scaffolding an existing directory

Use `sds-site-generator new` to scaffold the current directory, or
`npx sds-site-generator new` with a project-local npm installation.
An explicit `.` works too.
Unrelated files, including npm manifests and dependencies, are preserved.

If `site.toml`, `content/`, `public/`, `README.md`, or `.gitignore` already
exists, including as a symbolic link, the command lists the collisions before
writing files. Nothing is overwritten or merged. Generate a starter in a
separate new directory and selectively copy files or merge ignore rules and
the README when collisions need manual handling.

The starter is validated before installation. If a write fails, the command
attempts to remove its new files and reports any cleanup failures. This is not
crash-atomic: forced termination or a crash can leave a partial starter.
Inspect and move any partial entries before retrying.

## Daily commands

| Command | Result |
| --- | --- |
| `sds-site-generator new [DIRECTORY] --name NAME --url URL` | Create a site without overwriting existing entries; defaults to the current directory |
| `sds-site-generator preview [DIRECTORY] --port 4173` | Build, serve locally, and watch for edits |
| `sds-site-generator check [DIRECTORY]` | Validate without changing files |
| `sds-site-generator check [DIRECTORY] --strict` | Also fail on compatibility warnings |
| `sds-site-generator build [DIRECTORY]` | Generate `dist/` inside the site directory |
| `sds-site-generator vendor DIRECTORY [--version VERSION]` | Install all six platform executables and Node-free launchers; requires an explicit directory and pins this generator's version by default |

Brackets mark optional arguments; omit the brackets when typing. Directories
default to the current directory except for `vendor`, which requires a
directory argument. Quote paths and names with spaces. Errors return a nonzero
exit status. Use `sds-site-generator --help` for command help.

With a project-local npm installation, prefix direct commands with `npx`, or
use `npm run dev`, `npm run check`, and `npm run build` after
[configuring the scripts](installation.md#shared-npm-project).

With a [vendored portable bundle](installation.md#project-local-portable-bundle),
use `./tools/site-generator/sds-site-generator` on macOS/Linux or
`.\tools\site-generator\sds-site-generator.cmd` on Windows in place of
`sds-site-generator`. Its launchers select the bundled executable automatically.
See the installation guide for offline `vendor --archive` installation and
safe `vendor --replace` upgrades.

## Next steps

[Configure your site](configuration.md), [write content](../authoring/index.md),
then [build and deploy](../publishing/deployment.md).
