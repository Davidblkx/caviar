//! `protonmail_imap` trigger: polls Proton Mail Bridge (or any standard IMAP server)
//! for matching emails, deduplicates via `Message-ID` / `UIDVALIDITY:UID`, saves
//! `email.json` + `*.pdf` attachments into `/workspace/<job_id>/`, and enqueues jobs.

use std::collections::HashSet;
use std::sync::Arc;
use std::time::Duration;

use async_imap::Client;
use async_trait::async_trait;
use caviar_core::{
    Trigger, TriggerContext, TriggerError, TriggerHandler, TriggerKind, TriggerReport,
};
use caviar_protocol::{
    ApiErrorResponse, ConfigFieldSchema, ConfigFieldType, OutputFieldSchema, ProtonAuthRequest,
    ProtonBridgeStatus, ProtonSearchRequest, ProtonSearchResponse, TriggerTypeDescriptor,
};
use chrono::{Duration as ChronoDuration, Utc};
use futures_util::TryStreamExt;
use mail_parser::MessageParser;
use rustls::client::danger::{HandshakeSignatureValid, ServerCertVerified, ServerCertVerifier};
use rustls::pki_types::{CertificateDer, ServerName, UnixTime};
use rustls::{ClientConfig, DigitallySignedStruct, RootCertStore, SignatureScheme};
use serde::{Deserialize, Serialize};
use serde_json::json;
use thiserror::Error;
use tokio::io::{AsyncRead, AsyncWrite};
use tokio::net::TcpStream;
use tokio_rustls::TlsConnector;

/// Trigger identifier for ProtonMail IMAP polling.
pub const TRIGGER_ID: &str = "protonmail_imap";

/// Workspace filename written by this trigger containing parsed email metadata.
pub const EMAIL_METADATA_FILE: &str = "email.json";

/// IMAP transport encryption mode.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ImapTlsMode {
    #[default]
    Starttls,
    Tls,
    Plain,
}

impl<'de> Deserialize<'de> for ImapTlsMode {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: serde::Deserializer<'de>,
    {
        let raw = String::deserialize(deserializer)?;
        match raw.trim().to_ascii_lowercase().as_str() {
            "starttls" => Ok(Self::Starttls),
            "tls" | "ssl" => Ok(Self::Tls),
            "plain" | "none" => Ok(Self::Plain),
            other => Err(serde::de::Error::custom(format!(
                "invalid imap tls_mode '{other}'; expected 'starttls', 'tls', or 'plain'"
            ))),
        }
    }
}

/// Optional shared internal header name sent to `caviar-proton-sidecar`.
pub const SIDECAR_TOKEN_HEADER: &str = "x-sidecar-token";

/// Configuration for [`ProtonMailImapTrigger`], deserialized from `triggers.protonmail_imap`.
///
/// When `sidecar_url` is set (e.g. `http://protonmail-bridge:8090`), the trigger uses plain
/// HTTP against `caviar-proton-sidecar` and requires zero IMAP credentials in Caviar.
/// Otherwise it connects directly over IMAP using `host`/`port` and `CAVIAR_IMAP_*` secrets.
#[derive(Clone, Serialize, Deserialize)]
pub struct ProtonMailImapConfig {
    #[serde(default)]
    pub enabled: bool,
    /// Base URL of the `caviar-proton-sidecar` HTTP API (e.g. `http://protonmail-bridge:8090`).
    #[serde(default)]
    pub sidecar_url: String,
    /// Optional shared internal secret sent via `X-Sidecar-Token`.
    #[serde(default)]
    pub sidecar_token: Option<String>,
    #[serde(default = "default_host")]
    pub host: String,
    #[serde(default = "default_port")]
    pub port: u16,
    #[serde(default)]
    pub tls_mode: ImapTlsMode,
    /// Accept self-signed TLS certificates from a local Proton Mail Bridge sidecar.
    #[serde(default = "default_accept_invalid_certs")]
    pub accept_invalid_certs: bool,
    #[serde(default = "default_folder")]
    pub folder: String,
    #[serde(default = "default_poll_interval_secs")]
    pub poll_interval_secs: u64,
    #[serde(default = "default_lookback_hours")]
    pub lookback_hours: u64,
    #[serde(default)]
    pub sender_filter: String,
    #[serde(default)]
    pub subject_contains: String,
    /// When true, skip matching emails that have no PDF attachments.
    #[serde(default)]
    pub require_pdf: bool,
    #[serde(default = "default_topic")]
    pub topic: String,
    #[serde(default)]
    pub username: String,
    #[serde(default)]
    pub password: String,
}

