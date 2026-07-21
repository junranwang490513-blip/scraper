CREATE TABLE IF NOT EXISTS auth_user (
    id INTEGER PRIMARY KEY
);

CREATE TABLE IF NOT EXISTS xhs_xhsauthor (
    uid TEXT NOT NULL PRIMARY KEY,
    name TEXT
);

CREATE TABLE IF NOT EXISTS xhs_xhspostraw (
    uid TEXT NOT NULL PRIMARY KEY,
    url TEXT,
    html TEXT,
    updated_at TEXT NOT NULL,
    status TEXT NOT NULL,
    author_id TEXT NOT NULL
        REFERENCES xhs_xhsauthor(uid)
        DEFERRABLE INITIALLY DEFERRED,
    handler_id INTEGER
        REFERENCES auth_user(id)
        DEFERRABLE INITIALLY DEFERRED,
    task_id TEXT
);

CREATE INDEX IF NOT EXISTS xhs_xhspostraw_uid_a7e698c5_like
ON xhs_xhspostraw (uid);

CREATE INDEX IF NOT EXISTS xhs_xhspostraw_author_id_d8764afc
ON xhs_xhspostraw (author_id);

CREATE INDEX IF NOT EXISTS xhs_xhspostraw_author_id_d8764afc_like
ON xhs_xhspostraw (author_id);

CREATE INDEX IF NOT EXISTS xhs_xhspostraw_handler_id_2eaaa196
ON xhs_xhspostraw (handler_id);

CREATE TABLE IF NOT EXISTS weibo_weiboauthor (
    uid TEXT NOT NULL PRIMARY KEY,
    name TEXT,
    domain TEXT,
    num_followers INTEGER CHECK (num_followers >= 0),
    num_following INTEGER CHECK (num_following >= 0),
    gender INTEGER CHECK (gender >= 0),
    icons JSONB[] NOT NULL DEFAULT ARRAY[]::JSONB[],
    is_muted BOOLEAN,
    is_star BOOLEAN,
    location TEXT,
    member_rank INTEGER CHECK (member_rank >= 0),
    member_type INTEGER,
    num_received_comments INTEGER CHECK (num_received_comments >= 0),
    num_received_likes INTEGER CHECK (num_received_likes >= 0),
    num_received_reposts INTEGER CHECK (num_received_reposts >= 0),
    num_posts INTEGER CHECK (num_posts >= 0),
    is_svip BOOLEAN,
    is_top_user BOOLEAN,
    user_type INTEGER,
    is_v_plus BOOLEAN,
    is_verified BOOLEAN,
    verified_reason TEXT,
    verified_type INTEGER,
    verified_type_ext INTEGER,
    is_vvip BOOLEAN
);

CREATE TABLE IF NOT EXISTS weibo_weibopostraw (
    uid TEXT NOT NULL PRIMARY KEY,
    task_id TEXT,
    author_id TEXT NOT NULL
        REFERENCES weibo_weiboauthor(uid)
        ON DELETE CASCADE
        DEFERRABLE INITIALLY DEFERRED,
    url VARCHAR(200),
    content_html TEXT,
    repost_htmls TEXT[] NOT NULL DEFAULT ARRAY[]::TEXT[],
    comment_htmls TEXT[] NOT NULL DEFAULT ARRAY[]::TEXT[],
    liked_by TEXT[] NOT NULL DEFAULT ARRAY[]::TEXT[],
    updated_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    status VARCHAR(20) NOT NULL DEFAULT 'ID_ONLY'
        CHECK (status IN ('ID_ONLY', 'RETRIEVED', 'PROCESSING', 'DONE', 'ERROR')),
    handler_id INTEGER
        REFERENCES auth_user(id)
        ON DELETE SET NULL
        DEFERRABLE INITIALLY DEFERRED
);

CREATE INDEX IF NOT EXISTS weibo_weibopostraw_uid_39f3b34c_like
ON weibo_weibopostraw (uid);

CREATE INDEX IF NOT EXISTS weibo_weibopostraw_author_id_df13439b
ON weibo_weibopostraw (author_id);

CREATE INDEX IF NOT EXISTS weibo_weibopostraw_author_id_df13439b_like
ON weibo_weibopostraw (author_id);

CREATE INDEX IF NOT EXISTS weibo_weibopostraw_handler_id_298723a9
ON weibo_weibopostraw (handler_id);
