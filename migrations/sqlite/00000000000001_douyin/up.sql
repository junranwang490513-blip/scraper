-- 抖音三张表：作者 / 视频原始数据 / 评论原始数据
-- 命名约定沿用 {platform}_{platform}{entity}

CREATE TABLE IF NOT EXISTS douyin_douyinauthor (
    sec_user_id TEXT NOT NULL PRIMARY KEY,
    uid TEXT,
    short_id TEXT,
    nickname TEXT,
    signature TEXT,
    follower_count BIGINT CHECK (follower_count >= 0),
    following_count BIGINT CHECK (following_count >= 0),
    aweme_count BIGINT CHECK (aweme_count >= 0),
    total_favorited BIGINT CHECK (total_favorited >= 0),
    raw_json TEXT,
    updated_at TEXT NOT NULL
);

CREATE TABLE IF NOT EXISTS douyin_douyinvideoraw (
    aweme_id TEXT NOT NULL PRIMARY KEY,
    sec_user_id TEXT NOT NULL REFERENCES douyin_douyinauthor(sec_user_id) DEFERRABLE INITIALLY DEFERRED,
    url TEXT,
    description TEXT,
    raw_json TEXT,
    status TEXT NOT NULL DEFAULT 'ID_ONLY'
        CHECK (status IN ('ID_ONLY', 'RETRIEVED', 'COMMENTS_COMPLETE', 'COMMENTS_PARTIAL', 'COMMENTS_EMPTY', 'ERROR')),
    task_id TEXT,
    updated_at TEXT NOT NULL
);

CREATE INDEX IF NOT EXISTS douyin_douyinvideoraw_sec_user_id
ON douyin_douyinvideoraw (sec_user_id);

CREATE TABLE IF NOT EXISTS douyin_douyincommentraw (
    cid TEXT NOT NULL PRIMARY KEY,
    aweme_id TEXT NOT NULL REFERENCES douyin_douyinvideoraw(aweme_id) DEFERRABLE INITIALLY DEFERRED,
    parent_cid TEXT,
    raw_json TEXT NOT NULL,
    updated_at TEXT NOT NULL
);

CREATE INDEX IF NOT EXISTS douyin_douyincommentraw_aweme_id
ON douyin_douyincommentraw (aweme_id);

CREATE INDEX IF NOT EXISTS douyin_douyincommentraw_parent_cid
ON douyin_douyincommentraw (parent_cid);