impl std::fmt::Debug for ProtonMailImapConfig {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ProtonMailImapConfig")
            .field("enabled", &self.enabled)
            .field("sidecar_url", &self.sidecar_url)
            .field(
                "sidecar_token",
                &self.sidecar_token.as_ref().map(|_| "<redacted>"),
            )
            .field("host", &self.host)
            .field("port", &self.port)
            .field("tls_mode", &self.tls_mode)
            .field("accept_invalid_certs", &self.accept_invalid_certs)
            .field("folder", &self.folder)
            .field("poll_interval_secs", &self.poll_interval_secs)
            .field("lookback_hours", &self.lookback_hours)
            .field("sender_filter", &self.sender_filter)
            .field("subject_contains", &self.subject_contains)
            .field("require_pdf", &self.require_pdf)
            .field("topic", &self.topic)
            .field("username", &self.username)
            .field("password", &"<redacted>")
            .finish()
    }
}

impl Default for ProtonMailImapConfig {
    fn default() -> Self {
        Self {
            enabled: false,
            sidecar_url: String::new(),
            sidecar_token: None,
            host: default_host(),
            port: default_port(),
            tls_mode: ImapTlsMode::Starttls,
            accept_invalid_certs: default_accept_invalid_certs(),
            folder: default_folder(),
            poll_interval_secs: default_poll_interval_secs(),
            lookback_hours: default_lookback_hours(),
            sender_filter: String::new(),
            subject_contains: String::new(),
            require_pdf: false,
            topic: default_topic(),
            username: String::new(),
            password: String::new(),
        }
    }
}

fn default_host() -> String {
    "protonmail-bridge".to_string()
}

const fn default_port() -> u16 {
    1143
}

const fn default_accept_invalid_certs() -> bool {
    true
}

fn default_folder() -> String {
    "INBOX".to_string()
}

const fn default_poll_interval_secs() -> u64 {
    3600
}

const fn default_lookback_hours() -> u64 {
    24
}

fn default_topic() -> String {
    crate::TOPIC_EV_CHARGING_INVOICE.to_string()
}

/// Raw RFC 822 email fetched from IMAP.
#[derive(Debug, Clone)]
pub struct RawImapMessage {
    pub uid: u32,
    pub raw_rfc822: Vec<u8>,
}

/// Result of a single IMAP mailbox poll.
#[derive(Debug, Clone, Default)]
pub struct ImapFetchBatch {
    pub uid_validity: Option<u32>,
    pub messages: Vec<RawImapMessage>,
}

/// Metadata written to `email.json` inside each job workspace.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct EmailMetadata {
    pub message_id: String,
    pub uid: u32,
    pub from: String,
    pub subject: String,
    pub date: Option<String>,
    pub body_text: String,
    pub attachments: Vec<String>,
}

/// Errors produced while connecting to or querying IMAP.
#[derive(Debug, Error)]
pub enum ImapError {
    #[error("IMAP credentials (username/password) are not configured")]
    MissingCredentials,

    #[error("invalid TLS server name '{0}'")]
    InvalidServerName(String),

    #[error("network I/O error: {0}")]
    Io(#[from] std::io::Error),

    #[error("TLS configuration error: {0}")]
    Tls(String),

    #[error("IMAP protocol/auth error: {0}")]
    Imap(String),
}

/// Pluggable IMAP fetch backend (real `async-imap` in production, mock in tests).
#[async_trait]
pub trait ImapFetcher: Send + Sync {
    async fn fetch_matching(&self, folder: &str, query: &str) -> Result<ImapFetchBatch, ImapError>;
}

/// Production IMAP fetcher backed by `async-imap` + `tokio-rustls`.
#[derive(Debug, Clone)]
pub struct AsyncImapFetcher {
    config: ProtonMailImapConfig,
}

impl AsyncImapFetcher {
    #[must_use]
    pub fn new(config: ProtonMailImapConfig) -> Self {
        Self { config }
    }

