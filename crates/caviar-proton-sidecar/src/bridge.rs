//! Manages the local `proton-bridge` process lifecycle and interactive CLI
//! authentication via PTY without persisting user credentials.

use std::fmt;
use std::io::{Read, Write};
use std::sync::Arc;
use std::time::{Duration, Instant};

use async_trait::async_trait;
use caviar_protocol::ProtonAuthRequest;
use portable_pty::{CommandBuilder, PtySize, native_pty_system};
use thiserror::Error;
use tokio::net::TcpStream;
use tokio::process::{Child, Command};
use tokio::sync::Mutex;

/// Ephemeral in-memory local IMAP credentials issued by `proton-bridge`.
///
/// Never logged or written to Caviar config/storage.
#[derive(Clone, PartialEq, Eq)]
pub struct BridgeCredentials {
    pub username: String,
    pub password: String,
}

impl fmt::Debug for BridgeCredentials {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("BridgeCredentials")
            .field("username", &self.username)
            .field("password", &"<redacted>")
            .finish()
    }
}

/// Errors produced by [`BridgeController`] operations.
#[derive(Debug, Error)]
pub enum BridgeError {
    #[error("invalid authentication input: {0}")]
    BadRequest(String),

    #[error("Proton Mail authentication failed: {0}")]
    AuthFailed(String),

    #[error("bridge process/PTY error: {0}")]
    Process(String),
}

/// Abstraction over managing `proton-bridge` authentication and daemon state.
#[async_trait]
pub trait BridgeController: Send + Sync {
    /// Returns currently cached in-memory Bridge IMAP credentials, if authenticated.
    async fn credentials(&self) -> Option<BridgeCredentials>;

    /// Attempts to load an already-authenticated Bridge account from the local vault
    /// on startup and starts the non-interactive IMAP daemon if present.
    async fn bootstrap(&self) -> Result<Option<BridgeCredentials>, BridgeError>;

    /// Authenticates Proton Mail Bridge with ephemeral user credentials, retrieves
    /// local Bridge IMAP credentials in memory, and starts the IMAP daemon.
    async fn authenticate(&self, req: ProtonAuthRequest) -> Result<BridgeCredentials, BridgeError>;

    /// Logs out of Proton Mail Bridge and clears in-memory credentials.
    async fn logout(&self) -> Result<(), BridgeError>;

    /// Stops any managed `proton-bridge` daemon child cleanly.
    async fn shutdown(&self);
}

/// Production [`BridgeController`] driving `proton-bridge --cli` via PTY and running
/// `proton-bridge --noninteractive` as a supervised child process.
pub struct CliBridgeController {
    bridge_bin: String,
    imap_host: String,
    imap_port: u16,
    state: Arc<Mutex<BridgeRuntimeState>>,
}

struct BridgeRuntimeState {
    credentials: Option<BridgeCredentials>,
    daemon: Option<Child>,
}

impl CliBridgeController {
    #[must_use]
    pub fn new(
        bridge_bin: impl Into<String>,
        imap_host: impl Into<String>,
        imap_port: u16,
    ) -> Self {
        Self {
            bridge_bin: bridge_bin.into(),
            imap_host: imap_host.into(),
            imap_port,
            state: Arc::new(Mutex::new(BridgeRuntimeState {
                credentials: None,
                daemon: None,
            })),
        }
    }

    async fn stop_daemon_locked(state: &mut BridgeRuntimeState) {
        if let Some(mut child) = state.daemon.take() {
            let _ = child.kill().await;
            let _ = child.wait().await;
        }
    }

    async fn start_daemon_locked(&self, state: &mut BridgeRuntimeState) -> Result<(), BridgeError> {
        Self::stop_daemon_locked(state).await;

        let child = Command::new(&self.bridge_bin)
            .arg("--noninteractive")
            .kill_on_drop(true)
            .spawn()
            .map_err(|err| {
                BridgeError::Process(format!("failed to spawn '{}': {err}", self.bridge_bin))
            })?;

        state.daemon = Some(child);
        self.wait_for_imap_port().await;
        Ok(())
    }

