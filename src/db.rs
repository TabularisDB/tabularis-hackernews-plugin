use super::HnData;
use duckdb_neo::{
    connection::Connection,
    environment::{Environment, StorageLocation},
    logical_type::LogicalTypeID,
    types::{
        BlobValue, DateValue, TimeValue, TimestampMsValue, TimestampNsValue, TimestampSecValue,
        TimestampTzValue, TimestampValue,
    },
    value::Value,
    vector::Unknown,
    Parameters, Result,
};
use serde_json::{json, Value as JsonValue};
use std::time::Instant;

pub(super) fn build_db(
    data: &HnData,
    include_comments: bool,
    include_users: bool,
    include_polls: bool,
) -> Result<Connection> {
    let conn = Environment::new()?
        .open(StorageLocation::InMemory)?
        .connect()?;

    conn.execute(
        r#"
        CREATE TABLE stories (
            id          BIGINT,
            title       VARCHAR,
            url         VARCHAR,
            score       INTEGER,
            "by"        VARCHAR,
            time        BIGINT,
            descendants INTEGER,
            type        VARCHAR,
            text        VARCHAR
        )
    "#,
        Parameters::None,
    )?;
    {
        let stmt = conn.prepare("INSERT INTO stories VALUES (?,?,?,?,?,?,?,?,?)", false)?;
        for s in &data.stories {
            stmt.execute(Parameters::positional(&[
                &s.id,
                &s.title,
                &s.url,
                &s.score,
                &s.by,
                &s.time,
                &s.descendants,
                &s.story_type,
                &s.text,
            ]))?
            .drain()?;
        }
    }

    if include_comments {
        conn.execute(
            r#"
            CREATE TABLE comments (
                id       BIGINT,
                story_id BIGINT,
                parent   BIGINT,
                "by"     VARCHAR,
                text     VARCHAR,
                time     BIGINT,
                depth    INTEGER
            )
        "#,
            Parameters::None,
        )?;
        let stmt = conn.prepare("INSERT INTO comments VALUES (?,?,?,?,?,?,?)", false)?;
        for c in &data.comments {
            stmt.execute(Parameters::positional(&[
                &c.id,
                &c.story_id,
                &c.parent,
                &c.by,
                &c.text,
                &c.time,
                &c.depth,
            ]))?
            .drain()?;
        }
    }

    if include_users {
        conn.execute(
            r#"
            CREATE TABLE users (
                id              VARCHAR,
                karma           INTEGER,
                created         BIGINT,
                about           VARCHAR,
                submitted_count INTEGER
            )
        "#,
            Parameters::None,
        )?;
        let stmt = conn.prepare("INSERT INTO users VALUES (?,?,?,?,?)", false)?;
        for u in &data.users {
            stmt.execute(Parameters::positional(&[
                &u.id,
                &u.karma,
                &u.created,
                &u.about,
                &u.submitted_count,
            ]))?
            .drain()?;
        }
    }

    if include_polls {
        conn.execute(
            r#"
            CREATE TABLE poll_options (
                id      BIGINT,
                poll_id BIGINT,
                text    VARCHAR,
                score   INTEGER
            )
        "#,
            Parameters::None,
        )?;
        let stmt = conn.prepare("INSERT INTO poll_options VALUES (?,?,?,?)", false)?;
        for p in &data.poll_options {
            stmt.execute(Parameters::positional(&[
                &p.id, &p.poll_id, &p.text, &p.score,
            ]))?
            .drain()?;
        }
    }

    register_functions(&conn)?;
    Ok(conn)
}

fn register_functions(conn: &Connection) -> Result<()> {
    for routine in crate::routines::FUNCTIONS {
        conn.execute(routine.definition(), Parameters::None)?;
    }
    Ok(())
}

pub(super) fn run_query(
    conn: &Connection,
    query: &str,
    page: usize,
    page_size: usize,
) -> Result<JsonValue> {
    let start = Instant::now();
    let mut result = conn.query(query, Parameters::None)?;
    let offset = page.saturating_sub(1).saturating_mul(page_size);
    let end = if page_size == 0 {
        usize::MAX
    } else {
        offset.saturating_add(page_size)
    };
    let mut total_count = 0;
    let mut rows = Vec::new();

    // Count the entire result, but only materialize the requested page.
    while let Some(chunk) = result.next_chunk()? {
        let count = chunk.row_count()?;
        let first = offset.saturating_sub(total_count);
        let last = end.saturating_sub(total_count).min(count);
        for i in first..last {
            let mut row = Vec::with_capacity(chunk.col_count());
            for j in 0..chunk.col_count() {
                let vector = chunk.get_vector_at::<Unknown>(j)?;
                row.push(duckdb_val_to_json(vector.get_value_slow(i)?)?);
            }
            rows.push(row);
        }
        total_count += count;
    }

    let schema = result.schema()?;
    let columns = (0..schema.len()?)
        .map(|i| schema.name(i))
        .collect::<Result<Vec<_>>>()?;
    Ok(json!({
        "columns": columns,
        "rows": rows,
        "total_count": total_count,
        "pagination": (page_size > 0).then(|| json!({
            "page": page,
            "page_size": page_size,
            "total_rows": total_count,
            "has_more": end < total_count,
        })),
        "affected_rows": rows.len(),
        "execution_time_ms": start.elapsed().as_millis() as u64,
    }))
}

fn duckdb_val_to_json(value: Value) -> Result<JsonValue> {
    use LogicalTypeID as Type;
    Ok(match value.logical_type()?.id()? {
        Type::Boolean => json!(value.get::<bool>()?),
        Type::TinyInt => json!(value.get::<i8>()?),
        Type::SmallInt => json!(value.get::<i16>()?),
        Type::Integer => json!(value.get::<i32>()?),
        Type::BigInt => json!(value.get::<i64>()?),
        Type::HugeInt => json!(value.get::<i128>()?.map(|n| n.to_string())),
        Type::UTinyInt => json!(value.get::<u8>()?),
        Type::USmallInt => json!(value.get::<u16>()?),
        Type::UInteger => json!(value.get::<u32>()?),
        Type::UBigInt => json!(value.get::<u64>()?),
        Type::UHugeInt => json!(value.get::<u128>()?.map(|n| n.to_string())),
        Type::Float => json!(value.get::<f32>()?),
        Type::Double => json!(value.get::<f64>()?),
        Type::Varchar => json!(value.get::<String>()?),
        Type::Blob => json!(value
            .get::<BlobValue>()?
            .map(|b| format!("<binary {} bytes>", b.0.len()))),
        Type::Date => json!(value.get::<DateValue>()?.map(|v| v.0)),
        Type::Time => json!(value.get::<TimeValue>()?.map(|v| v.0)),
        Type::Timestamp => json!(value.get::<TimestampValue>()?.map(|v| v.0)),
        Type::TimestampSec => json!(value.get::<TimestampSecValue>()?.map(|v| v.0)),
        Type::TimestampMs => json!(value.get::<TimestampMsValue>()?.map(|v| v.0)),
        Type::TimestampNs => json!(value.get::<TimestampNsValue>()?.map(|v| v.0)),
        Type::TimestampTz => json!(value.get::<TimestampTzValue>()?.map(|v| v.0)),
        _ => JsonValue::Null,
    })
}

#[cfg(test)]
mod tests;
