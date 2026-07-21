use crate::config::get_config;
use crate::scraper::xhs::schema::{xhs_xhsauthor, xhs_xhspostraw};
use crate::utils::storage as storage_utils;
use chrono::Utc;
use diesel::pg::PgConnection;
use diesel::prelude::*;
use diesel::sqlite::SqliteConnection;

fn ensure_author_exists_sqlite(
    conn: &mut SqliteConnection,
    author_uid: &str,
) -> anyhow::Result<()> {
    diesel::insert_into(xhs_xhsauthor::table)
        .values((
            xhs_xhsauthor::uid.eq(author_uid),
            xhs_xhsauthor::name.eq::<Option<&str>>(None),
        ))
        .on_conflict(xhs_xhsauthor::uid)
        .do_nothing()
        .execute(conn)?;

    Ok(())
}

fn ensure_author_exists_postgres(conn: &mut PgConnection, author_uid: &str) -> anyhow::Result<()> {
    diesel::insert_into(xhs_xhsauthor::table)
        .values((
            xhs_xhsauthor::uid.eq(author_uid),
            xhs_xhsauthor::name.eq::<Option<&str>>(None),
        ))
        .on_conflict(xhs_xhsauthor::uid)
        .do_nothing()
        .execute(conn)?;

    Ok(())
}

fn save_post_raw_sqlite(
    conn: &mut SqliteConnection,
    post_id: &str,
    author_uid: &str,
    url: Option<&str>,
    html: Option<&str>,
    task_id_value: Option<&str>,
    retrieved_at: &str,
) -> anyhow::Result<()> {
    use crate::scraper::xhs::schema::xhs_xhspostraw::dsl;

    ensure_author_exists_sqlite(conn, author_uid)?;

    if let (Some(post_url), Some(post_html)) = (url, html) {
        if let Some(task_id) = task_id_value {
            diesel::insert_into(xhs_xhspostraw::table)
                .values((
                    dsl::uid.eq(post_id),
                    dsl::author_id.eq(author_uid),
                    dsl::html.eq(Some(post_html)),
                    dsl::url.eq(Some(post_url)),
                    dsl::updated_at.eq(retrieved_at),
                    dsl::status.eq("RETRIEVED"),
                    dsl::task_id.eq(Some(task_id)),
                ))
                .on_conflict(dsl::uid)
                .do_update()
                .set((
                    dsl::author_id.eq(author_uid),
                    dsl::html.eq(Some(post_html)),
                    dsl::url.eq(Some(post_url)),
                    dsl::updated_at.eq(retrieved_at),
                    dsl::status.eq("RETRIEVED"),
                    dsl::task_id.eq(Some(task_id)),
                ))
                .execute(conn)?;
        } else {
            diesel::insert_into(xhs_xhspostraw::table)
                .values((
                    dsl::uid.eq(post_id),
                    dsl::author_id.eq(author_uid),
                    dsl::html.eq(Some(post_html)),
                    dsl::url.eq(Some(post_url)),
                    dsl::updated_at.eq(retrieved_at),
                    dsl::status.eq("RETRIEVED"),
                    dsl::task_id.eq::<Option<&str>>(None),
                ))
                .on_conflict(dsl::uid)
                .do_update()
                .set((
                    dsl::author_id.eq(author_uid),
                    dsl::html.eq(Some(post_html)),
                    dsl::url.eq(Some(post_url)),
                    dsl::updated_at.eq(retrieved_at),
                    dsl::status.eq("RETRIEVED"),
                ))
                .execute(conn)?;
        }
    } else {
        diesel::insert_into(xhs_xhspostraw::table)
            .values((
                dsl::uid.eq(post_id),
                dsl::author_id.eq(author_uid),
                dsl::status.eq("ID_ONLY"),
                dsl::updated_at.eq(retrieved_at),
                dsl::task_id.eq(task_id_value),
            ))
            .on_conflict(dsl::uid)
            .do_nothing()
            .execute(conn)?;
    }

    Ok(())
}

