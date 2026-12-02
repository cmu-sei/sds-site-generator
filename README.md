# SDS Site Generator

Build a static documentation website from Markdown, images, and downloads,
with the [SDS Lite interface](https://github.com/cmu-sei/sds-lite),
navigation, and browser search.

The standalone executable needs no Node.js, npm, Rust, account, or external
search service. An optional npm package bundles the same executable.

## Get started

1. [Install the generator](docs-site/content/guides/start/installation.md):
   choose a standalone download, a
   [vendored portable bundle](docs-site/content/guides/start/installation.md#project-local-portable-bundle),
   or project-local npm setup.
2. [Create and preview your site](docs-site/content/guides/start/getting-started.md).
3. [Write content](docs-site/content/guides/authoring/index.md), then
   [build and deploy](docs-site/content/guides/publishing/deployment.md).

## Guides

- [Commands](docs-site/content/guides/start/getting-started.md#daily-commands)
  and [site configuration](docs-site/content/guides/start/configuration.md).
- [Markdown, links, code examples, and assets](docs-site/content/guides/authoring/index.md).
- [Team workflows and CI](docs-site/content/guides/publishing/team-workflows.md).
- [Imports and troubleshooting](docs-site/content/guides/maintenance/importing.md).
- [Stable URLs and migrations](docs-site/content/guides/maintenance/url-migrations.md).

The `new` command creates a small starter. The
[documentation site](docs-site/README.md) is the full guide and maintained
example.

## Develop the generator

Install the prerequisites in the [contributor guide](CONTRIBUTING.md), then:

```sh
npm ci
npm run dev
```

See the [development commands and checks](CONTRIBUTING.md#commands) and
[release process](RELEASING.md).

## License

[SEI Design System license](LICENSE). Bundled third-party software retains
its own terms. See [licensing and publication rights](docs-site/content/guides/publishing/licensing.md)
for software terms and rights to authored content.