    async fn wait_for_imap_port(&self) {
        let addr = format!("{}:{}", self.imap_host, self.imap_port);
        let deadline = Instant::now() + Duration::from_secs(20);
        while Instant::now() < deadline {
            if TcpStream::connect(&addr).await.is_ok() {
                // Allow Gluon a brief moment to finish unlocking the local IMAP user DB.
                tokio::time::sleep(Duration::from_secs(2)).await;
                return;
            }
            tokio::time::sleep(Duration::from_millis(250)).await;
        }
        tracing::warn!(%addr, "timed out waiting for local proton-bridge IMAP port to open");
    }
}

#[async_trait]
impl BridgeController for CliBridgeController {
    async fn credentials(&self) -> Option<BridgeCredentials> {
        let mut guard = self.state.lock().await;
        let creds = guard.credentials.clone()?;

        let needs_restart = match guard.daemon.as_mut() {
            None => true,
            Some(child) => match child.try_wait() {
                Ok(Some(status)) => {
                    tracing::warn!(
                        ?status,
                        "local proton-bridge daemon exited unexpectedly; restarting"
                    );
                    guard.daemon = None;
                    true
                }
                Ok(None) => false,
                Err(err) => {
                    tracing::warn!(%err, "failed to poll proton-bridge daemon status; restarting");
                    true
                }
            },
        };

        if needs_restart && let Err(err) = self.start_daemon_locked(&mut guard).await {
            tracing::error!(%err, "failed to restart local proton-bridge daemon");
        }

        Some(creds)
    }

    async fn bootstrap(&self) -> Result<Option<BridgeCredentials>, BridgeError> {
        let mut guard = self.state.lock().await;
        Self::stop_daemon_locked(&mut guard).await;

        let bin = self.bridge_bin.clone();
        let output = tokio::task::spawn_blocking(move || run_cli_info(&bin))
            .await
            .map_err(|e| BridgeError::Process(e.to_string()))??;

        if let Some(creds) = parse_bridge_info_output(&output) {
            tracing::info!(account = %creds.username, "loaded existing proton-bridge session");
            guard.credentials = Some(creds.clone());
            self.start_daemon_locked(&mut guard).await?;
            Ok(Some(creds))
        } else {
            tracing::info!("proton-bridge is not authenticated yet; waiting for /auth");
            guard.credentials = None;
            Ok(None)
        }
    }

    async fn authenticate(&self, req: ProtonAuthRequest) -> Result<BridgeCredentials, BridgeError> {
        if req.email.trim().is_empty() || req.password.is_empty() {
            return Err(BridgeError::BadRequest(
                "email and password are required".to_string(),
            ));
        }

        let mut guard = self.state.lock().await;
        Self::stop_daemon_locked(&mut guard).await;

        let bin = self.bridge_bin.clone();
        let creds = tokio::task::spawn_blocking(move || run_cli_login(&bin, &req))
            .await
            .map_err(|e| BridgeError::Process(e.to_string()))??;

        guard.credentials = Some(creds.clone());
        self.start_daemon_locked(&mut guard).await?;
        Ok(creds)
    }

    async fn logout(&self) -> Result<(), BridgeError> {
        let mut guard = self.state.lock().await;
        Self::stop_daemon_locked(&mut guard).await;

        let bin = self.bridge_bin.clone();
        let _ = tokio::task::spawn_blocking(move || run_cli_logout(&bin)).await;
        guard.credentials = None;
        Ok(())
    }

    async fn shutdown(&self) {
        let mut guard = self.state.lock().await;
        Self::stop_daemon_locked(&mut guard).await;
    }
}

struct BridgePtySession {
    reader: Box<dyn Read + Send>,
    writer: Box<dyn Write + Send>,
    child: Box<dyn portable_pty::Child + Send + Sync>,
}

fn spawn_bridge_cli_pty(bridge_bin: &str) -> Result<BridgePtySession, BridgeError> {
    let pty_system = native_pty_system();
    let pair = pty_system
        .openpty(PtySize {
            rows: 40,
            cols: 120,
            pixel_width: 0,
            pixel_height: 0,
        })
        .map_err(|e| BridgeError::Process(format!("openpty failed: {e}")))?;

    let mut cmd = CommandBuilder::new(bridge_bin);
    cmd.arg("--cli");
    let child = pair
        .slave
        .spawn_command(cmd)
        .map_err(|e| BridgeError::Process(format!("failed to spawn '{bridge_bin} --cli': {e}")))?;
    drop(pair.slave);

    let reader = pair
        .master
        .try_clone_reader()
        .map_err(|e| BridgeError::Process(format!("pty reader failed: {e}")))?;
    let writer = pair
        .master
        .take_writer()
        .map_err(|e| BridgeError::Process(format!("pty writer failed: {e}")))?;

    Ok(BridgePtySession {
        reader,
        writer,
        child,
    })
}

