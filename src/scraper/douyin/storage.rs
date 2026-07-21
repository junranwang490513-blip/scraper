// 抖音存储层：作者 / 视频 / 评论 upsert 与状态机
// 设计说明：xhs/weibo 为 SQLite 与 Postgres 写了两份几乎相同的函数；
// 这里用 macro 按后端生成同名函数（storage::sqlite::* / storage::postgres::*），消除重复。

use chrono::Utc;
use std::collections::BTreeMap;

// ===== 视频状态机常量 =====
// ID_ONLY → RETRIEVED → COMMENTS_COMPLETE / COMMENTS_PARTIAL / COMMENTS_EMPTY（ERROR 为兜底）
pub const STATUS_ID_ONLY: &str = "ID_ONLY";
pub const STATUS_RETRIEVED: &str = "RETRIEVED";
pub const STATUS_COMMENTS_COMPLETE: &str = "COMMENTS_COMPLETE";
pub const STATUS_COMMENTS_PARTIAL: &str = "COMMENTS_PARTIAL";
pub const STATUS_COMMENTS_EMPTY: &str = "COMMENTS_EMPTY";
pub const STATUS_ERROR: &str = "ERROR";

/// 当前时间戳字符串（两种后端统一 TEXT 存储，格式与 xhs 一致）
pub fn now_timestamp() -> String {
    Utc::now().format("%Y-%m-%d %H:%M:%S").to_string()
}

/// 作者信息（从 /user/profile/other/ 响应解析后传入）
#[derive(Debug, Default, Clone)]
pub struct AuthorProfile {
    pub uid: Option<String>,
    pub short_id: Option<String>,
    pub nickname: Option<String>,
    pub signature: Option<String>,
    pub follower_count: Option<i64>,
    pub following_count: Option<i64>,
    pub aweme_count: Option<i64>,
    pub total_favorited: Option<i64>,
    pub raw_json: Option<String>,
}

#[derive(Debug, Default)]
pub struct RunDbStats {
    pub total: i64,
    pub statuses: BTreeMap<String, i64>,
}

#[derive(Debug, Clone)]
pub struct VideoPreview {
    pub aweme_id: String,
    pub sec_user_id: Option<String>,
    pub author_nickname: Option<String>,
    pub url: String,
    pub status: String,
    pub saved_comments: i64,
}

#[derive(Debug, Clone)]
pub struct AuthorQueuePreview {
    pub sec_user_id: String,
    pub nickname: String,
    pub saved_videos: i64,
}

