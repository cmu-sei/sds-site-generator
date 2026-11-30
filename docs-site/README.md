# Documentation site

The end-user guide, maintained example site, and this repository's GitHub Pages site.

Install the [development prerequisites](../CONTRIBUTING.md#prerequisites),
then run from the repository root:

```sh
npm ci
npm run check
npm run build
npm run dev
```

Preview at the printed `/sds-site-generator/` address; save and refresh after
edits. Stop preview before running a separate build. To reuse the guide, copy it
without `dist/` and edit `site.toml`, or use `new` for a smaller starter.

Reproduce the Pages output with a deployment URL applied to a temporary copy:

```sh
npm ci --ignore-scripts
npm run build:generator
node scripts/package.mjs pages https://your-org.github.io/your-repository/
```

Only the contents of `pages-dist/` are deployed. See
[the publishing guide](content/guides/publishing/deployment.md) for author-facing instructions.

Production Pages deploys the latest published stable generator release, not
every push to `main`. See [the maintainer release guide](../RELEASING.md) for
release preparation, automatic deployment, and manual deployment retries.
