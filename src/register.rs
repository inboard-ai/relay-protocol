//! What a relay announces when it registers with Concourse.

use serde::{Deserialize, Serialize};

/// The body of `POST /api/v1/relay/register`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Registration {
    /// The databases the relay reaches.
    pub connections: Vec<Connection>,
    /// The kinds of job the relay accepts beyond SQL.
    #[serde(default)]
    pub capabilities: Vec<Capability>,
}

/// A database the relay reaches, named by the relay's own id.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Connection {
    pub id: String,
    pub name: String,
    pub dialect: String,
}

/// A kind of job a relay accepts beyond SQL.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Capability {
    /// The relay runs [`Action::Fetch`](crate::job::Action::Fetch): its own
    /// configuration enabled egress.
    Egress,
    /// A capability a newer relay announces that this version doesn't know.
    #[serde(other)]
    Unknown,
}

impl Registration {
    /// Whether the relay announced `capability`.
    pub fn offers(&self, capability: Capability) -> bool {
        self.capabilities.contains(&capability)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn registration_round_trips_with_egress() {
        let registration = Registration {
            connections: vec![Connection {
                id: "fpa".into(),
                name: "FPA".into(),
                dialect: "postgres".into(),
            }],
            capabilities: vec![Capability::Egress],
        };
        let value = serde_json::to_value(&registration).unwrap();
        assert_eq!(value["capabilities"], serde_json::json!(["egress"]));
        let parsed: Registration = serde_json::from_value(value).unwrap();
        assert_eq!(parsed, registration);
        assert!(parsed.offers(Capability::Egress));
    }

    #[test]
    fn registration_without_capabilities_offers_none() {
        let json = r#"{"connections":[{"id":"fpa","name":"FPA","dialect":"postgres"}]}"#;
        let parsed: Registration = serde_json::from_str(json).unwrap();
        assert!(parsed.capabilities.is_empty());
        assert!(!parsed.offers(Capability::Egress));
    }

    #[test]
    fn unknown_capability_parses_as_unknown() {
        let json = r#"{"connections":[],"capabilities":["egress","teleport"]}"#;
        let parsed: Registration = serde_json::from_str(json).unwrap();
        assert_eq!(
            parsed.capabilities,
            vec![Capability::Egress, Capability::Unknown]
        );
    }
}
