use anyhow::{Context, Result, bail, ensure};
use serde::Deserialize;
use sha2::{Digest, Sha256};
use std::cell::Cell;
use std::collections::{BTreeMap, BTreeSet};
use std::fs::{self, File, OpenOptions, TryLockError};
use std::io::{self, BufRead, BufReader, Read, Seek, SeekFrom};
use std::path::Path;
use std::time::Duration;

const MARKER: &str = ".site-generator-portable.json";
const MAX_ARCHIVE: u64 = 1024 * 1024 * 1024;
const MAX_FILE: u64 = 512 * 1024 * 1024;
const MAX_UNPACKED: u64 = 2 * MAX_ARCHIVE;
const MAX_METADATA: u64 = 64 * 1024;
const MAX_ENTRIES: usize = 32;
const RELEASES: &str = "https://github.com/cmu-sei/sds-site-generator/releases/download";

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Manifest {
    format: u32,
    version: String,
    files: BTreeMap<String, String>,
}

pub(super) fn install(
    directory: &Path,
    version: &str,
    archive: Option<&Path>,
    checksum_file: Option<&Path>,
    replace: bool,
) -> Result<()> {
    validate_version(version)?;
    let name = directory
        .file_name()
        .context("Choose a dedicated vendor directory, not . or a filesystem root.")?;
    let parent = directory
        .parent()
        .filter(|path| !path.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    fs::create_dir_all(parent).context("Create vendor parent directory")?;
    let parent = parent
        .canonicalize()
        .context("Resolve vendor parent directory")?;
    let destination = parent.join(name);
    let _lock = lock(&parent)?;
    let existing = inspect_destination(&destination, replace)?;
    if existing {
        check_not_running(&destination)?;
    }
    let temporary = tempfile::Builder::new()
        .prefix(".site-generator-vendor-")
        .tempdir_in(&parent)?;
    let result = (|| {
        let downloaded = temporary
            .path()
            .join(format!("sds-site-generator-portable-v{version}.tar.gz"));
        let (source, sums) = if let Some(archive) = archive {
            let sums = checksum_file
                .map(Path::to_path_buf)
                .unwrap_or_else(|| archive.with_file_name("SHA256SUMS"));
            (archive.to_path_buf(), read_small(&sums)?)
        } else {
            let agent: ureq::Agent = ureq::Agent::config_builder()
                .timeout_global(Some(Duration::from_secs(120)))
                .https_only(true)
                .build()
                .into();
            let base = format!("{RELEASES}/v{version}");
            let sums = temporary.path().join("SHA256SUMS");
            download(&agent, &format!("{base}/SHA256SUMS"), &sums, MAX_METADATA)?;
            let filename = downloaded.file_name().unwrap().to_string_lossy();
            download(
                &agent,
                &format!("{base}/{filename}"),
                &downloaded,
                MAX_ARCHIVE,
            )?;
            (downloaded, read_small(&sums)?)
        };
        let filename = source
            .file_name()
            .and_then(|value| value.to_str())
            .context("Archive filename must be UTF-8.")?;
        ensure!(
            filename == format!("sds-site-generator-portable-v{version}.tar.gz")
                || filename == format!("sds-site-generator-portable-v{version}.zip"),
            "Expected a portable archive named sds-site-generator-portable-v{version}.tar.gz or .zip."
        );
        let expected = checksum(&sums, filename)?;
        let mut archive = File::open(&source)
            .with_context(|| format!("Open portable archive {}", source.display()))?;
        ensure!(
            archive.metadata()?.len() <= MAX_ARCHIVE,
            "Portable archive exceeds the size limit."
        );
        ensure!(
            digest(&mut archive)? == expected,
            "Checksum mismatch for {}. No installation files were changed.",
            source.display()
        );
        // Verify and extract from the same open file, not a replaceable pathname.
        archive.seek(SeekFrom::Start(0))?;
        let staging = temporary.path().join("bundle");
        fs::create_dir(&staging)?;
        extract(archive, filename.ends_with(".zip"), &staging)?;
        validate_bundle(&staging, Some(version))?;
        set_executable_modes(&staging)?;
        publish(
            &staging,
            &destination,
            &temporary.path().join("previous"),
            existing,
        )?;
        Ok(())
    })();
    // Preserve a backup if rollback failed, including on Windows with open executables.
    if temporary.path().join("previous").exists() {
        let recovery = temporary.keep();
        return result.with_context(|| {
            format!(
                "The previous installation is preserved at {}.",
                recovery.join("previous").display()
            )
        });
    }
    let cleanup = temporary
        .close()
        .context("Clean up vendor staging directory");
    match (result, cleanup) {
        (Ok(()), Ok(())) => Ok(()),
        (Err(error), Ok(())) | (Ok(()), Err(error)) => Err(error),
        (Err(error), Err(cleanup)) => Err(error.context(format!("{cleanup:#}"))),
    }
}

fn check_not_running(destination: &Path) -> Result<()> {
    let destination = destination
        .canonicalize()
        .context("Resolve the existing vendor directory")?;
    let executable = std::env::current_exe()
        .context("Locate the running generator")?
        .canonicalize()
        .context("Resolve the running generator")?;
    ensure!(
        !executable.starts_with(destination),
        "Cannot replace the directory containing the running generator. Run vendor using a separate standalone executable."
    );
    Ok(())
}

fn validate_version(version: &str) -> Result<()> {
    let (base, beta) = match version.split_once("-beta.") {
        Some((base, beta)) => (base, Some(beta)),
        None => (version, None),
    };
    let number = |part: &str| {
        !part.is_empty()
            && part.bytes().all(|byte| byte.is_ascii_digit())
            && (part.len() == 1 || !part.starts_with('0'))
            && part.parse::<u64>().is_ok()
    };
    ensure!(
        base.split('.').count() == 3
            && base.split('.').all(number)
            && beta.is_none_or(|value| number(value) && value != "0"),
        "Invalid release version: {version}. Use a version such as 0.6.0 or 0.6.0-beta.1, without v."
    );
    Ok(())
}

fn lock(parent: &Path) -> Result<File> {
    let path = parent.join(".site-generator-vendor.lock");
    if let Some(metadata) = metadata(&path)? {
        ensure!(
            metadata.is_file(),
            "Vendor lock must be a regular file, not a symbolic link."
        );
    }
    let file = OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .open(path)?;
    match file.try_lock() {
        Ok(()) => {}
        Err(TryLockError::WouldBlock) => bail!(
            "Another vendor command is using {}. Retry after it finishes.",
            parent.display()
        ),
        Err(TryLockError::Error(error)) => return Err(error).context("Lock vendor directory"),
    }
    Ok(file)
}

fn metadata(path: &Path) -> Result<Option<fs::Metadata>> {
    match fs::symlink_metadata(path) {
        Ok(value) => Ok(Some(value)),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(error) => Err(error).with_context(|| format!("Inspect {}", path.display())),
    }
}

fn inspect_destination(directory: &Path, replace: bool) -> Result<bool> {
    let Some(metadata) = metadata(directory)? else {
        return Ok(false);
    };
    ensure!(
        replace,
        "{} already exists. Use --replace only for a complete portable installation.",
        directory.display()
    );
    ensure!(
        metadata.is_dir(),
        "Refusing to replace a file or symbolic link: {}.",
        directory.display()
    );
    validate_bundle(directory, None)
        .context("Refusing to replace an unrecognized, modified, or incomplete portable directory. Move it aside manually; no files were changed.")?;
    Ok(true)
}

fn download(agent: &ureq::Agent, url: &str, path: &Path, limit: u64) -> Result<()> {
    let mut response = agent.get(url).header("User-Agent", "sds-site-generator").call()
        .with_context(|| format!("Download {url}. Use --archive with an approved local portable archive for offline installation."))?;
    let mut file = File::create(path)?;
    let length = io::copy(
        &mut response.body_mut().as_reader().take(limit + 1),
        &mut file,
    )
    .with_context(|| format!("Read download {url}"))?;
    ensure!(length <= limit, "Download exceeds the size limit: {url}");
    Ok(())
}

fn read_small(path: &Path) -> Result<String> {
    let mut text = String::new();
    File::open(path)
        .with_context(|| format!("Open {}", path.display()))?
        .take(MAX_METADATA + 1)
        .read_to_string(&mut text)?;
    ensure!(
        text.len() as u64 <= MAX_METADATA,
        "Metadata file is too large: {}",
        path.display()
    );
    Ok(text)
}

fn checksum(sums: &str, filename: &str) -> Result<String> {
    let mut selected = None;
    for line in sums.lines() {
        if let Some((hash, name)) = line.split_once("  ")
            && name == filename
        {
            ensure!(
                selected.is_none() && valid_hash(hash),
                "Invalid or duplicate checksum for {filename}."
            );
            selected = Some(hash.to_owned());
        }
    }
    selected.with_context(|| format!("SHA256SUMS has no checksum for {filename}."))
}

fn valid_hash(value: &str) -> bool {
    value.len() == 64
        && value
            .bytes()
            .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
}

fn digest(reader: &mut impl Read) -> Result<String> {
    let mut hash = Sha256::new();
    io::copy(reader, &mut hash)?;
    Ok(format!("{:x}", hash.finalize()))
}

fn expected_files() -> BTreeSet<String> {
    let mut files: BTreeSet<String> = [
        ".gitattributes",
        "sds-site-generator",
        "sds-site-generator.cmd",
        "VERSION",
        "README.md",
        "LICENSE",
        "SDS-Lite-LICENSE.txt",
        "Lucide-LICENSE.txt",
        "highlight-LICENSE.txt",
    ]
    .into_iter()
    .map(String::from)
    .collect();
    for platform in ["darwin", "linux", "win32"] {
        for arch in ["arm64", "x64"] {
            let extension = if platform == "win32" { ".exe" } else { "" };
            files.insert(format!(
                "native/{platform}-{arch}/sds-site-generator{extension}"
            ));
        }
    }
    files
}

fn allowed_directory(name: &str) -> bool {
    name == "native"
        || expected_files().iter().any(|file| {
            file.rsplit_once('/')
                .is_some_and(|(parent, _)| parent == name)
        })
}

fn entry_name(name: &str, directory: bool) -> Result<&str> {
    let name = name.strip_prefix("./").unwrap_or(name);
    let name = if directory {
        name.strip_suffix('/').unwrap_or(name)
    } else {
        name
    };
    ensure!(
        (directory && allowed_directory(name))
            || (!directory && (name == MARKER || expected_files().contains(name))),
        "Unexpected or unsafe portable archive entry: {name:?}."
    );
    Ok(name)
}

fn validate_pax(mut bytes: &[u8]) -> Result<()> {
    while !bytes.is_empty() {
        let separator = bytes
            .iter()
            .position(|byte| *byte == b' ')
            .context("Invalid portable tar metadata record")?;
        let length: usize = std::str::from_utf8(&bytes[..separator])?.parse()?;
        ensure!(
            length > separator + 1 && length <= bytes.len() && bytes[length - 1] == b'\n',
            "Invalid portable tar metadata length."
        );
        let record = &bytes[separator + 1..length - 1];
        let equals = record
            .iter()
            .position(|byte| *byte == b'=')
            .context("Invalid portable tar metadata field")?;
        let key = std::str::from_utf8(&record[..equals])?;
        ensure!(
            matches!(
                key,
                "mtime"
                    | "atime"
                    | "ctime"
                    | "uid"
                    | "gid"
                    | "uname"
                    | "gname"
                    | "LIBARCHIVE.creationtime"
            ) || key.starts_with("SCHILY.xattr.")
                || key.starts_with("LIBARCHIVE.xattr."),
            "Unsupported portable tar metadata key: {key}."
        );
        bytes = &bytes[length..];
    }
    Ok(())
}

struct ZipMetadataGuard<'a> {
    file: File,
    budget: &'a Cell<Option<u64>>,
}