fn read_until_any(
    reader: &mut dyn Read,
    buffer: &mut String,
    needles: &[&str],
    timeout: Duration,
) -> Result<Option<usize>, BridgeError> {
    let deadline = Instant::now() + timeout;
    let mut chunk = [0u8; 2048];
    let mut search_from = 0usize;

    loop {
        let clean = strip_ansi(&buffer[search_from..]);
        let lower = clean.to_ascii_lowercase();
        for (idx, needle) in needles.iter().enumerate() {
            if lower.contains(&needle.to_ascii_lowercase()) {
                return Ok(Some(idx));
            }
        }

        if Instant::now() >= deadline {
            return Ok(None);
        }

        match reader.read(&mut chunk) {
            Ok(0) => return Ok(None),
            Ok(n) => {
                buffer.push_str(&String::from_utf8_lossy(&chunk[..n]));
                if buffer.len() > 16 * 1024 {
                    search_from = buffer.len().saturating_sub(8 * 1024);
                }
            }
            Err(err) if err.kind() == std::io::ErrorKind::Interrupted => continue,
            Err(err) => {
                return Err(BridgeError::Process(format!("pty read failed: {err}")));
            }
        }
    }
}

fn send_line(writer: &mut dyn Write, line: &str) -> Result<(), BridgeError> {
    writeln!(writer, "{line}")
        .and_then(|()| writer.flush())
        .map_err(|e| BridgeError::Process(format!("pty write failed: {e}")))
}

/// Sends a command at the `ishell` `>>>` prompt and drains the echoed command line
/// (including `ishell`'s per-character `>>> ` redraws) up to the first `\n` after it.
/// Any bytes received *after* that newline are returned so subsequent reads never lose data.
fn send_shell_command(
    reader: &mut dyn Read,
    writer: &mut dyn Write,
    cmd: &str,
) -> Result<String, BridgeError> {
    send_line(writer, cmd)?;
    let mut buf = String::new();
    let deadline = Instant::now() + Duration::from_secs(10);
    let mut chunk = [0u8; 2048];

    loop {
        if let Some(nl) = buf.find('\n') {
            return Ok(buf[nl + 1..].to_string());
        }
        if Instant::now() >= deadline {
            return Ok(buf);
        }
        match reader.read(&mut chunk) {
            Ok(0) => return Ok(buf),
            Ok(n) => buf.push_str(&String::from_utf8_lossy(&chunk[..n])),
            Err(err) if err.kind() == std::io::ErrorKind::Interrupted => continue,
            Err(err) => return Err(BridgeError::Process(format!("pty read failed: {err}"))),
        }
    }
}

/// Runs `info` inside an active `proton-bridge --cli` PTY session, matching on
/// semantic `info` output (`Security:`, `currently locked`, `no active accounts`)
/// instead of `>>>` so async `Sync (...)` log lines and `ishell` prompt redraws
/// can never prematurely truncate the response.
fn query_cli_info_until_unlocked(
    reader: &mut dyn Read,
    writer: &mut dyn Write,
) -> Result<String, BridgeError> {
    let mut last_captured = String::new();
    let mut empty_attempts = 0u32;

    for attempt in 0..15 {
        if attempt > 0 {
            std::thread::sleep(Duration::from_secs(2));
        }
        let mut out = send_shell_command(reader, writer, "info")?;
        let matched = read_until_any(
            reader,
            &mut out,
            &[
                "security:",
                "no active accounts",
                "no accounts",
                "please add an account",
                "currently locked",
                "please wait",
            ],
            Duration::from_secs(4),
        )?;
        let captured = strip_ansi(&out);
        if parse_bridge_info_output(&captured).is_some() {
            return Ok(captured);
        }
        let lower = captured.to_ascii_lowercase();
        last_captured = captured;

        match matched {
            Some(1..=3) => break, // Definitely no accounts configured.
            Some(4 | 5) => {
                tracing::debug!(
                    attempt = attempt + 1,
                    "proton-bridge account still unlocking; retrying 'info'"
                );
            }
            _ => {
                if lower.contains("sync") || lower.contains("configuration for") {
                    tracing::debug!(
                        attempt = attempt + 1,
                        "proton-bridge emitted sync/partial output during 'info'; retrying"
                    );
                } else {
                    empty_attempts += 1;
                    if empty_attempts >= 2 {
                        break;
                    }
                }
            }
        }
    }
    Ok(last_captured)
}