    fn build_tls_connector(&self) -> Result<TlsConnector, ImapError> {
        let provider = ring_crypto_provider();
        let builder = ClientConfig::builder_with_provider(Arc::clone(&provider))
            .with_safe_default_protocol_versions()
            .map_err(|err| ImapError::Tls(err.to_string()))?;

        let tls_config = if self.config.accept_invalid_certs {
            builder
                .dangerous()
                .with_custom_certificate_verifier(Arc::new(AcceptSelfSignedBridgeCert(provider)))
                .with_no_client_auth()
        } else {
            let mut roots = RootCertStore::empty();
            roots.extend(webpki_roots::TLS_SERVER_ROOTS.iter().cloned());
            builder.with_root_certificates(roots).with_no_client_auth()
        };

        Ok(TlsConnector::from(Arc::new(tls_config)))
    }
}

#[async_trait]
impl ImapFetcher for AsyncImapFetcher {
    async fn fetch_matching(&self, folder: &str, query: &str) -> Result<ImapFetchBatch, ImapError> {
        if self.config.username.trim().is_empty() || self.config.password.is_empty() {
            return Err(ImapError::MissingCredentials);
        }

        let addr = format!("{}:{}", self.config.host, self.config.port);
        let tcp = TcpStream::connect(&addr).await?;

        match self.config.tls_mode {
            ImapTlsMode::Plain => {
                let mut client = Client::new(tcp);
                let _greeting = client.read_response().await?;
                poll_authenticated_client(
                    client,
                    &self.config.username,
                    &self.config.password,
                    folder,
                    query,
                )
                .await
            }
            ImapTlsMode::Tls => {
                let connector = self.build_tls_connector()?;
                let server_name = ServerName::try_from(self.config.host.clone())
                    .map_err(|_| ImapError::InvalidServerName(self.config.host.clone()))?;
                let tls_stream = connector.connect(server_name, tcp).await?;
                let mut client = Client::new(tls_stream);
                let _greeting = client.read_response().await?;
                poll_authenticated_client(
                    client,
                    &self.config.username,
                    &self.config.password,
                    folder,
                    query,
                )
                .await
            }
            ImapTlsMode::Starttls => {
                let mut plain_client = Client::new(tcp);
                let _greeting = plain_client.read_response().await?;
                plain_client
                    .run_command_and_check_ok("STARTTLS", None)
                    .await
                    .map_err(|err| ImapError::Imap(format!("STARTTLS failed: {err}")))?;

                let raw_tcp = plain_client.into_inner();
                let connector = self.build_tls_connector()?;
                let server_name = ServerName::try_from(self.config.host.clone())
                    .map_err(|_| ImapError::InvalidServerName(self.config.host.clone()))?;
                let tls_stream = connector.connect(server_name, raw_tcp).await?;
                let client = Client::new(tls_stream);

                poll_authenticated_client(
                    client,
                    &self.config.username,
                    &self.config.password,
                    folder,
                    query,
                )
                .await
            }
        }
    }
}

async fn poll_authenticated_client<T>(
    client: Client<T>,
    username: &str,
    password: &str,
    folder: &str,
    query: &str,
) -> Result<ImapFetchBatch, ImapError>
where
    T: AsyncRead + AsyncWrite + Unpin + std::fmt::Debug + Send,
{
    let mut session = client
        .login(username, password)
        .await
        .map_err(|(err, _)| ImapError::Imap(format!("IMAP login failed: {err}")))?;

    let mailbox = session
        .select(folder)
        .await
        .map_err(|err| ImapError::Imap(format!("SELECT '{folder}' failed: {err}")))?;
    let uid_validity = mailbox.uid_validity;

    let uid_set = session
        .uid_search(query)
        .await
        .map_err(|err| ImapError::Imap(format!("UID SEARCH '{query}' failed: {err}")))?;

    let mut uids: Vec<u32> = uid_set.into_iter().collect();
    uids.sort_unstable();

    let mut messages = Vec::with_capacity(uids.len());
    if !uids.is_empty() {
        let uid_list = uids
            .iter()
            .map(u32::to_string)
            .collect::<Vec<_>>()
            .join(",");

        let mut fetch_stream = session
            .uid_fetch(uid_list, "(UID BODY.PEEK[])")
            .await
            .map_err(|err| ImapError::Imap(format!("UID FETCH failed: {err}")))?;

        while let Some(fetched) = fetch_stream
            .try_next()
            .await
            .map_err(|err| ImapError::Imap(format!("UID FETCH stream error: {err}")))?
        {
            if let (Some(uid), Some(body)) = (fetched.uid, fetched.body()) {
                messages.push(RawImapMessage {
                    uid,
                    raw_rfc822: body.to_vec(),
                });
            }
        }
    }

    let _ = session.logout().await;

    messages.sort_by_key(|m| m.uid);
    Ok(ImapFetchBatch {
        uid_validity,
        messages,
    })
}

#[allow(deprecated)]
fn ring_crypto_provider() -> Arc<rustls::crypto::CryptoProvider> {
    Arc::new(rustls::crypto::ring::default_provider())
}

/// TLS certificate verifier used strictly for the local Docker Proton Mail Bridge
/// sidecar's self-signed certificate when `accept_invalid_certs = true`.
#[derive(Debug)]
struct AcceptSelfSignedBridgeCert(Arc<rustls::crypto::CryptoProvider>);

impl ServerCertVerifier for AcceptSelfSignedBridgeCert {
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

/// Errors produced by [`ProtonSidecarClient`].
#[derive(Debug, Error)]
pub enum SidecarClientError {
    #[error("failed to reach Proton Bridge sidecar: {0}")]
    Transport(#[from] reqwest::Error),

    #[error("Proton Bridge sidecar returned HTTP {status}: {message}")]
    HttpStatus { status: u16, message: String },
}

/// Plain HTTP client talking to `caviar-proton-sidecar`.
#[derive(Debug, Clone)]
pub struct ProtonSidecarClient {
    base_url: String,
    token: Option<String>,
    http: reqwest::Client,
}

impl ProtonSidecarClient {
    /// Creates a new sidecar client pointing at `base_url`.
    #[must_use]
    pub fn new(base_url: impl Into<String>, token: Option<String>) -> Self {
        crate::ensure_rustls_crypto_provider();
        let http = reqwest::Client::builder()
            .timeout(Duration::from_secs(60))
            .build()
            .unwrap_or_default();
        Self {
            base_url: base_url.into().trim_end_matches('/').to_string(),
            token: token.filter(|t| !t.trim().is_empty()),
            http,
        }
    }

