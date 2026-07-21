use std::collections::{BTreeMap, HashSet};
use std::io::{self, IsTerminal};
use std::path::{Path, PathBuf};

use anyhow::{Context, anyhow, bail};
use chaser_oxide::{Browser, BrowserConfig, ChaserPage, ChaserProfile};
use clap::{Parser, ValueEnum};
use futures::StreamExt;
use inquire::{Confirm, MultiSelect, Select, Text};

mod config;
mod scraper;
mod utils;

use scraper::douyin::{
    by_author_id as douyin_by_author_id, by_keyword as douyin_by_keyword,
    by_video as douyin_by_video,
};
use scraper::weibo::{by_author_id as weibo_by_author_id, get_user_info as weibo_get_user_info};
use scraper::xhs::{by_author_id, by_keyword};

#[derive(Debug, Parser)]
#[command(name = "social-media-scraper-chaser-oxide")]
#[command(about = "Social media scraper CLI")]
struct Cli {
    /// Interactive platform shortcut. Example: `cargo run -- douyin`.
    #[arg(value_enum, conflicts_with = "platform")]
    platform_command: Option<PlatformArg>,

    /// Config file path. Defaults to config.toml.
    #[arg(long, default_value = config::DEFAULT_CONFIG_PATH)]
    config: String,

    /// Platform override.
    #[arg(long, value_enum)]
    platform: Option<PlatformArg>,

    /// Task override.
    #[arg(long, value_enum)]
    task: Option<TaskArg>,

    /// Optional task ID override.
    #[arg(long)]
    task_id: Option<String>,

    /// Author ID override (xhs/douyin by_author_id / weibo tasks).
    #[arg(long)]
    author_id: Option<String>,

    /// Keyword override (xhs/douyin by_keyword).
    #[arg(long)]
    keyword: Option<String>,

    /// Douyin video IDs or URLs, comma-separated; may be repeated.
    #[arg(long = "video", value_delimiter = ',')]
    videos: Option<Vec<String>>,

    /// Load a Douyin video batch from an earlier task ID.
    #[arg(long)]
    source_task_id: Option<String>,

    /// With --source-task-id, skip videos already attempted and marked COMMENTS_PARTIAL.
    #[arg(long, default_value_t = false)]
    skip_partial: bool,

    /// id_only override. Example: --id-only true
    #[arg(long, value_parser = clap::value_parser!(bool))]
    id_only: Option<bool>,

    /// Post ID filters override, comma-separated.
    #[arg(long, value_delimiter = ',')]
    restrict_to_post_ids: Option<Vec<String>>,

    /// Database backend override.
    #[arg(long, value_enum)]
    db_backend: Option<DbBackendArg>,

    /// SQLite path override.
    #[arg(long)]
    sqlite_path: Option<String>,

    /// PostgreSQL host override.
    #[arg(long)]
    pg_host: Option<String>,

    /// PostgreSQL port override.
    #[arg(long)]
    pg_port: Option<u16>,

    /// PostgreSQL database override.
    #[arg(long)]
    pg_db: Option<String>,

    /// PostgreSQL user override.
    #[arg(long)]
    pg_user: Option<String>,

    /// PostgreSQL password override.
    #[arg(long)]
    pg_password: Option<String>,

    /// Persistent browser profile dir override (douyin; keeps login across runs).
    #[arg(long)]
    browser_profile: Option<String>,

    /// 仅供交互模式保存本次选择的卫生健康作者队列。
    #[arg(skip)]
    health_author_queue: Option<Vec<scraper::douyin::storage::AuthorQueuePreview>>,
}

#[derive(Debug, Clone, Copy, ValueEnum)]
enum PlatformArg {
    #[value(alias = "xiaohongshu")]
    Xhs,
    #[value(alias = "wb", alias = "weibo_cn", alias = "weibo_com")]
    Weibo,
    Douyin,
    Bilibili,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum)]
enum TaskArg {
    ByAuthorId,
    ByKeyword,
    ByVideo,
    #[value(skip)]
    ByAuthorQueue,
    GetAuthorInformation,
}

#[derive(Debug, Clone, Copy, ValueEnum)]
enum DbBackendArg {
    Sqlite,
    #[value(alias = "postgres")]
    Postgresql,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum NormalizedPlatform {
    Xhs,
    Weibo,
    Douyin,
    Bilibili,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum NormalizedTask {
    ByAuthorId,
    ByKeyword,
    ByVideo,
    GetAuthorInformation,
}

#[derive(Debug, Clone)]
enum RuntimeTask {
    XhsByAuthorId {
        author_id: String,
        id_only: bool,
        restrict_to_post_ids: Option<Vec<String>>,
        task_id: Option<String>,
    },
    XhsByKeyword {
        keyword: String,
        id_only: bool,
        restrict_to_post_ids: Option<Vec<String>>,
        task_id: Option<String>,
    },
    WeiboByAuthorId {
        author_id: String,
    },
    WeiboGetAuthorInformation {
        author_ids: String,
    },
    DouyinByAuthorId {
        author_id: String,
        id_only: bool,
        restrict_to_post_ids: Option<Vec<String>>,
        task_id: Option<String>,
    },
    DouyinByKeyword {
        keyword: String,
        id_only: bool,
        restrict_to_post_ids: Option<Vec<String>>,
        task_id: Option<String>,
    },
    DouyinByVideo {
        videos: Vec<String>,
        source_task_id: Option<String>,
        skip_partial: bool,
        task_id: Option<String>,
    },
}

impl PlatformArg {
    fn as_config_value(self) -> &'static str {
        match self {
            PlatformArg::Xhs => "xiaohongshu",
            PlatformArg::Weibo => "weibo",
            PlatformArg::Douyin => "douyin",
            PlatformArg::Bilibili => "bilibili",
        }
    }
}

impl TaskArg {
    fn as_config_value(self) -> &'static str {
        match self {
            TaskArg::ByAuthorId => "by_author_id",
            TaskArg::ByKeyword => "by_keyword",
            TaskArg::ByVideo => "by_video",
            TaskArg::ByAuthorQueue => "by_author_queue",
            TaskArg::GetAuthorInformation => "get_author_information",
        }
    }
}

impl DbBackendArg {
    fn as_config_backend(self) -> config::DatabaseBackend {
        match self {
            Self::Sqlite => config::DatabaseBackend::Sqlite,
            Self::Postgresql => config::DatabaseBackend::Postgresql,
        }
    }
}

impl NormalizedPlatform {
    fn parse(value: &str) -> Option<Self> {
        match value.trim().to_ascii_lowercase().as_str() {
            "xiaohongshu" | "xhs" => Some(Self::Xhs),
            "weibo" | "wb" | "weibo_cn" | "weibo_com" => Some(Self::Weibo),
            "douyin" => Some(Self::Douyin),
            "bilibili" => Some(Self::Bilibili),
            _ => None,
        }
    }

    fn as_name(self) -> &'static str {
        match self {
            Self::Xhs => "xiaohongshu",
            Self::Weibo => "weibo",
            Self::Douyin => "douyin",
            Self::Bilibili => "bilibili",
        }
    }
}

impl NormalizedTask {
    fn parse(value: &str) -> Option<Self> {
        match value.trim().to_ascii_lowercase().as_str() {
            "by_author_id" | "by-author-id" => Some(Self::ByAuthorId),
            "by_keyword" | "by-keyword" => Some(Self::ByKeyword),
            "by_video" | "by-video" => Some(Self::ByVideo),
            "get_author_information" | "get-author-information" => Some(Self::GetAuthorInformation),
            _ => None,
        }
    }

