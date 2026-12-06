//! Jobs Concourse sends a relay, and the results the relay posts back.

use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::{fetch, host, Url};

/// What a relay is asked to do.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Action {
    /// Execute a SQL query and return results.
    Query { connection_id: String, sql: String },
    /// List all tables in the database.
    ListTables { connection_id: String },
    /// Describe a single table's columns.
    DescribeTable {
        connection_id: String,
        table: String,
    },
    /// Return the full schema for a table.
    TableSchema {
        connection_id: String,
        table: String,
    },
    /// GET `url` from the relay's network, sending `user_agent`, and upload
    /// the body if it is at most `limit` bytes (never past
    /// [`fetch::MAX_BYTES`]). Concourse fills `allowed` with the
    /// organization's destinations for this use; the relay refuses any hop,
    /// the first or a redirect, whose host none of them names, and applies
    /// its own transport rules on every hop.
    Fetch {
        url: Url,
        user_agent: String,
        limit: u64,
        allowed: Vec<host::Pattern>,
    },
}

/// Where a job runs: against one of the relay's databases, or out to the
/// web from the relay's network.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Target<'job> {
    /// The database the relay registered under this id.
    Connection(&'job str),
    /// The relay's egress, which its own configuration must enable.
    Egress,
}

/// A job dispatched to a relay for execution.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Job {
    /// Unique request identifier for correlating results.
    pub request_id: Uuid,
    /// The action to perform.
    pub action: Action,
}

/// A column definition returned from introspection.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ColumnDef {
    pub name: String,
    pub data_type: String,
    #[serde(default)]
    pub nullable: bool,
    #[serde(default)]
    pub primary_key: bool,
}

/// Result returned by a relay after executing a job.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Result {
    pub request_id: Uuid,
    #[serde(flatten)]
    pub outcome: Outcome,
}

/// How a job ended, tagged by `status`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "status", rename_all = "snake_case")]
pub enum Outcome {
    /// A SQL action's rows.
    Success(Rows),
    /// A SQL action failed.
    Error { error: String },
    /// A fetch's body was uploaded; this is what it holds.
    Fetched(fetch::Fetched),
    /// A fetch returned no body.
    Failed { failure: fetch::Failure },
    /// The relay doesn't know the action named by its `type` tag.
    Unsupported { action: String },
}

/// What a SQL action returned.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Rows {
    /// Column names for query results.
    #[serde(default)]
    pub columns: Vec<String>,
    /// Rows of values for query results.
    #[serde(default)]
    pub rows: Vec<Vec<serde_json::Value>>,
    /// Column definitions for introspection results.
    #[serde(default)]
    pub column_defs: Vec<ColumnDef>,
    /// Table names for list_tables results.
    #[serde(default)]
    pub tables: Vec<String>,
}