    fn attach_token(&self, req: reqwest::RequestBuilder) -> reqwest::RequestBuilder {
        match &self.token {
            Some(tok) => req.header(SIDECAR_TOKEN_HEADER, tok),
            None => req,
        }
    }

    /// Queries `GET /status` on the sidecar.
    pub async fn status(&self) -> Result<ProtonBridgeStatus, SidecarClientError> {
        let url = format!("{}/status", self.base_url);
        let resp = self.attach_token(self.http.get(url)).send().await?;
        parse_sidecar_json(resp).await
    }

    /// Sends ephemeral credentials to `POST /auth` on the sidecar.
    pub async fn authenticate(
        &self,
        payload: &ProtonAuthRequest,
    ) -> Result<ProtonBridgeStatus, SidecarClientError> {
        let url = format!("{}/auth", self.base_url);
        let resp = self
            .attach_token(self.http.post(url).json(payload))
            .send()
            .await?;
        parse_sidecar_json(resp).await
    }

    /// Calls `POST /logout` on the sidecar.
    pub async fn logout(&self) -> Result<ProtonBridgeStatus, SidecarClientError> {
        let url = format!("{}/logout", self.base_url);
        let resp = self.attach_token(self.http.post(url)).send().await?;
        parse_sidecar_json(resp).await
    }

    /// Calls `POST /messages/search` to fetch lightweight email metadata without attachments.
    pub async fn search_messages(
        &self,
        payload: &ProtonSearchRequest,
    ) -> Result<ProtonSearchResponse, SidecarClientError> {
        let url = format!("{}/messages/search", self.base_url);
        let resp = self
            .attach_token(self.http.post(url).json(payload))
            .send()
            .await?;
        parse_sidecar_json(resp).await
    }