    fn as_name(self) -> &'static str {
        match self {
            Self::ByAuthorId => "by_author_id",
            Self::ByKeyword => "by_keyword",
            Self::ByVideo => "by_video",
            Self::GetAuthorInformation => "get_author_information",
        }
    }
}

fn main() -> anyhow::Result<()> {
    let cli = Cli::parse();

    let runtime = tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()?;

    runtime.block_on(run_cli(cli))
}

async fn run_cli(mut cli: Cli) -> anyhow::Result<()> {
    prepare_cli(&mut cli)?;
    let config_path = Path::new(&cli.config);
    let mut app_config = load_initial_config(config_path)?;

    apply_db_overrides(&mut app_config, &cli)?;
    if cli.task == Some(TaskArg::ByAuthorQueue) {
        if !matches!(cli.platform, Some(PlatformArg::Douyin)) {
            bail!("by-author-queue is only available for douyin");
        }
        apply_douyin_browser_profile_override(&mut app_config, &cli);
        config::set_config(app_config.clone());
        println!("Config: {}", config_path.display());
        println!("Database: {}", app_config.selected_db_backend().as_str());
        println!("Running: douyin / health_author_queue");
        return run_douyin_health_author_queue(
            cli.health_author_queue.take().unwrap_or_default(),
            cli.id_only.unwrap_or(true),
            cli.task_id,
        )
        .await;
    }
    apply_task_overrides(&mut app_config, &cli)?;
    ensure_douyin_task_id(&mut app_config);

    config::set_config(app_config.clone());

    let db_info = app_config.selected_db_backend().as_str();

    let runtime_task = resolve_runtime_task(&app_config)?;

    println!("Config: {}", config_path.display());
    println!("Database: {}", db_info);

    match runtime_task {
        RuntimeTask::XhsByAuthorId {
            author_id,
            id_only,
            restrict_to_post_ids,
            task_id,
        } => {
            println!("Running: xiaohongshu / by_author_id");
            run_xiaohongshu_scraper_with_filter(&author_id, id_only, restrict_to_post_ids, task_id)
                .await
        }
        RuntimeTask::XhsByKeyword {
            keyword,
            id_only,
            restrict_to_post_ids,
            task_id,
        } => {
            println!("Running: xiaohongshu / by_keyword");
            run_xiaohongshu_keyword_scraper_with_filter(
                &keyword,
                id_only,
                restrict_to_post_ids,
                task_id,
            )
            .await
        }
        RuntimeTask::WeiboByAuthorId { author_id } => {
            println!("Running: weibo / by_author_id");
            run_weibo_scraper(&author_id, NormalizedTask::ByAuthorId).await
        }
        RuntimeTask::WeiboGetAuthorInformation { author_ids } => {
            println!("Running: weibo / get_author_information");
            run_weibo_scraper(&author_ids, NormalizedTask::GetAuthorInformation).await
        }
        RuntimeTask::DouyinByAuthorId {
            author_id,
            id_only,
            restrict_to_post_ids,
            task_id,
        } => {
            println!("Running: douyin / by_author_id");
            run_douyin_by_author_id_scraper(&author_id, id_only, restrict_to_post_ids, task_id)
                .await
        }
        RuntimeTask::DouyinByKeyword {
            keyword,
            id_only,
            restrict_to_post_ids,
            task_id,
        } => {
            println!("Running: douyin / by_keyword");
            run_douyin_by_keyword_scraper(&keyword, id_only, restrict_to_post_ids, task_id).await
        }
        RuntimeTask::DouyinByVideo {
            videos,
            source_task_id,
            skip_partial,
            task_id,
        } => {
            println!("Running: douyin / by_video");
            run_douyin_by_video_scraper(videos, source_task_id, skip_partial, task_id).await
        }
    }
}

fn ensure_douyin_task_id(app_config: &mut config::AppConfig) {
    let Some(task) = app_config.task.as_mut() else {
        return;
    };
    if NormalizedPlatform::parse(&task.platform) != Some(NormalizedPlatform::Douyin)
        || task.task_id.is_some()
    {
        return;
    }
    let mode = NormalizedTask::parse(&task.name)
        .map(NormalizedTask::as_name)
        .unwrap_or("task")
        .replace('_', "-");
    task.task_id = Some(format!(
        "douyin-{mode}-{}-{}",
        chrono::Utc::now().format("%Y%m%d-%H%M%S"),
        std::process::id()
    ));
}

/// 将位置平台快捷方式转成原有 override，并在终端中补齐抖音任务。
fn prepare_cli(cli: &mut Cli) -> anyhow::Result<()> {
    let interactive_shortcut = cli.platform_command.is_some();
    if let Some(platform) = cli.platform_command {
        cli.platform = Some(platform);
    }

    if !interactive_shortcut || !matches!(cli.platform, Some(PlatformArg::Douyin)) {
        return Ok(());
    }
    let supplied_modes = usize::from(cli.author_id.is_some())
        + usize::from(cli.keyword.is_some())
        + usize::from(cli.videos.is_some() || cli.source_task_id.is_some());
    if supplied_modes > 1 {
        bail!("Douyin shortcut accepts one input mode: author, keyword, or video batch");
    }
    if cli.task.is_none() {
        cli.task = if cli.author_id.is_some() {
            Some(TaskArg::ByAuthorId)
        } else if cli.keyword.is_some() {
            Some(TaskArg::ByKeyword)
        } else if cli.videos.is_some() || cli.source_task_id.is_some() {
            Some(TaskArg::ByVideo)
        } else {
            None
        };
    }

    let missing_input = match cli.task {
        Some(TaskArg::ByAuthorId) => cli.author_id.is_none(),
        Some(TaskArg::ByKeyword) => cli.keyword.is_none(),
        Some(TaskArg::ByVideo) => cli.videos.is_none() && cli.source_task_id.is_none(),
        Some(TaskArg::ByAuthorQueue) => cli.health_author_queue.is_none(),
        Some(TaskArg::GetAuthorInformation) => {
            bail!("Task get-author-information is not implemented for douyin")
        }
        None => true,
    };
    if cli.task.is_some() && !missing_input {
        ensure_interactive_task_id(cli);
        return Ok(());
    }

    if !io::stdin().is_terminal() {
        bail!(
            "Interactive douyin mode requires a terminal. For scripts use either \
             `douyin --task by-author-id --author-id <creator-profile-url>` or \
             `douyin --task by-keyword --keyword <keyword>` or \
             `douyin --task by-video --video <video-id-or-url>`"
        );
    }
    prompt_for_douyin_task_interactive(cli)?;
    ensure_interactive_task_id(cli);
    Ok(())
}

