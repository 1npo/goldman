//! The HTTPS server: TLS, device tokens, and the headers every response carries.

use std::net::{IpAddr, Ipv4Addr};
use std::path::Path;

use goldman::server::{DeviceStore, RunningServer, ServerOptions};
use reqwest::blocking::{Client, Response};
use reqwest::tls::Version;

fn options(dir: &Path) -> ServerOptions {
    ServerOptions {
        data_dir: dir.to_path_buf(),
        bind: IpAddr::V4(Ipv4Addr::LOCALHOST),
        port: 0,
        database: dir.join("goldman.db"),
        databases: Vec::new(),
        clock: std::sync::Arc::new(goldman::domain::SystemClock::new(jiff::tz::TimeZone::UTC)),
        week_start: jiff::civil::Weekday::Monday,
        schedule: goldman::server::schedule::Schedule::default(),
        jobs: None,
        poll: std::time::Duration::from_millis(100),
        events: goldman::server::Bus::new(),
        listen: None,
        ops: None,
        config_text: None,
        schedule_file: None,
        schedule_table: toml::Table::new(),
        keep: None,
    }
}

fn start(dir: &Path) -> RunningServer {
    RunningServer::start(&options(dir)).unwrap()
}

/// A client that trusts only the server's certificate in `dir`.
fn client_for(dir: &Path) -> reqwest::blocking::ClientBuilder {
    let pem = std::fs::read(dir.join("server-cert.pem")).unwrap();
    Client::builder().tls_certs_only([reqwest::Certificate::from_pem(&pem).unwrap()])
}

fn get(server: &RunningServer, client: &Client, token: Option<&str>) -> Response {
    let mut request = client.get(format!("https://{}/api/v2/about", server.addr()));
    if let Some(token) = token {
        request = request.bearer_auth(token);
    }
    request.send().unwrap()
}

fn error_code(response: Response) -> String {
    let body: serde_json::Value = response.json().unwrap();
    body["error"]["code"].as_str().unwrap().to_owned()
}

// --- Device tokens -------------------------------------------------------------------

#[test]
fn a_new_token_is_256_random_bits_and_is_stored_only_as_a_hash() {
    let dir = tempfile::tempdir().unwrap();
    let devices = DeviceStore::new(dir.path());

    let token = devices.add("laptop").unwrap();
    let other = devices.add("phone").unwrap();

    assert_eq!(token.len(), 64);
    assert!(token.bytes().all(|b| b.is_ascii_hexdigit()));
    assert_ne!(token, other);
    let stored = std::fs::read_to_string(dir.path().join("devices.json")).unwrap();
    assert!(!stored.contains(&token) && !stored.contains(&other));
    assert_eq!(devices.verify(&token).unwrap().as_deref(), Some("laptop"));
    assert_eq!(devices.verify(&other).unwrap().as_deref(), Some("phone"));
}

#[test]
fn an_unknown_or_empty_token_verifies_as_nobody() {
    let dir = tempfile::tempdir().unwrap();
    let devices = DeviceStore::new(dir.path());
    devices.add("laptop").unwrap();

    assert_eq!(devices.verify("nope").unwrap(), None);
    assert_eq!(devices.verify("").unwrap(), None);
}

#[test]
fn a_device_name_can_be_used_once() {
    let dir = tempfile::tempdir().unwrap();
    let devices = DeviceStore::new(dir.path());
    devices.add("laptop").unwrap();

    let err = devices.add("laptop").unwrap_err();

    assert_eq!(err.to_string(), "Device 'laptop' already has a token");
}

#[test]
fn a_blank_device_name_is_refused() {
    let dir = tempfile::tempdir().unwrap();

    let err = DeviceStore::new(dir.path()).add("  ").unwrap_err();

    assert_eq!(err.to_string(), "A device needs a name");
}

#[test]
fn devices_are_listed_in_the_order_they_were_added() {
    let dir = tempfile::tempdir().unwrap();
    let devices = DeviceStore::new(dir.path());
    devices.add("phone").unwrap();
    devices.add("laptop").unwrap();

    let names: Vec<_> = devices
        .list()
        .unwrap()
        .into_iter()
        .map(|d| d.name)
        .collect();

    assert_eq!(names, ["phone", "laptop"]);
}

