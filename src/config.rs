use serde::{Deserialize, Serialize};
use std::fs;
use std::path::Path;
use std::sync::{OnceLock, RwLock};

pub const DEFAULT_CONFIG_PATH: &str = "config.toml";

static CONFIG: OnceLock<RwLock<AppConfig>> = OnceLock::new();

#[derive(Debug, Deserialize, Serialize, Clone, Copy, PartialEq, Eq)]
pub enum DatabaseBackend {
    #[serde(rename = "sqlite")]
    Sqlite,
    #[serde(rename = "postgresql", alias = "postgres")]
    Postgresql,
}

impl Default for DatabaseBackend {
    fn default() -> Self {
        Self::Sqlite
    }
}

impl DatabaseBackend {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Sqlite => "sqlite",
            Self::Postgresql => "postgresql",
        }
    }
}

#[derive(Debug, Deserialize, Serialize, Clone)]
pub struct DatabaseConfig {
    pub backend: Option<DatabaseBackend>,
}

#[derive(Debug, Deserialize, Serialize, Clone)]
pub struct AppConfig {
    pub database: Option<DatabaseConfig>,
    pub postgres: Option<PostgresConfig>,
    pub sqlite: Option<SqliteConfig>,
    pub task: Option<GlobalTaskConfig>,
    pub xhs: Option<XhsConfig>,
    pub weibo: Option<WeiboConfig>,
    pub douyin: Option<DouyinConfig>,
    // weibo_cn and weibo_com are legacy fields kept for now but their internals are simplified
    pub weibo_cn: Option<WeiboConfig>,
    pub weibo_com: Option<WeiboConfig>,
}

#[derive(Debug, Deserialize, Serialize, Clone)]
pub struct PostgresConfig {
    pub host: Option<String>,
    pub port: Option<u16>,
    pub db: Option<String>,
    pub user: Option<String>,
    pub password: Option<String>,
}

#[derive(Debug, Deserialize, Serialize, Clone)]
pub struct SqliteConfig {
    pub path: String,
}

#[derive(Debug, Deserialize, Serialize, Clone)]
pub struct GlobalTaskConfig {
    pub platform: String,
    pub name: String,
    pub task_id: Option<String>,
}

#[derive(Debug, Deserialize, Serialize, Clone)]
pub struct XhsConfig {
    // urls field removed
    pub task: Option<XhsTaskConfig>,
}

#[derive(Debug, Deserialize, Serialize, Clone)]
pub struct XhsTaskConfig {
    pub by_author_id: Option<XhsByAuthorIdConfig>,
    pub by_keyword: Option<XhsByKeywordConfig>,
}

#[derive(Debug, Deserialize, Serialize, Clone)]
pub struct XhsByAuthorIdConfig {
    pub author_id: String,
    #[allow(dead_code)]
    pub id_only: Option<bool>,
    #[allow(dead_code)]
    pub restrict_to_post_ids: Option<Vec<String>>,
}

#[derive(Debug, Deserialize, Serialize, Clone)]
pub struct XhsByKeywordConfig {
    pub keyword: String,
    #[allow(dead_code)]
    pub id_only: Option<bool>,
    #[allow(dead_code)]
    pub restrict_to_post_ids: Option<Vec<String>>,
}

#[derive(Debug, Deserialize, Serialize, Clone)]
pub struct WeiboConfig {
    // urls field removed
    pub task: Option<WeiboTaskConfig>,
}

#[derive(Debug, Deserialize, Serialize, Clone)]
pub struct WeiboTaskConfig {
    pub by_author_id: Option<WeiboByAuthorIdConfig>,
    pub get_author_information: Option<WeiboGetAuthorInformationConfig>,
}

#[derive(Debug, Deserialize, Serialize, Clone)]
pub struct WeiboByAuthorIdConfig {
    pub author_id: String,
    #[allow(dead_code)]
    pub id_only: Option<bool>,
    #[allow(dead_code)]
    pub restrict_to_post_ids: Option<Vec<String>>,
}

#[derive(Debug, Deserialize, Serialize, Clone)]
pub struct WeiboGetAuthorInformationConfig {
    pub author_id: String,
}

#[derive(Debug, Deserialize, Serialize, Clone)]
pub struct DouyinConfig {
    /// 持久化浏览器 profile 目录（保存登录态，首次扫码后跨次运行复用）。
    /// 未配置时每次使用临时 profile，登录不保留。
    pub browser_profile: Option<String>,
    /// 抖音专用节奏；避免复用全局 smart_sleep 的 30 秒长尾。
    pub pacing: Option<DouyinPacingConfig>,
    pub task: Option<DouyinTaskConfig>,
}

#[derive(Debug, Deserialize, Serialize, Clone)]
pub struct DouyinPacingConfig {
    /// 页面内点击、滚动后的随机等待范围（毫秒）。
    pub action_min_ms: Option<u64>,
    pub action_max_ms: Option<u64>,
    /// 两个视频之间的随机等待范围（毫秒）。
    pub video_min_ms: Option<u64>,
    pub video_max_ms: Option<u64>,
}