    /// Downloads raw binary attachment bytes via `GET /messages/{uid}/attachments/{index}`.
    pub async fn download_attachment(
        &self,
        folder: &str,
        uid: u32,
        index: usize,
    ) -> Result<Vec<u8>, SidecarClientError> {
        let url = format!("{}/messages/{uid}/attachments/{index}", self.base_url);
        let resp = self
            .attach_token(self.http.get(url).query(&[("folder", folder)]))
            .send()
            .await?;

        if !resp.status().is_success() {
            return Err(extract_sidecar_http_error(resp).await);
        }
        Ok(resp.bytes().await?.to_vec())
    }
}

async fn parse_sidecar_json<T: serde::de::DeserializeOwned>(
    resp: reqwest::Response,
) -> Result<T, SidecarClientError> {
    if !resp.status().is_success() {
        return Err(extract_sidecar_http_error(resp).await);
    }
    Ok(resp.json::<T>().await?)
}

async fn extract_sidecar_http_error(resp: reqwest::Response) -> SidecarClientError {
    let status = resp.status().as_u16();
    let body = resp.text().await.unwrap_or_default();
    let message = serde_json::from_str::<ApiErrorResponse>(&body)
        .map(|e| e.error)
        .unwrap_or_else(|_| {
            if body.trim().is_empty() {
                format!("HTTP {status}")
            } else {
                body
            }
        });
    SidecarClientError::HttpStatus { status, message }
}

/// Trigger that polls Proton Mail Bridge (via HTTP sidecar or direct IMAP) and enqueues jobs.
pub struct ProtonMailImapTrigger {
    config: ProtonMailImapConfig,
    fetcher: Arc<dyn ImapFetcher>,
    sidecar: Option<ProtonSidecarClient>,
}

#[derive(Debug, Clone, Deserialize)]
struct ProtonMailTriggerParams {
    #[serde(default = "default_folder")]
    folder: String,
    #[serde(default = "default_lookback_hours")]
    lookback_hours: u64,
    #[serde(default)]
    sender_filter: String,
    #[serde(default)]
    subject_contains: String,
    #[serde(default)]
    require_pdf: bool,
}

impl Default for ProtonMailTriggerParams {
    fn default() -> Self {
        Self {
            folder: default_folder(),
            lookback_hours: default_lookback_hours(),
            sender_filter: String::new(),
            subject_contains: String::new(),
            require_pdf: false,
        }
    }
}

impl From<&ProtonMailImapConfig> for ProtonMailTriggerParams {
    fn from(cfg: &ProtonMailImapConfig) -> Self {
        Self {
            folder: cfg.folder.clone(),
            lookback_hours: cfg.lookback_hours,
            sender_filter: cfg.sender_filter.clone(),
            subject_contains: cfg.subject_contains.clone(),
            require_pdf: cfg.require_pdf,
        }
    }
}

impl ProtonMailImapTrigger {
    /// Builds a production [`ProtonMailImapTrigger`]: uses HTTP sidecar mode when
    /// `config.sidecar_url` is set, otherwise falls back to direct `async-imap`.
    #[must_use]
    pub fn from_config(config: ProtonMailImapConfig) -> Self {
        let sidecar = if config.sidecar_url.trim().is_empty() {
            None
        } else {
            Some(ProtonSidecarClient::new(
                config.sidecar_url.clone(),
                config.sidecar_token.clone(),
            ))
        };
        let fetcher = Arc::new(AsyncImapFetcher::new(config.clone()));
        Self {
            config,
            fetcher,
            sidecar,
        }
    }

    /// Builds a [`ProtonMailImapTrigger`] with a custom [`ImapFetcher`] (useful for tests).
    #[must_use]
    pub fn with_fetcher(config: ProtonMailImapConfig, fetcher: Arc<dyn ImapFetcher>) -> Self {
        Self {
            config,
            fetcher,
            sidecar: None,
        }
    }

    async fn run_with_params(
        &self,
        ctx: &TriggerContext,
        params: &ProtonMailTriggerParams,
    ) -> Result<TriggerReport, TriggerError> {
        if let Some(sidecar) = &self.sidecar {
            return self.run_via_sidecar(sidecar, ctx, params).await;
        }
        self.run_via_imap(ctx, params).await
    }

    async fn run_via_sidecar(
        &self,
        sidecar: &ProtonSidecarClient,
        ctx: &TriggerContext,
        params: &ProtonMailTriggerParams,
    ) -> Result<TriggerReport, TriggerError> {
        let req = ProtonSearchRequest {
            folder: params.folder.clone(),
            lookback_hours: params.lookback_hours,
            sender_filter: params.sender_filter.clone(),
            subject_contains: params.subject_contains.clone(),
            require_pdf: params.require_pdf,
        };

        let batch = sidecar
            .search_messages(&req)
            .await
            .map_err(|err| TriggerError::Execution(err.to_string()))?;

        let mut report = TriggerReport::default();
        let mut max_uid: Option<u32> = None;

        for msg in batch.messages {
            max_uid = Some(max_uid.map_or(msg.uid, |prev| prev.max(msg.uid)));

            // Deduplicate before downloading any attachment bytes!
            if ctx.has_processed(&msg.message_id).await? {
                report.events_skipped += 1;
                continue;
            }

            let is_dynamic = ctx.workflow_id().is_some();
            let draft = if is_dynamic {
                ctx.create_job_for_workflow(Some(msg.message_id.clone()), json!({}))
                    .await?
            } else {
                ctx.create_job(
                    self.config.topic.clone(),
                    Some(msg.message_id.clone()),
                    json!({
                        "sender": msg.from,
                        "subject": msg.subject,
                        "uid": msg.uid,
                    }),
                )
                .await?
            };

            let mut saved_attachments = Vec::with_capacity(msg.attachments.len());
            for att in &msg.attachments {
                let bytes = sidecar
                    .download_attachment(&params.folder, msg.uid, att.index)
                    .await
                    .map_err(|err| TriggerError::Execution(err.to_string()))?;
                draft.workspace().write_bytes(&att.filename, &bytes).await?;
                saved_attachments.push(att.filename.clone());
            }

            let email_meta = EmailMetadata {
                message_id: msg.message_id,
                uid: msg.uid,
                from: msg.from,
                subject: msg.subject,
                date: msg.date,
                body_text: msg.body_text,
                attachments: saved_attachments,
            };
            if is_dynamic {
                let trigger_val = serde_json::to_value(&email_meta)
                    .map_err(|err| TriggerError::Execution(err.to_string()))?;
                draft.workspace().write_trigger_output(&trigger_val).await?;
            } else {
                draft
                    .workspace()
                    .write_json(EMAIL_METADATA_FILE, &email_meta)
                    .await?;
            }

            match draft.commit().await? {
                Some(job_id) => {
                    tracing::info!(
                        %job_id,
                        uid = msg.uid,
                        trigger_id = ctx.trigger_id(),
                        "enqueued job from ProtonMail HTTP sidecar"
                    );
                    report.jobs_enqueued += 1;
                }
                None => report.events_skipped += 1,
            }
        }

        if let Some(last_uid) = max_uid {
            ctx.save_cursor(json!({
                "uid_validity": batch.uid_validity,
                "last_uid": last_uid,
            }))
            .await?;
        }

        Ok(report)
    }