fn prompt_for_douyin_task_interactive(cli: &mut Cli) -> anyhow::Result<()> {
    if cli.task.is_none() {
        let mode = Select::new(
            "Choose Douyin mode",
            vec![
                "Creator profile/share URL or sec_user_id",
                "Search by keyword",
                "One or more video IDs/URLs",
                "Videos saved by an earlier task ID",
                "Nickname-matched health creators, one at a time",
            ],
        )
        .prompt()
        .map_err(|e| anyhow!("Interactive mode selection failed: {e}"))?;
        cli.task = Some(if mode.starts_with("Creator") {
            TaskArg::ByAuthorId
        } else if mode.starts_with("Search") {
            TaskArg::ByKeyword
        } else if mode.starts_with("Nickname-matched") {
            TaskArg::ByAuthorQueue
        } else {
            TaskArg::ByVideo
        });
        if mode.starts_with("Videos saved") {
            loop {
                let input = Text::new("Earlier task ID")
                    .prompt()
                    .map_err(|e| anyhow!("Source task input failed: {e}"))?;
                if let Some(value) = normalize_optional_string(&input) {
                    cli.source_task_id = Some(value);
                    break;
                }
                println!("Please enter a non-empty task ID.");
            }
        }
    }

    match cli.task {
        Some(TaskArg::ByAuthorId) if cli.author_id.is_none() => {
            cli.author_id = Some(
                Text::new("Creator profile/share URL or sec_user_id")
                    .prompt()
                    .map_err(|e| anyhow!("Author input failed: {e}"))?,
            );
        }
        Some(TaskArg::ByKeyword) if cli.keyword.is_none() => {
            cli.keyword = Some(
                Text::new("Search keyword")
                    .prompt()
                    .map_err(|e| anyhow!("Keyword input failed: {e}"))?,
            );
        }
        Some(TaskArg::ByVideo) if cli.videos.is_none() && cli.source_task_id.is_none() => loop {
            let input = Text::new("Video IDs or URLs (separate with commas or spaces)")
                .prompt()
                .map_err(|e| anyhow!("Video input failed: {e}"))?;
            match validated_video_inputs(&input) {
                Ok(valid) => {
                    cli.videos = Some(valid);
                    break;
                }
                Err(error) => println!("{error}"),
            }
        },
        Some(TaskArg::ByAuthorQueue) if cli.health_author_queue.is_none() => {
            cli.health_author_queue = Some(prompt_for_health_author_queue(cli)?);
        }
        _ => {}
    }

    if matches!(cli.task, Some(TaskArg::ByVideo)) {
        print_interactive_video_preview(cli)?;
    }

    if cli.id_only.is_none() && !matches!(cli.task, Some(TaskArg::ByVideo)) {
        cli.id_only = Some(
            Confirm::new("Collect video metadata only (skip comments)?")
                .with_default(true)
                .prompt()
                .map_err(|e| anyhow!("Collection option failed: {e}"))?,
        );
    }
    if matches!(cli.task, Some(TaskArg::ByAuthorQueue))
        && cli.id_only == Some(false)
        && !Confirm::new(
            "Deep mode may collect every visible video and comment for each creator. Continue?",
        )
        .with_default(false)
        .prompt()
        .map_err(|e| anyhow!("Deep creator queue confirmation failed: {e}"))?
    {
        bail!("Deep creator queue cancelled by user");
    }

    let summary = match cli.task {
        Some(TaskArg::ByAuthorId) => format!(
            "Author: {} | metadata_only={}",
            cli.author_id.as_deref().unwrap_or_default(),
            cli.id_only.unwrap_or(true)
        ),
        Some(TaskArg::ByKeyword) => format!(
            "Keyword: {} | metadata_only={}",
            cli.keyword.as_deref().unwrap_or_default(),
            cli.id_only.unwrap_or(true)
        ),
        Some(TaskArg::ByVideo) => format!(
            "Videos: {} explicit | source_task={}",
            cli.videos.as_ref().map_or(0, Vec::len),
            cli.source_task_id.as_deref().unwrap_or("none")
        ),
        Some(TaskArg::ByAuthorQueue) => format!(
            "Health creators: {} | metadata_only={} | prompts before each next creator",
            cli.health_author_queue.as_ref().map_or(0, Vec::len),
            cli.id_only.unwrap_or(true)
        ),
        _ => String::new(),
    };
    println!("\nTask summary: {summary}");
    if !Confirm::new("Start this task?")
        .with_default(true)
        .prompt()
        .map_err(|e| anyhow!("Task confirmation failed: {e}"))?
    {
        bail!("Task cancelled by user");
    }
    Ok(())
}

fn prompt_for_health_author_queue(
    cli: &Cli,
) -> anyhow::Result<Vec<scraper::douyin::storage::AuthorQueuePreview>> {
    let config_path = Path::new(&cli.config);
    let mut app_config = load_initial_config(config_path)?;
    apply_db_overrides(&mut app_config, cli)?;
    let mut db = scraper::douyin::storage::DbHandles::from_config(&app_config)?;
    let authors = db.health_author_queue()?;
    if authors.is_empty() {
        bail!("No saved health creators were found in the selected database");
    }

    let choices: Vec<String> = authors
        .iter()
        .map(|author| {
            format!(
                "{} | {} saved video(s) | {}",
                author.nickname, author.saved_videos, author.sec_user_id
            )
        })
        .collect();
    let selected = MultiSelect::new(
        "Choose health creators (Space selects, Enter confirms)",
        choices,
    )
    .prompt()
    .map_err(|e| anyhow!("Health creator selection failed: {e}"))?;
    if selected.is_empty() {
        bail!("Select at least one health creator");
    }
    let selected: HashSet<String> = selected.into_iter().collect();
    Ok(authors
        .into_iter()
        .filter(|author| {
            selected.contains(&format!(
                "{} | {} saved video(s) | {}",
                author.nickname, author.saved_videos, author.sec_user_id
            ))
        })
        .collect())
}

fn print_interactive_video_preview(cli: &Cli) -> anyhow::Result<()> {
    let config_path = Path::new(&cli.config);
    let mut app_config = load_initial_config(config_path)?;
    apply_db_overrides(&mut app_config, cli)?;
    apply_task_overrides(&mut app_config, cli)?;
    let RuntimeTask::DouyinByVideo {
        videos,
        source_task_id,
        skip_partial,
        ..
    } = resolve_runtime_task(&app_config)?
    else {
        return Ok(());
    };

    let mut db = scraper::douyin::storage::DbHandles::from_config(&app_config)?;
    let mut seen = HashSet::new();
    let mut ids: Vec<String> = videos
        .iter()
        .filter_map(|value| scraper::douyin::params::normalize_aweme_id(value))
        .filter(|value| seen.insert(value.clone()))
        .collect();
    if let Some(source_task_id) = source_task_id.as_deref() {
        let source_ids = db.video_ids_for_run(source_task_id, !skip_partial)?;
        for value in source_ids {
            if seen.insert(value.clone()) {
                ids.push(value);
            }
        }
    }
    if ids.is_empty() {
        bail!(
            "No pending videos found. The input is invalid, the source task does not exist, or all its videos are already complete."
        );
    }

    let previews = db.video_previews(&ids)?;
    let mut authors: BTreeMap<String, usize> = BTreeMap::new();
    for row in &previews {
        *authors
            .entry(
                row.author_nickname
                    .clone()
                    .unwrap_or_else(|| "Unknown author".to_string()),
            )
            .or_default() += 1;
    }

    println!("\nResolved video batch: {} video(s)", previews.len());
    println!("Authors in database:");
    for (author, count) in authors.iter().take(12) {
        println!("  - {author}: {count}");
    }
    if authors.len() > 12 {
        println!("  - ... {} more author(s)", authors.len() - 12);
    }
    println!("Video preview (first {}):", previews.len().min(20));
    for (index, row) in previews.iter().take(20).enumerate() {
        let author = row.author_nickname.as_deref().unwrap_or("Unknown author");
        let author_id = row.sec_user_id.as_deref().unwrap_or("unknown");
        println!(
            "  {:>2}. {} | author={} ({}) | status={} | saved_comments={}\n      {}",
            index + 1,
            row.aweme_id,
            author,
            author_id,
            row.status,
            row.saved_comments,
            row.url
        );
    }
    if previews.len() > 20 {
        println!("  ... {} more video(s) not shown", previews.len() - 20);
    }
    println!(
        "Comment totals are unknown for ID_ONLY videos until each page opens. The scraper will print a time estimate after the first comment response for every video."
    );
    Ok(())
}