impl Action {
    /// Where the action runs.
    pub fn target(&self) -> Target<'_> {
        match self {
            Self::Query { connection_id, .. }
            | Self::ListTables { connection_id }
            | Self::DescribeTable { connection_id, .. }
            | Self::TableSchema { connection_id, .. } => Target::Connection(connection_id),
            Self::Fetch { .. } => Target::Egress,
        }
    }

    /// The action's `type` tag on the wire.
    pub fn name(&self) -> &'static str {
        match self {
            Self::Query { .. } => "query",
            Self::ListTables { .. } => "list_tables",
            Self::DescribeTable { .. } => "describe_table",
            Self::TableSchema { .. } => "table_schema",
            Self::Fetch { .. } => "fetch",
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn round_trip<T>(value: &T) -> T
    where
        T: Serialize + for<'de> Deserialize<'de>,
    {
        serde_json::from_str(&serde_json::to_string(value).unwrap()).unwrap()
    }

    #[test]
    fn action_query_serializes_with_type_tag_and_connection() {
        let action = Action::Query {
            connection_id: "c1".into(),
            sql: "SELECT 1".into(),
        };
        let value = serde_json::to_value(&action).unwrap();
        assert_eq!(
            value,
            serde_json::json!({ "type": "query", "connection_id": "c1", "sql": "SELECT 1" })
        );
        assert_eq!(round_trip(&action), action);
    }

    #[test]
    fn every_sql_action_round_trips_and_targets_its_connection() {
        let actions = [
            Action::Query {
                connection_id: "c1".into(),
                sql: "SELECT 1".into(),
            },
            Action::ListTables {
                connection_id: "c1".into(),
            },
            Action::DescribeTable {
                connection_id: "c1".into(),
                table: "gl".into(),
            },
            Action::TableSchema {
                connection_id: "c1".into(),
                table: "gl".into(),
            },
        ];
        for action in actions {
            assert_eq!(round_trip(&action), action);
            assert_eq!(action.target(), Target::Connection("c1"));
        }
    }

    #[test]
    fn fetch_round_trips_and_targets_egress() {
        let job = Job {
            request_id: Uuid::nil(),
            action: Action::Fetch {
                url: Url::parse("https://cdn.example.com/logo.png").unwrap(),
                user_agent: "Veere/1.0".into(),
                limit: fetch::MAX_BYTES,
                allowed: vec![
                    host::Pattern::new("cdn.example.com").unwrap(),
                    host::Pattern::new("*.example.org").unwrap(),
                ],
            },
        };
        let value = serde_json::to_value(&job).unwrap();
        assert_eq!(value["action"]["type"], "fetch");
        assert_eq!(value["action"]["url"], "https://cdn.example.com/logo.png");
        assert_eq!(value["action"]["limit"], fetch::MAX_BYTES);
        assert_eq!(
            value["action"]["allowed"],
            serde_json::json!(["cdn.example.com", "*.example.org"])
        );
        assert_eq!(round_trip(&job), job);
        assert_eq!(job.action.target(), Target::Egress);
        assert_eq!(job.action.name(), "fetch");
    }

    #[test]
    fn sql_success_keeps_its_wire_shape() {
        let result = Result {
            request_id: Uuid::nil(),
            outcome: Outcome::Success(Rows {
                columns: vec!["id".into()],
                rows: vec![vec![serde_json::json!(1)]],
                ..Rows::default()
            }),
        };
        let value = serde_json::to_value(&result).unwrap();
        assert_eq!(value["status"], "success");
        assert_eq!(value["columns"], serde_json::json!(["id"]));
        assert_eq!(round_trip(&result), result);
    }

    #[test]
    fn sql_success_defaults_missing_fields() {
        let json = r#"{"request_id":"00000000-0000-0000-0000-000000000000","status":"success"}"#;
        let result: Result = serde_json::from_str(json).unwrap();
        assert_eq!(result.outcome, Outcome::Success(Rows::default()));
    }

    #[test]
    fn sql_error_keeps_its_wire_shape() {
        let json = r#"{"request_id":"00000000-0000-0000-0000-000000000000","status":"error","error":"boom"}"#;
        let result: Result = serde_json::from_str(json).unwrap();
        assert_eq!(
            result.outcome,
            Outcome::Error {
                error: "boom".into()
            }
        );
        assert_eq!(round_trip(&result), result);
    }

    #[test]
    fn fetched_result_round_trips_flat() {
        let result = Result {
            request_id: Uuid::nil(),
            outcome: Outcome::Fetched(fetch::Fetched {
                http_status: 200,
                final_url: Url::parse("https://cdn.example.com/logo.png").unwrap(),
                redirects: vec![fetch::Hop {
                    url: Url::parse("https://example.com/logo.png").unwrap(),
                    status: 302,
                    duration_ms: 3,
                }],
                length: 4,
                sha256: fetch::Digest::of(b"logo"),
                duration_ms: 9,
            }),
        };
        let value = serde_json::to_value(&result).unwrap();
        assert_eq!(value["status"], "fetched");
        assert_eq!(value["http_status"], 200);
        assert_eq!(value["length"], 4);
        assert_eq!(value["sha256"], fetch::Digest::of(b"logo").to_string());
        assert_eq!(value["duration_ms"], 9);
        assert_eq!(
            value["redirects"],
            serde_json::json!([
                { "url": "https://example.com/logo.png", "status": 302, "duration_ms": 3 }
            ])
        );
        assert_eq!(round_trip(&result), result);
    }

    #[test]
    fn failed_result_round_trips_with_its_code() {
        let result = Result {
            request_id: Uuid::nil(),
            outcome: Outcome::Failed {
                failure: fetch::Failure::Address {
                    host: "metadata.internal".into(),
                    address: "169.254.169.254".parse().unwrap(),
                },
            },
        };
        let value = serde_json::to_value(&result).unwrap();
        assert_eq!(value["status"], "failed");
        assert_eq!(value["failure"]["code"], "address");
        assert_eq!(round_trip(&result), result);
    }

    #[test]
    fn unsupported_result_names_the_action() {
        let result = Result {
            request_id: Uuid::nil(),
            outcome: Outcome::Unsupported {
                action: "teleport".into(),
            },
        };
        let value = serde_json::to_value(&result).unwrap();
        assert_eq!(
            value,
            serde_json::json!({
                "request_id": "00000000-0000-0000-0000-000000000000",
                "status": "unsupported",
                "action": "teleport"
            })
        );
        assert_eq!(round_trip(&result), result);
    }
}