// 按数据库后端生成同一组存储函数
macro_rules! define_backend_storage {
    ($mod_name:ident, $conn_ty:ty) => {
        pub mod $mod_name {
            use super::{AuthorProfile, AuthorQueuePreview, VideoPreview};
            use crate::scraper::douyin::schema::{
                douyin_douyinauthor, douyin_douyincommentraw, douyin_douyinscraperun,
                douyin_douyinscraperunvideo, douyin_douyinvideoraw,
            };
            use diesel::prelude::*;

            /// 确保作者行存在（只有 sec_user_id 时占位插入，冲突则忽略）
            pub fn ensure_author_exists(
                conn: &mut $conn_ty,
                sec_user_id: &str,
                now: &str,
            ) -> anyhow::Result<()> {
                use douyin_douyinauthor::dsl;

                diesel::insert_into(douyin_douyinauthor::table)
                    .values((dsl::sec_user_id.eq(sec_user_id), dsl::updated_at.eq(now)))
                    .on_conflict(dsl::sec_user_id)
                    .do_nothing()
                    .execute(conn)?;

                Ok(())
            }

            pub fn start_run(
                conn: &mut $conn_ty,
                task_id: &str,
                mode: &str,
                input_value: &str,
                now: &str,
            ) -> anyhow::Result<()> {
                use douyin_douyinscraperun::dsl;
                let values = (
                    dsl::task_id.eq(task_id),
                    dsl::mode.eq(mode),
                    dsl::input_value.eq(input_value),
                    dsl::status.eq("RUNNING"),
                    dsl::observed_count.eq(0_i64),
                    dsl::db_count.eq(0_i64),
                    dsl::started_at.eq(now),
                    dsl::finished_at.eq::<Option<&str>>(None),
                );
                diesel::insert_into(douyin_douyinscraperun::table)
                    .values(values.clone())
                    .on_conflict(dsl::task_id)
                    .do_update()
                    .set(values)
                    .execute(conn)?;
                Ok(())
            }

            pub fn finish_run(
                conn: &mut $conn_ty,
                task_id: &str,
                status: &str,
                observed_count: i64,
                db_count: i64,
                now: &str,
            ) -> anyhow::Result<()> {
                use douyin_douyinscraperun::dsl;
                diesel::update(douyin_douyinscraperun::table.filter(dsl::task_id.eq(task_id)))
                    .set((
                        dsl::status.eq(status),
                        dsl::observed_count.eq(observed_count),
                        dsl::db_count.eq(db_count),
                        dsl::finished_at.eq(Some(now)),
                    ))
                    .execute(conn)?;
                Ok(())
            }

            /// 保存/更新作者完整信息（profile 响应到达后调用）
            pub fn save_author_profile(
                conn: &mut $conn_ty,
                sec_user_id: &str,
                profile: &AuthorProfile,
                now: &str,
            ) -> anyhow::Result<()> {
                use douyin_douyinauthor::dsl;

                let values = (
                    dsl::sec_user_id.eq(sec_user_id),
                    dsl::uid.eq(profile.uid.as_deref()),
                    dsl::short_id.eq(profile.short_id.as_deref()),
                    dsl::nickname.eq(profile.nickname.as_deref()),
                    dsl::signature.eq(profile.signature.as_deref()),
                    dsl::follower_count.eq(profile.follower_count),
                    dsl::following_count.eq(profile.following_count),
                    dsl::aweme_count.eq(profile.aweme_count),
                    dsl::total_favorited.eq(profile.total_favorited),
                    dsl::raw_json.eq(profile.raw_json.as_deref()),
                    dsl::updated_at.eq(now),
                );

                diesel::insert_into(douyin_douyinauthor::table)
                    .values(values.clone())
                    .on_conflict(dsl::sec_user_id)
                    .do_update()
                    .set(values)
                    .execute(conn)?;

                Ok(())
            }

            /// 保存视频：有 raw_json 则刷新元数据，但不回退已有的评论状态。
            pub fn save_video_raw(
                conn: &mut $conn_ty,
                aweme_id: &str,
                sec_user_id: &str,
                url: Option<&str>,
                description: Option<&str>,
                raw_json: Option<&str>,
                task_id: Option<&str>,
                now: &str,
            ) -> anyhow::Result<()> {
                use douyin_douyinvideoraw::dsl;

                ensure_author_exists(conn, sec_user_id, now)?;

                if let Some(json) = raw_json {
                    let existing_status: Option<String> = douyin_douyinvideoraw::table
                        .filter(dsl::aweme_id.eq(aweme_id))
                        .select(dsl::status)
                        .first(conn)
                        .optional()?;
                    let next_status = match existing_status.as_deref() {
                        Some(super::STATUS_COMMENTS_COMPLETE)
                        | Some(super::STATUS_COMMENTS_PARTIAL)
                        | Some(super::STATUS_COMMENTS_EMPTY)
                        | Some(super::STATUS_ERROR) => existing_status.as_deref().unwrap(),
                        _ => super::STATUS_RETRIEVED,
                    };
                    let values = (
                        dsl::aweme_id.eq(aweme_id),
                        dsl::sec_user_id.eq(sec_user_id),
                        dsl::url.eq(url),
                        dsl::description.eq(description),
                        dsl::raw_json.eq(Some(json)),
                        dsl::status.eq(next_status),
                        dsl::task_id.eq(task_id),
                        dsl::updated_at.eq(now),
                    );

                    diesel::insert_into(douyin_douyinvideoraw::table)
                        .values(values)
                        .on_conflict(dsl::aweme_id)
                        .do_update()
                        .set((
                            dsl::sec_user_id.eq(sec_user_id),
                            dsl::url.eq(url),
                            dsl::description.eq(description),
                            dsl::raw_json.eq(Some(json)),
                            dsl::status.eq(next_status),
                            dsl::task_id.eq(task_id),
                            dsl::updated_at.eq(now),
                        ))
                        .execute(conn)?;
                } else {
                    diesel::insert_into(douyin_douyinvideoraw::table)
                        .values((
                            dsl::aweme_id.eq(aweme_id),
                            dsl::sec_user_id.eq(sec_user_id),
                            dsl::url.eq(url),
                            dsl::status.eq(super::STATUS_ID_ONLY),
                            dsl::task_id.eq(task_id),
                            dsl::updated_at.eq(now),
                        ))
                        .on_conflict(dsl::aweme_id)
                        .do_nothing()
                        .execute(conn)?;
                }

                if let Some(task_id) = task_id {
                    use douyin_douyinscraperun::dsl as run;
                    diesel::insert_into(douyin_douyinscraperun::table)
                        .values((
                            run::task_id.eq(task_id),
                            run::mode.eq("legacy"),
                            run::input_value.eq("unknown"),
                            run::status.eq("RUNNING"),
                            run::observed_count.eq(0_i64),
                            run::db_count.eq(0_i64),
                            run::started_at.eq(now),
                        ))
                        .on_conflict(run::task_id)
                        .do_nothing()
                        .execute(conn)?;
                    use douyin_douyinscraperunvideo::dsl as run_video;
                    diesel::insert_into(douyin_douyinscraperunvideo::table)
                        .values((
                            run_video::task_id.eq(task_id),
                            run_video::aweme_id.eq(aweme_id),
                            run_video::captured_at.eq(now),
                        ))
                        .on_conflict((run_video::task_id, run_video::aweme_id))
                        .do_nothing()
                        .execute(conn)?;
                }

                Ok(())
            }

            /// 更新视频状态（评论采集完成度判定后调用）
            pub fn update_video_status(
                conn: &mut $conn_ty,
                aweme_id: &str,
                status: &str,
                now: &str,
            ) -> anyhow::Result<()> {
                use douyin_douyinvideoraw::dsl;

                let current: Option<String> = douyin_douyinvideoraw::table
                    .filter(dsl::aweme_id.eq(aweme_id))
                    .select(dsl::status)
                    .first(conn)
                    .optional()?;
                let next_status = match (current.as_deref(), status) {
                    // 完整评论是终态；空评论视频后来可能新增评论，因此允许升级为部分或完整。
                    (Some(super::STATUS_COMMENTS_COMPLETE), _) => super::STATUS_COMMENTS_COMPLETE,
                    (Some(super::STATUS_COMMENTS_EMPTY), super::STATUS_COMMENTS_EMPTY)
                    | (Some(super::STATUS_COMMENTS_EMPTY), super::STATUS_ERROR) => {
                        super::STATUS_COMMENTS_EMPTY
                    }
                    (Some(super::STATUS_COMMENTS_PARTIAL), super::STATUS_COMMENTS_EMPTY)
                    | (Some(super::STATUS_COMMENTS_PARTIAL), super::STATUS_ERROR) => {
                        super::STATUS_COMMENTS_PARTIAL
                    }
                    _ => status,
                };

                diesel::update(douyin_douyinvideoraw::table.filter(dsl::aweme_id.eq(aweme_id)))
                    .set((dsl::status.eq(next_status), dsl::updated_at.eq(now)))
                    .execute(conn)?;

                Ok(())
            }

            /// 保存单条评论（一级评论 parent_cid=None，二级评论指向母评论 cid）
            pub fn save_comment_raw(
                conn: &mut $conn_ty,
                cid: &str,
                aweme_id: &str,
                parent_cid: Option<&str>,
                raw_json: &str,
                now: &str,
            ) -> anyhow::Result<()> {
                use douyin_douyincommentraw::dsl;

                let values = (
                    dsl::cid.eq(cid),
                    dsl::aweme_id.eq(aweme_id),
                    dsl::parent_cid.eq(parent_cid),
                    dsl::raw_json.eq(raw_json),
                    dsl::updated_at.eq(now),
                );

                diesel::insert_into(douyin_douyincommentraw::table)
                    .values(values.clone())
                    .on_conflict(dsl::cid)
                    .do_update()
                    .set(values)
                    .execute(conn)?;

                Ok(())
            }

            /// 统计某视频已持久化的评论数（完成度判定用）
            pub fn count_comments(
                conn: &mut $conn_ty,
                target_aweme_id: &str,
            ) -> anyhow::Result<i64> {
                use douyin_douyincommentraw::dsl;

                let count = douyin_douyincommentraw::table
                    .filter(dsl::aweme_id.eq(target_aweme_id))
                    .count()
                    .get_result::<i64>(conn)?;

                Ok(count)
            }

            pub fn count_primary_comments(
                conn: &mut $conn_ty,
                target_aweme_id: &str,
            ) -> anyhow::Result<i64> {
                use douyin_douyincommentraw::dsl;

                Ok(douyin_douyincommentraw::table
                    .filter(dsl::aweme_id.eq(target_aweme_id))
                    .filter(dsl::parent_cid.is_null())
                    .count()
                    .get_result::<i64>(conn)?)
            }

            /// 统计某次任务关联的视频状态，用于结束时核对。
            pub fn video_run_stats(
                conn: &mut $conn_ty,
                target_task_id: &str,
            ) -> anyhow::Result<super::RunDbStats> {
                use douyin_douyinvideoraw::dsl;

                use douyin_douyinscraperunvideo::dsl as run_video;
                let rows: Vec<String> = douyin_douyinscraperunvideo::table
                    .inner_join(douyin_douyinvideoraw::table)
                    .filter(run_video::task_id.eq(target_task_id))
                    .select(dsl::status)
                    .load(conn)?;
                let mut statuses = std::collections::BTreeMap::new();
                for status in rows {
                    *statuses.entry(status).or_insert(0) += 1;
                }
                Ok(super::RunDbStats {
                    total: statuses.values().sum(),
                    statuses,
                })
            }

            /// 读取历史任务中尚未评论完成的视频，供交互式批量任务复用。
            pub fn video_ids_for_run(
                conn: &mut $conn_ty,
                target_task_id: &str,
                include_partial: bool,
            ) -> anyhow::Result<Vec<String>> {
                use douyin_douyinscraperunvideo::dsl as run_video;
                use douyin_douyinvideoraw::dsl as video;
                let mut query = douyin_douyinscraperunvideo::table
                    .inner_join(douyin_douyinvideoraw::table)
                    .filter(run_video::task_id.eq(target_task_id))
                    .filter(video::status.ne(super::STATUS_COMMENTS_COMPLETE))
                    .filter(video::status.ne(super::STATUS_COMMENTS_EMPTY))
                    .into_boxed();
                if !include_partial {
                    query = query.filter(video::status.ne(super::STATUS_COMMENTS_PARTIAL));
                }
                Ok(query
                    .order((run_video::captured_at.asc(), run_video::aweme_id.asc()))
                    .select(run_video::aweme_id)
                    .load(conn)?)
            }

            /// 查询确认页所需的视频、作者和已存评论信息；不存在的 ID 也返回 NEW 行。
            pub fn video_previews(
                conn: &mut $conn_ty,
                aweme_ids: &[String],
            ) -> anyhow::Result<Vec<VideoPreview>> {
                let mut rows = Vec::with_capacity(aweme_ids.len());
                for aweme_id in aweme_ids {
                    use douyin_douyinvideoraw::dsl as video;
                    let stored: Option<(String, Option<String>, String)> =
                        douyin_douyinvideoraw::table
                            .filter(video::aweme_id.eq(aweme_id))
                            .select((video::sec_user_id, video::url, video::status))
                            .first(conn)
                            .optional()?;
                    let (sec_user_id, url, status) = match stored {
                        Some((sec_user_id, url, status)) => (Some(sec_user_id), url, status),
                        None => (None, None, "NEW".to_string()),
                    };
                    let author_nickname = match sec_user_id.as_deref() {
                        Some(sec_user_id) => {
                            use douyin_douyinauthor::dsl as author;
                            douyin_douyinauthor::table
                                .filter(author::sec_user_id.eq(sec_user_id))
                                .select(author::nickname)
                                .first::<Option<String>>(conn)
                                .optional()?
                                .flatten()
                        }
                        None => None,
                    };
                    use douyin_douyincommentraw::dsl as comment;
                    let saved_comments = douyin_douyincommentraw::table
                        .filter(comment::aweme_id.eq(aweme_id))
                        .count()
                        .get_result::<i64>(conn)?;
                    rows.push(VideoPreview {
                        aweme_id: aweme_id.clone(),
                        sec_user_id,
                        author_nickname,
                        url: url
                            .unwrap_or_else(|| crate::scraper::douyin::params::video_url(aweme_id)),
                        status,
                        saved_comments,
                    });
                }
                Ok(rows)
            }

            /// 读取已有视频关联的卫生健康类作者，供交互式逐作者队列选择。
            pub fn health_author_queue(
                conn: &mut $conn_ty,
            ) -> anyhow::Result<Vec<AuthorQueuePreview>> {
                use douyin_douyinauthor::dsl as author;
                use douyin_douyinvideoraw::dsl as video;
                let rows: Vec<(String, Option<String>, i64)> = douyin_douyinauthor::table
                    .inner_join(douyin_douyinvideoraw::table)
                    .filter(
                        author::nickname
                            .like("%卫健委%")
                            .or(author::nickname.like("%卫生健康%"))
                            .or(author::nickname.like("%医院%"))
                            .or(author::nickname.like("%疾控%"))
                            .or(author::nickname.like("%卫生监督%")),
                    )
                    .group_by((author::sec_user_id, author::nickname))
                    .select((
                        author::sec_user_id,
                        author::nickname,
                        diesel::dsl::count(video::aweme_id),
                    ))
                    .load(conn)?;
                let mut previews: Vec<AuthorQueuePreview> = rows
                    .into_iter()
                    .filter_map(|(sec_user_id, nickname, saved_videos)| {
                        nickname.map(|nickname| AuthorQueuePreview {
                            sec_user_id,
                            nickname,
                            saved_videos,
                        })
                    })
                    .collect();
                previews.sort_by(|left, right| {
                    right
                        .saved_videos
                        .cmp(&left.saved_videos)
                        .then_with(|| left.nickname.cmp(&right.nickname))
                });
                Ok(previews)
            }
        }
    };
}