fn run_cli_info(bridge_bin: &str) -> Result<String, BridgeError> {
    let BridgePtySession {
        mut reader,
        mut writer,
        mut child,
    } = spawn_bridge_cli_pty(bridge_bin)?;
    let mut buf = String::new();
    let _ = read_until_any(&mut *reader, &mut buf, &[">>>"], Duration::from_secs(15))?;

    let captured = query_cli_info_until_unlocked(&mut *reader, &mut *writer)?;

    let _ = send_line(&mut *writer, "exit");
    let _ = child.kill();
    let _ = child.wait();
    Ok(captured)
}

fn run_cli_logout(bridge_bin: &str) -> Result<(), BridgeError> {
    let BridgePtySession {
        mut reader,
        mut writer,
        mut child,
    } = spawn_bridge_cli_pty(bridge_bin)?;
    let mut buf = String::new();
    let _ = read_until_any(&mut *reader, &mut buf, &[">>>"], Duration::from_secs(15))?;

    let mut out = send_shell_command(&mut *reader, &mut *writer, "logout 0")?;
    let matched = read_until_any(
        &mut *reader,
        &mut out,
        &["are you sure", ">>>"],
        Duration::from_secs(15),
    )?;
    if matched == Some(0) {
        let mut confirm_out = send_shell_command(&mut *reader, &mut *writer, "yes")?;
        let _ = read_until_any(
            &mut *reader,
            &mut confirm_out,
            &[">>>"],
            Duration::from_secs(15),
        )?;
    }
    let _ = send_line(&mut *writer, "exit");
    let _ = child.kill();
    let _ = child.wait();
    Ok(())
}

fn run_cli_login(
    bridge_bin: &str,
    req: &ProtonAuthRequest,
) -> Result<BridgeCredentials, BridgeError> {
    let BridgePtySession {
        mut reader,
        mut writer,
        mut child,
    } = spawn_bridge_cli_pty(bridge_bin)?;
    let mut buf = String::new();

    let ready = read_until_any(&mut *reader, &mut buf, &[">>>"], Duration::from_secs(15))?;
    if ready.is_none() {
        let _ = child.kill();
        return Err(BridgeError::Process(
            "timed out waiting for proton-bridge CLI prompt".to_string(),
        ));
    }

    let mut buf = send_shell_command(&mut *reader, &mut *writer, "login")?;
    let matched = read_until_any(
        &mut *reader,
        &mut buf,
        &["username:", "already logged in"],
        Duration::from_secs(15),
    )?;
    if matched != Some(0) {
        let _ = send_line(&mut *writer, "exit");
        let _ = child.kill();
        return Err(BridgeError::AuthFailed(
            "did not receive Username prompt from proton-bridge".to_string(),
        ));
    }

    let mut buf = send_shell_command(&mut *reader, &mut *writer, req.email.trim())?;
    let matched = read_until_any(
        &mut *reader,
        &mut buf,
        &["password:"],
        Duration::from_secs(15),
    )?;
    if matched.is_none() {
        let _ = child.kill();
        return Err(BridgeError::AuthFailed(
            "did not receive Password prompt from proton-bridge".to_string(),
        ));
    }

    // `Password:` disables echo in ishell, so send directly and inspect post-auth output.
    let mut buf = String::new();
    send_line(&mut *writer, &req.password)?;

    for _ in 0..5 {
        let state = read_until_any(
            &mut *reader,
            &mut buf,
            &[
                "two factor code:",
                "mailbox password:",
                "was added successfully",
                "incorrect",
                "invalid",
                "failed",
                "wrong",
                ">>>",
            ],
            Duration::from_secs(45),
        )?;

        match state {
            Some(0) => {
                let Some(totp) = req.totp.as_deref().map(str::trim).filter(|s| !s.is_empty())
                else {
                    let _ = child.kill();
                    return Err(BridgeError::BadRequest(
                        "2FA code is required for this Proton account".to_string(),
                    ));
                };
                buf = send_shell_command(&mut *reader, &mut *writer, totp)?;
            }
            Some(1) => {
                let Some(mb_pw) = req.mailbox_password.as_deref().filter(|s| !s.is_empty()) else {
                    let _ = child.kill();
                    return Err(BridgeError::BadRequest(
                        "mailbox password is required for two-password Proton accounts".to_string(),
                    ));
                };
                buf = String::new();
                send_line(&mut *writer, mb_pw)?;
            }
            Some(2) => {
                let _ = read_until_any(&mut *reader, &mut buf, &[">>>"], Duration::from_secs(15))?;
                break;
            }
            Some(3..=6) => {
                let _ = child.kill();
                return Err(BridgeError::AuthFailed(
                    "invalid Proton credentials or 2FA code".to_string(),
                ));
            }
            Some(7) => break,
            None => {
                let _ = child.kill();
                return Err(BridgeError::AuthFailed(
                    "timed out waiting for Proton Mail login response".to_string(),
                ));
            }
            Some(_) => break,
        }
    }

    let info_output = query_cli_info_until_unlocked(&mut *reader, &mut *writer)?;

    let _ = send_line(&mut *writer, "exit");
    let _ = child.kill();
    let _ = child.wait();

    parse_bridge_info_output(&info_output).ok_or_else(|| {
        BridgeError::AuthFailed(
            "login did not yield local IMAP credentials from proton-bridge 'info'".to_string(),
        )
    })
}

