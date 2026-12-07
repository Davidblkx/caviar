//! Password verification, login rate limiting and token generation.

use std::collections::HashMap;
use std::fmt;
use std::sync::Mutex;
use std::time::{Duration, Instant};

use argon2::Argon2;
use argon2::password_hash::phc::PasswordHash;
use argon2::password_hash::{PasswordHasher, PasswordVerifier as _};
use base64::Engine as _;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use sha2::{Digest, Sha256};

/// Prefix of every API token secret.
pub const API_TOKEN_PREFIX: &str = "cvr_";
/// Characters of the random part shown in the visible token prefix.
const VISIBLE_PREFIX_CHARS: usize = 6;
/// Random bytes in session and API token secrets (256 bits).
const TOKEN_BYTES: usize = 32;

#[derive(Debug, thiserror::Error)]
pub enum AuthError {
    #[error("password must not be empty")]
    EmptyPassword,
    #[error("password hashing failed: {0}")]
    Hash(String),
}

/// The login password, kept only as an Argon2id PHC hash with a per-boot random salt.
pub struct PasswordVerifier {
    phc: String,
}

impl PasswordVerifier {
    pub fn from_plain(password: &str) -> Result<Self, AuthError> {
        if password.is_empty() {
            return Err(AuthError::EmptyPassword);
        }
        let phc = Argon2::default()
            .hash_password(password.as_bytes())
            .map_err(|e| AuthError::Hash(e.to_string()))?
            .to_string();
        Ok(Self { phc })
    }

    /// Constant-time check of `candidate`. CPU-heavy (tens of ms): call it from a blocking task.
    pub fn verify(&self, candidate: &str) -> bool {
        match PasswordHash::new(&self.phc) {
            Ok(hash) => Argon2::default()
                .verify_password(candidate.as_bytes(), &hash)
                .is_ok(),
            Err(_) => false,
        }
    }
}

impl fmt::Debug for PasswordVerifier {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("PasswordVerifier(<redacted>)")
    }
}

/// Sliding-window limiter for failed login attempts, keyed by client address.
#[derive(Debug)]
pub struct LoginRateLimiter {
    max_failures: usize,
    window: Duration,
    failures: Mutex<HashMap<String, Vec<Instant>>>,
}

impl Default for LoginRateLimiter {
    /// 10 failed attempts per minute.
    fn default() -> Self {
        Self::new(10, Duration::from_secs(60))
    }
}

impl LoginRateLimiter {
    pub fn new(max_failures: usize, window: Duration) -> Self {
        Self {
            max_failures,
            window,
            failures: Mutex::new(HashMap::new()),
        }
    }

    /// `Err(retry_after)` when `key` has used up its failed attempts in the current window.
    pub fn check(&self, key: &str, now: Instant) -> Result<(), Duration> {
        let mut map = self.lock();
        self.prune(&mut map, now);
        match map.get(key) {
            Some(attempts) if attempts.len() >= self.max_failures => {
                let oldest = attempts[0];
                Err(self.window.saturating_sub(now.duration_since(oldest)))
            }
            _ => Ok(()),
        }
    }

    pub fn record_failure(&self, key: &str, now: Instant) {
        let mut map = self.lock();
        self.prune(&mut map, now);
        map.entry(key.to_owned()).or_default().push(now);
    }

    /// Forgets failures for `key` (after a successful login).
    pub fn reset(&self, key: &str) {
        self.lock().remove(key);
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, HashMap<String, Vec<Instant>>> {
        // A poisoned lock only means another thread panicked mid-update; the data is
        // still a valid map of timestamps.
        self.failures.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn prune(&self, map: &mut HashMap<String, Vec<Instant>>, now: Instant) {
        map.retain(|_, attempts| {
            attempts.retain(|t| now.duration_since(*t) < self.window);
            !attempts.is_empty()
        });
    }
}

/// SHA-256 of a secret token, as lowercase hex. This is all that is ever stored.
pub fn hash_token(raw: &str) -> String {
    Sha256::digest(raw.as_bytes())
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

fn random_token() -> String {
    let mut bytes = [0u8; TOKEN_BYTES];
    rand::fill(&mut bytes);
    URL_SAFE_NO_PAD.encode(bytes)
}

/// New browser session secret: `(raw_token, sha256_hex)`.
pub fn generate_session_token() -> (String, String) {
    let raw = random_token();
    let hash = hash_token(&raw);
    (raw, hash)
}

/// New API token: `(raw_token, visible_prefix, sha256_hex)`, e.g. `cvr_9fK2ab…`.
pub fn generate_api_token() -> (String, String, String) {
    let random = random_token();
    let raw = format!("{API_TOKEN_PREFIX}{random}");
    let prefix = format!("{API_TOKEN_PREFIX}{}", &random[..VISIBLE_PREFIX_CHARS]);
    let hash = hash_token(&raw);
    (raw, prefix, hash)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn verifier_accepts_only_the_password() {
        let verifier = PasswordVerifier::from_plain("correct horse").unwrap();
        assert!(verifier.verify("correct horse"));
        assert!(!verifier.verify("correct horse "));
        assert!(!verifier.verify(""));
        assert!(!format!("{verifier:?}").contains("argon2"));
        assert!(PasswordVerifier::from_plain("").is_err());
    }

    #[test]
    fn rate_limiter_blocks_then_recovers() {
        let limiter = LoginRateLimiter::new(3, Duration::from_secs(60));
        let t0 = Instant::now();
        for i in 0..3 {
            assert!(limiter.check("1.2.3.4", t0).is_ok(), "attempt {i}");
            limiter.record_failure("1.2.3.4", t0);
        }
        let retry = limiter
            .check("1.2.3.4", t0 + Duration::from_secs(20))
            .unwrap_err();
        assert_eq!(retry, Duration::from_secs(40));
        // Other clients are unaffected.
        assert!(limiter.check("5.6.7.8", t0).is_ok());
        // Window passes.
        assert!(
            limiter
                .check("1.2.3.4", t0 + Duration::from_secs(61))
                .is_ok()
        );

        limiter.record_failure("9.9.9.9", t0);
        limiter.reset("9.9.9.9");
        assert!(limiter.lock().get("9.9.9.9").is_none());
    }

    #[test]
    fn tokens_are_random_and_hashed() {
        let (raw, hash) = generate_session_token();
        assert_eq!(raw.len(), 43);
        assert_eq!(hash, hash_token(&raw));
        assert_eq!(hash.len(), 64);
        assert_ne!(generate_session_token().0, raw);

        let (raw, prefix, hash) = generate_api_token();
        assert!(raw.starts_with("cvr_") && raw.starts_with(&prefix));
        assert_eq!(prefix.len(), 4 + VISIBLE_PREFIX_CHARS);
        assert_eq!(hash, hash_token(&raw));
    }

    #[test]
    fn hash_matches_known_vector() {
        assert_eq!(
            hash_token("abc"),
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
    }
}