define_backend_storage!(sqlite, diesel::sqlite::SqliteConnection);
define_backend_storage!(postgres, diesel::pg::PgConnection);

/// 双后端连接句柄：按配置持有 SQLite / Postgres 连接，
/// 写操作对所有已配置的后端同时生效（与 xhs/weibo 的双写行为一致）。
pub struct DbHandles {
    pub sqlite: Option<diesel::sqlite::SqliteConnection>,
    pub postgres: Option<diesel::pg::PgConnection>,
}

impl DbHandles {
    /// 依据全局配置建立连接（建连时自动跑 migrations）。两个后端都未配置时报错。
    pub fn from_config(config: &crate::config::AppConfig) -> anyhow::Result<Self> {
        let sqlite = crate::utils::storage::get_selected_sqlite_connection(config)?;
        let postgres = crate::utils::storage::get_selected_postgres_connection(config)?;
        if sqlite.is_none() && postgres.is_none() {
            anyhow::bail!("No database backend configured for douyin task");
        }
        Ok(Self { sqlite, postgres })
    }

    pub fn ensure_author_exists(&mut self, sec_user_id: &str, now: &str) -> anyhow::Result<()> {
        if let Some(conn) = self.sqlite.as_mut() {
            sqlite::ensure_author_exists(conn, sec_user_id, now)?;
        }
        if let Some(conn) = self.postgres.as_mut() {
            postgres::ensure_author_exists(conn, sec_user_id, now)?;
        }
        Ok(())
    }

