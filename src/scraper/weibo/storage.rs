use crate::config::get_config;
use crate::scraper::weibo::schema::{weibo_weiboauthor, weibo_weibopostraw};
use crate::utils::storage as storage_utils;
use chrono::{NaiveDateTime, Utc};
use diesel::pg::PgConnection;
use diesel::prelude::*;
use diesel::sqlite::SqliteConnection;
use serde_json::Value;

#[derive(Insertable)]
#[diesel(table_name = weibo_weibopostraw)]
#[diesel(treat_none_as_null = true)]
struct NewWeiboPostRaw {
    uid: String,
    task_id: Option<String>,
    url: Option<String>,
    content_html: Option<String>,
    updated_at: NaiveDateTime,
    status: String,
    author_id: String,
    handler_id: Option<i32>,
}

#[derive(Debug, Clone)]
struct WeiboAuthorProfile {
    uid: String,
    name: Option<String>,
    domain: Option<String>,
    icons: Vec<Value>,
    num_followers: Option<i32>,
    num_following: Option<i32>,
    gender: Option<i32>,
    is_muted: Option<bool>,
    is_star: Option<bool>,
    location: Option<String>,
    member_rank: Option<i32>,
    member_type: Option<i32>,
    num_received_comments: Option<i32>,
    num_received_likes: Option<i32>,
    num_received_reposts: Option<i32>,
    num_posts: Option<i32>,
    is_svip: Option<bool>,
    is_top_user: Option<bool>,
    user_type: Option<i32>,
    is_v_plus: Option<bool>,
    is_verified: Option<bool>,
    verified_reason: Option<String>,
    verified_type: Option<i32>,
    verified_type_ext: Option<i32>,
    is_vvip: Option<bool>,
}

fn parse_i64_from_value(value: Option<&Value>) -> Option<i64> {
    let value = value?;
    if let Some(v) = value.as_i64() {
        return Some(v);
    }

    let s = value.as_str()?.replace(',', "");
    s.parse::<i64>().ok()
}

fn parse_non_negative_i32(value: Option<&Value>) -> Option<i32> {
    let v = parse_i64_from_value(value)?;
    if v < 0 {
        return None;
    }
    i32::try_from(v).ok()
}

fn parse_i32_any(value: Option<&Value>) -> Option<i32> {
    parse_i64_from_value(value).and_then(|v| i32::try_from(v).ok())
}

fn parse_bool(value: Option<&Value>) -> Option<bool> {
    let value = value?;
    if let Some(v) = value.as_bool() {
        return Some(v);
    }
    if let Some(v) = value.as_i64() {
        return Some(v != 0);
    }
    let s = value.as_str()?.trim().to_ascii_lowercase();
    match s.as_str() {
        "1" | "true" | "yes" => Some(true),
        "0" | "false" | "no" => Some(false),
        _ => None,
    }
}

fn parse_gender(value: Option<&Value>) -> Option<i32> {
    let value = value?;
    if let Some(s) = value.as_str() {
        return match s {
            "m" | "M" => Some(1),
            "f" | "F" => Some(2),
            _ => None,
        };
    }
    parse_non_negative_i32(Some(value))
}

