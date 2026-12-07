//! Bootstrap settings read from process environment variables.
//!
//! Only what is needed before `config.json` can be loaded lives here; everything else is
//! runtime configuration (see [`crate::config`]).

use std::collections::HashMap;
use std::fmt;
use std::net::SocketAddr;
use std::path::PathBuf;

pub const ENV_PASSWORD: &str = "CAVIAR_PASSWORD";
pub const ENV_DATA_FOLDER: &str = "CAVIAR_DATA_FOLDER";
pub const ENV_BIND_ADDR: &str = "CAVIAR_BIND_ADDR";
pub const ENV_SECURE_COOKIES: &str = "CAVIAR_SECURE_COOKIES";

pub const DEFAULT_DATA_FOLDER: &str = ".caviar";
pub const DEFAULT_BIND_ADDR: &str = "0.0.0.0:8080";

#[derive(Debug, thiserror::Error, PartialEq, Eq)]
pub enum EnvError {
    #[error("{ENV_PASSWORD} is required")]
    MissingPassword,
    #[error("{ENV_PASSWORD} must not be blank")]
    BlankPassword,
    #[error("invalid value for {var}: {value:?} ({reason})")]
    Invalid {
        var: &'static str,
        value: String,
        reason: String,
    },
}

/// Process-level settings. Build it with [`AppEnv::from_os_env`] in `main`, and with
/// [`AppEnv::from_pairs`] in tests so global environment is never mutated.
#[derive(Clone)]
pub struct AppEnv {
    pub password: String,
    pub data_folder: PathBuf,
    pub bind_addr: SocketAddr,
    pub secure_cookies: bool,
}

impl AppEnv {
    pub fn from_os_env() -> Result<Self, EnvError> {
        Self::from_pairs(std::env::vars())
    }

    pub fn from_pairs<I, K, V>(pairs: I) -> Result<Self, EnvError>
    where
        I: IntoIterator<Item = (K, V)>,
        K: Into<String>,
        V: Into<String>,
    {
        let vars: HashMap<String, String> = pairs
            .into_iter()
            .map(|(k, v)| (k.into(), v.into()))
            .collect();
        // Optional variables set to an empty string are treated as unset.
        let optional = |name: &str| vars.get(name).map(|v| v.trim()).filter(|v| !v.is_empty());

        let password = vars.get(ENV_PASSWORD).ok_or(EnvError::MissingPassword)?;
        if password.trim().is_empty() {
            return Err(EnvError::BlankPassword);
        }

        let data_folder = PathBuf::from(optional(ENV_DATA_FOLDER).unwrap_or(DEFAULT_DATA_FOLDER));

        let bind_raw = optional(ENV_BIND_ADDR).unwrap_or(DEFAULT_BIND_ADDR);
        let bind_addr =
            bind_raw
                .parse()
                .map_err(|e: std::net::AddrParseError| EnvError::Invalid {
                    var: ENV_BIND_ADDR,
                    value: bind_raw.to_string(),
                    reason: e.to_string(),
                })?;

        let secure_cookies = match optional(ENV_SECURE_COOKIES) {
            None => true,
            Some(v) => match v.to_ascii_lowercase().as_str() {
                "true" | "1" | "yes" | "on" => true,
                "false" | "0" | "no" | "off" => false,
                _ => {
                    return Err(EnvError::Invalid {
                        var: ENV_SECURE_COOKIES,
                        value: v.to_string(),
                        reason: "expected true/false/1/0".into(),
                    });
                }
            },
        };

        Ok(Self {
            password: password.clone(),
            data_folder,
            bind_addr,
            secure_cookies,
        })
    }
}

impl fmt::Debug for AppEnv {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("AppEnv")
            .field("password", &"<redacted>")
            .field("data_folder", &self.data_folder)
            .field("bind_addr", &self.bind_addr)
            .field("secure_cookies", &self.secure_cookies)
            .finish()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn missing_password_errors() {
        let err = AppEnv::from_pairs([(ENV_DATA_FOLDER, "/data")]).unwrap_err();
        assert_eq!(err, EnvError::MissingPassword);
    }

    #[test]
    fn blank_password_errors() {
        for blank in ["", "   ", "\t\n"] {
            let err = AppEnv::from_pairs([(ENV_PASSWORD, blank)]).unwrap_err();
            assert_eq!(err, EnvError::BlankPassword);
        }
    }

    #[test]
    fn defaults_apply() {
        let env = AppEnv::from_pairs([(ENV_PASSWORD, "s3cret")]).unwrap();
        assert_eq!(env.password, "s3cret");
        assert_eq!(env.data_folder, PathBuf::from(".caviar"));
        assert_eq!(env.bind_addr, "0.0.0.0:8080".parse().unwrap());
        assert!(env.secure_cookies);
    }

    #[test]
    fn empty_optionals_use_defaults() {
        let env = AppEnv::from_pairs([
            (ENV_PASSWORD, "pw"),
            (ENV_DATA_FOLDER, ""),
            (ENV_BIND_ADDR, " "),
            (ENV_SECURE_COOKIES, ""),
        ])
        .unwrap();
        assert_eq!(env.data_folder, PathBuf::from(".caviar"));
        assert_eq!(env.bind_addr, "0.0.0.0:8080".parse().unwrap());
        assert!(env.secure_cookies);
    }

    #[test]
    fn custom_values_parse() {
        let env = AppEnv::from_pairs([
            (ENV_PASSWORD, "pw"),
            (ENV_DATA_FOLDER, "/var/lib/caviar"),
            (ENV_BIND_ADDR, "127.0.0.1:9000"),
            (ENV_SECURE_COOKIES, "false"),
        ])
        .unwrap();
        assert_eq!(env.data_folder, PathBuf::from("/var/lib/caviar"));
        assert_eq!(env.bind_addr, "127.0.0.1:9000".parse().unwrap());
        assert!(!env.secure_cookies);

        let env = AppEnv::from_pairs([(ENV_PASSWORD, "pw"), (ENV_SECURE_COOKIES, "0")]).unwrap();
        assert!(!env.secure_cookies);
    }

    #[test]
    fn invalid_values_error() {
        let err =
            AppEnv::from_pairs([(ENV_PASSWORD, "pw"), (ENV_BIND_ADDR, "not-an-addr")]).unwrap_err();
        assert!(matches!(
            err,
            EnvError::Invalid {
                var: ENV_BIND_ADDR,
                ..
            }
        ));

        let err =
            AppEnv::from_pairs([(ENV_PASSWORD, "pw"), (ENV_SECURE_COOKIES, "maybe")]).unwrap_err();
        assert!(matches!(
            err,
            EnvError::Invalid {
                var: ENV_SECURE_COOKIES,
                ..
            }
        ));
    }

    #[test]
    fn debug_hides_password() {
        let env = AppEnv::from_pairs([(ENV_PASSWORD, "super-secret-value")]).unwrap();
        let dbg = format!("{env:?}");
        assert!(!dbg.contains("super-secret-value"));
        assert!(dbg.contains("<redacted>"));
    }
}
