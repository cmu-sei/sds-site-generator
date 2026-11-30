mod build_workspace;
mod config;
mod content;
mod markup;
mod preview;
mod render;
mod search;

use anyhow::{Context, Result, ensure};
use build_workspace::BuildWorkspace;
use config::Config;
use content::Site;
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};

pub use content::Diagnostic;
pub use preview::preview;

pub struct CheckReport {
    pub pages: usize,
    pub warnings: Vec<Diagnostic>,
}

pub struct BuildReport {
    pub pages: usize,
    pub output: PathBuf,
    pub placeholder_url: bool,
    pub warnings: Vec<Diagnostic>,
}

pub fn create(directory: &Path, name: &str, url: &str) -> Result<()> {
    let existing = match fs::symlink_metadata(directory) {
        Ok(_) => {
            ensure!(
                directory.is_dir(),
                "{} is not a directory.",
                directory.display()
            );
            true
        }
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => false,
        Err(error) => return Err(error).context("Inspect site directory"),
    };
    if existing {
        let mut collisions = Vec::new();
        for name in ["site.toml", "content", "public", "README.md", ".gitignore"] {
            let path = directory.join(name);
            match fs::symlink_metadata(&path) {
                Ok(_) => collisions.push(name),
                Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
                Err(error) => {
                    return Err(error).with_context(|| format!("Inspect {}", path.display()));
                }
            }
        }
        ensure!(
            collisions.is_empty(),
            "Cannot create a site in {}: already exists: {}. No files were changed; move conflicting entries or choose another directory.",
            directory.display(),
            collisions.join(", ")
        );
    }
    let config = Config::new(name, url)?;
    let parent = directory
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    fs::create_dir_all(parent)?;
    let temporary = tempfile::tempdir_in(if existing { directory } else { parent })?;
    let staging = temporary.path().join("site");
    fs::create_dir(&staging)?;
    fs::create_dir(staging.join("content"))?;
    fs::create_dir(staging.join("content/guides"))?;
    fs::create_dir(staging.join("public"))?;
    fs::write(staging.join("site.toml"), toml::to_string_pretty(&config)?)?;
    fs::write(
        staging.join("content/index.md"),
        include_str!("../starter/index.md"),
    )?;
    fs::write(
        staging.join("content/guides/index.md"),
        include_str!("../starter/guides.md"),
    )?;
    fs::write(
        staging.join("content/guides/publishing.md"),
        include_str!("../starter/publishing.md"),
    )?;
    fs::write(
        staging.join(".gitignore"),
        "/dist/\n/.tmp*/\n/.site-generator-build-*/\n/.site-generator.lock\n",
    )?;
    fs::write(
        staging.join("README.md"),
        include_str!("../starter/README.md"),
    )?;
    check(&staging)?;
    if existing {
        publish_starter(&staging, directory, |file, bytes| file.write_all(bytes))?;
    } else {
        fs::rename(staging, directory)?;
    }
    Ok(())
}

fn publish_starter(
    staging: &Path,
    directory: &Path,
    mut write: impl FnMut(&mut fs::File, &[u8]) -> std::io::Result<()>,
) -> Result<()> {
    let mut created = Vec::new();
    let result: Result<()> = (|| {
        for name in ["content", "content/guides", "public"] {
            let path = directory.join(name);
            fs::create_dir(&path).with_context(|| format!("Create {}", path.display()))?;
            created.push((path, true));
        }
        for source in content::files(staging)? {
            let path = directory.join(source.strip_prefix(staging)?);
            let bytes = fs::read(&source)?;
            let mut file = fs::OpenOptions::new()
                .write(true)
                .create_new(true)
                .open(&path)
                .with_context(|| format!("Create {}", path.display()))?;
            created.push((path.clone(), false));
            write(&mut file, &bytes).with_context(|| format!("Write {}", path.display()))?;
        }
        Ok(())
    })();
    if let Err(mut error) = result {
        for (path, is_directory) in created.into_iter().rev() {
            let cleanup = if is_directory {
                fs::remove_dir(&path)
            } else {
                fs::remove_file(&path)
            };
            if let Err(cleanup_error) = cleanup {
                error = error.context(format!(
                    "Could not roll back {}: {cleanup_error}",
                    path.display()
                ));
            }
        }
        return Err(error);
    }
    Ok(())
}

pub fn check(directory: &Path) -> Result<CheckReport> {
    let site = Site::load(directory)?;
    Ok(CheckReport {
        pages: site.pages.len(),
        warnings: site.diagnostics,
    })
}

