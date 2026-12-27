//! TLS to the server, trusting exactly one certificate: the one whose SHA-256
//! fingerprint the user confirmed when connecting (trust on first use). Names and
//! issuers are not checked; the pin replaces them. TLS 1.3 only, as the server.

use std::net::{TcpStream, ToSocketAddrs};
use std::sync::Arc;
use std::time::Duration;

use rustls::client::danger::{HandshakeSignatureValid, ServerCertVerified, ServerCertVerifier};
use rustls::crypto::{CryptoProvider, verify_tls13_signature};
use rustls::pki_types::{CertificateDer, ServerName, UnixTime};
use rustls::{DigitallySignedStruct, SignatureScheme};
use sha2::{Digest, Sha256};

use super::{Request, Response, Transport};
use crate::error::{Error, Result};

const CONNECT_TIMEOUT: Duration = Duration::from_secs(10);

/// The SHA-256 of a DER certificate, as 64 lowercase hex digits (what the server
/// prints when it starts).
fn fingerprint(cert: &[u8]) -> String {
    use std::fmt::Write as _;
    Sha256::digest(cert)
        .iter()
        .fold(String::with_capacity(64), |mut out, b| {
            let _ = write!(out, "{b:02x}");
            out
        })
}

fn provider() -> Arc<CryptoProvider> {
    Arc::new(rustls::crypto::aws_lc_rs::default_provider())
}

/// Accepts the certificate whose fingerprint is `pin`, or any certificate when there
/// is no pin (only for reading the fingerprint before the user confirms it). Either
/// way the server must prove it holds the certificate's key.
#[derive(Debug)]
struct Pin {
    pin: Option<String>,
    provider: Arc<CryptoProvider>,
}

impl ServerCertVerifier for Pin {
    fn verify_server_cert(
        &self,
        end_entity: &CertificateDer<'_>,
        _intermediates: &[CertificateDer<'_>],
        _server_name: &ServerName<'_>,
        _ocsp_response: &[u8],
        _now: UnixTime,
    ) -> std::result::Result<ServerCertVerified, rustls::Error> {
        match &self.pin {
            Some(pin) if !fingerprint(end_entity).eq_ignore_ascii_case(pin) => {
                Err(rustls::Error::General(MISMATCH.to_owned()))
            }
            _ => Ok(ServerCertVerified::assertion()),
        }
    }

    fn verify_tls12_signature(
        &self,
        _message: &[u8],
        _cert: &CertificateDer<'_>,
        _dss: &DigitallySignedStruct,
    ) -> std::result::Result<HandshakeSignatureValid, rustls::Error> {
        Err(rustls::Error::General("TLS 1.2 is not accepted".to_owned()))
    }

    fn verify_tls13_signature(
        &self,
        message: &[u8],
        cert: &CertificateDer<'_>,
        dss: &DigitallySignedStruct,
    ) -> std::result::Result<HandshakeSignatureValid, rustls::Error> {
        verify_tls13_signature(
            message,
            cert,
            dss,
            &self.provider.signature_verification_algorithms,
        )
    }

    fn supported_verify_schemes(&self) -> Vec<SignatureScheme> {
        self.provider
            .signature_verification_algorithms
            .supported_schemes()
    }
}

const MISMATCH: &str = "certificate does not match the pinned fingerprint";

fn client_config(pin: Option<String>) -> Result<rustls::ClientConfig> {
    let provider = provider();
    let config = rustls::ClientConfig::builder_with_provider(provider.clone())
        .with_protocol_versions(&[&rustls::version::TLS13])
        .map_err(|e| Error::Client(format!("Cannot set up TLS: {e}")))?
        .dangerous()
        .with_custom_certificate_verifier(Arc::new(Pin { pin, provider }))
        .with_no_client_auth();
    Ok(config)
}

/// `https://host:port`, checked, with any trailing `/` removed.
fn base_url(url: &str) -> Result<reqwest::Url> {
    let parsed = reqwest::Url::parse(url)
        .map_err(|e| Error::Client(format!("Not a server URL: {url} ({e})")))?;
    if parsed.scheme() != "https" || parsed.host_str().is_none() {
        return Err(Error::Client(format!(
            "Not a server URL: {url} (expected https://host:port)"
        )));
    }
    Ok(parsed)
}

/// HTTPS to one server, pinned to its certificate.
pub struct PinnedTransport {
    base: String,
    http: reqwest::blocking::Client,
}

impl PinnedTransport {
    /// For the server at `url` (`https://host:port`) whose certificate has the SHA-256
    /// fingerprint `pin`, called by the CLI.
    pub fn new(url: &str, pin: &str) -> Result<Self> {
        Self::for_program(url, pin, "cli")
    }