#[test]
fn a_revoked_token_stops_working_and_the_name_can_be_reused() {
    let dir = tempfile::tempdir().unwrap();
    let devices = DeviceStore::new(dir.path());
    let token = devices.add("laptop").unwrap();

    devices.revoke("laptop").unwrap();

    assert_eq!(devices.verify(&token).unwrap(), None);
    assert!(devices.list().unwrap().is_empty());
    assert_ne!(devices.add("laptop").unwrap(), token);
}

#[test]
fn revoking_an_unknown_device_says_so() {
    let dir = tempfile::tempdir().unwrap();

    let err = DeviceStore::new(dir.path()).revoke("ghost").unwrap_err();

    assert_eq!(err.to_string(), "No device named 'ghost'");
}

/// SYSTEM-B002.
#[cfg(unix)]
#[test]
fn the_device_file_is_private() {
    use std::os::unix::fs::PermissionsExt;
    let dir = tempfile::tempdir().unwrap();
    DeviceStore::new(dir.path()).add("laptop").unwrap();

    let mode = std::fs::metadata(dir.path().join("devices.json"))
        .unwrap()
        .permissions()
        .mode();

    assert_eq!(mode & 0o777, 0o600);
}

// --- The server ----------------------------------------------------------------------

#[test]
fn a_request_with_a_valid_token_is_answered() {
    let dir = tempfile::tempdir().unwrap();
    let token = DeviceStore::new(dir.path()).add("laptop").unwrap();
    let server = start(dir.path());
    let client = client_for(dir.path()).build().unwrap();

    let response = get(&server, &client, Some(&token));

    assert_eq!(response.status(), 200);
    let body: serde_json::Value = response.json().unwrap();
    assert_eq!(body["app_version"], env!("CARGO_PKG_VERSION"));
    assert_eq!(body["api_version"], 2);
    assert_eq!(body["device"], "laptop");
}

/// SERVER-B001.
#[test]
fn a_missing_or_wrong_token_is_refused_with_a_json_error() {
    let dir = tempfile::tempdir().unwrap();
    DeviceStore::new(dir.path()).add("laptop").unwrap();
    let server = start(dir.path());
    let client = client_for(dir.path()).build().unwrap();

    let missing = get(&server, &client, None);
    let wrong = get(&server, &client, Some("not-a-token"));

    assert_eq!(missing.status(), 401);
    assert_eq!(error_code(missing), "unauthorized");
    assert_eq!(wrong.status(), 401);
    assert_eq!(error_code(wrong), "unauthorized");
}

/// SERVER-B001.
#[test]
fn a_token_revoked_while_the_server_runs_stops_working() {
    let dir = tempfile::tempdir().unwrap();
    let devices = DeviceStore::new(dir.path());
    let token = devices.add("laptop").unwrap();
    let server = start(dir.path());
    let client = client_for(dir.path()).build().unwrap();
    assert_eq!(get(&server, &client, Some(&token)).status(), 200);

    devices.revoke("laptop").unwrap();

    assert_eq!(get(&server, &client, Some(&token)).status(), 401);
}

#[test]
fn every_response_carries_the_version_headers() {
    let dir = tempfile::tempdir().unwrap();
    let token = DeviceStore::new(dir.path()).add("laptop").unwrap();
    let server = start(dir.path());
    let client = client_for(dir.path()).build().unwrap();

    let unauthorized = get(&server, &client, None);
    let ok = get(&server, &client, Some(&token));
    let missing = client
        .get(format!("https://{}/api/v2/nowhere", server.addr()))
        .bearer_auth(&token)
        .send()
        .unwrap();

    for response in [&unauthorized, &ok, &missing] {
        let headers = response.headers();
        assert_eq!(headers["x-goldman-version"], env!("CARGO_PKG_VERSION"));
        assert_eq!(headers["x-goldman-api-version"], "2");
    }
    assert_eq!(missing.status(), 404);
    assert_eq!(error_code(missing), "not_found");
}

