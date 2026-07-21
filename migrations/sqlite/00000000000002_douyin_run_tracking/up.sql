CREATE TABLE IF NOT EXISTS douyin_douyinscraperun (
    task_id TEXT PRIMARY KEY NOT NULL,
    mode TEXT NOT NULL,
    input_value TEXT NOT NULL,
    status TEXT NOT NULL,
    observed_count BIGINT NOT NULL DEFAULT 0,
    db_count BIGINT NOT NULL DEFAULT 0,
    started_at TEXT NOT NULL,
    finished_at TEXT
);

CREATE TABLE IF NOT EXISTS douyin_douyinscraperunvideo (
    task_id TEXT NOT NULL,
    aweme_id TEXT NOT NULL,
    captured_at TEXT NOT NULL,
    PRIMARY KEY (task_id, aweme_id),
    FOREIGN KEY (task_id) REFERENCES douyin_douyinscraperun(task_id) ON DELETE CASCADE,
    FOREIGN KEY (aweme_id) REFERENCES douyin_douyinvideoraw(aweme_id) ON DELETE CASCADE
);

CREATE INDEX IF NOT EXISTS idx_douyin_runvideo_aweme
    ON douyin_douyinscraperunvideo(aweme_id);
