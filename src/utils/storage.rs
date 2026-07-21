use crate::config::AppConfig;
use diesel::connection::SimpleConnection;
use diesel::pg::PgConnection;
use diesel::prelude::*;
use diesel::sqlite::SqliteConnection;
use diesel_migrations::{EmbeddedMigrations, MigrationHarness, embed_migrations};
use std::path::Path;

const SQLITE_MIGRATIONS: EmbeddedMigrations = embed_migrations!("migrations/sqlite");
const POSTGRES_MIGRATIONS: EmbeddedMigrations = embed_migrations!("migrations/postgres");

pub fn get_selected_sqlite_connection(
    config: &AppConfig,
) -> anyhow::Result<Option<SqliteConnection>> {
    let Some(sqlite_url) = config.selected_sqlite_url() else {
        return Ok(None);
    };

    let sqlite_path = sqlite_url
        .strip_prefix("sqlite://")
        .unwrap_or(sqlite_url.as_str());

    ensure_sqlite_parent_dir(sqlite_path)?;

    let mut conn = SqliteConnection::establish(sqlite_path).map_err(|e| {
        anyhow::anyhow!(
            "Failed to connect SQLite database at '{}': {e}",
            sqlite_path
        )
    })?;
    init_sqlite_schema(&mut conn)?;

    Ok(Some(conn))
}

pub fn get_selected_postgres_connection(
    config: &AppConfig,
) -> anyhow::Result<Option<PgConnection>> {
    let Some(pg_url) = config.selected_postgres_url() else {
        return Ok(None);
    };

    let mut conn = PgConnection::establish(&pg_url)
        .map_err(|e| anyhow::anyhow!("Failed to connect PostgreSQL database: {e}"))?;
    init_postgres_schema(&mut conn)?;

    Ok(Some(conn))
}

pub fn init_sqlite_schema(conn: &mut SqliteConnection) -> anyhow::Result<()> {
    // WAL 允许采集写入与只读进度查询并存；busy_timeout 避免短暂锁竞争直接中止长任务。
    conn.batch_execute(
        "PRAGMA busy_timeout = 30000;\
         PRAGMA journal_mode = WAL;\
         PRAGMA synchronous = NORMAL;\
         PRAGMA foreign_keys = ON;",
    )?;
    conn.run_pending_migrations(SQLITE_MIGRATIONS)
        .map_err(|e| anyhow::anyhow!("Failed to run SQLite migrations: {e}"))?;
    Ok(())
}

pub fn init_postgres_schema(conn: &mut PgConnection) -> anyhow::Result<()> {
    conn.run_pending_migrations(POSTGRES_MIGRATIONS)
        .map_err(|e| anyhow::anyhow!("Failed to run PostgreSQL migrations: {e}"))?;
    Ok(())
}

fn ensure_sqlite_parent_dir(sqlite_path: &str) -> anyhow::Result<()> {
    if sqlite_path == ":memory:" {
        return Ok(());
    }

    let path = Path::new(sqlite_path);
    let Some(parent) = path.parent() else {
        return Ok(());
    };

    if parent.as_os_str().is_empty() {
        return Ok(());
    }

    std::fs::create_dir_all(parent).map_err(|e| {
        anyhow::anyhow!(
            "Failed to create parent directory '{}' for SQLite database: {e}",
            parent.display()
        )
    })?;

    Ok(())
}

#[cfg(test)]
mod tests {
    use super::init_sqlite_schema;
    use diesel::prelude::*;
    use diesel::sql_query;
    use diesel::sql_types::BigInt;
    use diesel::sqlite::SqliteConnection;

    #[derive(QueryableByName)]
    struct CountRow {
        #[diesel(sql_type = BigInt)]
        count: i64,
    }

    #[test]
    fn initializes_expected_sqlite_schema() -> anyhow::Result<()> {
        let mut conn = SqliteConnection::establish(":memory:")
            .map_err(|e| anyhow::anyhow!("Failed to create in-memory SQLite DB: {e}"))?;

        init_sqlite_schema(&mut conn)?;

        let required_tables = [
            "auth_user",
            "xhs_xhsauthor",
            "xhs_xhspostraw",
            "weibo_weiboauthor",
            "weibo_weibopostraw",
            "douyin_douyinauthor",
            "douyin_douyinvideoraw",
            "douyin_douyincommentraw",
        ];

        for table in required_tables {
            let query = format!(
                "SELECT COUNT(1) AS count FROM sqlite_master WHERE type = 'table' AND name = '{}'",
                table
            );
            let row: CountRow = sql_query(query).get_result(&mut conn)?;
            assert_eq!(row.count, 1, "missing table {table}");
        }

        let required_weibo_author_columns = [
            "uid",
            "name",
            "domain",
            "num_followers",
            "num_following",
            "gender",
            "icons",
            "is_muted",
            "is_star",
            "location",
            "member_rank",
            "member_type",
            "num_received_comments",
            "num_received_likes",
            "num_received_reposts",
            "num_posts",
            "is_svip",
            "is_top_user",
            "user_type",
            "is_v_plus",
            "is_verified",
            "verified_reason",
            "verified_type",
            "verified_type_ext",
            "is_vvip",
        ];

        for column in required_weibo_author_columns {
            let query = format!(
                "SELECT COUNT(1) AS count FROM pragma_table_info('weibo_weiboauthor') WHERE name = '{}'",
                column
            );
            let row: CountRow = sql_query(query).get_result(&mut conn)?;
            assert_eq!(row.count, 1, "missing weibo_weiboauthor column {column}");
        }

        let required_weibo_postraw_columns = [
            "uid",
            "task_id",
            "author_id",
            "url",
            "content_html",
            "repost_htmls",
            "comment_htmls",
            "liked_by",
            "updated_at",
            "status",
            "handler_id",
        ];

        for column in required_weibo_postraw_columns {
            let query = format!(
                "SELECT COUNT(1) AS count FROM pragma_table_info('weibo_weibopostraw') WHERE name = '{}'",
                column
            );
            let row: CountRow = sql_query(query).get_result(&mut conn)?;
            assert_eq!(row.count, 1, "missing weibo_weibopostraw column {column}");
        }

        Ok(())
    }
}
