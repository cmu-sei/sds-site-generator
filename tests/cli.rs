use std::fs;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpStream;
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

struct Preview {
    child: Child,
    address: String,
}

impl Drop for Preview {
    fn drop(&mut self) {
        self.child.kill().expect("stop preview child");
        self.child.wait().expect("reap preview child");
    }
}

fn request(address: &str, method: &str, path: &str) -> String {
    let mut stream = TcpStream::connect(address).unwrap();
    stream
        .set_read_timeout(Some(Duration::from_secs(3)))
        .unwrap();
    write!(
        stream,
        "{method} {path} HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n\r\n"
    )
    .unwrap();
    let mut response = String::new();
    stream.read_to_string(&mut response).unwrap();
    response
}

fn encoding_headers(address: &str, encoding: &str) -> String {
    let mut stream = TcpStream::connect(address).unwrap();
    stream
        .set_read_timeout(Some(Duration::from_secs(3)))
        .unwrap();
    write!(stream, "HEAD /demo/_site/sds-lite/sds.css HTTP/1.1\r\nHost: localhost\r\nAccept-Encoding: {encoding}\r\nConnection: close\r\n\r\n").unwrap();
    let mut response = String::new();
    stream.read_to_string(&mut response).unwrap();
    response
}

#[test]
fn cli_preview_serves_watches_and_preserves_a_good_build() {
    let temporary = tempfile::tempdir().unwrap();
    let root = temporary.path().join("docs");
    site_generator::create(&root, "Preview test", "https://example.org/demo/").unwrap();
    fs::create_dir_all(root.join("public/downloads/100%25")).unwrap();
    fs::write(
        root.join("public/downloads/100%25/notes.txt"),
        "Encoded directory download.",
    )
    .unwrap();
    let workspace = root.join(".site-generator-build-recovery");
    let recovery = workspace.join("previous");
    fs::create_dir_all(&recovery).unwrap();
    fs::write(
        workspace.join(".site-generator-workspace"),
        "site-generator workspace v1\n",
    )
    .unwrap();
    fs::write(recovery.join("important.txt"), "keep").unwrap();
    let mut child = Command::new(env!("CARGO_BIN_EXE_sds-site-generator"))
        .arg("preview")
        .arg(&root)
        .args(["--port", "0"])
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let mut stdout = BufReader::new(child.stdout.take().unwrap());
    let mut stderr = BufReader::new(child.stderr.take().unwrap());
    let mut line = String::new();
    stdout.read_line(&mut line).unwrap();
    assert!(line.starts_with("Built "), "{line}");
    line.clear();
    stdout.read_line(&mut line).unwrap();
    let url = url::Url::parse(line.trim().strip_prefix("Preview: ").unwrap()).unwrap();
    let preview = Preview {
        child,
        address: format!("{}:{}", url.host_str().unwrap(), url.port().unwrap()),
    };
    let mut warning = String::new();
    stderr.read_line(&mut warning).unwrap();
    assert!(
        warning.contains(&recovery.canonicalize().unwrap().display().to_string())
            && warning.contains("Previous-build files are preserved"),
        "{warning}"
    );
    assert!(recovery.join("important.txt").is_file());

    let home = request(&preview.address, "GET", "/demo/");
    assert!(home.starts_with("HTTP/1.1 200"));
    assert!(home.contains("id=\"welcome\""));
    assert!(home.contains("<h1 id=\"welcome\">Welcome</h1>"));
    assert!(home.contains(">Welcome</h1>"));
    assert!(request(&preview.address, "GET", "/").contains("Location: /demo/"));
    for method in ["GET", "HEAD"] {
        let redirect = request(&preview.address, method, "/demo");
        assert!(redirect.starts_with("HTTP/1.1 301"), "{redirect}");
        assert!(redirect.contains("Location: /demo/"), "{redirect}");
        for (path, status, location) in [
            (
                "/?q=plain%20text&empty=",
                302,
                "/demo/?q=plain%20text&empty=",
            ),
            (
                "/demo?q=plain%20text&empty=",
                301,
                "/demo/?q=plain%20text&empty=",
            ),
            (
                "/demo/search?q=plain%20text&empty=",
                301,
                "/demo/search/?q=plain%20text&empty=",
            ),
            (
                "/demo/downloads/100%2525?download=1",
                301,
                "/demo/downloads/100%2525/?download=1",
            ),
        ] {
            let redirect = request(&preview.address, method, path);
            assert!(
                redirect.starts_with(&format!("HTTP/1.1 {status}")),
                "{redirect}"
            );
            assert!(
                redirect
                    .lines()
                    .any(|line| line == format!("Location: {location}")),
                "{path}: {redirect}"
            );
        }
    }
    let download = request(
        &preview.address,
        "GET",
        "/demo/downloads/100%2525/notes.txt",
    );
    assert!(download.starts_with("HTTP/1.1 200"), "{download}");
    assert!(
        download.ends_with("Encoded directory download."),
        "{download}"
    );
    assert!(request(&preview.address, "GET", "/demonstration").starts_with("HTTP/1.1 404"));
    assert!(request(&preview.address, "GET", "/demo/guides").contains("Location: /demo/guides/"));
    assert!(request(&preview.address, "GET", "/demo/absent/").starts_with("HTTP/1.1 404"));
    assert!(request(&preview.address, "GET", "/demo/%2e%2e/site.toml").starts_with("HTTP/1.1 400"));
    assert!(
        request(&preview.address, "GET", "/demo/.site-generator-output")
            .starts_with("HTTP/1.1 400")
    );
    assert!(request(&preview.address, "POST", "/demo/").starts_with("HTTP/1.1 405"));
    let head = request(&preview.address, "HEAD", "/demo/");
    assert!(head.starts_with("HTTP/1.1 200"));
    assert!(!head.contains("<!doctype"));
    let gzip = encoding_headers(&preview.address, "br, gzip");
    assert!(gzip.contains("Content-Encoding: gzip"), "{gzip}");
    assert!(gzip.contains("Vary: Accept-Encoding"));
    assert!(!encoding_headers(&preview.address, "gzip;q=0").contains("Content-Encoding"));

    fs::write(
        root.join("content/index.md"),
        "# Updated\n\nFresh content for live preview.",
    )
    .unwrap();
    let deadline = Instant::now() + Duration::from_secs(8);
    loop {
        if request(&preview.address, "GET", "/demo/").contains("Fresh content for live preview.") {
            break;
        }
        assert!(
            Instant::now() < deadline,
            "Preview did not rebuild after editing Markdown."
        );
        std::thread::sleep(Duration::from_millis(100));
    }
    let good = fs::read(root.join("dist/index.html")).unwrap();
    fs::write(
        root.join("content/broken.md"),
        "# Broken\n\n[Missing](missing.md)",
    )
    .unwrap();
    std::thread::sleep(Duration::from_millis(1200));
    assert_eq!(fs::read(root.join("dist/index.html")).unwrap(), good);
    assert!(request(&preview.address, "GET", "/demo/").contains("Fresh content for live preview."));
    fs::remove_file(root.join("content/broken.md")).unwrap();
    fs::write(
        root.join("content/index.md"),
        "# Recovered\n\nPreview recovered after an error.",
    )
    .unwrap();
    let deadline = Instant::now() + Duration::from_secs(8);
    loop {
        if request(&preview.address, "GET", "/demo/").contains("Preview recovered after an error.")
        {
            break;
        }
        assert!(Instant::now() < deadline, "Preview did not recover.");
        std::thread::sleep(Duration::from_millis(100));
    }
}