fn extract_author_profile(requested_author_id: &str, user: &Value) -> WeiboAuthorProfile {
    let status_total_counter = user.get("status_total_counter").unwrap_or(&Value::Null);

    let uid = user
        .get("idstr")
        .and_then(Value::as_str)
        .map(ToOwned::to_owned)
        .or_else(|| {
            user.get("id")
                .and_then(|v| parse_i64_from_value(Some(v)))
                .map(|v| v.to_string())
        })
        .unwrap_or_else(|| requested_author_id.to_string());

    WeiboAuthorProfile {
        uid,
        name: user
            .get("screen_name")
            .and_then(Value::as_str)
            .map(ToOwned::to_owned),
        domain: user
            .get("domain")
            .and_then(Value::as_str)
            .map(ToOwned::to_owned),
        icons: user
            .get("icon_list")
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default(),
        num_followers: parse_non_negative_i32(user.get("followers_count")),
        num_following: parse_non_negative_i32(user.get("friends_count")),
        gender: parse_gender(user.get("gender")),
        is_muted: parse_bool(user.get("is_muteuser")),
        is_star: parse_bool(user.get("is_star")),
        location: user
            .get("location")
            .and_then(Value::as_str)
            .map(ToOwned::to_owned),
        member_rank: parse_non_negative_i32(user.get("mbrank")),
        member_type: parse_i32_any(user.get("mbtype")),
        num_received_comments: parse_non_negative_i32(status_total_counter.get("comment_cnt")),
        num_received_likes: parse_non_negative_i32(status_total_counter.get("like_cnt")),
        num_received_reposts: parse_non_negative_i32(status_total_counter.get("repost_cnt")),
        num_posts: parse_non_negative_i32(user.get("statuses_count")),
        is_svip: parse_bool(user.get("svip")),
        is_top_user: parse_bool(user.get("top_user")),
        user_type: parse_i32_any(user.get("user_type")),
        is_v_plus: parse_bool(user.get("v_plus")),
        is_verified: parse_bool(user.get("verified")),
        verified_reason: user
            .get("verified_reason")
            .and_then(Value::as_str)
            .map(ToOwned::to_owned),
        verified_type: parse_i32_any(user.get("verified_type")),
        verified_type_ext: parse_i32_any(user.get("verified_type_ext")),
        is_vvip: parse_bool(user.get("vvip")),
    }
}

fn ensure_author_exists_sqlite(
    conn: &mut SqliteConnection,
    author_uid: &str,
) -> anyhow::Result<()> {
    diesel::insert_into(weibo_weiboauthor::table)
        .values((
            weibo_weiboauthor::uid.eq(author_uid),
            weibo_weiboauthor::name.eq::<Option<&str>>(None),
        ))
        .on_conflict(weibo_weiboauthor::uid)
        .do_nothing()
        .execute(conn)?;

    Ok(())
}

