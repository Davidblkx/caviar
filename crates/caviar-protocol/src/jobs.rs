//! Job lifecycle enums shared by storage, engine and API.

use std::fmt;
use std::str::FromStr;

use serde::{Deserialize, Serialize};

macro_rules! string_enum {
    ($(#[$doc:meta])* $name:ident { $($variant:ident => $text:literal),+ $(,)? }) => {
        $(#[$doc])*
        #[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
        #[serde(rename_all = "snake_case")]
        pub enum $name {
            $($variant),+
        }

        impl $name {
            pub const ALL: &'static [$name] = &[$(Self::$variant),+];

            pub fn as_str(self) -> &'static str {
                match self {
                    $(Self::$variant => $text),+
                }
            }
        }

        impl fmt::Display for $name {
            fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str(self.as_str())
            }
        }

        impl FromStr for $name {
            type Err = String;

            fn from_str(s: &str) -> Result<Self, Self::Err> {
                match s {
                    $($text => Ok(Self::$variant),)+
                    other => Err(format!(concat!("unknown ", stringify!($name), " `{}`"), other)),
                }
            }
        }
    };
}

string_enum!(
    /// State of a job still in the `jobs` table.
    JobStatus {
        Ready => "ready",
        Running => "running",
        WaitingUser => "waiting_user",
        WaitingRetry => "waiting_retry",
        WaitingTime => "waiting_time",
        Failed => "failed",
    }
);

string_enum!(
    /// Final state of an archived job.
    HistoryStatus {
        Completed => "completed",
        Failed => "failed",
        Cancelled => "cancelled",
    }
);

string_enum!(
    /// What started a job.
    TriggerKind {
        Manual => "manual",
        Cron => "cron",
        Event => "event",
    }
);

string_enum!(
    /// How to retry a failed job.
    RetryMode {
        // Re-run the failed node with the job's original snapshot.
        Step => "step",
        // Restart from the entry node on the workflow's latest version.
        Latest => "latest",
    }
);

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn strings_roundtrip() {
        for s in JobStatus::ALL {
            assert_eq!(s.as_str().parse::<JobStatus>().unwrap(), *s);
            assert_eq!(serde_json::to_value(s).unwrap(), s.as_str());
        }
        for s in HistoryStatus::ALL {
            assert_eq!(s.as_str().parse::<HistoryStatus>().unwrap(), *s);
        }
        for s in TriggerKind::ALL {
            assert_eq!(s.as_str().parse::<TriggerKind>().unwrap(), *s);
        }
        assert_eq!("latest".parse::<RetryMode>().unwrap(), RetryMode::Latest);
        assert!("done".parse::<JobStatus>().is_err());
    }
}