impl Read for ZipMetadataGuard<'_> {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        if let Some(budget) = self.budget.get() {
            if budget == 0 && !buffer.is_empty() {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidData,
                    "Portable ZIP metadata exceeds the read limit.",
                ));
            }
            let length = buffer.len().min(budget as usize);
            let read = self.file.read(&mut buffer[..length])?;
            self.budget.set(Some(budget - read as u64));
            Ok(read)
        } else {
            self.file.read(buffer)
        }
    }
}

impl Seek for ZipMetadataGuard<'_> {
    fn seek(&mut self, position: SeekFrom) -> io::Result<u64> {
        let position = self.file.seek(position)?;
        if self.budget.get().is_some() {
            // zip retries older EOCD candidates. Check each before it can allocate from its counts.
            let mut header = [0; 22];
            let result = self.file.read_exact(&mut header);
            self.file.seek(SeekFrom::Start(position))?;
            if let Err(error) = &result
                && error.kind() != io::ErrorKind::UnexpectedEof
            {
                return Err(result.unwrap_err());
            }
            if &header[..4] == b"PK\x05\x06" {
                let short =
                    |offset| u16::from_le_bytes(header[offset..offset + 2].try_into().unwrap());
                let long = |offset| {
                    u32::from_le_bytes(header[offset..offset + 4].try_into().unwrap()) as u64
                };
                if result.is_err()
                    || short(4) != 0
                    || short(6) != 0
                    || short(8) != short(10)
                    || short(10) as usize > MAX_ENTRIES
                    || long(12) > MAX_METADATA
                    || long(16) + long(12) != position
                {
                    return Err(io::Error::new(
                        io::ErrorKind::InvalidData,
                        "Invalid or oversized portable ZIP metadata; ZIP64 and split archives are unsupported.",
                    ));
                }
            }
        }
        Ok(position)
    }
}