    pub fn start_run(
        &mut self,
        task_id: &str,
        mode: &str,
        input_value: &str,
        now: &str,
    ) -> anyhow::Result<()> {
        if let Some(conn) = self.sqlite.as_mut() {
            sqlite::start_run(conn, task_id, mode, input_value, now)?;
        }
        if let Some(conn) = self.postgres.as_mut() {
            postgres::start_run(conn, task_id, mode, input_value, now)?;
        }
        Ok(())
    }

    pub fn finish_run(
        &mut self,
        task_id: &str,
        status: &str,
        observed_count: i64,
        db_count: i64,
        now: &str,
    ) -> anyhow::Result<()> {
        if let Some(conn) = self.sqlite.as_mut() {
            sqlite::finish_run(conn, task_id, status, observed_count, db_count, now)?;
        }
        if let Some(conn) = self.postgres.as_mut() {
            postgres::finish_run(conn, task_id, status, observed_count, db_count, now)?;
        }
        Ok(())
    }

    pub fn save_author_profile(
        &mut self,
        sec_user_id: &str,
        profile: &AuthorProfile,
        now: &str,
    ) -> anyhow::Result<()> {
        if let Some(conn) = self.sqlite.as_mut() {
            sqlite::save_author_profile(conn, sec_user_id, profile, now)?;
        }
        if let Some(conn) = self.postgres.as_mut() {
            postgres::save_author_profile(conn, sec_user_id, profile, now)?;
        }
        Ok(())
    }