fn ensure_interactive_task_id(cli: &mut Cli) {
    if cli.task_id.is_some() {
        return;
    }
    let timestamp = chrono::Utc::now().format("%Y%m%d-%H%M%S");
    let mode = match cli.task {
        Some(TaskArg::ByAuthorId) => "author",
        Some(TaskArg::ByKeyword) => "keyword",
        Some(TaskArg::ByVideo) => "video",
        Some(TaskArg::ByAuthorQueue) => "author-queue",
        _ => "task",
    };
    cli.task_id = Some(format!("douyin-{mode}-{timestamp}-{}", std::process::id()));
}

fn load_initial_config(path: &Path) -> anyhow::Result<config::AppConfig> {
    if path.exists() {
        config::read_config_from_path(path)
            .with_context(|| format!("Failed to load config from {}", path.display()))
    } else {
        Ok(config::AppConfig::default())
    }
}

fn apply_db_overrides(app_config: &mut config::AppConfig, cli: &Cli) -> anyhow::Result<()> {
    let has_sqlite_override = cli.sqlite_path.is_some();
    let has_postgres_override = cli.pg_host.is_some()
        || cli.pg_port.is_some()
        || cli.pg_db.is_some()
        || cli.pg_user.is_some()
        || cli.pg_password.is_some();

    if cli.db_backend.is_none() && has_sqlite_override && has_postgres_override {
        bail!("Mixed SQLite/PostgreSQL inline args require --db-backend to choose one backend");
    }

    let selected_backend = cli.db_backend.or_else(|| {
        if has_sqlite_override {
            Some(DbBackendArg::Sqlite)
        } else if has_postgres_override {
            Some(DbBackendArg::Postgresql)
        } else {
            None
        }
    });

    if matches!(selected_backend, Some(DbBackendArg::Sqlite)) && has_postgres_override {
        bail!("PostgreSQL inline args cannot be used when SQLite backend is selected");
    }
    if matches!(selected_backend, Some(DbBackendArg::Postgresql)) && has_sqlite_override {
        bail!("SQLite inline args cannot be used when PostgreSQL backend is selected");
    }

    if let Some(selected_backend) = selected_backend {
        app_config
            .database
            .get_or_insert(config::DatabaseConfig { backend: None })
            .backend = Some(selected_backend.as_config_backend());
    }

    if let Some(path) = &cli.sqlite_path {
        app_config
            .sqlite
            .get_or_insert(config::SqliteConfig {
                path: "data.db".to_string(),
            })
            .path = path.clone();
    }

    if has_postgres_override {
        let pg = app_config
            .postgres
            .get_or_insert_with(default_postgres_config);

        if let Some(host) = &cli.pg_host {
            pg.host = Some(host.clone());
        }
        if let Some(port) = cli.pg_port {
            pg.port = Some(port);
        }
        if let Some(db) = &cli.pg_db {
            pg.db = Some(db.clone());
        }
        if let Some(user) = &cli.pg_user {
            pg.user = Some(user.clone());
        }
        if let Some(password) = &cli.pg_password {
            pg.password = normalize_optional_string(password);
        }
    }

    match app_config.selected_db_backend() {
        config::DatabaseBackend::Sqlite => {
            app_config.sqlite.get_or_insert(config::SqliteConfig {
                path: "data.db".to_string(),
            });
        }
        config::DatabaseBackend::Postgresql => {
            app_config
                .postgres
                .get_or_insert_with(default_postgres_config);
        }
    }

    Ok(())
}

fn apply_task_overrides(app_config: &mut config::AppConfig, cli: &Cli) -> anyhow::Result<()> {
    if cli.platform.is_some() || cli.task.is_some() || cli.task_id.is_some() {
        let task_cfg = app_config
            .task
            .get_or_insert_with(default_global_task_config);

        if let Some(platform) = cli.platform {
            task_cfg.platform = platform.as_config_value().to_string();
        }
        if let Some(task) = cli.task {
            task_cfg.name = task.as_config_value().to_string();
        }
        if let Some(task_id) = &cli.task_id {
            task_cfg.task_id = normalize_optional_string(task_id);
        }
    }

    // browser_profile 是抖音平台级 override，不应依赖其他任务参数才生效。
    if let Some(task_cfg) = app_config.task.as_ref() {
        if NormalizedPlatform::parse(&task_cfg.platform) == Some(NormalizedPlatform::Douyin) {
            apply_douyin_browser_profile_override(app_config, cli);
        } else if cli.browser_profile.is_some() {
            bail!("--browser-profile is only valid for douyin");
        }
    } else if cli.browser_profile.is_some() {
        bail!("--browser-profile requires douyin to be selected in config or CLI");
    }

    let has_task_specific_override = cli.author_id.is_some()
        || cli.keyword.is_some()
        || cli.videos.is_some()
        || cli.source_task_id.is_some()
        || cli.id_only.is_some()
        || cli.restrict_to_post_ids.is_some();

    if !has_task_specific_override {
        return Ok(());
    }

    let task_cfg = app_config.task.as_ref().ok_or_else(|| {
        anyhow!(
            "Task-specific inline args require a task. Set [task] in config or pass --platform and --task"
        )
    })?;

    let platform = NormalizedPlatform::parse(&task_cfg.platform).ok_or_else(|| {
        anyhow!(
            "Unsupported platform in task config: '{}'. Supported: xhs, weibo, douyin",
            task_cfg.platform
        )
    })?;

    let task = NormalizedTask::parse(&task_cfg.name).ok_or_else(|| {
        anyhow!(
            "Unsupported task in task config: '{}'. Supported: by_author_id, by_keyword, by_video, get_author_information",
            task_cfg.name
        )
    })?;

    match (platform, task) {
        (NormalizedPlatform::Xhs, NormalizedTask::ByAuthorId) => {
            if cli.keyword.is_some() {
                bail!("--keyword is only valid for task by_keyword");
            }

            let xhs_task_cfg = ensure_xhs_task_config(app_config);
            let by_author =
                xhs_task_cfg
                    .by_author_id
                    .get_or_insert_with(|| config::XhsByAuthorIdConfig {
                        author_id: String::new(),
                        id_only: None,
                        restrict_to_post_ids: None,
                    });

            if let Some(author_id) = &cli.author_id {
                by_author.author_id = author_id.clone();
            }
            if let Some(id_only) = cli.id_only {
                by_author.id_only = Some(id_only);
            }
            if let Some(ids) = &cli.restrict_to_post_ids {
                by_author.restrict_to_post_ids = normalize_id_list(ids);
            }
        }
        (NormalizedPlatform::Xhs, NormalizedTask::ByKeyword) => {
            if cli.author_id.is_some() {
                bail!("--author-id is not valid for task by_keyword");
            }

            let xhs_task_cfg = ensure_xhs_task_config(app_config);
            let by_keyword =
                xhs_task_cfg
                    .by_keyword
                    .get_or_insert_with(|| config::XhsByKeywordConfig {
                        keyword: String::new(),
                        id_only: None,
                        restrict_to_post_ids: None,
                    });

            if let Some(keyword) = &cli.keyword {
                by_keyword.keyword = keyword.clone();
            }
            if let Some(id_only) = cli.id_only {
                by_keyword.id_only = Some(id_only);
            }
            if let Some(ids) = &cli.restrict_to_post_ids {
                by_keyword.restrict_to_post_ids = normalize_id_list(ids);
            }
        }
        (NormalizedPlatform::Weibo, NormalizedTask::ByAuthorId) => {
            if cli.keyword.is_some() {
                bail!("--keyword is only valid for task by_keyword, not by_author_id");
            }

            let weibo_task_cfg = ensure_weibo_task_config(app_config);
            let by_author =
                weibo_task_cfg
                    .by_author_id
                    .get_or_insert_with(|| config::WeiboByAuthorIdConfig {
                        author_id: String::new(),
                        id_only: None,
                        restrict_to_post_ids: None,
                    });

            if let Some(author_id) = &cli.author_id {
                by_author.author_id = author_id.clone();
            }
            if let Some(id_only) = cli.id_only {
                by_author.id_only = Some(id_only);
            }
            if let Some(ids) = &cli.restrict_to_post_ids {
                by_author.restrict_to_post_ids = normalize_id_list(ids);
            }
        }
        (NormalizedPlatform::Weibo, NormalizedTask::GetAuthorInformation) => {
            if cli.keyword.is_some() || cli.id_only.is_some() || cli.restrict_to_post_ids.is_some()
            {
                bail!(
                    "Only --author-id is supported for weibo get_author_information inline overrides"
                );
            }

            let weibo_task_cfg = ensure_weibo_task_config(app_config);
            let info = weibo_task_cfg
                .get_author_information
                .get_or_insert_with(|| config::WeiboGetAuthorInformationConfig {
                    author_id: String::new(),
                });

            if let Some(author_id) = &cli.author_id {
                info.author_id = author_id.clone();
            }
        }
        (NormalizedPlatform::Douyin, NormalizedTask::ByAuthorId) => {
            if cli.keyword.is_some() {
                bail!("--keyword is only valid for task by_keyword");
            }

            let douyin_task_cfg = ensure_douyin_task_config(app_config);
            let by_author = douyin_task_cfg.by_author_id.get_or_insert_with(|| {
                config::DouyinByAuthorIdConfig {
                    author_id: String::new(),
                    id_only: None,
                    restrict_to_post_ids: None,
                }
            });

            if let Some(author_id) = &cli.author_id {
                by_author.author_id = author_id.clone();
            }
            if let Some(id_only) = cli.id_only {
                by_author.id_only = Some(id_only);
            }
            if let Some(ids) = &cli.restrict_to_post_ids {
                by_author.restrict_to_post_ids = normalize_id_list(ids);
            }
        }
        (NormalizedPlatform::Douyin, NormalizedTask::ByKeyword) => {
            if cli.author_id.is_some() {
                bail!("--author-id is not valid for task by_keyword");
            }

            let douyin_task_cfg = ensure_douyin_task_config(app_config);
            let by_keyword =
                douyin_task_cfg
                    .by_keyword
                    .get_or_insert_with(|| config::DouyinByKeywordConfig {
                        keyword: String::new(),
                        id_only: None,
                        restrict_to_post_ids: None,
                    });

            if let Some(keyword) = &cli.keyword {
                by_keyword.keyword = keyword.clone();
            }
            if let Some(id_only) = cli.id_only {
                by_keyword.id_only = Some(id_only);
            }
            if let Some(ids) = &cli.restrict_to_post_ids {
                by_keyword.restrict_to_post_ids = normalize_id_list(ids);
            }
        }
        (NormalizedPlatform::Douyin, NormalizedTask::ByVideo) => {
            if cli.author_id.is_some()
                || cli.keyword.is_some()
                || cli.id_only.is_some()
                || cli.restrict_to_post_ids.is_some()
            {
                bail!("by_video accepts --video and/or --source-task-id only");
            }
            let douyin_task_cfg = ensure_douyin_task_config(app_config);
            let by_video =
                douyin_task_cfg
                    .by_video
                    .get_or_insert_with(|| config::DouyinByVideoConfig {
                        videos: Vec::new(),
                        source_task_id: None,
                        skip_partial: false,
                    });
            if let Some(videos) = &cli.videos {
                by_video.videos = normalize_id_list(videos).unwrap_or_default();
            }
            if let Some(source_task_id) = &cli.source_task_id {
                by_video.source_task_id = normalize_optional_string(source_task_id);
            }
            if cli.skip_partial {
                by_video.skip_partial = true;
            }
        }
        (platform, task) => {
            bail!(
                "Task '{}' is not implemented for platform '{}'",
                task.as_name(),
                platform.as_name()
            );
        }
    }

    Ok(())
}

