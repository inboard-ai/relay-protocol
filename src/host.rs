//! The hosts a fetch may reach, as an organization's destinations name
//! them. Hosts are read by the same rules as Concourse's
//! `module/workspace/src/egress/domain.rs` and Veere's
//! `model/src/project/intake/fetch/domain.rs`: lowercase, international
//! names in punycode, no trailing dot, at least two labels, never an IP
//! address.

use std::fmt;

use serde::{Deserialize, Serialize};

/// One host, or every host below one on a label boundary (`*.acme.com`),
/// that a fetch may reach. On the wire it is the text an administrator
/// wrote, normalized.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub struct Pattern(Kind);

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
enum Kind {
    /// This host alone.
    Exact(String),
    /// Every host below this one, though not the host itself.
    Below(String),
}

/// Why text isn't a host [`Pattern`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Invalid {
    Empty(String),
    Address(String),
    Shape(String),
    Label(String),
    Wildcard(String),
}

impl Pattern {
    /// The pattern `raw` names: a host such as `cdn.acme.com`, or `*.`
    /// before one.
    ///
    /// # Errors
    ///
    /// [`Invalid`] unless `raw` is a host, or `*.` and a host, of at
    /// least two labels and not an IP address.
    pub fn new(raw: &str) -> Result<Self, Invalid> {
        let trimmed = raw.trim();
        match trimmed.strip_prefix("*.") {
            Some(below) => Ok(Self(Kind::Below(domain(below, trimmed)?))),
            None => Ok(Self(Kind::Exact(domain(trimmed, trimmed)?))),
        }
    }

    /// Whether `host`, a parsed URL's host, is one this pattern names.
    pub fn matches(&self, host: &str) -> bool {
        let host = host.strip_suffix('.').unwrap_or(host);
        match &self.0 {
            Kind::Exact(domain) => host == domain,
            Kind::Below(domain) => host
                .strip_suffix(domain.as_str())
                .is_some_and(|head| head.len() > 1 && head.ends_with('.')),
        }
    }
}

impl fmt::Display for Pattern {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match &self.0 {
            Kind::Exact(domain) => f.write_str(domain),
            Kind::Below(domain) => write!(f, "*.{domain}"),
        }
    }
}

impl TryFrom<String> for Pattern {
    type Error = Invalid;

    fn try_from(raw: String) -> Result<Self, Invalid> {
        Self::new(&raw)
    }
}

impl From<Pattern> for String {
    fn from(pattern: Pattern) -> Self {
        pattern.to_string()
    }
}

impl fmt::Display for Invalid {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Empty(_) => f.write_str("a destination names a host, and this one is blank"),
            Self::Address(raw) => write!(f, "“{raw}” is an IP address, not a host"),
            Self::Shape(raw) => write!(f, "“{raw}” is not a host name"),
            Self::Label(raw) => write!(f, "“{raw}” names a single label"),
            Self::Wildcard(raw) => write!(f, "“{raw}” uses * other than as its first label"),
        }
    }
}

impl std::error::Error for Invalid {}

/// `host` normalized as a URL's host is; `raw` is what errors quote.
fn domain(host: &str, raw: &str) -> Result<String, Invalid> {
    let host = host.strip_suffix('.').unwrap_or(host);
    if host.is_empty() {
        return Err(Invalid::Empty(raw.to_owned()));
    }
    let bare = host.trim_start_matches('[').trim_end_matches(']');
    if bare.parse::<std::net::IpAddr>().is_ok() {
        return Err(Invalid::Address(raw.to_owned()));
    }
    if host.contains('*') {
        return Err(Invalid::Wildcard(raw.to_owned()));
    }
    if host.chars().any(|c| {
        c.is_whitespace() || matches!(c, '/' | '\\' | ':' | '@' | '?' | '#' | '%' | '[' | ']')
    }) {
        return Err(Invalid::Shape(raw.to_owned()));
    }
    let domain = match url::Host::parse(host) {
        Ok(url::Host::Domain(domain)) => domain,
        Ok(url::Host::Ipv4(_) | url::Host::Ipv6(_)) => {
            return Err(Invalid::Address(raw.to_owned()))
        }
        Err(_) => return Err(Invalid::Shape(raw.to_owned())),
    };
    if domain.split('.').any(str::is_empty) {
        return Err(Invalid::Shape(raw.to_owned()));
    }
    if !domain.contains('.') {
        return Err(Invalid::Label(raw.to_owned()));
    }
    Ok(domain)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn patterns_normalize_as_url_hosts_do() {
        assert_eq!(
            Pattern::new(" CDN.Acme.com. ").unwrap().to_string(),
            "cdn.acme.com"
        );
        assert_eq!(
            Pattern::new("*.Acme.COM").unwrap().to_string(),
            "*.acme.com"
        );
        assert_eq!(
            Pattern::new("bücher.de").unwrap().to_string(),
            "xn--bcher-kva.de"
        );
    }

    #[test]
    fn patterns_refuse_what_is_not_a_host() {
        assert_eq!(Pattern::new(""), Err(Invalid::Empty(String::new())));
        assert_eq!(
            Pattern::new("10.0.0.7"),
            Err(Invalid::Address("10.0.0.7".into()))
        );
        assert_eq!(Pattern::new("[::1]"), Err(Invalid::Address("[::1]".into())));
        assert_eq!(
            Pattern::new("localhost"),
            Err(Invalid::Label("localhost".into()))
        );
        assert_eq!(
            Pattern::new("cdn.*.com"),
            Err(Invalid::Wildcard("cdn.*.com".into()))
        );
        assert_eq!(
            Pattern::new("https://acme.com/"),
            Err(Invalid::Shape("https://acme.com/".into()))
        );
    }

    #[test]
    fn exact_pattern_names_its_host_alone() {
        let pattern = Pattern::new("cdn.acme.com").unwrap();
        assert!(pattern.matches("cdn.acme.com"));
        assert!(pattern.matches("cdn.acme.com."));
        assert!(!pattern.matches("img.cdn.acme.com"));
        assert!(!pattern.matches("acme.com"));
    }

    #[test]
    fn wildcard_names_hosts_below_on_a_label_boundary() {
        let pattern = Pattern::new("*.acme.com").unwrap();
        assert!(pattern.matches("cdn.acme.com"));
        assert!(pattern.matches("a.b.acme.com"));
        assert!(!pattern.matches("acme.com"));
        assert!(!pattern.matches("notacme.com"));
        assert!(!pattern.matches(".acme.com"));
    }

    #[test]
    fn patterns_round_trip_as_strings_and_refuse_bad_ones() {
        let patterns = vec![
            Pattern::new("cdn.acme.com").unwrap(),
            Pattern::new("*.acme.com").unwrap(),
        ];
        let json = serde_json::to_string(&patterns).unwrap();
        assert_eq!(json, r#"["cdn.acme.com","*.acme.com"]"#);
        let parsed: Vec<Pattern> = serde_json::from_str(&json).unwrap();
        assert_eq!(parsed, patterns);
        assert!(serde_json::from_str::<Pattern>(r#""10.0.0.7""#).is_err());
    }
}