#[test]
fn a_client_that_only_speaks_tls_1_2_cannot_connect() {
    let dir = tempfile::tempdir().unwrap();
    let server = start(dir.path());
    let client = client_for(dir.path())
        .max_tls_version(Version::TLS_1_2)
        .build()
        .unwrap();

    let result = client
        .get(format!("https://{}/api/v2/about", server.addr()))
        .send();

    assert!(result.is_err());
}

#[test]
fn a_client_that_does_not_trust_the_certificate_cannot_connect() {
    let dir = tempfile::tempdir().unwrap();
    let server = start(dir.path());
    let client = Client::new();

    let result = client
        .get(format!("https://{}/api/v2/about", server.addr()))
        .send();

    assert!(result.is_err());
}

/// SERVER-B003.
#[test]
fn the_certificate_is_made_once_and_reused() {
    let dir = tempfile::tempdir().unwrap();
    let first = start(dir.path());
    let fingerprint = first.fingerprint().to_owned();
    let pem = std::fs::read(dir.path().join("server-cert.pem")).unwrap();
    first.stop();

    let second = start(dir.path());

    assert_eq!(second.fingerprint(), fingerprint);
    assert_eq!(
        std::fs::read(dir.path().join("server-cert.pem")).unwrap(),
        pem
    );
    assert_eq!(fingerprint.len(), 64);
}

const CERT: &str = "server-cert.pem";
const KEY: &str = "server-key.pem";

/// A directory holding the pair a first start made.
fn with_identity() -> tempfile::TempDir {
    let dir = tempfile::tempdir().unwrap();
    goldman::server::Identity::load_or_create(dir.path()).unwrap();
    dir
}

/// Every entry in `dir`: its name, and its bytes if it is a file.
fn entries(dir: &Path) -> Vec<(String, Option<Vec<u8>>)> {
    let mut entries: Vec<_> = std::fs::read_dir(dir)
        .unwrap()
        .map(|entry| {
            let entry = entry.unwrap();
            let bytes = entry
                .file_type()
                .unwrap()
                .is_file()
                .then(|| std::fs::read(entry.path()).unwrap());
            (entry.file_name().into_string().unwrap(), bytes)
        })
        .collect();
    entries.sort();
    entries
}

/// Starts a server that must refuse: it says what is wrong and how to start over, and
/// leaves the data directory as it was.
fn assert_refused(dir: &Path, problem: &str) {
    let before = entries(dir);

    let error = match RunningServer::start(&options(dir)) {
        Ok(_) => panic!("the server started"),
        Err(e) => e.to_string(),
    };

    assert!(error.contains(problem), "{error}");
    let delete = format!(
        "delete both {} and {}",
        dir.join(CERT).display(),
        dir.join(KEY).display()
    );
    assert!(error.contains(&delete), "{error}");
    assert!(
        error.contains("every client must then connect again"),
        "{error}"
    );
    assert_eq!(entries(dir), before);
}

/// SERVER-B003.
#[test]
fn a_missing_certificate_is_not_replaced() {
    let dir = with_identity();
    std::fs::remove_file(dir.path().join(CERT)).unwrap();

    let problem = format!("{} is missing", dir.path().join(CERT).display());
    assert_refused(dir.path(), &problem);
}

/// SERVER-B003.
#[test]
fn a_missing_key_is_not_replaced() {
    let dir = with_identity();
    std::fs::remove_file(dir.path().join(KEY)).unwrap();

    let problem = format!("{} is missing", dir.path().join(KEY).display());
    assert_refused(dir.path(), &problem);
}

/// SERVER-B003.
#[test]
fn a_directory_at_the_certificate_path_keeps_the_key() {
    let dir = with_identity();
    std::fs::remove_file(dir.path().join(CERT)).unwrap();
    std::fs::create_dir(dir.path().join(CERT)).unwrap();

    let problem = format!("cannot read {}", dir.path().join(CERT).display());
    assert_refused(dir.path(), &problem);
}