fn extract(file: File, zip: bool, staging: &Path) -> Result<()> {
    let mut seen = BTreeSet::new();
    let mut total = 0;
    let mut write_entry =
        |name: &str, directory: bool, size: u64, reader: &mut dyn Read| -> Result<()> {
            let name = entry_name(name, directory)?;
            ensure!(
                seen.insert(name.to_owned()),
                "Duplicate archive entry: {name}."
            );
            let path = staging.join(name);
            if directory {
                ensure!(
                    size == 0,
                    "Portable directory entry has a nonzero size: {name}."
                );
                fs::create_dir_all(path)?;
            } else {
                let limit = if name == MARKER || name == "VERSION" {
                    MAX_METADATA
                } else {
                    MAX_FILE
                };
                total += size;
                ensure!(
                    size <= limit && total <= MAX_UNPACKED,
                    "Portable archive exceeds extraction size limits."
                );
                if let Some(parent) = path.parent() {
                    fs::create_dir_all(parent)?;
                }
                let mut output = OpenOptions::new().write(true).create_new(true).open(path)?;
                let length = io::copy(&mut reader.take(limit + 1), &mut output)?;
                ensure!(length == size, "Incorrect archive entry size: {name}.");
            }
            Ok(())
        };
    if zip {
        let budget = Cell::new(Some(4 * MAX_METADATA));
        let mut archive = zip::ZipArchive::new(ZipMetadataGuard {
            file,
            budget: &budget,
        })
        .context("Read portable ZIP")?;
        budget.set(None);
        ensure!(
            archive.len() <= MAX_ENTRIES,
            "Too many portable archive entries."
        );
        for index in 0..archive.len() {
            let mut entry = archive.by_index(index)?;
            let kind = entry.unix_mode().unwrap_or(0) & 0o170000;
            let directory = entry.is_dir();
            ensure!(
                kind == 0 || kind == if directory { 0o040000 } else { 0o100000 },
                "Portable ZIP contains a link or special file."
            );
            let name = entry.name().to_owned();
            let size = entry.size();
            write_entry(&name, directory, size, &mut entry)?;
        }
    } else {
        // Bound eager header parsing and retain read-ahead bytes for the final EOF check.
        let mut gzip = flate2::bufread::GzDecoder::new(BufReader::new(file.take(MAX_METADATA)));
        ensure!(
            gzip.header().is_some(),
            "Invalid or oversized portable gzip header."
        );
        let remaining = MAX_ARCHIVE - MAX_METADATA + gzip.get_ref().get_ref().limit();
        gzip.get_mut().get_mut().set_limit(remaining);
        let max_headers = 2 * MAX_ENTRIES;
        let stream_limit = MAX_UNPACKED + MAX_METADATA + max_headers as u64 * 1024 + 1024;
        let mut archive = tar::Archive::new(gzip.take(stream_limit));
        let mut metadata_size = 0;
        let mut entries = 0;
        // Raw iteration exposes extension headers before tar allocates or expands their bodies.
        for (index, entry) in archive.entries()?.raw(true).enumerate() {
            ensure!(index < max_headers, "Too many portable tar headers.");
            let mut entry = entry?;
            let kind = entry.header().entry_type();
            if kind.is_pax_local_extensions() || kind.is_pax_global_extensions() {
                let size = entry.size();
                metadata_size += size.min(MAX_METADATA + 1);
                ensure!(
                    metadata_size <= MAX_METADATA,
                    "Portable tar metadata exceeds the size limit."
                );
                let mut bytes = Vec::new();
                entry.read_to_end(&mut bytes)?;
                ensure!(
                    bytes.len() as u64 == size,
                    "Truncated portable tar metadata."
                );
                // Preserve bsdtar timestamp/xattr compatibility without applying path or size overrides.
                validate_pax(&bytes)?;
                continue;
            }
            entries += 1;
            ensure!(entries <= MAX_ENTRIES, "Too many portable archive entries.");
            ensure!(
                kind.is_file() || kind.is_dir(),
                "Portable tar contains a link or special file."
            );
            let name = std::str::from_utf8(&entry.path_bytes())?.to_owned();
            let size = entry.size();
            write_entry(&name, kind.is_dir(), size, &mut entry)?;
        }
        // Tar stops at its terminator before gzip necessarily validates its trailer.
        let mut stream = archive.into_inner();
        io::copy(&mut stream, &mut io::sink()).context("Validate portable gzip stream")?;
        ensure!(
            stream.limit() > 0,
            "Portable tar exceeds the decompressed stream size limit."
        );
        let mut compressed = stream.into_inner().into_inner();
        ensure!(
            compressed.fill_buf()?.is_empty(),
            "Portable gzip contains trailing data or additional members, which are unsupported."
        );
    }
    Ok(())
}

