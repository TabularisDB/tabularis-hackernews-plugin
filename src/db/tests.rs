use super::*;
use crate::{CommentRow, PollOptionRow, StoryRow, UserRow};

fn sample() -> HnData {
    HnData {
        stories: vec![StoryRow {
            id: 42,
            title: Some("What's new? 🦆".into()),
            url: None,
            score: Some(12),
            by: Some("alice".into()),
            time: Some(1700000000),
            descendants: Some(1),
            story_type: Some("poll".into()),
            text: None,
        }],
        comments: vec![CommentRow {
            id: 43,
            story_id: 42,
            parent: Some(42),
            by: Some("bob".into()),
            text: Some("hello".into()),
            time: None,
            depth: 1,
        }],
        users: vec![UserRow {
            id: "alice".into(),
            karma: Some(99),
            created: None,
            about: None,
            submitted_count: None,
        }],
        poll_options: vec![PollOptionRow {
            id: 44,
            poll_id: 42,
            text: Some("yes".into()),
            score: Some(7),
        }],
    }
}

#[test]
fn joins_all_enabled_tables_and_preserves_nulls() -> Result<()> {
    let conn = build_db(&sample(), true, true, true)?;
    let result = run_query(
        &conn,
        r#"
        SELECT s.title, s.url, u.karma, c.text AS reply, p.score
        FROM stories s JOIN users u ON s."by" = u.id
        JOIN comments c ON c.story_id = s.id
        JOIN poll_options p ON p.poll_id = s.id
    "#,
        1,
        100,
    )?;
    assert_eq!(
        result["columns"],
        json!(["title", "url", "karma", "reply", "score"])
    );
    assert_eq!(
        result["rows"],
        json!([["What's new? 🦆", null, 99, "hello", 7]])
    );
    Ok(())
}

#[test]
fn disabled_tables_are_absent_and_empty_results_keep_their_schema() -> Result<()> {
    let conn = build_db(&sample(), false, false, false)?;
    for table in ["comments", "users", "poll_options"] {
        assert!(run_query(&conn, &format!("SELECT * FROM {table}"), 1, 100).is_err());
    }
    let empty = run_query(&conn, "SELECT id, title FROM stories WHERE false", 1, 100)?;
    assert_eq!(empty["columns"], json!(["id", "title"]));
    assert_eq!(empty["rows"], json!([]));
    assert_eq!(empty["total_count"], 0);
    Ok(())
}

#[test]
fn pages_across_chunks_without_repeating_the_last_page() -> Result<()> {
    let conn = build_db(&sample(), false, false, false)?;
    let sql = "SELECT i FROM range(4101) AS t(i) ORDER BY i";
    let page = run_query(&conn, sql, 2, 2050)?;
    assert_eq!(page["rows"][0], json!([2050]));
    assert_eq!(page["rows"][2049], json!([4099]));
    assert_eq!(page["total_count"], 4101);
    assert_eq!(page["affected_rows"], 2050);
    assert_eq!(run_query(&conn, sql, 3, 2050)?["rows"], json!([[4100]]));
    assert_eq!(run_query(&conn, "SELECT 1", 2, 100)?["rows"], json!([]));
    assert_eq!(run_query(&conn, sql, 1, 0)?["affected_rows"], 4101);
    Ok(())
}

#[test]
fn preserves_scalar_types_and_aggregate_precision() -> Result<()> {
    let conn = build_db(&sample(), false, false, false)?;
    let result = run_query(
        &conn,
        "SELECT true, -2::SMALLINT, 3::UBIGINT, 1.5::DOUBLE,
        (SELECT sum(score) FROM stories), 9223372036854775808::HUGEINT,
        DATE '1970-01-02', TIME '00:00:01', TIMESTAMP '1970-01-01 00:00:02',
        'abc'::BLOB, NULL::VARCHAR",
        1,
        100,
    )?;
    assert_eq!(
        result["rows"],
        json!([[
            true,
            -2,
            3,
            1.5,
            "12",
            "9223372036854775808",
            1,
            1000000,
            2000000,
            "<binary 3 bytes>",
            null
        ]])
    );
    Ok(())
}

#[test]
fn reports_page_boundaries_to_tabularis() -> Result<()> {
    let conn = build_db(&sample(), false, false, false)?;
    let sql = "SELECT * FROM range(4)";
    assert_eq!(
        run_query(&conn, sql, 1, 2)?["pagination"],
        json!({
            "page": 1, "page_size": 2, "total_rows": 4, "has_more": true
        })
    );
    assert_eq!(
        run_query(&conn, sql, 2, 2)?["pagination"]["has_more"],
        false
    );
    assert_eq!(run_query(&conn, sql, 1, 0)?["pagination"], JsonValue::Null);
    Ok(())
}

#[test]
fn helpers_work_on_story_columns_and_after_a_rebuild() -> Result<()> {
    let mut data = sample();
    data.stories[0].url = Some("https://Docs.Example.org:8080/path?q=1".into());
    for with_users in [false, true] {
        let conn = build_db(&data, false, with_users, false)?;
        let result = run_query(
            &conn,
            r#"SELECT hn_item_url(id), hn_user_url("by"), hn_domain(url), hn_time(time) FROM stories"#,
            1,
            100,
        )?;
        assert_eq!(
            result["rows"],
            json!([[
                "https://news.ycombinator.com/item?id=42",
                "https://news.ycombinator.com/user?id=alice",
                "docs.example.org",
                "2023-11-14 22:13:20"
            ]])
        );
    }
    Ok(())
}

#[test]
fn helpers_handle_nulls_escaped_usernames_and_the_unix_epoch() -> Result<()> {
    let conn = build_db(&sample(), false, false, false)?;
    let result = run_query(
        &conn,
        "SELECT hn_item_url(NULL), hn_user_url(NULL),
        hn_domain(NULL), hn_time(NULL), hn_user_url('a+b &c'), hn_time(0), hn_time(-1)",
        1,
        100,
    )?;
    assert_eq!(
        result["rows"],
        json!([[
            null,
            null,
            null,
            null,
            "https://news.ycombinator.com/user?id=a%2Bb%20%26c",
            "1970-01-01 00:00:00",
            "1969-12-31 23:59:59"
        ]])
    );
    Ok(())
}

#[test]
fn domain_extracts_http_hosts_and_skips_missing_or_invalid_links() -> Result<()> {
    let conn = build_db(&sample(), false, false, false)?;
    let result = run_query(
        &conn,
        "SELECT hn_domain('HTTP://Example.COM?ref=hn'),
        hn_domain('https://user@host.test:123#frag'), hn_domain('http://[::1]:8080/'),
        hn_domain(''), hn_domain('ftp://example.com'), hn_domain('https://bad host/'),
        hn_domain('/item?id=42')",
        1,
        100,
    )?;
    assert_eq!(
        result["rows"],
        json!([["example.com", "host.test", "[::1]", null, null, null, null]])
    );
    Ok(())
}
