//! Local IMAP client connecting strictly to the co-located `proton-bridge`
//! daemon on `127.0.0.1:1143` (STARTTLS with Bridge's self-signed local cert).

use std::collections::HashSet;
use std::sync::Arc;

use async_imap::Client;
use async_trait::async_trait;
use caviar_protocol::{
    ProtonAttachmentMeta, ProtonMessageSummary, ProtonSearchRequest, ProtonSearchResponse,
};
use chrono::{Duration as ChronoDuration, Utc};
use futures_util::TryStreamExt;
use mail_parser::MessageParser;
use rustls::client::danger::{HandshakeSignatureValid, ServerCertVerified, ServerCertVerifier};
use rustls::pki_types::{CertificateDer, ServerName, UnixTime};
use rustls::{ClientConfig, DigitallySignedStruct, SignatureScheme};
use thiserror::Error;
use tokio::net::TcpStream;
use tokio_rustls::TlsConnector;

use crate::bridge::BridgeCredentials;

/// Binary attachment payload returned by [`LocalImapClient::download_attachment`].
#[derive(Debug, Clone)]
pub struct AttachmentBlob {
    pub filename: String,
    pub content_type: String,
    pub bytes: Vec<u8>,
}

/// Errors produced while querying the local Proton Mail Bridge IMAP port.
#[derive(Debug, Error)]
pub enum LocalImapError {
    #[error("network I/O error connecting to local proton-bridge: {0}")]
    Io(#[from] std::io::Error),

    #[error("TLS error: {0}")]
    Tls(String),

    #[error("IMAP error: {0}")]
    Imap(String),

    #[error("message or attachment not found")]
    NotFound,
}

/// Abstraction over local IMAP operations for unit testing the HTTP API.
#[async_trait]
pub trait LocalImapClient: Send + Sync {
    async fn health_check(&self, creds: &BridgeCredentials) -> Result<(), LocalImapError>;

    async fn search_messages(
        &self,
        creds: &BridgeCredentials,
        req: &ProtonSearchRequest,
    ) -> Result<ProtonSearchResponse, LocalImapError>;

    async fn download_attachment(
        &self,
        creds: &BridgeCredentials,
        folder: &str,
        uid: u32,
        attachment_index: usize,
    ) -> Result<AttachmentBlob, LocalImapError>;
}

/// Production [`LocalImapClient`] talking to `127.0.0.1:1143` over STARTTLS.
#[derive(Debug, Clone)]
pub struct BridgeLocalImap {
    host: String,
    port: u16,
}

impl BridgeLocalImap {
    #[must_use]
    pub fn new(host: impl Into<String>, port: u16) -> Self {
        Self {
            host: host.into(),
            port,
        }
    }

    async fn connect_authenticated(
        &self,
        creds: &BridgeCredentials,
    ) -> Result<async_imap::Session<tokio_rustls::client::TlsStream<TcpStream>>, LocalImapError>
    {
        let addr = format!("{}:{}", self.host, self.port);
        let tcp = TcpStream::connect(&addr).await?;
        let mut plain = Client::new(tcp);
        let _greeting = plain.read_response().await?;
        plain
            .run_command_and_check_ok("STARTTLS", None)
            .await
            .map_err(|e| LocalImapError::Imap(format!("STARTTLS failed: {e}")))?;

        let raw_tcp = plain.into_inner();
        let provider = ring_crypto_provider();
        let tls_cfg = ClientConfig::builder_with_provider(Arc::clone(&provider))
            .with_safe_default_protocol_versions()
            .map_err(|e| LocalImapError::Tls(e.to_string()))?
            .dangerous()
            .with_custom_certificate_verifier(Arc::new(LocalBridgeCertVerifier(provider)))
            .with_no_client_auth();

        let connector = TlsConnector::from(Arc::new(tls_cfg));
        let server_name = ServerName::try_from(self.host.clone())
            .map_err(|_| LocalImapError::Tls(format!("invalid host '{}'", self.host)))?;
        let tls_stream = connector.connect(server_name, raw_tcp).await?;
        let client = Client::new(tls_stream);

        client
            .login(&creds.username, &creds.password)
            .await
            .map_err(|(e, _)| LocalImapError::Imap(format!("IMAP login failed: {e}")))
    }
}

#[async_trait]
impl LocalImapClient for BridgeLocalImap {
    async fn health_check(&self, creds: &BridgeCredentials) -> Result<(), LocalImapError> {
        let mut session = self.connect_authenticated(creds).await?;
        session
            .noop()
            .await
            .map_err(|e| LocalImapError::Imap(format!("NOOP failed: {e}")))?;
        let _ = session.logout().await;
        Ok(())
    }