    async fn run_via_imap(
        &self,
        ctx: &TriggerContext,
        params: &ProtonMailTriggerParams,
    ) -> Result<TriggerReport, TriggerError> {
        let query = build_search_query_for(params);
        let batch = self
            .fetcher
            .fetch_matching(&params.folder, &query)
            .await
            .map_err(|err| TriggerError::Execution(err.to_string()))?;

        let mut report = TriggerReport::default();
        let mut max_uid: Option<u32> = None;

        for raw_msg in &batch.messages {
            max_uid = Some(max_uid.map_or(raw_msg.uid, |prev| prev.max(raw_msg.uid)));

            let Some(parsed) = MessageParser::default().parse(&raw_msg.raw_rfc822) else {
                tracing::warn!(uid = raw_msg.uid, "skipping unparseable RFC 822 email");
                report.events_skipped += 1;
                continue;
            };

            let from_text = format_from_header(&parsed);
            let subject = parsed.subject().unwrap_or_default().to_string();

            if !matches_filter(&from_text, &params.sender_filter)
                || !matches_filter(&subject, &params.subject_contains)
            {
                report.events_skipped += 1;
                continue;
            }

            let external_id = parsed
                .message_id()
                .map(str::trim)
                .filter(|id| !id.is_empty())
                .map(ToString::to_string)
                .unwrap_or_else(|| {
                    format!("uid:{}:{}", batch.uid_validity.unwrap_or(0), raw_msg.uid)
                });

            if ctx.has_processed(&external_id).await? {
                report.events_skipped += 1;
                continue;
            }

            let pdf_attachments = extract_pdf_attachments(&parsed);
            if params.require_pdf && pdf_attachments.is_empty() {
                tracing::debug!(
                    uid = raw_msg.uid,
                    subject = %subject,
                    "skipping matching email without PDF attachments"
                );
                report.events_skipped += 1;
                continue;
            }

            let body_text = parsed
                .body_text(0)
                .map(|c| c.into_owned())
                .unwrap_or_default();
            let date_str = parsed.date().map(|d| d.to_rfc3339());
            let attachment_names: Vec<String> = pdf_attachments
                .iter()
                .map(|(name, _)| name.clone())
                .collect();

            let email_meta = EmailMetadata {
                message_id: external_id.clone(),
                uid: raw_msg.uid,
                from: from_text.clone(),
                subject: subject.clone(),
                date: date_str,
                body_text,
                attachments: attachment_names,
            };

            let is_dynamic = ctx.workflow_id().is_some();
            let draft = if is_dynamic {
                let trigger_val = serde_json::to_value(&email_meta)
                    .map_err(|err| TriggerError::Execution(err.to_string()))?;
                ctx.create_job_for_workflow(Some(external_id), trigger_val)
                    .await?
            } else {
                let d = ctx
                    .create_job(
                        self.config.topic.clone(),
                        Some(external_id),
                        json!({
                            "sender": from_text,
                            "subject": subject,
                            "uid": raw_msg.uid,
                        }),
                    )
                    .await?;
                d.workspace()
                    .write_json(EMAIL_METADATA_FILE, &email_meta)
                    .await?;
                d
            };

            for (filename, bytes) in pdf_attachments {
                draft.workspace().write_bytes(&filename, &bytes).await?;
            }

            match draft.commit().await? {
                Some(job_id) => {
                    tracing::info!(
                        %job_id,
                        uid = raw_msg.uid,
                        trigger_id = ctx.trigger_id(),
                        "enqueued job from ProtonMail IMAP message"
                    );
                    report.jobs_enqueued += 1;
                }
                None => {
                    report.events_skipped += 1;
                }
            }
        }

        if let Some(last_uid) = max_uid {
            ctx.save_cursor(json!({
                "uid_validity": batch.uid_validity,
                "last_uid": last_uid,
            }))
            .await?;
        }

        Ok(report)
    }