/// Strips ANSI CSI escape sequences from terminal output.
#[must_use]
pub fn strip_ansi(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    let mut chars = input.chars().peekable();
    while let Some(ch) = chars.next() {
        if ch == '\x1b' {
            if chars.peek() == Some(&'[') {
                let _ = chars.next();
                for seq in chars.by_ref() {
                    if ('@'..='~').contains(&seq) {
                        break;
                    }
                }
            }
            continue;
        }
        out.push(ch);
    }
    out
}

/// Parses `Username:` and `Password:` fields from `proton-bridge --cli` `info` output.
#[must_use]
pub fn parse_bridge_info_output(raw: &str) -> Option<BridgeCredentials> {
    let clean = strip_ansi(raw);
    let mut username: Option<String> = None;
    let mut password: Option<String> = None;

    for line in clean.lines() {
        let trimmed = line.trim();
        let lower = trimmed.to_ascii_lowercase();
        if let Some(rest) = lower.strip_prefix("username:") {
            let offset = trimmed.len() - rest.len();
            let val = trimmed[offset..].trim();
            if !val.is_empty() && username.is_none() {
                username = Some(val.to_string());
            }
        } else if let Some(rest) = lower.strip_prefix("password:") {
            let offset = trimmed.len() - rest.len();
            let val = trimmed[offset..].trim();
            if !val.is_empty() && password.is_none() {
                password = Some(val.to_string());
            }
        }
    }

    match (username, password) {
        (Some(username), Some(password)) => Some(BridgeCredentials { username, password }),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn strips_ansi_and_parses_proton_bridge_info_output() {
        let sample = "\x1b[1mConfiguration for user@proton.me\x1b[0m\r\n\
            IMAP Settings\r\n\
            Address:   127.0.0.1\r\n\
            IMAP port: 1143\r\n\
            Username:  user@proton.me\r\n\
            Password:  AbCdEf123456_BridgePass\r\n\
            Security:  STARTTLS\r\n";

        let creds = parse_bridge_info_output(sample).expect("parse credentials");
        assert_eq!(creds.username, "user@proton.me");
        assert_eq!(creds.password, "AbCdEf123456_BridgePass");
        assert!(!format!("{creds:?}").contains("AbCdEf123456_BridgePass"));
    }

    #[test]
    fn returns_none_when_no_account_configured() {
        let empty = "No active accounts found.\n>>> ";
        assert!(parse_bridge_info_output(empty).is_none());
    }
}