fn resolve_runtime_task(app_config: &config::AppConfig) -> anyhow::Result<RuntimeTask> {
    let task_cfg = app_config.task.as_ref().ok_or_else(|| {
        anyhow!("No task configured. Set [task] in config or pass --platform and --task inline")
    })?;

    let platform = NormalizedPlatform::parse(&task_cfg.platform).ok_or_else(|| {
        anyhow!(
            "Unsupported platform '{}'. Supported values: xhs, weibo, douyin",
            task_cfg.platform
        )
    })?;

    let task = NormalizedTask::parse(&task_cfg.name).ok_or_else(|| {
        anyhow!(
            "Unsupported task '{}'. Supported values: by_author_id, by_keyword, by_video, get_author_information",
            task_cfg.name
        )
    })?;

    match (platform, task) {
        (NormalizedPlatform::Xhs, NormalizedTask::ByAuthorId) => {
            let task_entry = app_config
                .xhs
                .as_ref()
                .and_then(|x| x.task.as_ref())
                .and_then(|t| t.by_author_id.as_ref())
                .ok_or_else(|| anyhow!("Missing [xhs.task.by_author_id] configuration"))?;

            let author_id = ensure_non_empty(task_entry.author_id.clone(), "xhs author_id")?;

            Ok(RuntimeTask::XhsByAuthorId {
                author_id,
                id_only: task_entry.id_only.unwrap_or(false),
                restrict_to_post_ids: normalize_owned_id_list(
                    task_entry.restrict_to_post_ids.clone(),
                ),
                task_id: task_cfg.task_id.clone(),
            })
        }
        (NormalizedPlatform::Xhs, NormalizedTask::ByKeyword) => {
            let task_entry = app_config
                .xhs
                .as_ref()
                .and_then(|x| x.task.as_ref())
                .and_then(|t| t.by_keyword.as_ref())
                .ok_or_else(|| anyhow!("Missing [xhs.task.by_keyword] configuration"))?;

            let keyword = ensure_non_empty(task_entry.keyword.clone(), "xhs keyword")?;

            Ok(RuntimeTask::XhsByKeyword {
                keyword,
                id_only: task_entry.id_only.unwrap_or(false),
                restrict_to_post_ids: normalize_owned_id_list(
                    task_entry.restrict_to_post_ids.clone(),
                ),
                task_id: task_cfg.task_id.clone(),
            })
        }
        (NormalizedPlatform::Weibo, NormalizedTask::ByAuthorId) => {
            let task_entry = app_config
                .weibo
                .as_ref()
                .and_then(|w| w.task.as_ref())
                .and_then(|t| t.by_author_id.as_ref())
                .or_else(|| {
                    app_config
                        .weibo_com
                        .as_ref()
                        .and_then(|w| w.task.as_ref())
                        .and_then(|t| t.by_author_id.as_ref())
                })
                .or_else(|| {
                    app_config
                        .weibo_cn
                        .as_ref()
                        .and_then(|w| w.task.as_ref())
                        .and_then(|t| t.by_author_id.as_ref())
                })
                .ok_or_else(|| anyhow!("Missing [weibo.task.by_author_id] configuration"))?;

            let author_id = ensure_non_empty(task_entry.author_id.clone(), "weibo author_id")?;

            Ok(RuntimeTask::WeiboByAuthorId { author_id })
        }
        (NormalizedPlatform::Weibo, NormalizedTask::GetAuthorInformation) => {
            let task_entry = app_config
                .weibo
                .as_ref()
                .and_then(|w| w.task.as_ref())
                .and_then(|t| t.get_author_information.as_ref())
                .or_else(|| {
                    app_config
                        .weibo_com
                        .as_ref()
                        .and_then(|w| w.task.as_ref())
                        .and_then(|t| t.get_author_information.as_ref())
                })
                .or_else(|| {
                    app_config
                        .weibo_cn
                        .as_ref()
                        .and_then(|w| w.task.as_ref())
                        .and_then(|t| t.get_author_information.as_ref())
                })
                .ok_or_else(|| {
                    anyhow!("Missing [weibo.task.get_author_information] configuration")
                })?;

            let author_ids = ensure_non_empty(task_entry.author_id.clone(), "weibo author_id")?;

            Ok(RuntimeTask::WeiboGetAuthorInformation { author_ids })
        }
        (NormalizedPlatform::Douyin, NormalizedTask::ByAuthorId) => {
            let task_entry = app_config
                .douyin
                .as_ref()
                .and_then(|d| d.task.as_ref())
                .and_then(|t| t.by_author_id.as_ref())
                .ok_or_else(|| anyhow!("Missing [douyin.task.by_author_id] configuration"))?;

            let author_id = ensure_non_empty(
                task_entry.author_id.clone(),
                "douyin author_id (sec_user_id)",
            )?;

            Ok(RuntimeTask::DouyinByAuthorId {
                author_id,
                id_only: task_entry.id_only.unwrap_or(false),
                restrict_to_post_ids: normalize_owned_id_list(
                    task_entry.restrict_to_post_ids.clone(),
                ),
                task_id: task_cfg.task_id.clone(),
            })
        }
        (NormalizedPlatform::Douyin, NormalizedTask::ByKeyword) => {
            let task_entry = app_config
                .douyin
                .as_ref()
                .and_then(|d| d.task.as_ref())
                .and_then(|t| t.by_keyword.as_ref())
                .ok_or_else(|| anyhow!("Missing [douyin.task.by_keyword] configuration"))?;

            let keyword = ensure_non_empty(task_entry.keyword.clone(), "douyin keyword")?;

            Ok(RuntimeTask::DouyinByKeyword {
                keyword,
                id_only: task_entry.id_only.unwrap_or(false),
                restrict_to_post_ids: normalize_owned_id_list(
                    task_entry.restrict_to_post_ids.clone(),
                ),
                task_id: task_cfg.task_id.clone(),
            })
        }
        (NormalizedPlatform::Douyin, NormalizedTask::ByVideo) => {
            let task_entry = app_config
                .douyin
                .as_ref()
                .and_then(|d| d.task.as_ref())
                .and_then(|t| t.by_video.as_ref())
                .ok_or_else(|| anyhow!("Missing [douyin.task.by_video] configuration"))?;
            let videos =
                normalize_owned_id_list(Some(task_entry.videos.clone())).unwrap_or_default();
            let source_task_id = task_entry
                .source_task_id
                .as_deref()
                .and_then(normalize_optional_string);
            if videos.is_empty() && source_task_id.is_none() {
                bail!("douyin by_video requires at least one video or source_task_id");
            }
            Ok(RuntimeTask::DouyinByVideo {
                videos,
                source_task_id,
                skip_partial: task_entry.skip_partial,
                task_id: task_cfg.task_id.clone(),
            })
        }
        (platform, task) => bail!(
            "Task '{}' is not implemented for platform '{}'",
            task.as_name(),
            platform.as_name()
        ),
    }
}