pub fn build(directory: &Path) -> Result<BuildReport> {
    let root = directory
        .canonicalize()
        .with_context(|| format!("Open {}", directory.display()))?;
    let mut workspace = BuildWorkspace::new(&root)?;
    let result = write_build(&root, &mut workspace);
    workspace.finish(result)
}

fn write_build(root: &Path, workspace: &mut BuildWorkspace) -> Result<BuildReport> {
    let mut site = Site::load(root)?;
    site.diagnostics.extend_from_slice(workspace.warnings());
    let output = root.join("dist");
    let staging = workspace.staging();
    render::write(&site, staging)?;
    search::write(&site, staging)?;
    for (relative, asset) in &site.assets {
        let destination = staging.join(relative);
        ensure!(
            !destination.exists(),
            "Public asset {} conflicts with generated output.",
            relative.display()
        );
        if let Some(parent) = destination.parent() {
            fs::create_dir_all(parent)?;
        }

        if let Some(bytes) = &asset.bytes {
            fs::write(destination, bytes)?;
        } else {
            fs::copy(&asset.source, destination)?;
        }
    }
    fs::write(
        staging.join("_site/diagnostics.json"),
        serde_json::to_vec_pretty(&site.diagnostics)?,
    )?;
    for path in content::files(staging)? {
        if matches!(
            path.extension().and_then(|s| s.to_str()),
            Some("html" | "css" | "js" | "json" | "xml" | "svg" | "txt")
        ) {
            let mut encoder =
                flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::default());
            encoder.write_all(&fs::read(&path)?)?;
            let compressed = encoder.finish()?;
            let destination = path.with_file_name(format!(
                "{}.gz",
                path.file_name()
                    .context("Output file has no name.")?
                    .to_string_lossy()
            ));
            ensure!(
                !destination.exists(),
                "Precompressed output {} conflicts with an authored public file.",
                destination.display()
            );
            fs::write(destination, compressed)?;
        }
    }
    workspace.publish()?;
    Ok(BuildReport {
        pages: site.pages.len(),
        output,
        placeholder_url: site.config.url.host_str() == Some("example.com"),
        warnings: site.diagnostics,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn starter_publication_rolls_back_partial_writes() {
        let temporary = tempfile::tempdir().unwrap();
        let staging = temporary.path().join("starter");
        create(&staging, "Starter", "https://example.org/").unwrap();
        let destination = temporary.path().join("project");
        fs::create_dir(&destination).unwrap();
        fs::write(destination.join("package.json"), "{}").unwrap();
        let mut writes = 0;

        let error = publish_starter(&staging, &destination, |file, bytes| {
            writes += 1;
            if writes == 3 {
                file.write_all(&bytes[..1])?;
                return Err(std::io::Error::other("simulated write failure"));
            }
            file.write_all(bytes)
        })
        .unwrap_err();

        assert!(format!("{error:#}").contains("simulated write failure"));
        assert_eq!(fs::read_dir(&destination).unwrap().count(), 1);
        assert_eq!(
            fs::read_to_string(destination.join("package.json")).unwrap(),
            "{}"
        );
    }

    #[test]
    fn starter_publication_preserves_late_collisions_and_reports_failed_cleanup() {
        for obstruct_cleanup in [false, true] {
            let temporary = tempfile::tempdir().unwrap();
            let staging = temporary.path().join("starter");
            create(&staging, "Starter", "https://example.org/").unwrap();
            let destination = temporary.path().join("project");
            fs::create_dir(&destination).unwrap();

            let error = publish_starter(&staging, &destination, |file, bytes| {
                file.write_all(bytes)?;
                fs::write(destination.join("README.md"), "concurrent file")?;
                if obstruct_cleanup {
                    fs::write(destination.join("public/keep"), "concurrent asset")?;
                }
                Ok(())
            })
            .unwrap_err();

            let diagnostic = format!("{error:#}");
            assert!(diagnostic.contains("README.md"), "{diagnostic}");
            assert_eq!(
                fs::read_to_string(destination.join("README.md")).unwrap(),
                "concurrent file"
            );
            assert!(!destination.join(".gitignore").exists());
            assert!(!destination.join("content").exists());
            if obstruct_cleanup {
                assert!(diagnostic.contains("Could not roll back"), "{diagnostic}");
                assert_eq!(
                    fs::read_to_string(destination.join("public/keep")).unwrap(),
                    "concurrent asset"
                );
            } else {
                assert_eq!(fs::read_dir(&destination).unwrap().count(), 1);
            }
        }
    }
}
