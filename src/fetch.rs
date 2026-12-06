//! What a relay reports about a fetch.
//!
//! The relay uploads a fetched body on its own, as raw octets to
//! `POST /api/v1/relay/results/{request_id}/body`, before it posts the
//! job's result. The result carries only the metadata in [`Fetched`], and
//! Concourse checks the stored body against its length and digest.

use std::fmt;
use std::net::IpAddr;
use std::str::FromStr;
use std::time::Duration;

use serde::{Deserialize, Deserializer, Serialize, Serializer};
use sha2::Sha256;

use crate::Url;

/// The most bytes one fetch may return, whatever limit the job asks for.
pub const MAX_BYTES: u64 = 32 * 1024 * 1024;

/// How long a relay spends on one fetch, redirects and body included. It
/// is longer than a SQL job's 30 s and shorter than the app's 120 s tool
/// timeout; Concourse waits longer than this, plus the body's upload.
pub const TIMEOUT: Duration = Duration::from_secs(60);

/// A fetch that returned a body.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Fetched {
    /// The HTTP status of the final response. It isn't named `status`
    /// because a job result already uses that key for its outcome.
    pub http_status: u16,
    /// The URL that served the body, once redirects were followed.
    pub final_url: Url,
    /// The redirects the relay followed, in order. Empty when the first URL
    /// answered; never longer than the relay's redirect limit.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub redirects: Vec<Hop>,
    /// The body's length in bytes.
    pub length: u64,
    /// The body's SHA-256.
    pub sha256: Digest,
    /// How long the whole fetch took, redirects and body included.
    pub duration_ms: u32,
}

/// One redirect the relay followed.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Hop {
    /// The URL that answered with the redirect.
    pub url: Url,
    /// The redirect's 3xx status.
    pub status: u16,
    /// How long the hop's request took.
    pub duration_ms: u32,
}

/// Why a fetch returned no body.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "code", rename_all = "snake_case")]
pub enum Failure {
    /// The relay's configuration doesn't enable egress.
    Disabled,
    /// The URL, or a redirect's location, isn't a URL the relay can request.
    Malformed { url: String },
    /// The URL isn't https.
    Scheme { url: Url },
    /// A hop's host matches none of the job's allowed patterns: an IP
    /// address, or a host the organization didn't list.
    Destination { host: String },
    /// A hop asks for a port other than https's 443.
    Port { host: String, port: u16 },
    /// The URL carries a user name or password.
    Credentials,
    /// The host has a loopback, private, link-local, metadata or otherwise
    /// non-public address.
    Address { host: String, address: IpAddr },
    /// DNS gave the host no address.
    Unresolved { host: String, reason: String },
    /// The fetch was redirected more times than the relay follows.
    Redirects,
    /// A redirect led from https to http.
    Downgrade,
    /// The server answered with a status other than success or redirect.
    Status { url: Url, status: u16 },
    /// The body is longer than the limit.
    TooLarge { limit: u64 },
    /// The fetch took longer than [`TIMEOUT`].
    Timeout,
    /// The request failed on the network.
    Network { url: Url, reason: String },
    /// Concourse didn't take the body's upload.
    Upload { status: Option<u16>, reason: String },
}

/// A SHA-256 digest, written as 64 lowercase hex digits.
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub struct Digest([u8; 32]);

/// Why text isn't a [`Digest`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DigestError;

impl Digest {
    /// The SHA-256 of `bytes`.
    pub fn of(bytes: &[u8]) -> Self {
        use sha2::Digest as _;
        Self(Sha256::digest(bytes).into())
    }

    /// The digest's 32 bytes.
    pub fn as_bytes(&self) -> &[u8; 32] {
        &self.0
    }
}

impl Failure {
    /// The failure's `code`, as its JSON carries it: a stable name a log or
    /// an audit record can keep without the URL some failures hold.
    pub fn code(&self) -> &'static str {
        match self {
            Self::Disabled => "disabled",
            Self::Malformed { .. } => "malformed",
            Self::Scheme { .. } => "scheme",
            Self::Destination { .. } => "destination",
            Self::Port { .. } => "port",
            Self::Credentials => "credentials",
            Self::Address { .. } => "address",
            Self::Unresolved { .. } => "unresolved",
            Self::Redirects => "redirects",
            Self::Downgrade => "downgrade",
            Self::Status { .. } => "status",
            Self::TooLarge { .. } => "too_large",
            Self::Timeout => "timeout",
            Self::Network { .. } => "network",
            Self::Upload { .. } => "upload",
        }
    }
}

impl fmt::Display for Digest {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        for byte in self.0 {
            write!(f, "{byte:02x}")?;
        }
        Ok(())
    }
}

impl fmt::Debug for Digest {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "Digest({self})")
    }
}

impl FromStr for Digest {
    type Err = DigestError;

    fn from_str(text: &str) -> Result<Self, DigestError> {
        let text = text.as_bytes();
        if text.len() != 64 {
            return Err(DigestError);
        }
        let mut bytes = [0u8; 32];
        for (byte, pair) in bytes.iter_mut().zip(text.chunks_exact(2)) {
            *byte = (nibble(pair[0])? << 4) | nibble(pair[1])?;
        }
        Ok(Self(bytes))
    }
}

impl fmt::Display for DigestError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("a SHA-256 digest is 64 lowercase hex digits")
    }
}