fn default_postgres_config() -> config::PostgresConfig {
    config::PostgresConfig {
        host: Some("localhost".to_string()),
        port: Some(5432),
        db: Some("postgres".to_string()),
        user: Some("postgres".to_string()),
        password: None,
    }
}

fn default_global_task_config() -> config::GlobalTaskConfig {
    config::GlobalTaskConfig {
        platform: "xiaohongshu".to_string(),
        name: "by_author_id".to_string(),
        task_id: None,
    }
}

fn ensure_xhs_task_config(app_config: &mut config::AppConfig) -> &mut config::XhsTaskConfig {
    app_config
        .xhs
        .get_or_insert(config::XhsConfig { task: None })
        .task
        .get_or_insert(config::XhsTaskConfig {
            by_author_id: None,
            by_keyword: None,
        })
}

fn ensure_weibo_task_config(app_config: &mut config::AppConfig) -> &mut config::WeiboTaskConfig {
    app_config
        .weibo
        .get_or_insert(config::WeiboConfig { task: None })
        .task
        .get_or_insert(config::WeiboTaskConfig {
            by_author_id: None,
            get_author_information: None,
        })
}

fn ensure_douyin_task_config(app_config: &mut config::AppConfig) -> &mut config::DouyinTaskConfig {
    app_config
        .douyin
        .get_or_insert(config::DouyinConfig {
            browser_profile: None,
            pacing: None,
            task: None,
        })
        .task
        .get_or_insert(config::DouyinTaskConfig {
            by_author_id: None,
            by_keyword: None,
            by_video: None,
        })
}

/// CLI --browser-profile 覆盖 [douyin].browser_profile
fn apply_douyin_browser_profile_override(app_config: &mut config::AppConfig, cli: &Cli) {
    if let Some(profile) = &cli.browser_profile {
        app_config
            .douyin
            .get_or_insert(config::DouyinConfig {
                browser_profile: None,
                pacing: None,
                task: None,
            })
            .browser_profile = normalize_optional_string(profile);
    }
}

fn normalize_optional_string(value: &str) -> Option<String> {
    let trimmed = value.trim();
    if trimmed.is_empty() {
        None
    } else {
        Some(trimmed.to_string())
    }
}

fn normalize_id_list(ids: &[String]) -> Option<Vec<String>> {
    let filtered: Vec<String> = ids
        .iter()
        .map(|item| item.trim())
        .filter(|item| !item.is_empty())
        .map(ToString::to_string)
        .collect();

    if filtered.is_empty() {
        None
    } else {
        Some(filtered)
    }
}

fn normalize_owned_id_list(ids: Option<Vec<String>>) -> Option<Vec<String>> {
    let filtered: Vec<String> = ids
        .unwrap_or_default()
        .into_iter()
        .map(|item| item.trim().to_string())
        .filter(|item| !item.is_empty())
        .collect();

    if filtered.is_empty() {
        None
    } else {
        Some(filtered)
    }
}

fn split_video_inputs(value: &str) -> Option<Vec<String>> {
    let values: Vec<String> = value
        .split(|character: char| character == ',' || character.is_whitespace())
        .map(str::trim)
        .filter(|item| !item.is_empty())
        .map(ToString::to_string)
        .collect();
    (!values.is_empty()).then_some(values)
}

fn validated_video_inputs(value: &str) -> anyhow::Result<Vec<String>> {
    let values = split_video_inputs(value).unwrap_or_default();
    let valid: Vec<String> = values
        .into_iter()
        .filter(|item| scraper::douyin::params::normalize_aweme_id(item).is_some())
        .collect();
    if valid.is_empty() {
        bail!("Please enter at least one valid Douyin video ID or URL.");
    }
    Ok(valid)
}

fn ensure_non_empty(value: String, field_name: &str) -> anyhow::Result<String> {
    let trimmed = value.trim().to_string();
    if trimmed.is_empty() {
        bail!("Missing required value for {}", field_name);
    }
    Ok(trimmed)
}

async fn run_xiaohongshu_scraper_with_filter(
    author_id: &str,
    id_only: bool,
    restrict_to_post_ids: Option<Vec<String>>,
    task_id: Option<String>,
) -> anyhow::Result<()> {
    let profile = ChaserProfile::windows().build();

    let config = BrowserConfig::builder()
        .viewport(None)
        .build()
        .map_err(anyhow::Error::msg)?;

    let (browser, mut handler) = Browser::launch(config).await?;

    tokio::spawn(async move { while let Some(_) = handler.next().await {} });

    let page = browser.new_page("about:blank").await?;
    let chaser = ChaserPage::new(page);

    chaser.apply_profile(&profile).await?;

    by_author_id::task_scrape_all_posts(
        &browser,
        &chaser,
        author_id,
        id_only,
        restrict_to_post_ids,
        task_id,
    )
    .await?;

    Ok(())
}