fn validate_bundle(directory: &Path, version: Option<&str>) -> Result<()> {
    let mut actual = BTreeSet::new();
    fn visit(root: &Path, directory: &Path, files: &mut BTreeSet<String>) -> Result<()> {
        for entry in fs::read_dir(directory)? {
            let entry = entry?;
            let path = entry.path();
            let name = path
                .strip_prefix(root)?
                .components()
                .map(|component| {
                    component
                        .as_os_str()
                        .to_str()
                        .context("Non-UTF-8 vendor path")
                })
                .collect::<Result<Vec<_>>>()?
                .join("/");
            let kind = entry.file_type()?;
            ensure!(
                kind.is_file() || kind.is_dir(),
                "Portable directory contains a link or special file: {name}."
            );
            entry_name(&name, kind.is_dir())?;
            if kind.is_dir() {
                visit(root, &path, files)?;
            } else {
                files.insert(name);
            }
        }
        Ok(())
    }
    visit(directory, directory, &mut actual)?;
    let expected = expected_files();
    let mut with_marker = expected.clone();
    with_marker.insert(MARKER.to_owned());
    ensure!(
        actual == with_marker,
        "Portable directory has missing or unexpected files."
    );
    let manifest: Manifest = serde_json::from_str(&read_small(&directory.join(MARKER))?)
        .context("Read portable ownership manifest")?;
    validate_version(&manifest.version)?;
    ensure!(
        manifest.format == 1 && version.is_none_or(|version| manifest.version == version),
        "Portable manifest format or version does not match."
    );
    ensure!(
        manifest.files.keys().cloned().collect::<BTreeSet<_>>() == expected,
        "Portable manifest has missing or unexpected files."
    );
    ensure!(
        read_small(&directory.join("VERSION"))? == format!("{}\n", manifest.version),
        "Portable VERSION does not match its manifest."
    );
    for (name, hash) in manifest.files {
        ensure!(
            valid_hash(&hash),
            "Invalid portable manifest checksum: {name}."
        );
        let mut file = File::open(directory.join(&name))?;
        let size = file.metadata()?.len();
        ensure!(
            size > 0 && size <= MAX_FILE && digest(&mut file)? == hash,
            "Portable file is empty, oversized, or has a checksum mismatch: {name}."
        );
    }
    Ok(())
}

fn set_executable_modes(directory: &Path) -> Result<()> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        for name in expected_files() {
            if name == "sds-site-generator"
                || (name.starts_with("native/") && !name.ends_with(".exe"))
            {
                fs::set_permissions(directory.join(name), fs::Permissions::from_mode(0o755))?;
            }
        }
    }
    #[cfg(not(unix))]
    let _ = directory;
    Ok(())
}

fn publish(staging: &Path, destination: &Path, backup: &Path, existing: bool) -> Result<()> {
    publish_using(staging, destination, backup, existing, |from, to| {
        fs::rename(from, to)
    })
}