impl std::error::Error for DigestError {}

impl Serialize for Digest {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.collect_str(self)
    }
}

impl<'de> Deserialize<'de> for Digest {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let text = String::deserialize(deserializer)?;
        text.parse().map_err(serde::de::Error::custom)
    }
}

fn nibble(digit: u8) -> Result<u8, DigestError> {
    match digit {
        b'0'..=b'9' => Ok(digit - b'0'),
        b'a'..=b'f' => Ok(digit - b'a' + 10),
        _ => Err(DigestError),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn digest_of_empty_input_is_the_known_value() {
        assert_eq!(
            Digest::of(b"").to_string(),
            "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855"
        );
    }

    #[test]
    fn digest_round_trips_through_text() {
        let digest = Digest::of(b"logo");
        let parsed: Digest = digest.to_string().parse().unwrap();
        assert_eq!(parsed, digest);
    }

    #[test]
    fn digest_refuses_bad_text() {
        assert_eq!("abc".parse::<Digest>(), Err(DigestError));
        let upper = Digest::of(b"logo").to_string().to_uppercase();
        assert_eq!(upper.parse::<Digest>(), Err(DigestError));
    }

    #[test]
    fn fetched_round_trips() {
        let fetched = Fetched {
            http_status: 200,
            final_url: Url::parse("https://cdn.example.com/logo.png").unwrap(),
            redirects: Vec::new(),
            length: 4,
            sha256: Digest::of(b"logo"),
            duration_ms: 12,
        };
        let json = serde_json::to_string(&fetched).unwrap();
        let parsed: Fetched = serde_json::from_str(&json).unwrap();
        assert_eq!(parsed, fetched);
    }

    #[test]
    fn fetched_without_redirects_leaves_the_field_out() {
        let fetched = Fetched {
            http_status: 200,
            final_url: Url::parse("https://cdn.example.com/logo.png").unwrap(),
            redirects: Vec::new(),
            length: 4,
            sha256: Digest::of(b"logo"),
            duration_ms: 12,
        };
        let value = serde_json::to_value(&fetched).unwrap();
        assert!(value.get("redirects").is_none(), "{value}");
        let parsed: Fetched = serde_json::from_value(value).unwrap();
        assert_eq!(parsed, fetched);
    }

    #[test]
    fn fetched_redirects_round_trip_in_order() {
        let fetched = Fetched {
            http_status: 200,
            final_url: Url::parse("https://cdn.example.com/logo.png").unwrap(),
            redirects: vec![
                Hop {
                    url: Url::parse("https://example.com/logo.png").unwrap(),
                    status: 301,
                    duration_ms: 5,
                },
                Hop {
                    url: Url::parse("https://www.example.com/logo.png").unwrap(),
                    status: 302,
                    duration_ms: 7,
                },
            ],
            length: 4,
            sha256: Digest::of(b"logo"),
            duration_ms: 30,
        };
        let value = serde_json::to_value(&fetched).unwrap();
        assert_eq!(
            value["redirects"],
            serde_json::json!([
                { "url": "https://example.com/logo.png", "status": 301, "duration_ms": 5 },
                { "url": "https://www.example.com/logo.png", "status": 302, "duration_ms": 7 }
            ])
        );
        assert_eq!(value["duration_ms"], 30);
        let parsed: Fetched = serde_json::from_value(value).unwrap();
        assert_eq!(parsed, fetched);
    }

    #[test]
    fn failure_serializes_with_a_code() {
        let failure = Failure::Address {
            host: "intranet.example.com".into(),
            address: "10.0.0.7".parse().unwrap(),
        };
        let value = serde_json::to_value(&failure).unwrap();
        assert_eq!(
            value,
            serde_json::json!({ "code": "address", "host": "intranet.example.com", "address": "10.0.0.7" })
        );
        let parsed: Failure = serde_json::from_value(value).unwrap();
        assert_eq!(parsed, failure);
    }

    #[test]
    fn every_failure_round_trips() {
        let url = Url::parse("https://example.com/a.png").unwrap();
        let failures = [
            Failure::Disabled,
            Failure::Malformed { url: "::".into() },
            Failure::Scheme {
                url: Url::parse("http://example.com/").unwrap(),
            },
            Failure::Credentials,
            Failure::Destination {
                host: "evil.example.net".into(),
            },
            Failure::Port {
                host: "cdn.example.com".into(),
                port: 8443,
            },
            Failure::Address {
                host: "localhost".into(),
                address: "::1".parse().unwrap(),
            },
            Failure::Unresolved {
                host: "nowhere.invalid".into(),
                reason: "no address".into(),
            },
            Failure::Redirects,
            Failure::Downgrade,
            Failure::Status {
                url: url.clone(),
                status: 404,
            },
            Failure::TooLarge { limit: MAX_BYTES },
            Failure::Timeout,
            Failure::Network {
                url,
                reason: "reset".into(),
            },
            Failure::Upload {
                status: Some(413),
                reason: "too large".into(),
            },
        ];
        for failure in failures {
            let json = serde_json::to_string(&failure).unwrap();
            let parsed: Failure = serde_json::from_str(&json).unwrap();
            assert_eq!(parsed, failure, "{json}");
            let value: serde_json::Value = serde_json::from_str(&json).unwrap();
            assert_eq!(value["code"], failure.code(), "{json}");
        }
    }
}