#[test]
fn cli_new_defaults_to_current_directory_without_changing_existing_files() {
    let temporary = tempfile::tempdir().unwrap();
    let root = temporary.path();
    fs::write(root.join("package.json"), "{\"private\":true}\n").unwrap();
    fs::write(root.join("package-lock.json"), "{}\n").unwrap();
    fs::create_dir(root.join("node_modules")).unwrap();
    fs::write(root.join("node_modules/keep"), "dependency").unwrap();
    let output = Command::new(env!("CARGO_BIN_EXE_sds-site-generator"))
        .current_dir(root)
        .args([
            "new",
            "--name",
            "Npm site",
            "--url",
            "https://example.org/docs/",
        ])
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert_eq!(
        fs::read_to_string(root.join("package.json")).unwrap(),
        "{\"private\":true}\n"
    );
    assert_eq!(
        fs::read_to_string(root.join("package-lock.json")).unwrap(),
        "{}\n"
    );
    assert_eq!(
        fs::read_to_string(root.join("node_modules/keep")).unwrap(),
        "dependency"
    );
    assert_eq!(site_generator::check(root).unwrap().pages, 3);
    assert!(root.join("public").is_dir());
    let configuration = fs::read(root.join("site.toml")).unwrap();
    let collision = Command::new(env!("CARGO_BIN_EXE_sds-site-generator"))
        .current_dir(root)
        .arg("new")
        .output()
        .unwrap();
    assert!(!collision.status.success());
    assert!(String::from_utf8_lossy(&collision.stderr).contains("already exists"));
    assert_eq!(fs::read(root.join("site.toml")).unwrap(), configuration);
}

#[test]
fn cli_returns_nonzero_and_explains_invalid_input() {
    let temporary = tempfile::tempdir().unwrap();
    let output = Command::new(env!("CARGO_BIN_EXE_sds-site-generator"))
        .arg("check")
        .arg(temporary.path())
        .output()
        .unwrap();
    assert!(!output.status.success());
    let diagnostic = String::from_utf8(output.stderr).unwrap();
    assert!(diagnostic.contains("Missing site.toml"), "{diagnostic}");
}

#[test]
fn cli_vendor_reports_invalid_versions_and_missing_offline_checksums() {
    let temporary = tempfile::tempdir().unwrap();
    let directory = temporary.path().join("tools/generator");
    for (arguments, expected) in [
        (vec!["--version", "../invalid"], "Invalid release version"),
        (vec!["--archive", "missing.tar.gz"], "SHA256SUMS"),
    ] {
        let output = Command::new(env!("CARGO_BIN_EXE_sds-site-generator"))
            .arg("vendor")
            .arg(&directory)
            .args(arguments)
            .output()
            .unwrap();
        assert!(!output.status.success());
        let error = String::from_utf8_lossy(&output.stderr);
        assert!(error.contains(expected), "{error}");
        assert!(!directory.exists());
    }
}

#[test]
fn cli_vendor_requires_an_explicit_directory() {
    let temporary = tempfile::tempdir().unwrap();
    let output = Command::new(env!("CARGO_BIN_EXE_sds-site-generator"))
        .current_dir(temporary.path())
        .arg("vendor")
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(2));
    let error = String::from_utf8_lossy(&output.stderr);
    assert!(error.contains("<DIRECTORY>"), "{error}");
    assert_eq!(fs::read_dir(temporary.path()).unwrap().count(), 0);
}