    #[allow(clippy::too_many_arguments)]
    pub fn save_video_raw(
        &mut self,
        aweme_id: &str,
        sec_user_id: &str,
        url: Option<&str>,
        description: Option<&str>,
        raw_json: Option<&str>,
        task_id: Option<&str>,
        now: &str,
    ) -> anyhow::Result<()> {
        if let Some(conn) = self.sqlite.as_mut() {
            sqlite::save_video_raw(
                conn,
                aweme_id,
                sec_user_id,
                url,
                description,
                raw_json,
                task_id,
                now,
            )?;
        }
        if let Some(conn) = self.postgres.as_mut() {
            postgres::save_video_raw(
                conn,
                aweme_id,
                sec_user_id,
                url,
                description,
                raw_json,
                task_id,
                now,
            )?;
        }
        Ok(())
    }

    pub fn save_comment_raw(
        &mut self,
        cid: &str,
        aweme_id: &str,
        parent_cid: Option<&str>,
        raw_json: &str,
        now: &str,
    ) -> anyhow::Result<()> {
        if let Some(conn) = self.sqlite.as_mut() {
            sqlite::save_comment_raw(conn, cid, aweme_id, parent_cid, raw_json, now)?;
        }
        if let Some(conn) = self.postgres.as_mut() {
            postgres::save_comment_raw(conn, cid, aweme_id, parent_cid, raw_json, now)?;
        }
        Ok(())
    }

