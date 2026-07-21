// 抖音 diesel 表定义（SQLite 与 Postgres 共用：列类型无差异，时间戳沿用 xhs 的 TEXT 策略）

diesel::table! {
    douyin_douyinauthor (sec_user_id) {
        sec_user_id -> Text,
        uid -> Nullable<Text>,
        short_id -> Nullable<Text>,
        nickname -> Nullable<Text>,
        signature -> Nullable<Text>,
        follower_count -> Nullable<BigInt>,
        following_count -> Nullable<BigInt>,
        aweme_count -> Nullable<BigInt>,
        total_favorited -> Nullable<BigInt>,
        raw_json -> Nullable<Text>,
        updated_at -> Text,
    }
}

diesel::table! {
    douyin_douyinscraperun (task_id) {
        task_id -> Text,
        mode -> Text,
        input_value -> Text,
        status -> Text,
        observed_count -> BigInt,
        db_count -> BigInt,
        started_at -> Text,
        finished_at -> Nullable<Text>,
    }
}

diesel::table! {
    douyin_douyinscraperunvideo (task_id, aweme_id) {
        task_id -> Text,
        aweme_id -> Text,
        captured_at -> Text,
    }
}

diesel::joinable!(douyin_douyinscraperunvideo -> douyin_douyinscraperun (task_id));
diesel::joinable!(douyin_douyinscraperunvideo -> douyin_douyinvideoraw (aweme_id));

diesel::table! {
    douyin_douyinvideoraw (aweme_id) {
        aweme_id -> Text,
        sec_user_id -> Text,
        url -> Nullable<Text>,
        description -> Nullable<Text>,
        raw_json -> Nullable<Text>,
        status -> Text,
        task_id -> Nullable<Text>,
        updated_at -> Text,
    }
}

diesel::table! {
    douyin_douyincommentraw (cid) {
        cid -> Text,
        aweme_id -> Text,
        parent_cid -> Nullable<Text>,
        raw_json -> Text,
        updated_at -> Text,
    }
}

diesel::joinable!(douyin_douyinvideoraw -> douyin_douyinauthor (sec_user_id));
diesel::joinable!(douyin_douyincommentraw -> douyin_douyinvideoraw (aweme_id));

diesel::allow_tables_to_appear_in_same_query!(
    douyin_douyinauthor,
    douyin_douyinvideoraw,
    douyin_douyincommentraw,
    douyin_douyinscraperun,
    douyin_douyinscraperunvideo,
);