    async fn search_messages(
        &self,
        creds: &BridgeCredentials,
        req: &ProtonSearchRequest,
    ) -> Result<ProtonSearchResponse, LocalImapError> {
        let mut session = self.connect_authenticated(creds).await?;
        let folder = if req.folder.trim().is_empty() {
            "INBOX"
        } else {
            req.folder.trim()
        };
        let mailbox = session
            .select(folder)
            .await
            .map_err(|e| LocalImapError::Imap(format!("SELECT '{folder}' failed: {e}")))?;

        let query = build_search_query(req);
        let uid_set = session
            .uid_search(&query)
            .await
            .map_err(|e| LocalImapError::Imap(format!("UID SEARCH failed: {e}")))?;

        let mut uids: Vec<u32> = uid_set.into_iter().collect();
        uids.sort_unstable();

        let mut messages = Vec::new();
        if !uids.is_empty() {
            let uid_list = uids
                .iter()
                .map(u32::to_string)
                .collect::<Vec<_>>()
                .join(",");

            let mut stream = session
                .uid_fetch(uid_list, "(UID BODY.PEEK[])")
                .await
                .map_err(|e| LocalImapError::Imap(format!("UID FETCH failed: {e}")))?;

            while let Some(fetched) = stream
                .try_next()
                .await
                .map_err(|e| LocalImapError::Imap(format!("UID FETCH stream error: {e}")))?
            {
                let (Some(uid), Some(body)) = (fetched.uid, fetched.body()) else {
                    continue;
                };
                if let Some(summary) = parse_message_summary(uid, mailbox.uid_validity, body, req) {
                    messages.push(summary);
                }
            }
        }

        let _ = session.logout().await;
        messages.sort_by_key(|m| m.uid);

        Ok(ProtonSearchResponse {
            uid_validity: mailbox.uid_validity,
            messages,
        })
    }

    async fn download_attachment(
        &self,
        creds: &BridgeCredentials,
        folder: &str,
        uid: u32,
        attachment_index: usize,
    ) -> Result<AttachmentBlob, LocalImapError> {
        let mut session = self.connect_authenticated(creds).await?;
        let folder = if folder.trim().is_empty() {
            "INBOX"
        } else {
            folder.trim()
        };
        session
            .select(folder)
            .await
            .map_err(|e| LocalImapError::Imap(format!("SELECT '{folder}' failed: {e}")))?;

        let mut stream = session
            .uid_fetch(uid.to_string(), "(UID BODY.PEEK[])")
            .await
            .map_err(|e| LocalImapError::Imap(format!("UID FETCH failed: {e}")))?;

        let mut raw_body: Option<Vec<u8>> = None;
        while let Some(fetched) = stream
            .try_next()
            .await
            .map_err(|e| LocalImapError::Imap(format!("UID FETCH stream error: {e}")))?
        {
            if fetched.uid == Some(uid)
                && let Some(body) = fetched.body()
            {
                raw_body = Some(body.to_vec());
                break;
            }
        }
        drop(stream);
        let _ = session.logout().await;

        let raw_bytes = raw_body.ok_or(LocalImapError::NotFound)?;
        let parsed = MessageParser::default()
            .parse(&raw_bytes)
            .ok_or(LocalImapError::NotFound)?;

        let mut used_names = HashSet::new();
        for (idx, part) in parsed.attachments().enumerate() {
            let raw_name = part.attachment_name().unwrap_or("");
            let content_type = format_content_type(&part);
            let filename = deduplicate_name(&sanitize_filename(raw_name, idx + 1), &mut used_names);
            if idx == attachment_index {
                return Ok(AttachmentBlob {
                    filename,
                    content_type,
                    bytes: part.decoded().into_owned(),
                });
            }
        }

        Err(LocalImapError::NotFound)
    }
}

fn build_search_query(req: &ProtonSearchRequest) -> String {
    let since =
        Utc::now() - ChronoDuration::hours(i64::try_from(req.lookback_hours.max(1)).unwrap_or(24));
    let since_str = since.format("%d-%b-%Y").to_string();

    let mut parts = vec![format!("SINCE {since_str}")];
    if !req.sender_filter.trim().is_empty() {
        let escaped = req
            .sender_filter
            .trim()
            .replace('\\', "\\\\")
            .replace('"', "\\\"");
        parts.push(format!("FROM \"{escaped}\""));
    }
    if !req.subject_contains.trim().is_empty() {
        let escaped = req
            .subject_contains
            .trim()
            .replace('\\', "\\\\")
            .replace('"', "\\\"");
        parts.push(format!("SUBJECT \"{escaped}\""));
    }
    parts.join(" ")
}

/// Parses an RFC 822 message into [`ProtonMessageSummary`], applying client-side filters.
#[must_use]
pub fn parse_message_summary(
    uid: u32,
    uid_validity: Option<u32>,
    raw_rfc822: &[u8],
    req: &ProtonSearchRequest,
) -> Option<ProtonMessageSummary> {
    let parsed = MessageParser::default().parse(raw_rfc822)?;

    let from = parsed
        .from()
        .map(|list| {
            list.mailboxes()
                .filter_map(|mb| mb.address().map(ToString::to_string))
                .collect::<Vec<_>>()
                .join(", ")
        })
        .unwrap_or_default();
    let subject = parsed.subject().unwrap_or_default().to_string();

    if !matches_filter(&from, &req.sender_filter)
        || !matches_filter(&subject, &req.subject_contains)
    {
        return None;
    }

    let mut used_names = HashSet::new();
    let mut attachments = Vec::new();
    let mut has_pdf = false;

    for (idx, part) in parsed.attachments().enumerate() {
        let raw_name = part.attachment_name().unwrap_or("");
        let content_type = format_content_type(&part);
        let is_pdf = part.is_content_type("application", "pdf")
            || raw_name.to_ascii_lowercase().ends_with(".pdf");
        if is_pdf {
            has_pdf = true;
        }
        let filename = deduplicate_name(&sanitize_filename(raw_name, idx + 1), &mut used_names);
        let size_bytes = part.decoded().len();
        attachments.push(ProtonAttachmentMeta {
            index: idx,
            filename,
            content_type,
            size_bytes,
        });
    }

    if req.require_pdf && !has_pdf {
        return None;
    }

    let message_id = parsed
        .message_id()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(ToString::to_string)
        .unwrap_or_else(|| format!("uid:{}:{uid}", uid_validity.unwrap_or(0)));

    let body_text = parsed
        .body_text(0)
        .map(|c| c.into_owned())
        .unwrap_or_default();
    let date = parsed.date().map(|d| d.to_rfc3339());

    Some(ProtonMessageSummary {
        uid,
        message_id,
        from,
        subject,
        date,
        body_text,
        attachments,
    })
}

fn format_content_type(part: &mail_parser::MessagePart<'_>) -> String {
    match part.content_type() {
        Some(ct) => match ct.subtype() {
            Some(sub) => format!("{}/{}", ct.ctype(), sub),
            None => ct.ctype().to_string(),
        },
        None => "application/octet-stream".to_string(),
    }
}

fn matches_filter(haystack: &str, filter: &str) -> bool {
    let filter = filter.trim();
    if filter.is_empty() {
        return true;
    }
    haystack
        .to_ascii_lowercase()
        .contains(&filter.to_ascii_lowercase())
}

fn sanitize_filename(raw: &str, fallback_index: usize) -> String {
    let leaf = raw.rsplit(['/', '\\']).next().unwrap_or("").trim();
    let cleaned: String = leaf
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_') {
                c
            } else {
                '_'
            }
        })
        .collect();
    let cleaned = cleaned.trim_start_matches('.');
    if cleaned.is_empty() {
        format!("attachment_{fallback_index}.bin")
    } else {
        cleaned.to_string()
    }
}

