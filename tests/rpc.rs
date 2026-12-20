use serde_json::{json, Value};
use std::io::Write;
use std::process::{Command, Stdio};

#[test]
fn metadata_matches_the_tabularis_protocol_without_network_access() {
    let mut child = Command::new(env!("CARGO_BIN_EXE_tabularis-hackernews-plugin"))
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let mut input = child.stdin.take().unwrap();
    let requests = [
        ("initialize", json!({"settings":{"include_users": true}})),
        ("get_schema_snapshot", json!({})),
        ("get_all_columns_batch", json!({})),
        ("get_all_foreign_keys_batch", json!({})),
        ("get_columns", json!({"table":"users"})),
        ("get_database_sql_capabilities", json!({})),
        ("insert_record", json!({})),
    ];
    for (id, (method, params)) in requests.iter().enumerate() {
        writeln!(
            input,
            "{}",
            json!({"jsonrpc":"2.0","id":id,"method":method,"params":params})
        )
        .unwrap();
    }
    drop(input);
    let output = child.wait_with_output().unwrap();
    assert!(output.status.success());
    let replies: Vec<Value> = String::from_utf8(output.stdout)
        .unwrap()
        .lines()
        .map(|line| serde_json::from_str(line).unwrap())
        .collect();
    assert_eq!(replies.len(), requests.len());
    for (id, reply) in replies.iter().enumerate() {
        assert_eq!(reply["id"], id);
        assert_eq!(reply["jsonrpc"], "2.0");
    }
    let schema = replies[1]["result"].as_array().unwrap();
    assert_eq!(schema.len(), 2);
    for (table, name) in schema.iter().zip(["stories", "users"]) {
        assert_eq!(table["name"], name);
        assert_eq!(table["foreign_keys"], json!([]));
        assert_eq!(table["columns"][0]["is_pk"], true);
        assert_eq!(table["columns"][1]["is_pk"], false);
        assert_eq!(table["columns"], replies[2]["result"][name]);
    }
    assert_eq!(replies[3]["result"], json!({"stories":[],"users":[]}));
    assert_eq!(replies[4]["result"], schema[1]["columns"]);
    assert_eq!(replies[5]["error"]["code"], -32601);
    assert_eq!(replies[6]["error"]["code"], -32603);
}

#[test]
fn routines_are_discoverable_before_loading_the_feed() {
    let manifest: Value = serde_json::from_str(include_str!("../.tabularium")).unwrap();
    let capabilities = &manifest["capabilities"];
    assert_eq!(capabilities["routines"], true);
    let functions = capabilities["sql_syntax"]["functions"].as_array().unwrap();
    let mut child = Command::new(env!("CARGO_BIN_EXE_tabularis-hackernews-plugin"))
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let mut input = child.stdin.take().unwrap();
    let mut output = std::io::BufReader::new(child.stdout.take().unwrap());
    let mut rpc = |method: &str, params: Value| {
        use std::io::BufRead;
        writeln!(
            input,
            "{}",
            json!({"jsonrpc":"2.0","id":1,"method":method,"params":params})
        )
        .unwrap();
        let mut line = String::new();
        output.read_line(&mut line).unwrap();
        serde_json::from_str::<Value>(&line).unwrap()
    };
    rpc("initialize", json!({"settings":{}}));
    let list = rpc("get_routines", json!({}));
    let entries = list["result"].as_array().unwrap();
    assert_eq!(entries.len(), functions.len());
    for (entry, name) in entries.iter().zip(functions) {
        assert_eq!(entry["name"], *name);
        assert_eq!(entry["routine_type"], "FUNCTION");
        let params = json!({"routine_name":name, "routine_type":"FUNCTION"});
        let definition = rpc("get_routine_definition", params.clone());
        assert_eq!(entry["definition"], definition["result"]);
        assert!(definition["result"]
            .as_str()
            .unwrap()
            .contains(&format!("CREATE MACRO {}(", name.as_str().unwrap())));
        let args = rpc("get_routine_parameters", params);
        assert_eq!(args["result"][0]["mode"], "IN");
        assert_eq!(args["result"][0]["ordinal_position"], 1);
        assert_eq!(
            args["result"][0]["data_type"],
            match name.as_str().unwrap() {
                "hn_item_url" | "hn_time" => "BIGINT",
                _ => "VARCHAR",
            }
        );
    }
    assert_eq!(
        rpc("get_routine_definition", json!({"routine_name":"unknown"}))["error"]["code"],
        -32602
    );
    drop(input);
    let status = child.wait_with_output().unwrap();
    assert!(status.status.success());
    assert!(status.stderr.is_empty());
}