fn ensure_author_exists_postgres(conn: &mut PgConnection, author_uid: &str) -> anyhow::Result<()> {
    diesel::insert_into(weibo_weiboauthor::table)
        .values((
            weibo_weiboauthor::uid.eq(author_uid),
            weibo_weiboauthor::name.eq::<Option<&str>>(None),
        ))
        .on_conflict(weibo_weiboauthor::uid)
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
    retrieved_at: NaiveDateTime,
) -> anyhow::Result<()> {
    use crate::scraper::weibo::schema::weibo_weibopostraw::dsl;

    ensure_author_exists_sqlite(conn, author_uid)?;

    if let (Some(post_url), Some(post_html)) = (url, html) {
        if let Some(task_id) = task_id_value {
            diesel::insert_into(weibo_weibopostraw::table)
                .values((
                    dsl::uid.eq(post_id),
                    dsl::author_id.eq(author_uid),
                    dsl::content_html.eq(Some(post_html)),
                    dsl::url.eq(Some(post_url)),
                    dsl::updated_at.eq(retrieved_at),
                    dsl::status.eq("RETRIEVED"),
                    dsl::task_id.eq(Some(task_id)),
                ))
                .on_conflict(dsl::uid)
                .do_update()
                .set((
                    dsl::author_id.eq(author_uid),
                    dsl::content_html.eq(Some(post_html)),
                    dsl::url.eq(Some(post_url)),
                    dsl::updated_at.eq(retrieved_at),
                    dsl::status.eq("RETRIEVED"),
                    dsl::task_id.eq(Some(task_id)),
                ))
                .execute(conn)?;
        } else {
            diesel::insert_into(weibo_weibopostraw::table)
                .values((
                    dsl::uid.eq(post_id),
                    dsl::author_id.eq(author_uid),
                    dsl::content_html.eq(Some(post_html)),
                    dsl::url.eq(Some(post_url)),
                    dsl::updated_at.eq(retrieved_at),
                    dsl::status.eq("RETRIEVED"),
                    dsl::task_id.eq::<Option<&str>>(None),
                ))
                .on_conflict(dsl::uid)
                .do_update()
                .set((
                    dsl::author_id.eq(author_uid),
                    dsl::content_html.eq(Some(post_html)),
                    dsl::url.eq(Some(post_url)),
                    dsl::updated_at.eq(retrieved_at),
                    dsl::status.eq("RETRIEVED"),
                ))
                .execute(conn)?;
        }
    } else {
        diesel::insert_into(weibo_weibopostraw::table)
            .values((
                dsl::uid.eq(post_id),
                dsl::author_id.eq(author_uid),
                dsl::status.eq("ID_ONLY"),
                dsl::updated_at.eq(retrieved_at),
                dsl::task_id.eq(task_id_value),
                dsl::url.eq(url),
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
    retrieved_at: NaiveDateTime,
) -> anyhow::Result<()> {
    use crate::scraper::weibo::schema::weibo_weibopostraw::dsl;

    ensure_author_exists_postgres(conn, author_uid)?;

    if let (Some(post_url), Some(post_html)) = (url, html) {
        if let Some(task_id) = task_id_value {
            diesel::insert_into(weibo_weibopostraw::table)
                .values((
                    dsl::uid.eq(post_id),
                    dsl::author_id.eq(author_uid),
                    dsl::content_html.eq(Some(post_html)),
                    dsl::url.eq(Some(post_url)),
                    dsl::updated_at.eq(retrieved_at),
                    dsl::status.eq("RETRIEVED"),
                    dsl::task_id.eq(Some(task_id)),
                ))
                .on_conflict(dsl::uid)
                .do_update()
                .set((
                    dsl::author_id.eq(author_uid),
                    dsl::content_html.eq(Some(post_html)),
                    dsl::url.eq(Some(post_url)),
                    dsl::updated_at.eq(retrieved_at),
                    dsl::status.eq("RETRIEVED"),
                    dsl::task_id.eq(Some(task_id)),
                ))
                .execute(conn)?;
        } else {
            diesel::insert_into(weibo_weibopostraw::table)
                .values((
                    dsl::uid.eq(post_id),
                    dsl::author_id.eq(author_uid),
                    dsl::content_html.eq(Some(post_html)),
                    dsl::url.eq(Some(post_url)),
                    dsl::updated_at.eq(retrieved_at),
                    dsl::status.eq("RETRIEVED"),
                    dsl::task_id.eq::<Option<&str>>(None),
                ))
                .on_conflict(dsl::uid)
                .do_update()
                .set((
                    dsl::author_id.eq(author_uid),
                    dsl::content_html.eq(Some(post_html)),
                    dsl::url.eq(Some(post_url)),
                    dsl::updated_at.eq(retrieved_at),
                    dsl::status.eq("RETRIEVED"),
                ))
                .execute(conn)?;
        }
    } else {
        diesel::insert_into(weibo_weibopostraw::table)
            .values((
                dsl::uid.eq(post_id),
                dsl::author_id.eq(author_uid),
                dsl::status.eq("ID_ONLY"),
                dsl::updated_at.eq(retrieved_at),
                dsl::task_id.eq(task_id_value),
                dsl::url.eq(url),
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
    use crate::scraper::weibo::schema::weibo_weibopostraw::dsl;

    let exists = diesel::select(diesel::dsl::exists(
        weibo_weibopostraw::table
            .filter(dsl::uid.eq(post_id))
            .filter(dsl::content_html.is_not_null()),
    ))
    .get_result::<bool>(conn)?;

    Ok(exists)
}

fn is_post_already_scraped_postgres(
    conn: &mut PgConnection,
    post_id: &str,
) -> anyhow::Result<bool> {
    use crate::scraper::weibo::schema::weibo_weibopostraw::dsl;

    let exists = diesel::select(diesel::dsl::exists(
        weibo_weibopostraw::table
            .filter(dsl::uid.eq(post_id))
            .filter(dsl::content_html.is_not_null()),
    ))
    .get_result::<bool>(conn)?;

    Ok(exists)
}

fn save_author_sqlite(
    conn: &mut SqliteConnection,
    author_uid: &str,
    author_name: Option<&str>,
) -> anyhow::Result<()> {
    use crate::scraper::weibo::schema::weibo_weiboauthor::dsl;

    ensure_author_exists_sqlite(conn, author_uid)?;

    diesel::insert_into(weibo_weiboauthor::table)
        .values((dsl::uid.eq(author_uid), dsl::name.eq(author_name)))
        .on_conflict(dsl::uid)
        .do_nothing()
        .execute(conn)?;

    Ok(())
}

fn save_author_postgres(
    conn: &mut PgConnection,
    author_uid: &str,
    author_name: Option<&str>,
) -> anyhow::Result<()> {
    use crate::scraper::weibo::schema::weibo_weiboauthor::dsl;

    ensure_author_exists_postgres(conn, author_uid)?;

    diesel::insert_into(weibo_weiboauthor::table)
        .values((dsl::uid.eq(author_uid), dsl::name.eq(author_name)))
        .on_conflict(dsl::uid)
        .do_nothing()
        .execute(conn)?;

    Ok(())
}

fn save_author_profile_sqlite(
    conn: &mut SqliteConnection,
    profile: &WeiboAuthorProfile,
) -> anyhow::Result<()> {
    use crate::scraper::weibo::schema::weibo_weiboauthor::dsl;
    let icons_json = serde_json::to_string(&profile.icons).unwrap_or_else(|_| "[]".to_string());

    diesel::insert_into(weibo_weiboauthor::table)
        .values((
            dsl::uid.eq(profile.uid.as_str()),
            dsl::name.eq(profile.name.as_deref()),
            dsl::domain.eq(profile.domain.as_deref()),
            dsl::icons.eq(icons_json.as_str()),
            dsl::num_followers.eq(profile.num_followers),
            dsl::num_following.eq(profile.num_following),
            dsl::gender.eq(profile.gender),
            dsl::is_muted.eq(profile.is_muted),
            dsl::is_star.eq(profile.is_star),
            dsl::location.eq(profile.location.as_deref()),
            dsl::member_rank.eq(profile.member_rank),
            dsl::member_type.eq(profile.member_type),
            dsl::num_received_comments.eq(profile.num_received_comments),
            dsl::num_received_likes.eq(profile.num_received_likes),
            dsl::num_received_reposts.eq(profile.num_received_reposts),
            dsl::num_posts.eq(profile.num_posts),
            dsl::is_svip.eq(profile.is_svip),
            dsl::is_top_user.eq(profile.is_top_user),
            dsl::user_type.eq(profile.user_type),
            dsl::is_v_plus.eq(profile.is_v_plus),
            dsl::is_verified.eq(profile.is_verified),
            dsl::verified_reason.eq(profile.verified_reason.as_deref()),
            dsl::verified_type.eq(profile.verified_type),
            dsl::verified_type_ext.eq(profile.verified_type_ext),
            dsl::is_vvip.eq(profile.is_vvip),
        ))
        .on_conflict(dsl::uid)
        .do_update()
        .set((
            dsl::name.eq(profile.name.as_deref()),
            dsl::domain.eq(profile.domain.as_deref()),
            dsl::icons.eq(icons_json.as_str()),
            dsl::num_followers.eq(profile.num_followers),
            dsl::num_following.eq(profile.num_following),
            dsl::gender.eq(profile.gender),
            dsl::is_muted.eq(profile.is_muted),
            dsl::is_star.eq(profile.is_star),
            dsl::location.eq(profile.location.as_deref()),
            dsl::member_rank.eq(profile.member_rank),
            dsl::member_type.eq(profile.member_type),
            dsl::num_received_comments.eq(profile.num_received_comments),
            dsl::num_received_likes.eq(profile.num_received_likes),
            dsl::num_received_reposts.eq(profile.num_received_reposts),
            dsl::num_posts.eq(profile.num_posts),
            dsl::is_svip.eq(profile.is_svip),
            dsl::is_top_user.eq(profile.is_top_user),
            dsl::user_type.eq(profile.user_type),
            dsl::is_v_plus.eq(profile.is_v_plus),
            dsl::is_verified.eq(profile.is_verified),
            dsl::verified_reason.eq(profile.verified_reason.as_deref()),
            dsl::verified_type.eq(profile.verified_type),
            dsl::verified_type_ext.eq(profile.verified_type_ext),
            dsl::is_vvip.eq(profile.is_vvip),
        ))
        .execute(conn)?;

    Ok(())
}

fn save_author_profile_postgres(
    conn: &mut PgConnection,
    profile: &WeiboAuthorProfile,
) -> anyhow::Result<()> {
    use crate::scraper::weibo::schema_postgres::weibo_weiboauthor as weibo_weiboauthor_pg;
    use crate::scraper::weibo::schema_postgres::weibo_weiboauthor::dsl;

    diesel::insert_into(weibo_weiboauthor_pg::table)
        .values((
            dsl::uid.eq(profile.uid.as_str()),
            dsl::name.eq(profile.name.as_deref()),
            dsl::domain.eq(profile.domain.as_deref()),
            dsl::icons.eq(profile.icons.clone()),
            dsl::num_followers.eq(profile.num_followers),
            dsl::num_following.eq(profile.num_following),
            dsl::gender.eq(profile.gender),
            dsl::is_muted.eq(profile.is_muted),
            dsl::is_star.eq(profile.is_star),
            dsl::location.eq(profile.location.as_deref()),
            dsl::member_rank.eq(profile.member_rank),
            dsl::member_type.eq(profile.member_type),
            dsl::num_received_comments.eq(profile.num_received_comments),
            dsl::num_received_likes.eq(profile.num_received_likes),
            dsl::num_received_reposts.eq(profile.num_received_reposts),
            dsl::num_posts.eq(profile.num_posts),
            dsl::is_svip.eq(profile.is_svip),
            dsl::is_top_user.eq(profile.is_top_user),
            dsl::user_type.eq(profile.user_type),
            dsl::is_v_plus.eq(profile.is_v_plus),
            dsl::is_verified.eq(profile.is_verified),
            dsl::verified_reason.eq(profile.verified_reason.as_deref()),
            dsl::verified_type.eq(profile.verified_type),
            dsl::verified_type_ext.eq(profile.verified_type_ext),
            dsl::is_vvip.eq(profile.is_vvip),
        ))
        .on_conflict(dsl::uid)
        .do_update()
        .set((
            dsl::name.eq(profile.name.as_deref()),
            dsl::domain.eq(profile.domain.as_deref()),
            dsl::icons.eq(profile.icons.clone()),
            dsl::num_followers.eq(profile.num_followers),
            dsl::num_following.eq(profile.num_following),
            dsl::gender.eq(profile.gender),
            dsl::is_muted.eq(profile.is_muted),
            dsl::is_star.eq(profile.is_star),
            dsl::location.eq(profile.location.as_deref()),
            dsl::member_rank.eq(profile.member_rank),
            dsl::member_type.eq(profile.member_type),
            dsl::num_received_comments.eq(profile.num_received_comments),
            dsl::num_received_likes.eq(profile.num_received_likes),
            dsl::num_received_reposts.eq(profile.num_received_reposts),
            dsl::num_posts.eq(profile.num_posts),
            dsl::is_svip.eq(profile.is_svip),
            dsl::is_top_user.eq(profile.is_top_user),
            dsl::user_type.eq(profile.user_type),
            dsl::is_v_plus.eq(profile.is_v_plus),
            dsl::is_verified.eq(profile.is_verified),
            dsl::verified_reason.eq(profile.verified_reason.as_deref()),
            dsl::verified_type.eq(profile.verified_type),
            dsl::verified_type_ext.eq(profile.verified_type_ext),
            dsl::is_vvip.eq(profile.is_vvip),
        ))
        .execute(conn)?;

    Ok(())
}

fn save_post_ids_sqlite(
    conn: &mut SqliteConnection,
    posts: Vec<(String, String)>,
    author_uid: &str,
    task_id_value: Option<&str>,
    retrieved_at: NaiveDateTime,
) -> anyhow::Result<()> {
    use crate::scraper::weibo::schema::weibo_weibopostraw::dsl;

    ensure_author_exists_sqlite(conn, author_uid)?;

    for (post_id, url) in posts {
        let row = NewWeiboPostRaw {
            uid: post_id,
            task_id: task_id_value.map(ToOwned::to_owned),
            url: Some(url),
            content_html: None,
            updated_at: retrieved_at,
            status: "ID_ONLY".to_string(),
            author_id: author_uid.to_string(),
            handler_id: None,
        };

        diesel::insert_into(weibo_weibopostraw::table)
            .values(&row)
            .on_conflict(dsl::uid)
            .do_nothing()
            .execute(conn)?;
    }

    Ok(())
}

fn save_post_ids_postgres(
    conn: &mut PgConnection,
    posts: Vec<(String, String)>,
    author_uid: &str,
    task_id_value: Option<&str>,
    retrieved_at: NaiveDateTime,
) -> anyhow::Result<()> {
    use crate::scraper::weibo::schema::weibo_weibopostraw::dsl;

    ensure_author_exists_postgres(conn, author_uid)?;

    let rows: Vec<NewWeiboPostRaw> = posts
        .into_iter()
        .map(|(post_id, url)| NewWeiboPostRaw {
            uid: post_id,
            task_id: task_id_value.map(ToOwned::to_owned),
            url: Some(url),
            content_html: None,
            updated_at: retrieved_at,
            status: "ID_ONLY".to_string(),
            author_id: author_uid.to_string(),
            handler_id: None,
        })
        .collect();

    if rows.is_empty() {
        return Ok(());
    }

    diesel::insert_into(weibo_weibopostraw::table)
        .values(&rows)
        .on_conflict(dsl::uid)
        .do_nothing()
        .execute(conn)?;

    Ok(())
}

pub async fn save_post_raw(
    post_id: &str,
    author_uid: &str,
    url: Option<&str>,
    html: Option<&str>,
    task_id: Option<&str>,
) -> anyhow::Result<()> {
    let retrieved_at = Utc::now().naive_utc();
    let config = get_config();

    if let Some(mut conn) = storage_utils::get_selected_sqlite_connection(&config)? {
        save_post_raw_sqlite(
            &mut conn,
            post_id,
            author_uid,
            url,
            html,
            task_id,
            retrieved_at,
        )?;
    } else if let Some(mut conn) = storage_utils::get_selected_postgres_connection(&config)? {
        save_post_raw_postgres(
            &mut conn,
            post_id,
            author_uid,
            url,
            html,
            task_id,
            retrieved_at,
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

pub async fn save_author(author_uid: &str, author_name: Option<&str>) -> anyhow::Result<()> {
    let config = get_config();
    crate::logln!("Saving author {} ({:?})", author_uid, author_name);

    if let Some(mut conn) = storage_utils::get_selected_sqlite_connection(&config)? {
        save_author_sqlite(&mut conn, author_uid, author_name)?;
        crate::logln!(
            "Successfully saved/ensured author {} (SQLite/Diesel)",
            author_uid
        );
    } else if let Some(mut conn) = storage_utils::get_selected_postgres_connection(&config)? {
        save_author_postgres(&mut conn, author_uid, author_name)?;
        crate::logln!(
            "Successfully saved/ensured author {} (Postgres/Diesel)",
            author_uid
        );
    } else {
        anyhow::bail!(
            "Database backend '{}' is selected, but matching database configuration is missing",
            config.selected_db_backend().as_str()
        );
    }

    Ok(())
}

pub async fn save_author_profile_from_user_json(
    requested_author_id: &str,
    user: &Value,
) -> anyhow::Result<()> {
    let config = get_config();
    let profile = extract_author_profile(requested_author_id, user);

    if let Some(mut conn) = storage_utils::get_selected_sqlite_connection(&config)? {
        save_author_profile_sqlite(&mut conn, &profile)?;
        crate::logln!("Saved Weibo author profile {} (SQLite/Diesel)", profile.uid);
    } else if let Some(mut conn) = storage_utils::get_selected_postgres_connection(&config)? {
        save_author_profile_postgres(&mut conn, &profile)?;
        crate::logln!(
            "Saved Weibo author profile {} (Postgres/Diesel)",
            profile.uid
        );
    } else {
        anyhow::bail!(
            "Database backend '{}' is selected, but matching database configuration is missing",
            config.selected_db_backend().as_str()
        );
    }

    Ok(())
}

pub async fn save_post_ids(
    posts: Vec<(String, String)>, // (post_id, url)
    author_uid: &str,
    task_id: Option<&str>,
) -> anyhow::Result<()> {
    if posts.is_empty() {
        return Ok(());
    }

    let config = get_config();
    let retrieved_at = Utc::now().naive_utc();

    if let Some(mut conn) = storage_utils::get_selected_sqlite_connection(&config)? {
        save_post_ids_sqlite(&mut conn, posts, author_uid, task_id, retrieved_at)?;
        crate::logln!("Successfully saved batch posts (SQLite/Diesel)");
    } else if let Some(mut conn) = storage_utils::get_selected_postgres_connection(&config)? {
        save_post_ids_postgres(&mut conn, posts, author_uid, task_id, retrieved_at)?;
        crate::logln!("Successfully saved batch posts (Postgres/Diesel)");
    } else {
        anyhow::bail!(
            "Database backend '{}' is selected, but matching database configuration is missing",
            config.selected_db_backend().as_str()
        );
    }

    Ok(())
}