#[derive(Debug, Deserialize, Serialize, Clone)]
pub struct DouyinTaskConfig {
    pub by_author_id: Option<DouyinByAuthorIdConfig>,
    pub by_keyword: Option<DouyinByKeywordConfig>,
    pub by_video: Option<DouyinByVideoConfig>,
}

#[derive(Debug, Deserialize, Serialize, Clone)]
pub struct DouyinByAuthorIdConfig {
    /// sec_user_id、主页 URL 或分享链接均可（运行时归一化）
    pub author_id: String,
    pub id_only: Option<bool>,
    pub restrict_to_post_ids: Option<Vec<String>>,
}

#[derive(Debug, Deserialize, Serialize, Clone)]
pub struct DouyinByKeywordConfig {
    pub keyword: String,
    pub id_only: Option<bool>,
    pub restrict_to_post_ids: Option<Vec<String>>,
}

#[derive(Debug, Deserialize, Serialize, Clone)]
pub struct DouyinByVideoConfig {
    /// 视频 ID 或 URL；可一次配置多条，按顺序逐条采集评论。
    #[serde(default)]
    pub videos: Vec<String>,
    /// 可选：读取某次历史任务已保存的视频作为批量输入。
    pub source_task_id: Option<String>,
    /// 恢复中断任务时跳过已经尝试过并标为 PARTIAL 的视频。
    #[serde(default)]
    pub skip_partial: bool,
}

impl Default for AppConfig {
    fn default() -> Self {
        Self {
            database: Some(DatabaseConfig {
                backend: Some(DatabaseBackend::Sqlite),
            }),
            postgres: None,
            sqlite: Some(SqliteConfig {
                path: "data.db".to_string(),
            }),
            task: None,
            xhs: None,
            weibo: None,
            douyin: None,
            weibo_cn: None,
            weibo_com: None,
        }
    }
}

fn config_store() -> &'static RwLock<AppConfig> {
    CONFIG.get_or_init(|| RwLock::new(AppConfig::default()))
}

pub fn load_config() -> anyhow::Result<()> {
    load_config_or_default_from_path(Path::new(DEFAULT_CONFIG_PATH))
}

pub fn load_config_or_default_from_path(path: &Path) -> anyhow::Result<()> {
    if path.exists() {
        load_config_from_path(path)
    } else {
        set_config(AppConfig::default());
        Ok(())
    }
}

pub fn load_config_from_path(path: &Path) -> anyhow::Result<()> {
    let config = read_config_from_path(path)?;
    set_config(config);
    Ok(())
}

pub fn load_config_from_str(content: &str) -> anyhow::Result<()> {
    let config: AppConfig =
        toml::from_str(content).map_err(|e| anyhow::anyhow!("Failed to parse config: {e}"))?;
    set_config(config);
    Ok(())
}

pub fn read_config_from_path(path: &Path) -> anyhow::Result<AppConfig> {
    let content = fs::read_to_string(path)
        .map_err(|e| anyhow::anyhow!("Failed to read config file {}: {e}", path.display()))?;
    toml::from_str(&content).map_err(|e| anyhow::anyhow!("Failed to parse config: {e}"))
}

pub fn save_config_to_path(path: &Path, config: &AppConfig) -> anyhow::Result<()> {
    let toml_content = toml::to_string_pretty(config)
        .map_err(|e| anyhow::anyhow!("Failed to serialize config: {e}"))?;
    fs::write(path, toml_content)
        .map_err(|e| anyhow::anyhow!("Failed to write config file {}: {e}", path.display()))?;
    Ok(())
}

pub fn set_config(config: AppConfig) {
    let mut guard = config_store()
        .write()
        .expect("Config lock poisoned while writing");
    *guard = config;
}

pub fn get_config() -> AppConfig {
    config_store()
        .read()
        .expect("Config lock poisoned while reading")
        .clone()
}

impl AppConfig {
    pub fn selected_db_backend(&self) -> DatabaseBackend {
        self.database
            .as_ref()
            .and_then(|db| db.backend)
            .unwrap_or(DatabaseBackend::Sqlite)
    }

    pub fn postgres_url(&self) -> Option<String> {
        self.postgres.as_ref().map(|pg| {
            let host = pg.host.clone().unwrap_or_else(|| "localhost".to_string());
            let port = pg.port.unwrap_or(5432);
            let db = pg.db.clone().unwrap_or_else(|| "postgres".to_string());
            let user = pg.user.clone().unwrap_or_else(|| "postgres".to_string());
            let password = pg.password.clone().unwrap_or_default();

            format!("postgresql://{user}:{password}@{host}:{port}/{db}")
        })
    }

    pub fn selected_postgres_url(&self) -> Option<String> {
        if self.selected_db_backend() == DatabaseBackend::Postgresql {
            self.postgres_url()
        } else {
            None
        }
    }

    pub fn selected_sqlite_url(&self) -> Option<String> {
        if self.selected_db_backend() == DatabaseBackend::Sqlite {
            let path = self
                .sqlite
                .as_ref()
                .map(|sq| sq.path.clone())
                .unwrap_or_else(|| "data.db".to_string());
            Some(format!("sqlite://{}", path))
        } else {
            None
        }
    }
}
