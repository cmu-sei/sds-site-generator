# Standalone SDS site generator

Platform-specific archives contain one native executable. Portable bundles
include executables for macOS, Linux, and Windows on x64 and ARM64, plus
launchers that select the correct executable. No Node.js, npm, Rust, or
installation is required.

Extract the `.tar.gz` or `.zip` archive into a directory you control.
On macOS and Linux, use an extractor that preserves executable permissions
(for example `tar -xzf archive.tar.gz` or `unzip archive.zip`).
Keep the entire extracted portable directory together; its launcher selects
the sibling native binary.

## macOS and Linux

```sh
./sds-site-generator --version
./sds-site-generator new "my docs" --name "My documentation" --url https://example.org/docs/
./sds-site-generator check "my docs" --strict
./sds-site-generator build "my docs"
./sds-site-generator preview "my docs"
```

## Windows

From Command Prompt, use `sds-site-generator.exe` for a platform-specific archive
or `sds-site-generator.cmd` for a portable bundle instead of
`./sds-site-generator` in the commands above. From PowerShell, prefix the command
with `.\`, for example `.\sds-site-generator.exe --version` or
`.\sds-site-generator.cmd --version`. Quote paths containing spaces.

Run the command with `--help` or `<command> --help` for more options.
Build output is written to the site's `dist` directory. Preview serves the
site locally; stop it with Ctrl+C. Errors return the native command's exit code.

For complete instructions, see
[Installation](https://github.com/cmu-sei/sds-site-generator/blob/main/docs-site/content/guides/start/installation.md)
and [Getting started](https://github.com/cmu-sei/sds-site-generator/blob/main/docs-site/content/guides/start/getting-started.md).

## Portable bundle files

`VERSION` identifies the bundled release. `.site-generator-portable.json`
records its version and SHA-256 hashes of every other bundled file.
Commit the hidden manifest and `.gitattributes`, which disables Git
line-ending conversion so checkout preserves the bundle's exact bytes.

Release `SHA256SUMS` verifies both platform-specific and portable archives.
The included license files apply to the generator and its bundled assets.