async fn run_xiaohongshu_keyword_scraper_with_filter(
    keyword: &str,
    id_only: bool,
    restrict_to_post_ids: Option<Vec<String>>,
    task_id: Option<String>,
) -> anyhow::Result<()> {
    let profile = ChaserProfile::windows().build();

    let config = BrowserConfig::builder()
        .viewport(None)
        .build()
        .map_err(anyhow::Error::msg)?;

    let (browser, mut handler) = Browser::launch(config).await?;

    tokio::spawn(async move { while let Some(_) = handler.next().await {} });

    let page = browser.new_page("about:blank").await?;
    let chaser = ChaserPage::new(page);

    chaser.apply_profile(&profile).await?;

    by_keyword::task_scrape_by_keyword(
        &browser,
        &chaser,
        keyword,
        id_only,
        restrict_to_post_ids,
        task_id,
    )
    .await?;

    Ok(())
}

async fn run_douyin_by_author_id_scraper(
    author_id: &str,
    id_only: bool,
    restrict_to_post_ids: Option<Vec<String>>,
    task_id: Option<String>,
) -> anyhow::Result<()> {
    let profile = ChaserProfile::windows().build();

    let mut builder = BrowserConfig::builder().viewport(None);
    // 持久化 profile（保存登录态）：硬规则 —— 一个 profile 同时只能有一个 Chrome，启动前预检 SingletonLock
    if let Some(dir) = douyin_browser_profile_dir()? {
        ensure_profile_not_locked(&dir)?;
        println!("Using persistent browser profile: {}", dir.display());
        builder = builder.user_data_dir(&dir);
    }

    let config = builder.build().map_err(anyhow::Error::msg)?;

    let (browser, mut handler) = Browser::launch(config).await?;

    tokio::spawn(async move { while let Some(_) = handler.next().await {} });

    let page = browser.new_page("about:blank").await?;
    let chaser = ChaserPage::new(page);

    chaser.apply_profile(&profile).await?;

    douyin_by_author_id::task_scrape_by_author_id(
        &browser,
        &chaser,
        author_id,
        id_only,
        restrict_to_post_ids,
        task_id,
    )
    .await?;

    Ok(())
}

async fn run_douyin_by_keyword_scraper(
    keyword: &str,
    id_only: bool,
    restrict_to_post_ids: Option<Vec<String>>,
    task_id: Option<String>,
) -> anyhow::Result<()> {
    let profile = ChaserProfile::windows().build();

    let mut builder = BrowserConfig::builder().viewport(None);
    // 持久化 profile（保存登录态）：硬规则 —— 一个 profile 同时只能有一个 Chrome，启动前预检 SingletonLock
    if let Some(dir) = douyin_browser_profile_dir()? {
        ensure_profile_not_locked(&dir)?;
        println!("Using persistent browser profile: {}", dir.display());
        builder = builder.user_data_dir(&dir);
    }

    let config = builder.build().map_err(anyhow::Error::msg)?;

    let (browser, mut handler) = Browser::launch(config).await?;

    tokio::spawn(async move { while let Some(_) = handler.next().await {} });

    let page = browser.new_page("about:blank").await?;
    let chaser = ChaserPage::new(page);

    chaser.apply_profile(&profile).await?;

    douyin_by_keyword::task_scrape_by_keyword(
        &browser,
        &chaser,
        keyword,
        id_only,
        restrict_to_post_ids,
        task_id,
    )
    .await?;

    Ok(())
}

async fn run_douyin_by_video_scraper(
    videos: Vec<String>,
    source_task_id: Option<String>,
    skip_partial: bool,
    task_id: Option<String>,
) -> anyhow::Result<()> {
    let profile = ChaserProfile::windows().build();
    let mut builder = BrowserConfig::builder().viewport(None);
    if let Some(dir) = douyin_browser_profile_dir()? {
        ensure_profile_not_locked(&dir)?;
        println!("Using persistent browser profile: {}", dir.display());
        builder = builder.user_data_dir(&dir);
    }
    let config = builder.build().map_err(anyhow::Error::msg)?;
    let (browser, mut handler) = Browser::launch(config).await?;
    tokio::spawn(async move { while let Some(_) = handler.next().await {} });
    let page = browser.new_page("about:blank").await?;
    let chaser = ChaserPage::new(page);
    chaser.apply_profile(&profile).await?;
    douyin_by_video::task_scrape_by_video(
        &browser,
        &chaser,
        videos,
        source_task_id,
        skip_partial,
        task_id,
    )
    .await
}

async fn run_douyin_health_author_queue(
    authors: Vec<scraper::douyin::storage::AuthorQueuePreview>,
    id_only: bool,
    task_id_prefix: Option<String>,
) -> anyhow::Result<()> {
    if authors.is_empty() {
        bail!("The health creator queue is empty");
    }

    let profile = ChaserProfile::windows().build();
    let mut builder = BrowserConfig::builder().viewport(None);
    if let Some(dir) = douyin_browser_profile_dir()? {
        ensure_profile_not_locked(&dir)?;
        println!("Using persistent browser profile: {}", dir.display());
        builder = builder.user_data_dir(&dir);
    }
    let config = builder.build().map_err(anyhow::Error::msg)?;
    let (browser, mut handler) = Browser::launch(config).await?;
    tokio::spawn(async move { while let Some(_) = handler.next().await {} });
    let page = browser.new_page("about:blank").await?;
    let chaser = ChaserPage::new(page);
    chaser.apply_profile(&profile).await?;

    let queue_prefix = task_id_prefix.unwrap_or_else(|| {
        format!(
            "douyin-author-queue-{}-{}",
            chrono::Utc::now().format("%Y%m%d-%H%M%S"),
            std::process::id()
        )
    });
    let total = authors.len();
    for (index, author) in authors.iter().enumerate() {
        println!(
            "\nCreator queue [{}/{}]: {} | {} saved video(s) | {}",
            index + 1,
            total,
            author.nickname,
            author.saved_videos,
            author.sec_user_id
        );
        let task_id = format!("{queue_prefix}-{:02}", index + 1);
        if let Err(error) = douyin_by_author_id::task_scrape_by_author_id(
            &browser,
            &chaser,
            &author.sec_user_id,
            id_only,
            None,
            Some(task_id.clone()),
        )
        .await
        {
            if let Err(cleanup_error) =
                record_failed_author_queue_run(&task_id, &author.sec_user_id)
            {
                eprintln!("Could not finalize failed creator task {task_id}: {cleanup_error:#}");
            }
            return Err(error).with_context(|| {
                format!(
                    "Health creator queue stopped at {} ({})",
                    author.nickname, author.sec_user_id
                )
            });
        }

        if index + 1 < total {
            let next = &authors[index + 1];
            println!(
                "Completed {}. Next: {} ({} saved video(s)).",
                author.nickname, next.nickname, next.saved_videos
            );
            if !Confirm::new("Continue with the next creator?")
                .with_default(true)
                .prompt()
                .map_err(|e| anyhow!("Queue continuation prompt failed: {e}"))?
            {
                println!("Creator queue stopped by user after {}.", author.nickname);
                return Ok(());
            }
            scraper::douyin::pacing::between_videos().await;
        }
    }
    println!("Creator queue complete: {total}/{total} creator(s).");
    Ok(())
}