fn publish_using(
    staging: &Path,
    destination: &Path,
    backup: &Path,
    existing: bool,
    mut rename: impl FnMut(&Path, &Path) -> io::Result<()>,
) -> Result<()> {
    // Recheck ownership immediately before moving the old installation.
    ensure!(
        inspect_destination(destination, existing)? == existing,
        "Vendor destination changed during installation."
    );
    if existing {
        rename(destination, backup).context("Move previous portable installation aside")?;
    }
    if let Err(error) = rename(staging, destination) {
        if existing {
            rename(backup, destination).with_context(|| {
                format!(
                    "Installation failed: {error}. Restoring the previous installation also failed"
                )
            })?;
        }
        return Err(error).context("Publish portable installation");
    }
    if existing {
        fs::remove_dir_all(backup)
            .context("Installed the new bundle, but could not remove the previous installation")?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{Cursor, Write};

    fn temporary() -> tempfile::TempDir {
        tempfile::tempdir_in(std::env::current_dir().unwrap()).unwrap()
    }

    fn tar_entry(writer: &mut impl Write, name: &str, kind: u8, size: u64, body: &[u8]) {
        let mut header = tar::Header::new_gnu();
        header.set_path(name).unwrap();
        header.set_entry_type(tar::EntryType::new(kind));
        header.set_size(size);
        header.set_mode(0o755);
        header.set_cksum();
        writer.write_all(header.as_bytes()).unwrap();
        writer.write_all(body).unwrap();
        if body.len() as u64 == size {
            writer
                .write_all(&vec![0; (512 - body.len() % 512) % 512])
                .unwrap();
        }
    }

    #[test]
    fn replacement_refuses_the_running_directory_and_case_aliases() {
        let executable = std::env::current_exe().unwrap();
        let directory = executable.parent().unwrap();
        assert!(check_not_running(directory).is_err());
        assert!(check_not_running(&directory.canonicalize().unwrap()).is_err());
        let uppercase = directory.with_file_name(
            directory
                .file_name()
                .unwrap()
                .to_str()
                .unwrap()
                .to_uppercase(),
        );
        if uppercase.exists()
            && uppercase.canonicalize().unwrap() == directory.canonicalize().unwrap()
        {
            assert!(
                check_not_running(&uppercase).is_err(),
                "A case alias must not bypass the running-generator safeguard"
            );
        }
        assert!(check_not_running(temporary().path()).is_ok());
    }

    #[test]
    fn extraction_rejects_tar_metadata_before_reading_its_payload() {
        let temporary = temporary();
        for kind in *b"LKxg" {
            for truncated in [false, true] {
                let path = temporary.path().join("metadata.tar.gz");
                let mut writer = flate2::write::GzEncoder::new(
                    File::create(&path).unwrap(),
                    flate2::Compression::default(),
                );
                let body = if kind == b'x' || kind == b'g' {
                    b"16 path=VERSION\n".as_slice()
                } else {
                    b"VERSION\0".as_slice()
                };
                tar_entry(
                    &mut writer,
                    "././@LongLink",
                    kind,
                    if truncated {
                        MAX_METADATA + 1
                    } else {
                        body.len() as u64
                    },
                    if truncated { &[] } else { body },
                );
                if !truncated {
                    tar_entry(&mut writer, "VERSION", b'0', 6, b"1.0.0\n");
                    writer.write_all(&[0; 1024]).unwrap();
                }
                writer.finish().unwrap();
                let staging = tempfile::tempdir_in(temporary.path()).unwrap();
                let error = extract(File::open(&path).unwrap(), false, staging.path())
                    .expect_err("Metadata must be rejected before expansion");
                let expected = if kind == b'x' || kind == b'g' {
                    if truncated {
                        "Portable tar metadata exceeds"
                    } else {
                        "Unsupported portable tar metadata key"
                    }
                } else {
                    "Portable tar contains a link or special file"
                };
                assert!(format!("{error:#}").contains(expected), "{kind}: {error:#}");
                assert_eq!(fs::read_dir(staging.path()).unwrap().count(), 0);
            }
        }
    }

    #[test]
    fn extraction_bounds_pax_metadata_totals_and_rejects_truncated_bodies() {
        let temporary = temporary();
        for truncated in [false, true] {
            let path = temporary.path().join("pax.tar.gz");
            let mut writer = flate2::write::GzEncoder::new(
                File::create(&path).unwrap(),
                flate2::Compression::default(),
            );
            let body = if truncated {
                b"11 mtime=0\n".to_vec()
            } else {
                b"11 mtime=0\n".repeat(3000)
            };
            tar_entry(
                &mut writer,
                "PaxHeaders/metadata",
                b'x',
                body.len() as u64 + u64::from(truncated),
                &body,
            );
            if !truncated {
                tar_entry(&mut writer, "VERSION", b'0', 6, b"1.0.0\n");
                tar_entry(
                    &mut writer,
                    "PaxHeaders/metadata",
                    b'x',
                    body.len() as u64,
                    &body,
                );
                tar_entry(&mut writer, "README.md", b'0', 1, b"x");
                writer.write_all(&[0; 1024]).unwrap();
            }
            writer.finish().unwrap();
            let staging = tempfile::tempdir_in(temporary.path()).unwrap();
            let error = extract(File::open(&path).unwrap(), false, staging.path()).unwrap_err();
            let expected = if truncated {
                "Truncated portable tar metadata"
            } else {
                "Portable tar metadata exceeds the size limit"
            };
            assert!(format!("{error:#}").contains(expected), "{error:#}");
        }
    }

    #[test]
    fn extraction_rejects_tar_directory_payloads_before_skipping_them() {
        let temporary = temporary();
        for truncated in [false, true] {
            let path = temporary.path().join("directory.tar.gz");
            let mut writer = flate2::write::GzEncoder::new(
                File::create(&path).unwrap(),
                flate2::Compression::default(),
            );
            tar_entry(
                &mut writer,
                "native/",
                b'5',
                if truncated { MAX_UNPACKED + 1 } else { 1 },
                if truncated { &[] } else { b"x" },
            );
            writer.finish().unwrap();
            let staging = tempfile::tempdir_in(temporary.path()).unwrap();
            let error = extract(File::open(&path).unwrap(), false, staging.path())
                .expect_err("Directory entries must not contain data");
            assert!(
                format!("{error:#}").contains("Portable directory entry has a nonzero size"),
                "{error:#}"
            );
            assert_eq!(fs::read_dir(staging.path()).unwrap().count(), 0);
        }
    }

    #[test]
    fn extraction_bounds_gzip_filenames_and_comments_before_decoding_tar() {
        let temporary = temporary();
        for field in 0..3 {
            for oversized in [false, true] {
                let path = temporary.path().join("header.tar.gz");
                let length = if !oversized {
                    16
                } else if field == 2 {
                    MAX_METADATA as usize / 2
                } else {
                    MAX_METADATA as usize + 1
                };
                let text = vec![b'x'; length];
                let builder = match field {
                    0 => flate2::GzBuilder::new().filename(text),
                    1 => flate2::GzBuilder::new().comment(text),
                    _ => flate2::GzBuilder::new()
                        .filename(text.clone())
                        .comment(text),
                };
                let mut writer =
                    builder.write(File::create(&path).unwrap(), flate2::Compression::default());
                writer.write_all(&[0; 1024]).unwrap();
                writer.finish().unwrap();
                let staging = tempfile::tempdir_in(temporary.path()).unwrap();
                let result = extract(File::open(&path).unwrap(), false, staging.path());
                if oversized {
                    assert!(
                        format!("{:#}", result.expect_err("Gzip metadata must be bounded"))
                            .contains("Invalid or oversized portable gzip header")
                    );
                } else {
                    result.unwrap();
                }
            }
        }
    }

    #[test]
    fn extraction_rejects_zip_metadata_before_loading_the_central_directory() {
        let temporary = temporary();
        let original = temporary.path().join("original.zip");
        let mut writer = zip::ZipWriter::new(File::create(&original).unwrap());
        writer
            .start_file("VERSION", zip::write::SimpleFileOptions::default())
            .unwrap();
        writer.write_all(b"1.0.0\n").unwrap();
        writer.finish().unwrap();
        let original = fs::read(&original).unwrap();
        for (count, directory_size) in [
            (Some((MAX_ENTRIES + 1) as u16), None),
            (Some(u16::MAX), None),
            (None, Some((MAX_METADATA + 1) as u32)),
        ] {
            let mut bytes = original.clone();
            let end = bytes.len() - 22;
            assert_eq!(&bytes[end..end + 4], b"PK\x05\x06");
            if let Some(count) = count {
                bytes[end + 8..end + 10].copy_from_slice(&count.to_le_bytes());
                bytes[end + 10..end + 12].copy_from_slice(&count.to_le_bytes());
            }
            if let Some(size) = directory_size {
                bytes[end + 12..end + 16].copy_from_slice(&size.to_le_bytes());
            }
            let path = temporary.path().join("oversized.zip");
            fs::write(&path, bytes).unwrap();
            let staging = tempfile::tempdir_in(temporary.path()).unwrap();
            let error = extract(File::open(&path).unwrap(), true, staging.path()).unwrap_err();
            assert!(
                format!("{error:#}").contains("Invalid or oversized portable ZIP metadata"),
                "{error:#}"
            );
            assert_eq!(fs::read_dir(staging.path()).unwrap().count(), 0);
        }
        let mut bytes = original.clone();
        let end = bytes.len() - 22;
        bytes[end + 8..end + 12].fill(0xff);
        let mut extra_footer = original[end..].to_vec();
        extra_footer[8..10].copy_from_slice(&2u16.to_le_bytes());
        extra_footer[10..12].copy_from_slice(&2u16.to_le_bytes());
        let size = u32::from_le_bytes(extra_footer[12..16].try_into().unwrap()) + 22;
        extra_footer[12..16].copy_from_slice(&size.to_le_bytes());
        bytes.extend(extra_footer);
        let path = temporary.path().join("fallback.zip");
        fs::write(&path, bytes).unwrap();
        let staging = tempfile::tempdir_in(temporary.path()).unwrap();
        let error = extract(File::open(path).unwrap(), true, staging.path()).unwrap_err();
        assert!(
            format!("{error:#}").contains("Invalid or oversized portable ZIP metadata"),
            "{error:#}"
        );
    }

    #[test]
    fn extraction_rejects_payloads_in_zip_directory_entries() {
        let temporary = temporary();
        let path = temporary.path().join("directory.zip");
        let mut writer = zip::ZipWriter::new(File::create(&path).unwrap());
        writer
            .start_file("native/", zip::write::SimpleFileOptions::default())
            .unwrap();
        writer.write_all(b"x").unwrap();
        writer.finish().unwrap();
        let mut bytes = fs::read(&path).unwrap();
        let central = bytes
            .windows(4)
            .position(|bytes| bytes == b"PK\x01\x02")
            .unwrap();
        bytes[central + 38..central + 42].copy_from_slice(&(0o040755u32 << 16).to_le_bytes());
        fs::write(&path, bytes).unwrap();
        let staging = tempfile::tempdir_in(temporary.path()).unwrap();
        let error = extract(File::open(&path).unwrap(), true, staging.path()).unwrap_err();
        assert!(
            format!("{error:#}").contains("Portable directory entry has a nonzero size"),
            "{error:#}"
        );
        assert_eq!(fs::read_dir(staging.path()).unwrap().count(), 0);
    }

    #[test]
    fn system_tar_portable_bundle_extracts() {
        let temporary = temporary();
        let source = temporary.path().join("source");
        bundle(&source, "1.0.0");
        let archive = temporary.path().join("system.tar.gz");
        let mut files = expected_files();
        files.insert(MARKER.to_owned());
        let status = std::process::Command::new("tar")
            .env("COPYFILE_DISABLE", "1")
            .args(["-czf"])
            .arg(&archive)
            .args(["-C"])
            .arg(&source)
            .args(files)
            .status()
            .unwrap();
        assert!(status.success());
        let staging = temporary.path().join("staging");
        fs::create_dir(&staging).unwrap();
        extract(File::open(archive).unwrap(), false, &staging).unwrap();
        validate_bundle(&staging, Some("1.0.0")).unwrap();
    }

    #[test]
    #[cfg(unix)]
    fn system_zip_portable_bundle_extracts() {
        let temporary = temporary();
        let source = temporary.path().join("source");
        bundle(&source, "1.0.0");
        let archive = temporary.path().join("system.zip");
        let mut files = expected_files();
        files.insert(MARKER.to_owned());
        let status = std::process::Command::new("zip")
            .current_dir(&source)
            .args(["-q", "-X"])
            .arg(&archive)
            .args(files)
            .status()
            .unwrap();
        assert!(status.success());
        let staging = temporary.path().join("staging");
        fs::create_dir(&staging).unwrap();
        extract(File::open(archive).unwrap(), true, &staging).unwrap();
        validate_bundle(&staging, Some("1.0.0")).unwrap();
    }

    fn bundle(directory: &Path, version: &str) {
        fs::create_dir_all(directory).unwrap();
        let files: BTreeMap<_, _> = expected_files()
            .into_iter()
            .map(|name| {
                let path = directory.join(&name);
                fs::create_dir_all(path.parent().unwrap()).unwrap();
                let data = if name == "VERSION" {
                    format!("{version}\n")
                } else {
                    format!("fixture {name}\n")
                };
                fs::write(&path, data).unwrap();
                (name, digest(&mut File::open(path).unwrap()).unwrap())
            })
            .collect();
        fs::write(
            directory.join(MARKER),
            serde_json::to_vec(&serde_json::json!({
                "format": 1, "version": version, "files": files,
            }))
            .unwrap(),
        )
        .unwrap();
    }

    fn archive(root: &Path, version: &str, zip: bool) -> std::path::PathBuf {
        let source = root.join(format!("source-{version}"));
        bundle(&source, version);
        let archive = root.join(format!(
            "sds-site-generator-portable-v{version}.{}",
            if zip { "zip" } else { "tar.gz" }
        ));
        let file = File::create(&archive).unwrap();
        let mut files = expected_files();
        files.insert(MARKER.to_owned());
        if zip {
            let mut writer = zip::ZipWriter::new(file);
            for name in files {
                writer
                    .start_file(&name, zip::write::SimpleFileOptions::default())
                    .unwrap();
                writer
                    .write_all(&fs::read(source.join(name)).unwrap())
                    .unwrap();
            }
            writer.finish().unwrap();
        } else {
            let mut writer = tar::Builder::new(flate2::write::GzEncoder::new(
                file,
                flate2::Compression::default(),
            ));
            for name in files {
                writer
                    .append_path_with_name(source.join(&name), name)
                    .unwrap();
            }
            writer.into_inner().unwrap().finish().unwrap();
        }
        write_checksum(&archive);
        archive
    }

    fn write_checksum(archive: &Path) {
        let hash = digest(&mut File::open(archive).unwrap()).unwrap();
        fs::write(
            archive.with_file_name("SHA256SUMS"),
            format!(
                "{hash}  {}\n",
                archive.file_name().unwrap().to_str().unwrap()
            ),
        )
        .unwrap();
    }

    #[test]
    fn offline_formats_install_and_replace_pinned_bundles() {
        for zip in [false, true] {
            let temporary = tempfile::tempdir().unwrap();
            let archive = archive(temporary.path(), "1.2.3-beta.1", zip);
            let destination = temporary.path().join("tools with spaces/generator");
            let checksum_file = temporary.path().join("approved-checksums.txt");
            fs::rename(temporary.path().join("SHA256SUMS"), &checksum_file).unwrap();
            install(
                &destination,
                "1.2.3-beta.1",
                Some(&archive),
                Some(&checksum_file),
                false,
            )
            .unwrap();
            validate_bundle(&destination, Some("1.2.3-beta.1")).unwrap();
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                assert_eq!(
                    fs::metadata(destination.join("sds-site-generator"))
                        .unwrap()
                        .permissions()
                        .mode()
                        & 0o777,
                    0o755
                );
            }
            let newer = self::archive(temporary.path(), "1.2.3", zip);
            assert!(install(&destination, "1.2.3", Some(&newer), None, false).is_err());
            install(&destination, "1.2.3", Some(&newer), None, true).unwrap();
            validate_bundle(&destination, Some("1.2.3")).unwrap();
        }
    }

    #[test]
    fn incomplete_or_corrupt_gzip_preserves_existing_installation() {
        for missing_bytes in [0, 1, 8] {
            let temporary = temporary();
            let destination = temporary.path().join("generator");
            bundle(&destination, "1.0.0");
            let archive = archive(temporary.path(), "1.1.0", false);
            let mut bytes = fs::read(&archive).unwrap();
            if missing_bytes == 0 {
                let checksum = bytes.len() - 8;
                bytes[checksum] ^= 1;
            } else {
                bytes.truncate(bytes.len() - missing_bytes);
            }
            fs::write(&archive, bytes).unwrap();
            write_checksum(&archive);

            install(&destination, "1.1.0", Some(&archive), None, true)
                .expect_err("The complete gzip stream must be validated before replacement");
            validate_bundle(&destination, Some("1.0.0")).unwrap();
        }
    }

    #[test]
    fn appended_gzip_data_is_rejected_before_publication() {
        let mut extra = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::default());
        extra.write_all(b"unexpected member").unwrap();
        for suffix in [
            b"trailing data".to_vec(),
            vec![0x1f, 0x8b],
            extra.finish().unwrap(),
        ] {
            for replace in [false, true] {
                let temporary = temporary();
                let destination = temporary.path().join("generator");
                if replace {
                    bundle(&destination, "1.0.0");
                }
                let archive = archive(temporary.path(), "1.1.0", false);
                let mut bytes = fs::read(&archive).unwrap();
                bytes.extend_from_slice(&suffix);
                fs::write(&archive, bytes).unwrap();
                write_checksum(&archive);

                let error = install(&destination, "1.1.0", Some(&archive), None, replace)
                    .expect_err("The portable archive must not contain ignored trailing gzip data");
                assert!(format!("{error:#}").contains("trailing"), "{error:#}");
                if replace {
                    validate_bundle(&destination, Some("1.0.0")).unwrap();
                } else {
                    assert!(!destination.exists());
                }
            }
        }
    }

    #[test]
    fn failed_verification_preserves_existing_installation() {
        let temporary = tempfile::tempdir().unwrap();
        let destination = temporary.path().join("generator");
        bundle(&destination, "1.0.0");
        let archive = archive(temporary.path(), "1.1.0", false);
        fs::write(&archive, "tampered").unwrap();
        let error = install(&destination, "1.1.0", Some(&archive), None, true).unwrap_err();
        assert!(format!("{error:#}").contains("Checksum mismatch"));
        validate_bundle(&destination, Some("1.0.0")).unwrap();
        assert_eq!(
            fs::read_dir(temporary.path())
                .unwrap()
                .filter_map(|entry| {
                    let name = entry.unwrap().file_name().to_string_lossy().into_owned();
                    name.starts_with(".site-generator-vendor-").then_some(name)
                })
                .count(),
            0
        );
    }

    #[test]
    fn replacement_refuses_unowned_modified_extra_and_linked_entries() {
        let temporary = tempfile::tempdir().unwrap();
        let destination = temporary.path().join("generator");
        fs::create_dir(&destination).unwrap();
        fs::write(destination.join("important.txt"), "keep").unwrap();
        assert!(inspect_destination(&destination, true).is_err());
        assert_eq!(
            fs::read_to_string(destination.join("important.txt")).unwrap(),
            "keep"
        );
        fs::remove_file(destination.join("important.txt")).unwrap();
        bundle(&destination, "1.0.0");
        fs::write(destination.join("extra.txt"), "keep").unwrap();
        assert!(inspect_destination(&destination, true).is_err());
        fs::remove_file(destination.join("extra.txt")).unwrap();
        fs::write(destination.join("README.md"), "modified").unwrap();
        assert!(inspect_destination(&destination, true).is_err());
        #[cfg(unix)]
        {
            use std::os::unix::fs::symlink;
            let link = temporary.path().join("linked-generator");
            symlink(&destination, &link).unwrap();
            assert!(inspect_destination(&link, true).is_err());
            fs::remove_file(destination.join("README.md")).unwrap();
            symlink(
                temporary.path().join("outside"),
                destination.join("README.md"),
            )
            .unwrap();
            assert!(inspect_destination(&destination, true).is_err());
        }
    }

    #[test]
    #[cfg(unix)]
    fn replacement_refuses_literal_backslash_aliases_without_changing_files() {
        for alias in [
            "native\\linux-x64\\sds-site-generator",
            "native\\linux-x64/sds-site-generator",
        ] {
            let temporary = temporary();
            let destination = temporary.path().join("generator");
            bundle(&destination, "1.0.0");
            let unexpected = destination.join(alias);
            fs::create_dir_all(unexpected.parent().unwrap()).unwrap();
            fs::write(&unexpected, "keep unrelated contents").unwrap();
            let archive = archive(temporary.path(), "1.1.0", false);

            let error = install(&destination, "1.1.0", Some(&archive), None, true).unwrap_err();
            assert!(
                format!("{error:#}").contains("Unexpected or unsafe portable archive entry"),
                "{error:#}"
            );
            assert_eq!(
                fs::read_to_string(&unexpected).unwrap(),
                "keep unrelated contents"
            );
            assert_eq!(
                fs::read_to_string(destination.join("VERSION")).unwrap(),
                "1.0.0\n"
            );
        }
    }

    #[test]
    fn extraction_rejects_traversal_links_duplicates_and_wrong_contents() {
        let temporary = tempfile::tempdir().unwrap();
        for zip in [false, true] {
            for names in [
                vec!["../outside"],
                vec!["/absolute"],
                vec!["native\\linux-x64\\evil"],
                vec!["VERSION", "VERSION"],
            ] {
                let path = temporary.path().join("bad-archive");
                let file = File::create(&path).unwrap();
                if zip {
                    let mut writer = zip::ZipWriter::new(file);
                    for (index, name) in names.into_iter().enumerate() {
                        // ZIP writers themselves reject duplicates, so emit distinct ./ aliases.
                        let name = if name == "VERSION" && index > 0 {
                            "./VERSION"
                        } else {
                            name
                        };
                        writer
                            .start_file(name, zip::write::SimpleFileOptions::default())
                            .unwrap();
                        writer.write_all(b"bad").unwrap();
                    }
                    writer.finish().unwrap();
                } else {
                    let mut writer = tar::Builder::new(flate2::write::GzEncoder::new(
                        file,
                        flate2::Compression::default(),
                    ));
                    for name in names {
                        let mut header = tar::Header::new_gnu();
                        header.set_size(3);
                        header.set_mode(0o644);
                        header.as_mut_bytes()[..name.len()].copy_from_slice(name.as_bytes());
                        header.set_cksum();
                        writer.append(&header, Cursor::new(b"bad")).unwrap();
                    }
                    writer.into_inner().unwrap().finish().unwrap();
                }
                let staging = tempfile::tempdir_in(temporary.path()).unwrap();
                assert!(extract(File::open(&path).unwrap(), zip, staging.path()).is_err());
            }
        }
        let path = temporary.path().join("link.tar.gz");
        let mut writer = tar::Builder::new(flate2::write::GzEncoder::new(
            File::create(&path).unwrap(),
            flate2::Compression::default(),
        ));
        let mut header = tar::Header::new_gnu();
        header.set_entry_type(tar::EntryType::Symlink);
        header.set_size(0);
        header.set_mode(0o777);
        writer
            .append_link(&mut header, "VERSION", "../outside")
            .unwrap();
        writer.into_inner().unwrap().finish().unwrap();
        let staging = tempfile::tempdir_in(temporary.path()).unwrap();
        assert!(extract(File::open(path).unwrap(), false, staging.path()).is_err());
        bundle(staging.path(), "1.0.0");
        fs::write(staging.path().join("VERSION"), "2.0.0\n").unwrap();
        assert!(validate_bundle(staging.path(), Some("1.0.0")).is_err());
        assert!(!temporary.path().join("outside").exists());
    }

    #[test]
    fn publication_rolls_back_and_keeps_backup_if_restore_fails() {
        for fail_restore in [false, true] {
            let temporary = tempfile::tempdir().unwrap();
            let destination = temporary.path().join("generator");
            bundle(&destination, "1.0.0");
            let staging = temporary.path().join("staging");
            bundle(&staging, "2.0.0");
            let backup = temporary.path().join("previous");
            let mut count = 0;
            let result = publish_using(&staging, &destination, &backup, true, |from, to| {
                count += 1;
                if count == 2 || (count == 3 && fail_restore) {
                    Err(io::Error::other("injected rename failure"))
                } else {
                    fs::rename(from, to)
                }
            });
            assert!(result.is_err());
            validate_bundle(
                if fail_restore { &backup } else { &destination },
                Some("1.0.0"),
            )
            .unwrap();
            assert_eq!(backup.exists(), fail_restore);
        }
    }

    #[test]
    fn versions_checksums_and_parallel_installs_fail_explicitly() {
        for version in [
            "v1.0.0",
            "../1.0.0",
            "1.0",
            "1.0.0-beta.0",
            "01.0.0",
            "1.0.0+build",
        ] {
            assert!(validate_version(version).is_err(), "{version}");
        }
        let hash = "a".repeat(64);
        assert!(checksum(&format!("{hash}  bundle\n{hash}  bundle\n"), "bundle").is_err());
        assert!(checksum(&format!("{hash}  other\n"), "bundle").is_err());
        let temporary = tempfile::tempdir().unwrap();
        let _lock = lock(temporary.path()).unwrap();
        assert!(lock(temporary.path()).is_err());
    }

    #[test]
    fn downloads_surface_http_errors_and_enforce_size_limits() {
        let temporary = tempfile::tempdir().unwrap();
        let agent: ureq::Agent = ureq::Agent::config_builder()
            .timeout_global(Some(Duration::from_secs(5)))
            .build()
            .into();
        for (status, limit, success) in [(200, 8, true), (200, 2, false), (404, 8, false)] {
            let server = tiny_http::Server::http("127.0.0.1:0").unwrap();
            let url = format!("http://{}/bundle", server.server_addr());
            let response = std::thread::spawn(move || {
                let request = server
                    .recv_timeout(Duration::from_secs(5))
                    .unwrap()
                    .expect("download request");
                assert_eq!(request.url(), "/bundle");
                request
                    .respond(tiny_http::Response::from_string("archive").with_status_code(status))
                    .unwrap();
            });
            let path = temporary.path().join("download");
            let result = download(&agent, &url, &path, limit);
            assert_eq!(result.is_ok(), success, "{result:?}");
            response.join().unwrap();
            if success {
                assert_eq!(fs::read(path).unwrap(), b"archive");
            }
        }
    }
}