    /// As [`PinnedTransport::new`], for `program` (`cli` or `app`), which the server shows
    /// in its list of clients.
    pub fn for_program(url: &str, pin: &str, program: &str) -> Result<Self> {
        let base = base_url(url)?;
        let http = reqwest::blocking::Client::builder()
            .user_agent(crate::server::clients::agent(program))
            .tls_backend_preconfigured(client_config(Some(pin.to_owned()))?)
            .connect_timeout(CONNECT_TIMEOUT)
            .timeout(None)
            .build()
            .map_err(|e| Error::Client(format!("Cannot set up the HTTP client: {e}")))?;
        Ok(Self {
            base: base.as_str().trim_end_matches('/').to_owned(),
            http,
        })
    }
}

impl Transport for PinnedTransport {
    fn send(&self, request: Request) -> Result<Response> {
        let url = format!("{}/api/v1{}", self.base, request.path);
        let method = reqwest::Method::from_bytes(request.method.as_str().as_bytes())
            .expect("the API's methods are valid");
        let mut sending = self.http.request(method, &url).bearer_auth(&request.token);
        if let Some((content_type, bytes)) = request.body {
            sending = sending.header("Content-Type", content_type).body(bytes);
        }
        if let Some(timeout) = request.timeout {
            sending = sending.timeout(timeout);
        }
        let response = sending.send().map_err(|e| unreachable(&self.base, &e))?;
        let headers = response
            .headers()
            .iter()
            .filter_map(|(n, v)| Some((n.as_str().to_owned(), v.to_str().ok()?.to_owned())))
            .collect();
        Ok(Response {
            status: response.status().as_u16(),
            headers,
            body: Box::new(response),
        })
    }
}

/// Why a request got no answer, for the user. A pin mismatch says so plainly: the
/// server's certificate changed, or something else answers at that address.
fn unreachable(base: &str, error: &reqwest::Error) -> Error {
    let mut chain = String::new();
    let mut source: Option<&dyn std::error::Error> = Some(error);
    while let Some(e) = source {
        chain.push_str(&e.to_string());
        chain.push('\n');
        source = e.source();
    }
    if chain.contains(MISMATCH) {
        return Error::Client(format!(
            "The server at {base} presented a certificate that does not match the one \
             this machine trusts. If the server was reinstalled, run goldman connect again."
        ));
    }
    let why = if error.is_timeout() {
        "it did not answer in time"
    } else if error.is_connect() {
        "cannot connect"
    } else {
        "the connection failed"
    };
    Error::Client(format!("Cannot reach the server at {base}: {why}"))
}

/// Connects to `url` and returns the SHA-256 fingerprint of the certificate the server
/// presents, without trusting it: the user compares it with the one the server
/// printed before anything is sent.
pub fn probe(url: &str) -> Result<String> {
    let base = base_url(url)?;
    let host = base.host_str().unwrap_or_default().to_owned();
    let port = base.port_or_known_default().unwrap_or(443);
    let fail = |why: &dyn std::fmt::Display| {
        Error::Client(format!("Cannot reach the server at {url}: {why}"))
    };
    // `[::1]` in a URL is `::1` to the resolver and to rustls.
    let unbracketed = host
        .trim_start_matches('[')
        .trim_end_matches(']')
        .to_owned();
    let address = (unbracketed.as_str(), port)
        .to_socket_addrs()
        .map_err(|e| fail(&e))?
        .next()
        .ok_or_else(|| fail(&"the name has no address"))?;
    let mut socket = TcpStream::connect_timeout(&address, CONNECT_TIMEOUT).map_err(|e| fail(&e))?;
    socket
        .set_read_timeout(Some(CONNECT_TIMEOUT))
        .map_err(|e| fail(&e))?;
    let name = ServerName::try_from(unbracketed).map_err(|e| fail(&e))?;
    let mut tls = rustls::ClientConnection::new(Arc::new(client_config(None)?), name)
        .map_err(|e| fail(&e))?;
    while tls.is_handshaking() {
        tls.complete_io(&mut socket).map_err(|e| fail(&e))?;
    }
    let cert = tls
        .peer_certificates()
        .and_then(|certs| certs.first())
        .ok_or_else(|| fail(&"no certificate was presented"))?;
    let found = fingerprint(cert);
    tls.send_close_notify();
    let _ = tls.complete_io(&mut socket);
    Ok(found)
}