    /// Builds the IMAP `UID SEARCH` query string from lookback and optional filters.
    #[must_use]
    pub fn build_search_query(&self) -> String {
        build_search_query_for(&ProtonMailTriggerParams::from(&self.config))
    }
}

fn build_search_query_for(params: &ProtonMailTriggerParams) -> String {
    let since = Utc::now()
        - ChronoDuration::hours(i64::try_from(params.lookback_hours.max(1)).unwrap_or(24));
    let since_str = since.format("%d-%b-%Y").to_string();

    let mut parts = vec![format!("SINCE {since_str}")];
    if !params.sender_filter.trim().is_empty() {
        let escaped = escape_imap_quoted(params.sender_filter.trim());
        parts.push(format!("FROM \"{escaped}\""));
    }
    if !params.subject_contains.trim().is_empty() {
        let escaped = escape_imap_quoted(params.subject_contains.trim());
        parts.push(format!("SUBJECT \"{escaped}\""));
    }
    parts.join(" ")
}

fn escape_imap_quoted(input: &str) -> String {
    input.replace('\\', "\\\\").replace('"', "\\\"")
}

#[async_trait]
impl Trigger for ProtonMailImapTrigger {
    fn id(&self) -> &str {
        TRIGGER_ID
    }

    fn kind(&self) -> TriggerKind {
        if self.config.enabled {
            TriggerKind::Interval(Duration::from_secs(self.config.poll_interval_secs.max(60)))
        } else {
            TriggerKind::ManualOnly
        }
    }

    async fn run(&self, ctx: &TriggerContext) -> Result<TriggerReport, TriggerError> {
        let params = ProtonMailTriggerParams::from(&self.config);
        self.run_with_params(ctx, &params).await
    }
}

#[async_trait]
impl TriggerHandler for ProtonMailImapTrigger {
    fn descriptor(&self) -> TriggerTypeDescriptor {
        TriggerTypeDescriptor {
            type_id: TRIGGER_ID.to_string(),
            display_name: "Proton Mail IMAP".to_string(),
            description: "Polls Proton Mail Bridge (HTTP sidecar or direct IMAP) for matching emails and saves trigger.json + PDF attachments."
                .to_string(),
            supports_schedule: true,
            config_schema: vec![
                ConfigFieldSchema {
                    key: "folder".to_string(),
                    label: "Mailbox Folder".to_string(),
                    field_type: ConfigFieldType::String,
                    required: false,
                    supports_templates: false,
                    default_value: Some(json!("INBOX")),
                    description: "IMAP folder to poll (e.g. INBOX).".to_string(),
                },
                ConfigFieldSchema {
                    key: "lookback_hours".to_string(),
                    label: "Lookback Hours".to_string(),
                    field_type: ConfigFieldType::Integer,
                    required: false,
                    supports_templates: false,
                    default_value: Some(json!(24)),
                    description: "How many hours back to search for messages.".to_string(),
                },
                ConfigFieldSchema {
                    key: "sender_filter".to_string(),
                    label: "Sender Filter".to_string(),
                    field_type: ConfigFieldType::String,
                    required: false,
                    supports_templates: false,
                    default_value: Some(json!("")),
                    description: "Case-insensitive substring matched against the From header."
                        .to_string(),
                },
                ConfigFieldSchema {
                    key: "subject_contains".to_string(),
                    label: "Subject Contains".to_string(),
                    field_type: ConfigFieldType::String,
                    required: false,
                    supports_templates: false,
                    default_value: Some(json!("")),
                    description: "Case-insensitive substring matched against the Subject header."
                        .to_string(),
                },
                ConfigFieldSchema {
                    key: "require_pdf".to_string(),
                    label: "Require PDF Attachment".to_string(),
                    field_type: ConfigFieldType::Boolean,
                    required: false,
                    supports_templates: false,
                    default_value: Some(json!(false)),
                    description: "When checked, skip matching emails that do not include a PDF."
                        .to_string(),
                },
            ],
            outputs_schema: vec![
                OutputFieldSchema {
                    key: "message_id".to_string(),
                    description: "Email Message-ID (or UID fallback).".to_string(),
                },
                OutputFieldSchema {
                    key: "uid".to_string(),
                    description: "IMAP message UID.".to_string(),
                },
                OutputFieldSchema {
                    key: "from".to_string(),
                    description: "Sender email address.".to_string(),
                },
                OutputFieldSchema {
                    key: "subject".to_string(),
                    description: "Email subject line.".to_string(),
                },
                OutputFieldSchema {
                    key: "date".to_string(),
                    description: "RFC 3339 timestamp string (or null).".to_string(),
                },
                OutputFieldSchema {
                    key: "body_text".to_string(),
                    description: "Plain text body of the email.".to_string(),
                },
                OutputFieldSchema {
                    key: "attachments".to_string(),
                    description: "Array of saved PDF filenames in the job workspace.".to_string(),
                },
            ],
        }
    }

