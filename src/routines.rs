use serde_json::{json, Value};

pub struct Routine {
    pub name: &'static str,
    argument: &'static str,
    data_type: &'static str,
    expression: &'static str,
    example_column: &'static str,
}

// The Explorer reads this catalog before the first query has built the snapshot.
pub const FUNCTIONS: &[Routine] = &[
    Routine {
        name: "hn_item_url",
        argument: "item_id",
        data_type: "BIGINT",
        expression: "'https://news.ycombinator.com/item?id=' || item_id::VARCHAR",
        example_column: "id",
    },
    Routine {
        name: "hn_user_url",
        argument: "username",
        data_type: "VARCHAR",
        expression: "'https://news.ycombinator.com/user?id=' || url_encode(username::VARCHAR)",
        example_column: r#""by""#,
    },
    Routine {
        name: "hn_domain",
        argument: "link",
        data_type: "VARCHAR",
        expression: r"NULLIF(regexp_extract(lower(link::VARCHAR),
        '^https?://(?:[^/?#@]*@)?(\[[0-9a-f:]+\]|[^\s:/?#@]+)(?::[0-9]+)?(?:[/?#]|$)', 1), '')",
        example_column: "url",
    },
    Routine {
        name: "hn_time",
        argument: "unix_seconds",
        data_type: "BIGINT",
        expression: "strftime(make_timestamp(unix_seconds::BIGINT * 1000000), '%Y-%m-%d %H:%M:%S')",
        example_column: "time",
    },
];

impl Routine {
    pub fn definition(&self) -> String {
        format!(
            "-- SELECT {}({}) FROM stories LIMIT 10;\nCREATE MACRO {}({}) AS\n    {};",
            self.name, self.example_column, self.name, self.argument, self.expression
        )
    }

    pub fn parameters(&self) -> Value {
        json!([{
            "name": self.argument,
            "data_type": self.data_type,
            "mode": "IN",
            "ordinal_position": 1,
        }])
    }
}

pub fn list() -> Value {
    Value::Array(
        FUNCTIONS
            .iter()
            .map(|routine| {
                json!({
                    "name": routine.name,
                    "routine_type": "FUNCTION",
                    "definition": routine.definition(),
                })
            })
            .collect(),
    )
}