fn save_post_raw_postgres(
    conn: &mut PgConnection,
    post_id: &str,
    author_uid: &str,
    url: Option<&str>,
    html: Option<&str>,
    task_id_value: Option<&str>,
    retrieved_at: &str,
) -> anyhow::Result<()> {
    use crate::scraper::xhs::schema::xhs_xhspostraw::dsl;

    ensure_author_exists_postgres(conn, author_uid)?;

    if let (Some(post_url), Some(post_html)) = (url, html) {
        if let Some(task_id) = task_id_value {
            diesel::insert_into(xhs_xhspostraw::table)
                .values((
                    dsl::uid.eq(post_id),
                    dsl::author_id.eq(author_uid),
                    dsl::html.eq(Some(post_html)),
                    dsl::url.eq(Some(post_url)),
                    dsl::updated_at.eq(retrieved_at),
                    dsl::status.eq("RETRIEVED"),
                    dsl::task_id.eq(Some(task_id)),
                ))
                .on_conflict(dsl::uid)
                .do_update()
                .set((
                    dsl::author_id.eq(author_uid),
                    dsl::html.eq(Some(post_html)),
                    dsl::url.eq(Some(post_url)),
                    dsl::updated_at.eq(retrieved_at),
                    dsl::status.eq("RETRIEVED"),
                    dsl::task_id.eq(Some(task_id)),
                ))
                .execute(conn)?;
        } else {
            diesel::insert_into(xhs_xhspostraw::table)
                .values((
                    dsl::uid.eq(post_id),
                    dsl::author_id.eq(author_uid),
                    dsl::html.eq(Some(post_html)),
                    dsl::url.eq(Some(post_url)),
                    dsl::updated_at.eq(retrieved_at),
                    dsl::status.eq("RETRIEVED"),
                    dsl::task_id.eq::<Option<&str>>(None),
                ))
                .on_conflict(dsl::uid)
                .do_update()
                .set((
                    dsl::author_id.eq(author_uid),
                    dsl::html.eq(Some(post_html)),
                    dsl::url.eq(Some(post_url)),
                    dsl::updated_at.eq(retrieved_at),
                    dsl::status.eq("RETRIEVED"),
                ))
                .execute(conn)?;
        }
    } else {
        diesel::insert_into(xhs_xhspostraw::table)
            .values((
                dsl::uid.eq(post_id),
                dsl::author_id.eq(author_uid),
                dsl::status.eq("ID_ONLY"),
                dsl::updated_at.eq(retrieved_at),
                dsl::task_id.eq(task_id_value),
            ))
            .on_conflict(dsl::uid)
            .do_nothing()
            .execute(conn)?;
    }

    Ok(())
}

fn is_post_already_scraped_sqlite(
    conn: &mut SqliteConnection,
    post_id: &str,
) -> anyhow::Result<bool> {
    use crate::scraper::xhs::schema::xhs_xhspostraw::dsl;

    let exists = diesel::select(diesel::dsl::exists(
        xhs_xhspostraw::table
            .filter(dsl::uid.eq(post_id))
            .filter(dsl::html.is_not_null()),
    ))
    .get_result::<bool>(conn)?;

    Ok(exists)
}

fn is_post_already_scraped_postgres(
    conn: &mut PgConnection,
    post_id: &str,
) -> anyhow::Result<bool> {
    use crate::scraper::xhs::schema::xhs_xhspostraw::dsl;

    let exists = diesel::select(diesel::dsl::exists(
        xhs_xhspostraw::table
            .filter(dsl::uid.eq(post_id))
            .filter(dsl::html.is_not_null()),
    ))
    .get_result::<bool>(conn)?;

    Ok(exists)
}

pub async fn save_post_raw(
    post_id: &str,
    author_uid: &str,
    url: Option<&str>,
    html: Option<&str>,
    task_id: Option<&str>,
) -> anyhow::Result<()> {
    let retrieved_at = Utc::now().to_rfc3339();
    let config = get_config();

    if let Some(mut conn) = storage_utils::get_selected_sqlite_connection(&config)? {
        crate::logln!("Saving raw post data for {} (SQLite/Diesel)", post_id);
        save_post_raw_sqlite(
            &mut conn,
            post_id,
            author_uid,
            url,
            html,
            task_id,
            &retrieved_at,
        )?;
    } else if let Some(mut conn) = storage_utils::get_selected_postgres_connection(&config)? {
        crate::logln!("Saving raw post data for {} (Postgres/Diesel)", post_id);
        save_post_raw_postgres(
            &mut conn,
            post_id,
            author_uid,
            url,
            html,
            task_id,
            &retrieved_at,
        )?;
    } else {
        anyhow::bail!(
            "Database backend '{}' is selected, but matching database configuration is missing",
            config.selected_db_backend().as_str()
        );
    }

    Ok(())
}

pub async fn is_post_already_scraped(post_id: &str) -> anyhow::Result<bool> {
    let config = get_config();

    if let Some(mut conn) = storage_utils::get_selected_sqlite_connection(&config)? {
        is_post_already_scraped_sqlite(&mut conn, post_id)
    } else if let Some(mut conn) = storage_utils::get_selected_postgres_connection(&config)? {
        is_post_already_scraped_postgres(&mut conn, post_id)
    } else {
        anyhow::bail!(
            "Database backend '{}' is selected, but matching database configuration is missing",
            config.selected_db_backend().as_str()
        );
    }
}