fn record_failed_author_queue_run(task_id: &str, sec_user_id: &str) -> anyhow::Result<()> {
    let app_config = config::get_config();
    let mut db = scraper::douyin::storage::DbHandles::from_config(&app_config)?;
    let stats = db.video_run_stats(task_id)?;
    db.finish_run(
        task_id,
        "FAILED",
        stats.total,
        stats.total,
        &scraper::douyin::storage::now_timestamp(),
    )?;
    scraper::douyin::report::write_run_report(
        task_id,
        "by_author_id",
        sec_user_id,
        stats.total as usize,
        "FAILED",
        &stats,
        None,
    )?;
    Ok(())
}

/// 读取 [douyin].browser_profile：展开 ~，确保目录存在。未配置返回 None（临时 profile）
fn douyin_browser_profile_dir() -> anyhow::Result<Option<PathBuf>> {
    let app_config = config::get_config();
    let Some(raw) = app_config
        .douyin
        .as_ref()
        .and_then(|d| d.browser_profile.as_deref())
        .map(str::trim)
        .filter(|s| !s.is_empty())
    else {
        return Ok(None);
    };

    let path = if let Some(rest) = raw.strip_prefix("~/") {
        let home =
            std::env::var("HOME").context("HOME not set; cannot expand ~ in browser_profile")?;
        Path::new(&home).join(rest)
    } else {
        PathBuf::from(raw)
    };

    std::fs::create_dir_all(&path)
        .with_context(|| format!("Failed to create browser profile dir {}", path.display()))?;
    Ok(Some(path))
}

/// SingletonLock 预检：锁指向 "<hostname>-<pid>"，进程存活则拒绝启动，陈旧锁清理后继续
fn ensure_profile_not_locked(dir: &Path) -> anyhow::Result<()> {
    let lock = dir.join("SingletonLock");
    let Ok(target) = std::fs::read_link(&lock) else {
        return Ok(()); // 无锁
    };

    let target = target.to_string_lossy().to_string();
    let pid_alive = target
        .rsplit('-')
        .next()
        .and_then(|p| p.parse::<u32>().ok())
        .map(|pid| {
            std::process::Command::new("kill")
                .args(["-0", &pid.to_string()])
                .status()
                .map(|s| s.success())
                .unwrap_or(false)
        })
        .unwrap_or(false);

    if pid_alive {
        bail!(
            "Browser profile {} is in use by another Chrome process (SingletonLock -> {}). Close it first.",
            dir.display(),
            target
        );
    }

    // 陈旧锁：持有进程已退出，清理后继续
    println!(
        "Removing stale SingletonLock (previous owner {} not running)",
        target
    );
    let _ = std::fs::remove_file(&lock);
    Ok(())
}

async fn run_weibo_scraper(author_id: &str, task: NormalizedTask) -> anyhow::Result<()> {
    let profile = ChaserProfile::windows().build();

    let config = BrowserConfig::builder()
        .viewport(None)
        .build()
        .map_err(anyhow::Error::msg)?;

    let (browser, mut handler) = Browser::launch(config).await?;

    tokio::spawn(async move { while let Some(_) = handler.next().await {} });

    let page = browser.new_page("about:blank").await?;
    let chaser = ChaserPage::new(page);

    chaser.apply_profile(&profile).await?;

    match task {
        NormalizedTask::ByAuthorId => {
            weibo_by_author_id::task_scrape_by_author_id(&browser, &chaser, author_id).await?
        }
        NormalizedTask::GetAuthorInformation => {
            weibo_get_user_info::task_scrape_author_info(&browser, &chaser, author_id).await?
        }
        _ => {
            bail!("Unsupported weibo task")
        }
    }

    Ok(())
}

#[cfg(test)]
mod cli_tests {
    use super::*;
    #[test]
    fn parses_douyin_positional_shortcut_and_legacy_flags() {
        let shortcut = Cli::try_parse_from(["scraper", "douyin"]).unwrap();
        assert!(matches!(
            shortcut.platform_command,
            Some(PlatformArg::Douyin)
        ));

        let legacy = Cli::try_parse_from([
            "scraper",
            "--platform",
            "douyin",
            "--task",
            "by-keyword",
            "--keyword",
            "health",
        ])
        .unwrap();
        assert!(matches!(legacy.platform, Some(PlatformArg::Douyin)));
        assert!(matches!(legacy.task, Some(TaskArg::ByKeyword)));
    }

    #[test]
    fn interactive_shortcut_generates_traceable_task_id() -> anyhow::Result<()> {
        let mut cli = Cli::try_parse_from([
            "scraper",
            "douyin",
            "--task",
            "by-keyword",
            "--keyword",
            "public health",
            "--id-only",
            "true",
        ])?;
        prepare_cli(&mut cli)?;
        assert!(matches!(cli.task, Some(TaskArg::ByKeyword)));
        assert_eq!(cli.keyword.as_deref(), Some("public health"));
        assert_eq!(cli.id_only, Some(true));
        assert!(
            cli.task_id
                .as_deref()
                .is_some_and(|id| id.starts_with("douyin-keyword-"))
        );
        Ok(())
    }

    #[test]
    fn browser_profile_override_does_not_require_another_task_override() -> anyhow::Result<()> {
        let mut app_config = config::AppConfig::default();
        app_config.task = Some(config::GlobalTaskConfig {
            platform: "douyin".to_string(),
            name: "by_author_id".to_string(),
            task_id: None,
        });
        let cli = Cli::try_parse_from(["scraper", "--browser-profile", "/tmp/douyin-profile"])?;

        apply_task_overrides(&mut app_config, &cli)?;
        assert_eq!(
            app_config.douyin.and_then(|d| d.browser_profile),
            Some("/tmp/douyin-profile".to_string())
        );
        Ok(())
    }

    #[test]
    fn parses_direct_and_source_task_video_batches() -> anyhow::Result<()> {
        let direct = Cli::try_parse_from([
            "scraper",
            "douyin",
            "--task",
            "by-video",
            "--video",
            "123,https://www.douyin.com/video/456",
        ])?;
        assert!(matches!(direct.task, Some(TaskArg::ByVideo)));
        assert_eq!(direct.videos.as_ref().map(Vec::len), Some(2));

        let source = Cli::try_parse_from([
            "scraper",
            "douyin",
            "--task",
            "by-video",
            "--source-task-id",
            "health-search",
            "--skip-partial",
        ])?;
        assert_eq!(source.source_task_id.as_deref(), Some("health-search"));
        assert!(source.skip_partial);
        assert_eq!(
            split_video_inputs("123, https://www.douyin.com/video/456\n789"),
            Some(vec![
                "123".to_string(),
                "https://www.douyin.com/video/456".to_string(),
                "789".to_string()
            ])
        );
        Ok(())
    }

    #[test]
    fn rejects_empty_or_invalid_interactive_video_input() {
        assert!(validated_video_inputs("").is_err());
        assert!(validated_video_inputs("not-a-video").is_err());
        assert_eq!(
            validated_video_inputs("123, https://www.douyin.com/video/456").unwrap(),
            ["123", "https://www.douyin.com/video/456"]
        );
    }

    #[test]
    fn config_allows_source_task_without_explicit_videos() -> anyhow::Result<()> {
        let parsed: config::AppConfig = toml::from_str(
            r#"
            [task]
            platform = "douyin"
            name = "by_video"

            [douyin.task.by_video]
            source_task_id = "health-search"
            "#,
        )?;
        let runtime = resolve_runtime_task(&parsed)?;
        assert!(matches!(
            runtime,
            RuntimeTask::DouyinByVideo {
                videos,
                source_task_id: Some(source),
                ..
            } if videos.is_empty() && source == "health-search"
        ));
        Ok(())
    }
}