    async fn run(
        &self,
        ctx: &TriggerContext,
        config: &serde_json::Value,
    ) -> Result<TriggerReport, TriggerError> {
        let params: ProtonMailTriggerParams = if config.is_null() {
            ProtonMailTriggerParams::default()
        } else {
            serde_json::from_value(config.clone()).map_err(|err| {
                TriggerError::Execution(format!("invalid protonmail_imap trigger config: {err}"))
            })?
        };
        self.run_with_params(ctx, &params).await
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

fn format_from_header(msg: &mail_parser::Message<'_>) -> String {
    let Some(list) = msg.from() else {
        return String::new();
    };
    list.mailboxes()
        .filter_map(|mb| mb.address().map(ToString::to_string))
        .collect::<Vec<_>>()
        .join(", ")
}

fn extract_pdf_attachments(msg: &mail_parser::Message<'_>) -> Vec<(String, Vec<u8>)> {
    let mut results = Vec::new();
    let mut used_names = HashSet::new();

    for (idx, part) in msg.attachments().enumerate() {
        let raw_name = part.attachment_name().unwrap_or("");
        let is_pdf = part.is_content_type("application", "pdf")
            || raw_name.to_ascii_lowercase().ends_with(".pdf");
        if !is_pdf {
            continue;
        }

        let base_name = sanitize_pdf_filename(raw_name, idx + 1);
        let unique_name = deduplicate_filename(&base_name, &mut used_names);
        let bytes = part.decoded().into_owned();
        results.push((unique_name, bytes));
    }

    results
}

fn sanitize_pdf_filename(raw: &str, fallback_index: usize) -> String {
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
        return format!("attachment_{fallback_index}.pdf");
    }
    if cleaned.to_ascii_lowercase().ends_with(".pdf") {
        cleaned.to_string()
    } else {
        format!("{cleaned}.pdf")
    }
}

fn deduplicate_filename(name: &str, used: &mut HashSet<String>) -> String {
    if used.insert(name.to_ascii_lowercase()) {
        return name.to_string();
    }
    let stem = name
        .strip_suffix(".pdf")
        .or_else(|| name.strip_suffix(".PDF"))
        .unwrap_or(name);
    let mut counter = 2usize;
    loop {
        let candidate = format!("{stem}_{counter}.pdf");
        if used.insert(candidate.to_ascii_lowercase()) {
            return candidate;
        }
        counter += 1;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sanitizes_and_deduplicates_pdf_filenames() {
        assert_eq!(sanitize_pdf_filename("../evil/inv 01.pdf", 1), "inv_01.pdf");
        assert_eq!(sanitize_pdf_filename("", 2), "attachment_2.pdf");
        assert_eq!(sanitize_pdf_filename("report", 3), "report.pdf");

        let mut used = HashSet::new();
        assert_eq!(
            deduplicate_filename("invoice.pdf", &mut used),
            "invoice.pdf"
        );
        assert_eq!(
            deduplicate_filename("invoice.pdf", &mut used),
            "invoice_2.pdf"
        );
        assert_eq!(
            deduplicate_filename("INVOICE.PDF", &mut used),
            "INVOICE_3.pdf"
        );
    }

    #[test]
    fn builds_imap_search_query_with_filters() {
        let cfg = ProtonMailImapConfig {
            sender_filter: "billing@evcharge.example".to_string(),
            subject_contains: "Invoice".to_string(),
            lookback_hours: 48,
            ..Default::default()
        };
        let trigger = ProtonMailImapTrigger::from_config(cfg);
        let q = trigger.build_search_query();
        assert!(q.starts_with("SINCE "));
        assert!(q.contains("FROM \"billing@evcharge.example\""));
        assert!(q.contains("SUBJECT \"Invoice\""));
    }
}