    pub fn update_video_status(
        &mut self,
        aweme_id: &str,
        status: &str,
        now: &str,
    ) -> anyhow::Result<()> {
        if let Some(conn) = self.sqlite.as_mut() {
            sqlite::update_video_status(conn, aweme_id, status, now)?;
        }
        if let Some(conn) = self.postgres.as_mut() {
            postgres::update_video_status(conn, aweme_id, status, now)?;
        }
        Ok(())
    }

    /// 已持久化评论数（完成度判定用）。双后端同时配置时以 SQLite 为准（双写内容一致）。
    pub fn count_comments(&mut self, aweme_id: &str) -> anyhow::Result<i64> {
        if let Some(conn) = self.sqlite.as_mut() {
            return sqlite::count_comments(conn, aweme_id);
        }
        if let Some(conn) = self.postgres.as_mut() {
            return postgres::count_comments(conn, aweme_id);
        }
        anyhow::bail!("No database backend configured")
    }

    pub fn count_primary_comments(&mut self, aweme_id: &str) -> anyhow::Result<i64> {
        if let Some(conn) = self.sqlite.as_mut() {
            return sqlite::count_primary_comments(conn, aweme_id);
        }
        if let Some(conn) = self.postgres.as_mut() {
            return postgres::count_primary_comments(conn, aweme_id);
        }
        anyhow::bail!("No database backend configured")
    }

    pub fn video_run_stats(&mut self, task_id: &str) -> anyhow::Result<RunDbStats> {
        if let Some(conn) = self.sqlite.as_mut() {
            return sqlite::video_run_stats(conn, task_id);
        }
        if let Some(conn) = self.postgres.as_mut() {
            return postgres::video_run_stats(conn, task_id);
        }
        anyhow::bail!("No database backend configured")
    }

    pub fn video_ids_for_run(
        &mut self,
        task_id: &str,
        include_partial: bool,
    ) -> anyhow::Result<Vec<String>> {
        if let Some(conn) = self.sqlite.as_mut() {
            return sqlite::video_ids_for_run(conn, task_id, include_partial);
        }
        if let Some(conn) = self.postgres.as_mut() {
            return postgres::video_ids_for_run(conn, task_id, include_partial);
        }
        anyhow::bail!("No database backend configured")
    }

    pub fn video_previews(&mut self, aweme_ids: &[String]) -> anyhow::Result<Vec<VideoPreview>> {
        if let Some(conn) = self.sqlite.as_mut() {
            return sqlite::video_previews(conn, aweme_ids);
        }
        if let Some(conn) = self.postgres.as_mut() {
            return postgres::video_previews(conn, aweme_ids);
        }
        anyhow::bail!("No database backend configured")
    }