fn deduplicate_name(name: &str, used: &mut HashSet<String>) -> String {
    if used.insert(name.to_ascii_lowercase()) {
        return name.to_string();
    }
    let mut counter = 2usize;
    loop {
        let candidate = match name.rsplit_once('.') {
            Some((stem, ext)) => format!("{stem}_{counter}.{ext}"),
            None => format!("{name}_{counter}"),
        };
        if used.insert(candidate.to_ascii_lowercase()) {
            return candidate;
        }
        counter += 1;
    }
}

#[allow(deprecated)]
fn ring_crypto_provider() -> Arc<rustls::crypto::CryptoProvider> {
    Arc::new(rustls::crypto::ring::default_provider())
}

#[derive(Debug)]
struct LocalBridgeCertVerifier(Arc<rustls::crypto::CryptoProvider>);

impl ServerCertVerifier for LocalBridgeCertVerifier {
    fn verify_server_cert(
        &self,
        _end_entity: &CertificateDer<'_>,
        _intermediates: &[CertificateDer<'_>],
        _server_name: &ServerName<'_>,
        _ocsp_response: &[u8],
        _now: UnixTime,
    ) -> Result<ServerCertVerified, rustls::Error> {
        Ok(ServerCertVerified::assertion())
    }

    fn verify_tls12_signature(
        &self,
        _message: &[u8],
        _cert: &CertificateDer<'_>,
        _dss: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, rustls::Error> {
        Ok(HandshakeSignatureValid::assertion())
    }

    fn verify_tls13_signature(
        &self,
        _message: &[u8],
        _cert: &CertificateDer<'_>,
        _dss: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, rustls::Error> {
        Ok(HandshakeSignatureValid::assertion())
    }

    fn supported_verify_schemes(&self) -> Vec<SignatureScheme> {
        self.0.signature_verification_algorithms.supported_schemes()
    }
}