/// SERVER-B003.
#[test]
fn a_directory_at_the_key_path_is_refused() {
    let dir = with_identity();
    std::fs::remove_file(dir.path().join(KEY)).unwrap();
    std::fs::create_dir(dir.path().join(KEY)).unwrap();

    let problem = format!("cannot read {}", dir.path().join(KEY).display());
    assert_refused(dir.path(), &problem);
}

/// SERVER-B003.
#[test]
fn a_certificate_that_does_not_parse_is_refused() {
    let dir = with_identity();
    std::fs::write(dir.path().join(CERT), "not a certificate").unwrap();

    let problem = format!("{}: Not a certificate", dir.path().join(CERT).display());
    assert_refused(dir.path(), &problem);
}

/// SERVER-B003.
#[test]
fn a_certificate_with_a_damaged_body_is_refused() {
    let dir = with_identity();
    let pem = "-----BEGIN CERTIFICATE-----\nZ2FyYmFnZQ==\n-----END CERTIFICATE-----\n";
    std::fs::write(dir.path().join(CERT), pem).unwrap();

    assert_refused(dir.path(), "do not work together");
}

/// SERVER-B003.
#[test]
fn a_key_that_does_not_parse_is_refused() {
    let dir = with_identity();
    std::fs::write(dir.path().join(KEY), "not a key").unwrap();

    let problem = format!("{} is not a private key", dir.path().join(KEY).display());
    assert_refused(dir.path(), &problem);
}

/// SERVER-B003.
#[test]
fn a_key_of_another_certificate_is_refused() {
    let (dir, other) = (with_identity(), with_identity());
    std::fs::copy(other.path().join(KEY), dir.path().join(KEY)).unwrap();

    assert_refused(dir.path(), "do not work together");
}

/// SERVER-B003.
#[cfg(unix)]
#[test]
fn a_broken_symlink_counts_as_a_certificate_that_exists() {
    let dir = tempfile::tempdir().unwrap();
    std::os::unix::fs::symlink(dir.path().join("gone"), dir.path().join(CERT)).unwrap();

    let problem = format!("{} is missing", dir.path().join(KEY).display());
    assert_refused(dir.path(), &problem);
}

/// SERVER-B003.
#[cfg(unix)]
#[test]
fn broken_symlinks_at_both_paths_are_not_written_through() {
    let dir = tempfile::tempdir().unwrap();
    for name in [CERT, KEY] {
        std::os::unix::fs::symlink(dir.path().join("gone"), dir.path().join(name)).unwrap();
    }

    let problem = format!("cannot read {}", dir.path().join(CERT).display());
    assert_refused(dir.path(), &problem);
}

/// SERVER-B003.
#[test]
fn deleting_both_files_makes_a_new_identity() {
    let dir = tempfile::tempdir().unwrap();
    let first = start(dir.path());
    let fingerprint = first.fingerprint().to_owned();
    first.stop();
    std::fs::remove_file(dir.path().join(CERT)).unwrap();
    std::fs::remove_file(dir.path().join(KEY)).unwrap();

    let second = start(dir.path());

    assert_ne!(second.fingerprint(), fingerprint);
}

#[test]
fn the_fingerprint_is_the_sha256_of_the_certificate() {
    let dir = tempfile::tempdir().unwrap();
    let server = start(dir.path());

    let pem = std::fs::read_to_string(dir.path().join("server-cert.pem")).unwrap();

    assert_eq!(
        server.fingerprint(),
        goldman::server::fingerprint_of_pem(&pem).unwrap()
    );
}

/// SYSTEM-B002.
#[cfg(unix)]
#[test]
fn the_key_and_certificate_files_are_private() {
    use std::os::unix::fs::PermissionsExt;
    let dir = tempfile::tempdir().unwrap();
    start(dir.path());

    for name in ["server-key.pem", "server-cert.pem"] {
        let mode = std::fs::metadata(dir.path().join(name))
            .unwrap()
            .permissions()
            .mode();
        assert_eq!(mode & 0o777, 0o600, "{name}");
    }
}

#[test]
fn stopping_the_server_closes_the_port() {
    let dir = tempfile::tempdir().unwrap();
    let server = start(dir.path());
    let addr = server.addr();

    server.stop();

    assert!(std::net::TcpStream::connect(addr).is_err());
}