    pub fn health_author_queue(&mut self) -> anyhow::Result<Vec<AuthorQueuePreview>> {
        if let Some(conn) = self.sqlite.as_mut() {
            return sqlite::health_author_queue(conn);
        }
        if let Some(conn) = self.postgres.as_mut() {
            return postgres::health_author_queue(conn);
        }
        anyhow::bail!("No database backend configured")
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::utils::storage::init_sqlite_schema;
    use diesel::prelude::*;
    use diesel::sqlite::SqliteConnection;

    fn setup_conn() -> anyhow::Result<SqliteConnection> {
        let mut conn = SqliteConnection::establish(":memory:")
            .map_err(|e| anyhow::anyhow!("Failed to create in-memory SQLite DB: {e}"))?;
        init_sqlite_schema(&mut conn)?;
        Ok(conn)
    }

    #[test]
    fn video_lifecycle_id_only_to_comments_complete() -> anyhow::Result<()> {
        use crate::scraper::douyin::schema::douyin_douyinvideoraw::dsl as video_dsl;

        let mut conn = setup_conn()?;
        let now = now_timestamp();

        // 1. ID_ONLY 占位
        sqlite::save_video_raw(
            &mut conn,
            "111",
            "MS4wLjABtest",
            None,
            None,
            None,
            Some("t1"),
            &now,
        )?;
        let status: String = crate::scraper::douyin::schema::douyin_douyinvideoraw::table
            .filter(video_dsl::aweme_id.eq("111"))
            .select(video_dsl::status)
            .get_result(&mut conn)?;
        assert_eq!(status, STATUS_ID_ONLY);

        // 2. 再次 ID_ONLY 插入不报错、不覆盖
        sqlite::save_video_raw(
            &mut conn,
            "111",
            "MS4wLjABtest",
            None,
            None,
            None,
            None,
            &now,
        )?;

        // 3. 抓到内容后升级为 RETRIEVED
        sqlite::save_video_raw(
            &mut conn,
            "111",
            "MS4wLjABtest",
            Some("https://www.douyin.com/video/111"),
            Some("desc"),
            Some("{\"aweme_id\":\"111\"}"),
            Some("t1"),
            &now,
        )?;
        let status: String = crate::scraper::douyin::schema::douyin_douyinvideoraw::table
            .filter(video_dsl::aweme_id.eq("111"))
            .select(video_dsl::status)
            .get_result(&mut conn)?;
        assert_eq!(status, STATUS_RETRIEVED);

        // 4. 评论：一级 + 二级，upsert 幂等
        sqlite::save_comment_raw(&mut conn, "c1", "111", None, "{}", &now)?;
        sqlite::save_comment_raw(&mut conn, "c2", "111", Some("c1"), "{}", &now)?;
        sqlite::save_comment_raw(&mut conn, "c2", "111", Some("c1"), "{\"updated\":1}", &now)?;
        assert_eq!(sqlite::count_comments(&mut conn, "111")?, 2);
        assert_eq!(sqlite::count_primary_comments(&mut conn, "111")?, 1);

        // 5. 状态机推进
        sqlite::update_video_status(&mut conn, "111", STATUS_COMMENTS_COMPLETE, &now)?;
        let status: String = crate::scraper::douyin::schema::douyin_douyinvideoraw::table
            .filter(video_dsl::aweme_id.eq("111"))
            .select(video_dsl::status)
            .get_result(&mut conn)?;
        assert_eq!(status, STATUS_COMMENTS_COMPLETE);

        // 空评论不是永久终态：视频后来出现评论时，应能升级为 PARTIAL。
        sqlite::save_video_raw(
            &mut conn,
            "empty-then-commented",
            "MS4wLjABtest",
            Some("https://www.douyin.com/video/empty-then-commented"),
            None,
            None,
            Some("t-empty"),
            &now,
        )?;
        sqlite::update_video_status(
            &mut conn,
            "empty-then-commented",
            STATUS_COMMENTS_EMPTY,
            &now,
        )?;
        sqlite::save_comment_raw(
            &mut conn,
            "late-comment",
            "empty-then-commented",
            None,
            "{}",
            &now,
        )?;
        sqlite::update_video_status(
            &mut conn,
            "empty-then-commented",
            STATUS_COMMENTS_PARTIAL,
            &now,
        )?;
        let status: String = crate::scraper::douyin::schema::douyin_douyinvideoraw::table
            .filter(video_dsl::aweme_id.eq("empty-then-commented"))
            .select(video_dsl::status)
            .get_result(&mut conn)?;
        assert_eq!(status, STATUS_COMMENTS_PARTIAL);

        // 终态不得因后续一次不完整采集而降级。
        sqlite::update_video_status(&mut conn, "111", STATUS_COMMENTS_PARTIAL, &now)?;
        let status: String = crate::scraper::douyin::schema::douyin_douyinvideoraw::table
            .filter(video_dsl::aweme_id.eq("111"))
            .select(video_dsl::status)
            .get_result(&mut conn)?;
        assert_eq!(status, STATUS_COMMENTS_COMPLETE);

        // 6. 重新抓取元数据不得把评论终态回退为 RETRIEVED
        sqlite::save_video_raw(
            &mut conn,
            "111",
            "MS4wLjABtest",
            Some("https://www.douyin.com/video/111"),
            Some("refreshed desc"),
            Some("{\"aweme_id\":\"111\",\"refreshed\":true}"),
            Some("t2"),
            &now,
        )?;
        let status: String = crate::scraper::douyin::schema::douyin_douyinvideoraw::table
            .filter(video_dsl::aweme_id.eq("111"))
            .select(video_dsl::status)
            .get_result(&mut conn)?;
        assert_eq!(status, STATUS_COMMENTS_COMPLETE);

        let first_run = sqlite::video_run_stats(&mut conn, "t1")?;
        assert_eq!(first_run.total, 1);
        assert!(sqlite::video_ids_for_run(&mut conn, "t1", true)?.is_empty());
        assert_eq!(
            sqlite::video_ids_for_run(&mut conn, "t-empty", true)?,
            vec!["empty-then-commented"]
        );
        assert!(sqlite::video_ids_for_run(&mut conn, "t-empty", false)?.is_empty());
        let refreshed_run = sqlite::video_run_stats(&mut conn, "t2")?;
        assert_eq!(refreshed_run.total, 1);

        Ok(())
    }

    #[test]
    fn author_profile_upsert_fills_placeholder() -> anyhow::Result<()> {
        use crate::scraper::douyin::schema::douyin_douyinauthor::dsl as author_dsl;

        let mut conn = setup_conn()?;
        let now = now_timestamp();

        // 占位行
        sqlite::ensure_author_exists(&mut conn, "MS4wLjABtest", &now)?;

        // profile 到达后补全
        let profile = AuthorProfile {
            uid: Some("98086956383".to_string()),
            nickname: Some("test-user".to_string()),
            follower_count: Some(42),
            ..Default::default()
        };
        sqlite::save_author_profile(&mut conn, "MS4wLjABtest", &profile, &now)?;

        let (nickname, followers): (Option<String>, Option<i64>) =
            crate::scraper::douyin::schema::douyin_douyinauthor::table
                .filter(author_dsl::sec_user_id.eq("MS4wLjABtest"))
                .select((author_dsl::nickname, author_dsl::follower_count))
                .get_result(&mut conn)?;
        assert_eq!(nickname.as_deref(), Some("test-user"));
        assert_eq!(followers, Some(42));

        Ok(())
    }

    #[test]
    fn health_author_queue_filters_and_orders_saved_creators() -> anyhow::Result<()> {
        let mut conn = setup_conn()?;
        let now = now_timestamp();
        for (id, nickname, videos) in [
            ("shenzhen", "深圳卫健委", 2),
            ("luoyang", "洛阳卫健委", 1),
            ("cdc", "郑州疾控卫监小姐姐", 1),
            ("news", "普通新闻账号", 3),
        ] {
            sqlite::save_author_profile(
                &mut conn,
                id,
                &AuthorProfile {
                    nickname: Some(nickname.to_string()),
                    ..Default::default()
                },
                &now,
            )?;
            for index in 0..videos {
                sqlite::save_video_raw(
                    &mut conn,
                    &format!("{id}-{index}"),
                    id,
                    None,
                    None,
                    None,
                    None,
                    &now,
                )?;
            }
        }

        let queue = sqlite::health_author_queue(&mut conn)?;
        assert_eq!(queue.len(), 3);
        assert_eq!(queue[0].nickname, "深圳卫健委");
        assert_eq!(queue[0].saved_videos, 2);
        assert_eq!(queue[1].nickname, "洛阳卫健委");
        assert_eq!(queue[2].nickname, "郑州疾控卫监小姐姐");
        Ok(())
    }
}
