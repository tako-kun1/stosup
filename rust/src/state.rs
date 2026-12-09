use std::collections::{HashMap, HashSet, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::Arc;
use std::time::Duration;

use anyhow::{anyhow, Result};
use chrono::Utc;
use once_cell::sync::OnceCell;
use tokio::sync::{broadcast, mpsc, oneshot, Mutex, RwLock, Semaphore};

use crate::backup;
use crate::db::Database;
use crate::diagnostics::{self, DiagLogBuffer};
use crate::engine::media_reaction::{
    build_trigger_event, rule_has_playable_content, MediaCooldownTracker, MediaEvalContext,
};
use crate::engine::ng_word;
use crate::engine::poll::PollRuntime;
use crate::engine::queue::QueueRuntime;
use crate::engine::{counter, highlight, lottery, matches_pattern, stage_tools};
use crate::hotkeys::HotkeyManager;
use crate::license;
use crate::media;
use crate::mod_script::{ModScriptAction, ModScriptRuntime};
use crate::models::{
    ActiveStreamConnection, AppEvent, AutomationActionKind, BackupExportResult, BackupImportResult,
    CommentItem, CommentLotteryConfig, CommentLotteryState, ConnectionHistoryItem, ConnectionMode,
    ConnectionStateDto, ConnectionStatus, CreditsRollState, FeatureFlags, FirstTimeCounterConfig,
    FirstTimeCounterState, FirstTimeUser, HighlightRule, HotkeyBinding, InstalledMod,
    LotteryResult, LotteryWinner, MatchMode, MediaAnimationKind, MediaEffectType,
    MediaKind, MediaPosition, MediaReactionConfig, MediaReactionRule, MediaTriggerEvent,
    MessageRun, MessageRunKind, ModSavedState, ModScriptLogEntry, MonetizationEventKind,
    MonetizationItem, NgWordRule, ObsActionType, OwnChannelConfig, ObsAutomationRule, ObsTriggerType, ObsWsConfig,
    ObsWsStatus, OnAirReportDto, OnAirTickerConfig, OverlayClientStats, OverlayConfig,
    PickedCommentState, PlatformKind, PollConfig, PollState, QueueConfig, QueueEntryStatus,
    QueueState, RawIncomingComment, ReleaseNotesInfo, RemoteAccessConfig, RemoteAccessStatus,
    ResolvedYouTubeLive, SavedChannelItem, SetlistSong, SetlistState, SoundPadItem,
    StageArcadeState, StageTimerState, StreamProfile, StreamProfileSummary, StreamSessionSummary,
    TwitCastingAuthStatus, UiPreferences, UserLotteryRequest, UserRecord, UsersDelta, WordCounterConfig,
};
use crate::mods;
use crate::obs_ws::{ObsIncomingEvent, ObsWsManager};
use crate::overlay::{
    start_overlay_server, start_overlay_server_with_retry, OverlayServerHandle, OverlaySharedState,
};
use crate::platform::{demo, niconico, twitcasting, twitch, youtube, youtube_oauth, ProviderConnection};
use crate::profile;
use crate::remote;
use crate::report;
use crate::updater;

static RUNTIME: OnceCell<Arc<AppRuntime>> = OnceCell::new();

const MAX_SIMULTANEOUS_STREAMS: usize = 6;

pub struct ExtraProviderSlot {
    pub provider: ProviderConnection,
    pub info: ActiveStreamConnection,
    pub slot_gen: u64,
}

pub fn make_connection_id(platform: PlatformKind, stream_id: &str) -> String {
    format!("{}:{}", platform.as_str(), stream_id)
}

/// URL や ID からマルチ接続時のプラットフォーム／モードを自動判定する
/// 入力リンクから接続方式を決定する。リンクのドメイン・ID形式から判別できる場合はそれを優先し、
/// 判別できない場合のみ `selected` を使う（同一サイト内の方式差 = ツイキャス API/公開 は `selected` を尊重）
pub fn resolve_multistream_mode(input: &str, selected: ConnectionMode) -> ConnectionMode {
    match crate::platform::detect_platform_from_input(input) {
        Some(PlatformKind::Twitch) => ConnectionMode::TwitchIrc,
        Some(PlatformKind::Niconico) => ConnectionMode::NiconicoLive,
        Some(PlatformKind::TwitCasting) => {
            if selected == ConnectionMode::TwitCastingApi {
                ConnectionMode::TwitCastingApi
            } else {
                ConnectionMode::TwitCastingPublic
            }
        }
        Some(PlatformKind::YouTube) => {
            if selected == ConnectionMode::YouTubeDataApi {
                ConnectionMode::YouTubeDataApi
            } else {
                ConnectionMode::YouTubeInnerTube
            }
        }
        Some(PlatformKind::Demo) | None => selected,
    }
}

pub struct AppRuntime {
    pub db: Arc<Mutex<Database>>,
    pub db_path: PathBuf,
    pub media_dir: PathBuf,
    pub mods_dir: PathBuf,
    pub installed_mods: RwLock<Vec<InstalledMod>>,
    pub mod_script_runtime: Arc<Mutex<ModScriptRuntime>>,
    pub has_active_mod_scripts: AtomicBool,
    pub mod_states_lock: Mutex<()>,
    pub obs_pulse_semaphore: Arc<Semaphore>,
    pub overlay_state: Arc<OverlaySharedState>,
    pub overlay_server: Mutex<Option<OverlayServerHandle>>,
    pub overlay_config_lock: Mutex<()>,
    pub remote_config: RwLock<RemoteAccessConfig>,
    pub feature_flags: RwLock<FeatureFlags>,
    pub connection_state: RwLock<ConnectionStateDto>,
    pub connection_gen: AtomicU64,
    pub extra_slot_gen: AtomicU64,
    pub active_provider: Mutex<Option<ProviderConnection>>,
    pub extra_providers: Mutex<HashMap<String, ExtraProviderSlot>>,
    pub recent_comments: RwLock<VecDeque<CommentItem>>,
    pub user_lottery_won_ids: Mutex<HashSet<String>>,
    pub comment_lottery: Mutex<CommentLotteryState>,
    pub first_time_state: Mutex<FirstTimeCounterState>,
    pub poll_runtime: Mutex<PollRuntime>,
    pub picked_comment: Mutex<PickedCommentState>,
    pub queue_runtime: Mutex<QueueRuntime>,
    pub media_config: Mutex<MediaReactionConfig>,
    pub media_cooldown: Mutex<MediaCooldownTracker>,
    pub cached_highlight_rules: RwLock<Arc<Vec<HighlightRule>>>,
    pub cached_media_rules: RwLock<Arc<Vec<MediaReactionRule>>>,
    pub cached_word_counters: RwLock<Arc<Vec<WordCounterConfig>>>,
    pub cached_ng_word_rules: RwLock<Arc<Vec<NgWordRule>>>,
    pub obs_ws: Arc<ObsWsManager>,
    pub obs_ws_config: RwLock<ObsWsConfig>,
    pub obs_ws_event_tx: mpsc::UnboundedSender<ObsIncomingEvent>,
    pub hotkey_manager: Arc<HotkeyManager>,
    pub hotkey_bindings: RwLock<Vec<HotkeyBinding>>,
    pub active_profile_id: RwLock<String>,
    pub last_session_id: Mutex<String>,
    pub event_tx: broadcast::Sender<AppEvent>,
    pub comment_tx: mpsc::UnboundedSender<RawIncomingComment>,
    pub launched_after_update: RwLock<bool>,
    pub started_at_ms: i64,
    pub diag_log: Arc<DiagLogBuffer>,
    pub server_restart_count: AtomicU64,
    pub ui_preferences: RwLock<UiPreferences>,
    pub on_air_ticker: Mutex<OnAirTickerConfig>,
    pub stage_timer: Mutex<StageTimerState>,
    pub sound_pads: Mutex<Vec<SoundPadItem>>,
    pub credits_roll: Mutex<CreditsRollState>,
    pub setlist: Mutex<SetlistState>,
    pub stage_arcade: Mutex<StageArcadeState>,
    pub minigame_cooldowns: Mutex<HashMap<String, i64>>,
    pub read_comment_ids: RwLock<HashSet<String>>,
    /// ユーザー一覧の差分更新用に、前回取得以降に変化したユーザーを記録する
    pub users_delta: std::sync::Mutex<UsersDeltaTracker>,
}

/// 差分として個別取得するユーザー数の上限（超えたら全件取得のほうが安いため全件へ切り替える）
const USERS_DELTA_MAX_KEYS: usize = 300;

/// UI・オーバーレイが保持する支援イベント一覧の最大件数（list_monetization_events(150) と一致させる）
const MONETIZATION_LIST_LIMIT: usize = 150;

/// ユーザー一覧の変更追跡。コメント由来の変更はユーザー単位で記録し、
/// BAN・削除・セッション切替など一覧全体に影響する変更は full で全件取得を要求する
#[derive(Debug, Default)]
pub struct UsersDeltaTracker {
    keys: HashSet<(String, PlatformKind)>,
    full: bool,
}

impl UsersDeltaTracker {
    fn mark_user(&mut self, user_id: &str, platform: PlatformKind) {
        if self.full {
            return;
        }
        if self.keys.len() >= USERS_DELTA_MAX_KEYS {
            self.mark_full();
            return;
        }
        self.keys.insert((user_id.to_string(), platform));
    }

    fn mark_full(&mut self) {
        self.full = true;
        self.keys.clear();
    }

    /// 記録を取り出してリセットする。全件取得が必要なら None
    fn take(&mut self, force_full: bool) -> Option<Vec<(String, PlatformKind)>> {
        let full = force_full || self.full;
        self.full = false;
        let keys = std::mem::take(&mut self.keys);
        if full {
            None
        } else {
            Some(keys.into_iter().collect())
        }
    }
}

/// Windows ランナー (C++) と共有する `%APPDATA%\Stosup\window_state.ini` の `enabled` フラグを同期する
pub fn sync_window_state_ini(data_dir: &Path, remember: bool) {
    let ini_path = data_dir.join("window_state.ini");
    let mut kept_lines: Vec<String> = Vec::new();
    if let Ok(existing) = std::fs::read_to_string(&ini_path) {
        for raw_line in existing.lines() {
            let trimmed = raw_line.trim();
            if trimmed.is_empty()
                || trimmed.eq_ignore_ascii_case("[window]")
                || trimmed
                    .to_ascii_lowercase()
                    .starts_with("enabled=")
            {
                continue;
            }
            // ASCII の key=value 行のみ安全に保持（x/y/width/height/maximized 等）
            if trimmed.contains('=') && trimmed.is_ascii() {
                kept_lines.push(trimmed.to_string());
            }
        }
    }
    let mut out = String::from("[Window]\r\n");
    out.push_str(if remember {
        "enabled=1\r\n"
    } else {
        "enabled=0\r\n"
    });
    for line in kept_lines {
        out.push_str(&line);
        out.push_str("\r\n");
    }
    let _ = std::fs::create_dir_all(data_dir);
    let _ = std::fs::write(&ini_path, out.as_bytes());
}

pub fn get_runtime() -> Result<Arc<AppRuntime>> {
    RUNTIME
        .get()
        .cloned()
        .ok_or_else(|| anyhow!("Stosup コアがまだ初期化されていません"))
}

fn default_db_path() -> PathBuf {
    let base = dirs::data_dir().unwrap_or_else(|| PathBuf::from("."));
    base.join("Stosup").join("stosup.db")
}

/// アプリ起動時に一度だけランタイムを初期化する（二重呼び出し安全）
pub async fn initialize_runtime(after_update: bool) -> Result<Arc<AppRuntime>> {
    if let Some(existing) = RUNTIME.get() {
        if after_update {
            *existing.launched_after_update.write().await = true;
        }
        return Ok(Arc::clone(existing));
    }

    let db_path = default_db_path();
    let data_dir = db_path
        .parent()
        .map(|p| p.to_path_buf())
        .unwrap_or_else(|| PathBuf::from("."));
    let media_dir = data_dir.join("media");
    let _ = std::fs::create_dir_all(&media_dir);
    let mods_dir = data_dir.join("mods");
    let _ = std::fs::create_dir_all(&mods_dir);
    let db = Database::open(&db_path)?;
    let initial_mod_states = db.get_mod_states()?;
    let initial_mods = mods::scan_installed_mods(&mods_dir, &initial_mod_states);
    let mut initial_script_rt = ModScriptRuntime::new();
    initial_script_rt.reload_from_mods(&mods_dir, &initial_mods);

    let overlay_config = db.get_overlay_config()?;
    let remote_config = db.get_remote_access_config()?;
    let feature_flags = db.get_feature_flags()?;
    let first_time_config = db.get_first_time_config()?;
    let total_first_timers = db.count_all_time_first_timers()?;
    let first_time_state = FirstTimeCounterState {
        count: 0,
        total_detected_all_time: total_first_timers,
        recent_users: Vec::new(),
        config: first_time_config,
    };
    let initial_word_counters = db.list_word_counters()?;
    let counters = if feature_flags.word_counter_enabled {
        initial_word_counters.clone()
    } else {
        Vec::new()
    };
    let monetization_items = db.list_monetization_events(100)?;
    let poll_config = db.get_poll_config()?;
    let poll_rt = PollRuntime::with_config(poll_config);
    let poll_state = poll_rt.state.clone();
    let queue_state = db.get_queue_state()?;
    let queue_rt = QueueRuntime::from_state(queue_state.clone());
    let media_config = db.get_media_reaction_config()?;
    let initial_highlight_rules = db.list_highlight_rules()?;
    let initial_media_rules = db.list_media_reaction_rules()?;
    let initial_ng_rules = db.list_ng_word_rules()?;
    let initial_obs_ws_cfg = db.get_obs_ws_config()?;
    let initial_hotkeys = db.get_hotkey_bindings()?;
    let initial_active_profile = db.get_active_profile_id()?;
    let initial_ui_prefs = db.get_ui_preferences()?;
    sync_window_state_ini(&data_dir, initial_ui_prefs.remember_window_bounds);

    let initial_on_air_ticker = db.get_on_air_ticker_config().unwrap_or_default();
    let initial_stage_timer = db.get_stage_timer_state().unwrap_or_default();
    let initial_sound_pads = db.get_sound_pads().unwrap_or_default();
    let initial_credits_roll = db.get_credits_roll_state().unwrap_or_default();
    let initial_setlist = db.get_setlist_state().unwrap_or_default();
    let initial_stage_arcade = db.get_stage_arcade_state().unwrap_or_default();

    let db_arc = Arc::new(Mutex::new(db));
    let overlay_state = Arc::new(OverlaySharedState::new(
        media_dir.clone(),
        mods_dir.clone(),
        initial_mods.clone(),
        remote_config.clone(),
        overlay_config.clone(),
        counters,
        first_time_state.clone(),
        feature_flags.first_time_counter_enabled,
        monetization_items,
        feature_flags.superchat_enabled,
        poll_state,
        feature_flags.poll_enabled,
        queue_state,
        feature_flags.queue_enabled,
        media_config.clone(),
        feature_flags.media_reaction_enabled,
        feature_flags.pickup_enabled,
    ));
    overlay_state.set_obs_overlay_enabled(feature_flags.obs_overlay_enabled);
    overlay_state
        .update_on_air_ticker(initial_on_air_ticker.clone())
        .await;
    overlay_state
        .update_stage_timer(initial_stage_timer.clone())
        .await;
    overlay_state
        .update_credits_roll(initial_credits_roll.clone())
        .await;
    overlay_state.update_setlist(initial_setlist.clone()).await;
    overlay_state
        .update_stage_arcade(initial_stage_arcade.clone())
        .await;
    let (event_tx, _) = broadcast::channel::<AppEvent>(512);
    let (comment_tx, comment_rx) = mpsc::unbounded_channel::<RawIncomingComment>();
    let (obs_ws_event_tx, obs_ws_event_rx) = mpsc::unbounded_channel::<ObsIncomingEvent>();
    let obs_ws = Arc::new(ObsWsManager::new());
    let hotkey_manager = Arc::new(HotkeyManager::new());
    let hotkey_rx = hotkey_manager.start(initial_hotkeys.clone());

    // OBS オーバーレイまたは LAN アクセス機能が有効な場合にローカルサーバーを起動
    let should_start_server = feature_flags.obs_overlay_enabled || remote_config.allow_lan_access;
    let server_handle = if should_start_server {
        match start_overlay_server(
            overlay_config.port,
            remote_config.allow_lan_access,
            Arc::clone(&overlay_state),
        )
        .await
        {
            Ok(h) => Some(h),
            Err(_) => start_overlay_server(
                0,
                remote_config.allow_lan_access,
                Arc::clone(&overlay_state),
            )
            .await
            .ok(),
        }
    } else {
        None
    };

    if let Some(ref handle) = server_handle {
        if handle.port != overlay_config.port {
            let mut updated = overlay_config.clone();
            updated.port = handle.port;
            overlay_state.update_config(updated.clone()).await;
            let guard = db_arc.lock().await;
            let _ = guard.set_overlay_config(&updated);
        }
    }

    let auto_connect_obs = initial_obs_ws_cfg.enabled && initial_obs_ws_cfg.auto_connect;
    let obs_cfg_for_auto = initial_obs_ws_cfg.clone();

    let has_initial_scripts = initial_script_rt.has_any_scripts();
    let diag_log = Arc::clone(&overlay_state.diag_log);
    let initial_port = server_handle
        .as_ref()
        .map(|h| h.port)
        .unwrap_or(overlay_config.port);
    diag_log.record(
        "info",
        "runtime",
        "initialized",
        format!(
            "version={} server_running={} port={} lan={}",
            crate::updater::CURRENT_APP_VERSION,
            server_handle.is_some(),
            initial_port,
            remote_config.allow_lan_access
        ),
    );
    let runtime = Arc::new(AppRuntime {
        db: db_arc,
        db_path,
        media_dir,
        mods_dir,
        installed_mods: RwLock::new(initial_mods),
        mod_script_runtime: Arc::new(Mutex::new(initial_script_rt)),
        has_active_mod_scripts: AtomicBool::new(has_initial_scripts),
        mod_states_lock: Mutex::new(()),
        obs_pulse_semaphore: Arc::new(Semaphore::new(32)),
        overlay_state,
        overlay_server: Mutex::new(server_handle),
        overlay_config_lock: Mutex::new(()),
        remote_config: RwLock::new(remote_config),
        feature_flags: RwLock::new(feature_flags),
        connection_state: RwLock::new(ConnectionStateDto::default()),
        connection_gen: AtomicU64::new(0),
        extra_slot_gen: AtomicU64::new(0),
        active_provider: Mutex::new(None),
        extra_providers: Mutex::new(HashMap::new()),
        recent_comments: RwLock::new(VecDeque::new()),
        user_lottery_won_ids: Mutex::new(HashSet::new()),
        comment_lottery: Mutex::new(CommentLotteryState::default()),
        first_time_state: Mutex::new(first_time_state),
        poll_runtime: Mutex::new(poll_rt),
        picked_comment: Mutex::new(PickedCommentState::default()),
        queue_runtime: Mutex::new(queue_rt),
        media_config: Mutex::new(media_config),
        media_cooldown: Mutex::new(MediaCooldownTracker::default()),
        cached_highlight_rules: RwLock::new(Arc::new(initial_highlight_rules)),
        cached_media_rules: RwLock::new(Arc::new(initial_media_rules)),
        cached_word_counters: RwLock::new(Arc::new(initial_word_counters)),
        cached_ng_word_rules: RwLock::new(Arc::new(initial_ng_rules)),
        obs_ws,
        obs_ws_config: RwLock::new(initial_obs_ws_cfg),
        obs_ws_event_tx,
        hotkey_manager,
        hotkey_bindings: RwLock::new(initial_hotkeys),
        active_profile_id: RwLock::new(initial_active_profile),
        last_session_id: Mutex::new(String::new()),
        event_tx,
        comment_tx,
        launched_after_update: RwLock::new(after_update),
        started_at_ms: Utc::now().timestamp_millis(),
        diag_log,
        server_restart_count: AtomicU64::new(0),
        ui_preferences: RwLock::new(initial_ui_prefs),
        on_air_ticker: Mutex::new(initial_on_air_ticker),
        stage_timer: Mutex::new(initial_stage_timer),
        sound_pads: Mutex::new(initial_sound_pads),
        credits_roll: Mutex::new(initial_credits_roll),
        setlist: Mutex::new(initial_setlist),
        stage_arcade: Mutex::new(initial_stage_arcade),
        minigame_cooldowns: Mutex::new(HashMap::new()),
        read_comment_ids: RwLock::new(HashSet::new()),
        users_delta: std::sync::Mutex::new(UsersDeltaTracker::default()),
    });

    // バックグラウンドコメント処理ループを開始
    spawn_comment_processor(Arc::clone(&runtime), comment_rx);
    spawn_obs_ws_event_processor(Arc::clone(&runtime), obs_ws_event_rx);
    spawn_hotkey_processor(Arc::clone(&runtime), hotkey_rx);

    // 1日1回の自動世代バックアップは起動クリティカルパスから切り離しバックグラウンド実行
    {
        let db_for_backup = Arc::clone(&runtime.db);
        let backup_data_dir = data_dir.clone();
        tokio::spawn(async move {
            tokio::time::sleep(Duration::from_secs(3)).await;
            // 本日分のバックアップ有無は DB ロックなしでブロッキングプール上で事前確認
            let check_dir = backup_data_dir.clone();
            let needs = tokio::task::spawn_blocking(move || {
                backup::needs_auto_backup_today(&check_dir).unwrap_or(false)
            })
            .await
            .unwrap_or(false);
            if !needs {
                return;
            }
            let created = {
                let db_guard = db_for_backup.lock().await;
                backup::create_auto_backup_snapshot(&db_guard, &backup_data_dir).is_ok()
            };
            if created {
                let prune_dir = backup_data_dir;
                let _ = tokio::task::spawn_blocking(move || {
                    let _ = backup::prune_old_auto_backups(&prune_dir);
                })
                .await;
            }
        });
    }

    if auto_connect_obs {
        let rt_clone = Arc::clone(&runtime);
        tokio::spawn(async move {
            let _ = rt_clone
                .obs_ws
                .connect(obs_cfg_for_auto, rt_clone.obs_ws_event_tx.clone())
                .await;
        });
    }

    let _ = RUNTIME.set(Arc::clone(&runtime));
    Ok(runtime)
}

fn spawn_obs_ws_event_processor(
    runtime: Arc<AppRuntime>,
    mut rx: mpsc::UnboundedReceiver<ObsIncomingEvent>,
) {
    tokio::spawn(async move {
        while let Some(ev) = rx.recv().await {
            match ev {
                ObsIncomingEvent::StatusChanged(status) => {
                    runtime.emit(AppEvent::obs_ws_status_changed(status));
                }
                ObsIncomingEvent::StreamStarted => {
                    let cfg = runtime.obs_ws_config.read().await.clone();
                    if cfg.reset_first_time_on_stream_start {
                        let _ = runtime.reset_first_time_session_count().await;
                    }
                    if cfg.reset_counters_on_stream_start {
                        let ids: Vec<String> = runtime
                            .cached_word_counters
                            .read()
                            .await
                            .iter()
                            .map(|c| c.id.clone())
                            .collect();
                        for cid in ids {
                            let _ = runtime.reset_word_counter(&cid).await;
                        }
                    }
                    runtime.emit(AppEvent::system_notice(
                        "info",
                        "OBS の配信開始を検知しました",
                    ));
                }
                ObsIncomingEvent::StreamStopped => {
                    runtime.emit(AppEvent::system_notice(
                        "info",
                        "OBS の配信終了を検知しました",
                    ));
                }
            }
        }
    });
}

fn spawn_hotkey_processor(
    runtime: Arc<AppRuntime>,
    mut rx: mpsc::UnboundedReceiver<String>,
) {
    tokio::spawn(async move {
        while let Some(binding_id) = rx.recv().await {
            if let Err(e) = runtime.execute_hotkey_by_id(&binding_id).await {
                runtime.emit(AppEvent::system_notice(
                    "warning",
                    format!("ホットキー実行エラー: {}", e),
                ));
            }
        }
    });
}

/// 接続ごとのコメント中継を起動する。判定結果（他チャンネルなら true）を受け取るまでコメントを保留し、
/// 受け取った後は `from_other_channel` を付けて `out` へ流す。判定の送信側が破棄されたら保留分ごと破棄する。
fn spawn_channel_scoped_forwarder(
    out: mpsc::UnboundedSender<RawIncomingComment>,
) -> (crate::platform::IncomingCommentTx, oneshot::Sender<bool>) {
    let (tx, mut rx) = mpsc::unbounded_channel::<RawIncomingComment>();
    let (decision_tx, decision_rx) = oneshot::channel::<bool>();
    tokio::spawn(async move {
        let Ok(is_other) = decision_rx.await else {
            return;
        };
        while let Some(mut c) = rx.recv().await {
            c.from_other_channel = is_other;
            if out.send(c).is_err() {
                break;
            }
        }
    });
    (tx, decision_tx)
}

fn spawn_comment_processor(
    runtime: Arc<AppRuntime>,
    mut comment_rx: mpsc::UnboundedReceiver<RawIncomingComment>,
) {
    tokio::spawn(async move {
        while let Some(raw) = comment_rx.recv().await {
            if let Err(e) = runtime.handle_incoming_comment(raw).await {
                let _ = runtime
                    .event_tx
                    .send(AppEvent::system_notice("error", format!("コメント処理エラー: {}", e)));
            }
        }
    });
}

impl AppRuntime {
    pub fn emit(&self, ev: AppEvent) {
        let _ = self.event_tx.send(ev);
    }

    /// 他チャンネルの配信から取得したコメントをトークモニターへ表示する（それ以外の機能には一切反映しない）
    async fn show_other_channel_comment(
        &self,
        raw: RawIncomingComment,
        session_id: String,
        flags: &FeatureFlags,
        is_ng_masked: bool,
    ) {
        if !flags.comment_display_enabled {
            return;
        }
        let item = CommentItem {
            id: raw.id,
            session_id,
            platform: raw.platform,
            user_id: raw.user_id,
            user_name: raw.user_name,
            user_icon_url: raw.user_icon_url,
            user_memo: String::new(),
            is_first_time: false,
            message: raw.message,
            message_runs: raw.message_runs,
            timestamp_ms: raw.timestamp_ms,
            is_owner: raw.is_owner,
            is_moderator: raw.is_moderator,
            is_member: raw.is_member,
            is_banned: false,
            is_ng_masked,
            // OBS オーバーレイにも流さない
            hidden_from_overlay: true,
            highlight_rule_id: None,
            bubble_bg_color: None,
            bubble_text_color: None,
            bubble_border_color: None,
            event_kind: raw.event_kind,
            amount_display: raw.amount_display,
            event_accent_color: raw.tier_color,
            from_other_channel: true,
        };
        {
            let mut list = self.recent_comments.write().await;
            list.push_back(item.clone());
            while list.len() > 300 {
                list.pop_front();
            }
        }
        self.emit(AppEvent::comment_received(item));
    }

    /// 接続ごとのコメント送信口を作る。自分のチャンネルの配信か確定するまでコメントを保留し、
    /// 確定後に `from_other_channel` を付けて本流へ流す（確定前のコメントが誤って各機能へ入るのを防ぐ）。
    /// 接続に失敗して判定結果の送信側が破棄された場合は、保留分ごと破棄して終了する。
    fn channel_scoped_comment_tx(&self) -> (crate::platform::IncomingCommentTx, oneshot::Sender<bool>) {
        spawn_channel_scoped_forwarder(self.comment_tx.clone())
    }

    /// 接続確定後に自分のチャンネルの配信かを判定し、保留中のコメントを流し始める。他チャンネルなら true
    async fn apply_channel_scope(
        &self,
        conn: &mut ProviderConnection,
        decision: oneshot::Sender<bool>,
    ) -> bool {
        let cfg = self.get_own_channel_config().await;
        let is_other =
            !crate::platform::is_own_channel(conn.platform, &conn.owner_channel_ids, &cfg);
        conn.is_other_channel = is_other;
        let _ = decision.send(is_other);
        if is_other {
            self.emit(AppEvent::system_notice(
                "info",
                format!(
                    "「{}」は自分のチャンネル以外の配信のため、コメントの取得・表示のみ行います（エールボックス等の機能には反映しません）",
                    conn.stream_title
                ),
            ));
        }
        is_other
    }

    pub async fn get_own_channel_config(&self) -> OwnChannelConfig {
        let db = self.db.lock().await;
        db.get_own_channel_config().unwrap_or_default()
    }

    /// 自分のチャンネル設定を検証・正規化して保存する（YouTube はチャンネル ID を解決）。
    /// 空欄のサイトは未登録として扱う。
    pub async fn save_own_channel_config(
        &self,
        youtube: &str,
        twitch_input: &str,
        niconico_input: &str,
        twitcasting_input: &str,
    ) -> Result<OwnChannelConfig> {
        let prev = self.get_own_channel_config().await;

        let youtube_input = youtube.trim().to_string();
        let youtube_channel_id = if youtube_input.is_empty() {
            String::new()
        } else if youtube_input == prev.youtube_input && !prev.youtube_channel_id.is_empty() {
            prev.youtube_channel_id.clone()
        } else {
            youtube::resolve_youtube_channel_id(&youtube_input).await?
        };
        let twitch_login = if twitch_input.trim().is_empty() {
            String::new()
        } else {
            crate::platform::extract_twitch_channel(twitch_input)?
        };
        let niconico_id = crate::platform::normalize_niconico_owner_id(niconico_input)?;
        let twitcasting_user_id = if twitcasting_input.trim().is_empty() {
            String::new()
        } else {
            crate::platform::extract_twitcasting_target(twitcasting_input)?
                .user_id
                .to_ascii_lowercase()
        };

        let cfg = OwnChannelConfig {
            youtube_input,
            youtube_channel_id,
            twitch_login,
            niconico_id,
            twitcasting_user_id,
            setup_prompted: true,
        };
        {
            let db = self.db.lock().await;
            db.set_own_channel_config(&cfg)?;
        }
        self.diag_log.record(
            "info",
            "connection",
            "own_channels_saved",
            format!(
                "youtube={} twitch={} niconico={} twitcasting={}",
                !cfg.youtube_channel_id.is_empty(),
                !cfg.twitch_login.is_empty(),
                !cfg.niconico_id.is_empty(),
                !cfg.twitcasting_user_id.is_empty()
            ),
        );
        Ok(cfg)
    }

    /// 初回起動時の「自分のチャンネル」案内を表示済みにする（スキップ時）
    pub async fn mark_own_channel_setup_prompted(&self) -> Result<OwnChannelConfig> {
        let mut cfg = self.get_own_channel_config().await;
        cfg.setup_prompted = true;
        let db = self.db.lock().await;
        db.set_own_channel_config(&cfg)?;
        Ok(cfg)
    }

    /// 受信した生コメントを各機能の ON/OFF 設定に応じて処理する
    async fn handle_incoming_comment(&self, mut raw: RawIncomingComment) -> Result<()> {
        let session_id = self.connection_state.read().await.session_id.clone();
        if session_id.is_empty() {
            return Ok(());
        }

        let flags = self.feature_flags.read().await.clone();

        // NG ワード防御評価（有効かつルール存在時のみインプレース評価・非ヒット時ゼロアロケーション）
        let ng_flags = if flags.ng_word_filter_enabled {
            let ng_rules = Arc::clone(&*self.cached_ng_word_rules.read().await);
            if !ng_rules.is_empty() {
                ng_word::evaluate_ng_words_in_place(&mut raw.message, &mut raw.message_runs, &ng_rules)
            } else {
                ng_word::NgWordFlags::default()
            }
        } else {
            ng_word::NgWordFlags::default()
        };

        if ng_flags.drop_everywhere {
            return Ok(());
        }

        // 自分のチャンネル以外の配信のコメントは取得・表示のみ（名簿・エールボックス・集計・OBS 等へは反映しない）
        if raw.from_other_channel {
            self.show_other_channel_comment(raw, session_id, &flags, ng_flags.masked)
                .await;
            return Ok(());
        }

        let hidden_from_overlay = ng_flags.hide_from_overlay;
        let is_ng_masked = ng_flags.masked;

        // コメントを利用する全機能が OFF でも MOD スクリプトや OBS 連動が稼働中なら評価を継続する
        if !flags.comment_display_enabled
            && !flags.user_tracking_enabled
            && !flags.word_counter_enabled
            && !flags.first_time_counter_enabled
            && !flags.superchat_enabled
            && !flags.comment_lottery_enabled
            && !flags.poll_enabled
            && !flags.queue_enabled
            && !flags.media_reaction_enabled
            && !self.has_active_mod_scripts.load(Ordering::Relaxed)
            && !self.obs_ws.is_connected()
        {
            return Ok(());
        }

        let ft_config = if flags.first_time_counter_enabled {
            Some(self.first_time_state.lock().await.config.clone())
        } else {
            None
        };

        // ルール群は Arc::clone のみで共有取得（毎コメントの Vec 複製を撤廃）
        let rules = if flags.word_highlight_enabled && flags.comment_display_enabled {
            Some(Arc::clone(&*self.cached_highlight_rules.read().await))
        } else {
            None
        };
        let media_rules = if flags.media_reaction_enabled {
            Some(Arc::clone(&*self.cached_media_rules.read().await))
        } else {
            None
        };
        let word_counters = if flags.word_counter_enabled {
            Some(Arc::clone(&*self.cached_word_counters.read().await))
        } else {
            None
        };

        // ユーザー記録が OFF のとき、BAN/メモ/初見判定を必要とする他機能もすべて OFF なら DB 参照すら省略
        // （メモ表示はコメント表示が ON のときのみ意味を持つため comment_display_enabled に包含される）
        let need_user_meta = flags.comment_display_enabled
            || flags.first_time_counter_enabled
            || flags.word_counter_enabled
            || flags.comment_lottery_enabled
            || flags.poll_enabled
            || flags.queue_enabled
            || flags.media_reaction_enabled;

        // コメント1件に関わるすべての SQLite 書き込みを単一 SAVEPOINT トランザクションへ集約（WAL 同期回数 3〜6回 -> 1回）
        let (
            user_meta,
            updated_counters,
            first_time_trigger,
            new_all_time_ft,
            new_monetization,
        ) = {
            let db = self.db.lock().await;
            let (meta, counter_hits, trigger_reason, new_all_time, new_monetization) =
                db.in_savepoint("incoming_comment", |db| {
                    let meta = if flags.user_tracking_enabled {
                        db.record_user_comment_inner(&session_id, &raw)?
                    } else if need_user_meta {
                        db.get_user_comment_meta(&raw.user_id, raw.platform)?
                    } else {
                        crate::db::UserCommentMeta {
                            is_banned: false,
                            memo: String::new(),
                            was_unregistered: false,
                            already_first_time_detected: false,
                        }
                    };
                    let counter_hits = match word_counters {
                        Some(ref wc) if !wc.is_empty() => {
                            counter::process_counters_for_comment_with_list(
                                db,
                                wc,
                                &raw.user_id,
                                meta.is_banned,
                                &raw.message,
                            )?
                        }
                        _ => Vec::new(),
                    };

                    // 初見検知（生涯でまだ未検知のユーザーかつ BAN 除外条件を満たす場合）
                    let mut trigger_reason: Option<&'static str> = None;
                    if let Some(ref ft_cfg) = ft_config {
                        if !meta.already_first_time_detected
                            && (!ft_cfg.exclude_banned || !meta.is_banned)
                        {
                            let kw_matched = ft_cfg.detect_keyword
                                && ft_cfg.keywords.iter().any(|kw| {
                                    matches_pattern(&raw.message, kw, MatchMode::Contains, false)
                                });
                            if kw_matched {
                                trigger_reason = Some("初見ワード");
                            } else if ft_cfg.detect_unregistered && meta.was_unregistered {
                                trigger_reason = Some("未登録ユーザー");
                            }
                        }
                    }

                    let new_all_time = if trigger_reason.is_some() {
                        Some(db.mark_user_first_time_detected(&raw)?)
                    } else {
                        None
                    };

                    // オンエアレポート用の軽量セッションコメント履歴を記録
                    let _ = db.insert_session_comment(&session_id, &raw, trigger_reason.is_some());

                    // スーパーチャット / メンバーシップ専用記録（新規挿入時のみ差分通知の対象にする）
                    let new_monetization = if flags.superchat_enabled {
                        if let Some(ev_kind) = raw.event_kind {
                            let m_item = MonetizationItem {
                                id: raw.id.clone(),
                                session_id: session_id.clone(),
                                platform: raw.platform,
                                kind: ev_kind,
                                user_id: raw.user_id.clone(),
                                user_name: raw.user_name.clone(),
                                user_icon_url: raw.user_icon_url.clone(),
                                amount_display: raw
                                    .amount_display
                                    .clone()
                                    .unwrap_or_else(|| "支援イベント".to_string()),
                                amount_micros: raw.amount_micros,
                                currency: raw.currency.clone(),
                                tier_color: raw
                                    .tier_color
                                    .clone()
                                    .unwrap_or_else(|| "#FFB300".to_string()),
                                message: raw.message.clone(),
                                message_runs: raw.message_runs.clone(),
                                timestamp_ms: raw.timestamp_ms,
                                is_checked: false,
                                checked_at_ms: None,
                            };
                            if db.insert_monetization_event(&m_item)? {
                                Some(m_item)
                            } else {
                                None
                            }
                        } else {
                            None
                        }
                    } else {
                        None
                    };

                    Ok((
                        meta,
                        counter_hits,
                        trigger_reason,
                        new_all_time,
                        new_monetization,
                    ))
                })?;

            // カウンターの加算をメモリ上のキャッシュへ反映（COUNT(*) 集計付きの全件再読込を省略）。
            // DB ロックを保持したまま更新し、カウンター編集系 API（同じく DB ロック内でキャッシュを更新）との競合で
            // 加算が失われたり二重に数えられたりしないようにする
            let updated_counters = if counter_hits.is_empty() {
                None
            } else {
                let mut cache = self.cached_word_counters.write().await;
                let mut next = (**cache).clone();
                if counter::apply_counter_hits(&mut next, &counter_hits) {
                    *cache = Arc::new(next.clone());
                    Some(next)
                } else {
                    None
                }
            };
            drop(db);

            (
                meta,
                updated_counters,
                trigger_reason,
                new_all_time,
                new_monetization,
            )
        };

        let is_banned = user_meta.is_banned;
        let is_first_time = first_time_trigger.is_some();

        // 初見カウンター状態更新
        let updated_ft_state = if let Some(reason) = first_time_trigger {
            let mut ft = self.first_time_state.lock().await;
            ft.count += 1;
            if let Some(total) = new_all_time_ft {
                ft.total_detected_all_time = total;
            }
            ft.recent_users.insert(
                0,
                FirstTimeUser {
                    user_id: raw.user_id.clone(),
                    user_name: raw.user_name.clone(),
                    user_icon_url: raw.user_icon_url.clone(),
                    trigger_reason: reason.to_string(),
                    detected_at_ms: raw.timestamp_ms,
                },
            );
            if ft.recent_users.len() > 100 {
                ft.recent_users.truncate(100);
            }
            Some(ft.clone())
        } else {
            None
        };

        // 特定ワード反応ルールを評価（機能が有効な場合のみ吹き出し色を適用）
        let matched_rule = rules
            .as_deref()
            .and_then(|r| highlight::evaluate_highlight(&raw.message, r));

        let item = CommentItem {
            from_other_channel: false,
            id: raw.id,
            session_id,
            platform: raw.platform,
            user_id: raw.user_id,
            user_name: raw.user_name,
            user_icon_url: raw.user_icon_url,
            user_memo: if flags.user_memo_display_enabled {
                user_meta.memo
            } else {
                String::new()
            },
            is_first_time,
            message: raw.message,
            message_runs: raw.message_runs,
            timestamp_ms: raw.timestamp_ms,
            is_owner: raw.is_owner,
            is_moderator: raw.is_moderator,
            is_member: raw.is_member,
            is_banned,
            is_ng_masked,
            hidden_from_overlay,
            highlight_rule_id: matched_rule.map(|r| r.id.clone()),
            bubble_bg_color: matched_rule.map(|r| r.bg_color.clone()),
            bubble_text_color: matched_rule.map(|r| r.text_color.clone()),
            bubble_border_color: matched_rule.map(|r| r.border_color.clone()),
            event_kind: raw.event_kind,
            amount_display: raw.amount_display,
            event_accent_color: raw.tier_color,
        };

        // コメント表示機能が有効な場合のみ UI ＆ OBS へ反映（NG の OBS 非表示時は OBS へ流さない）
        if flags.comment_display_enabled {
            {
                let mut list = self.recent_comments.write().await;
                list.push_back(item.clone());
                while list.len() > 300 {
                    list.pop_front();
                }
            }
            self.emit(AppEvent::comment_received(item.clone()));
            if flags.obs_overlay_enabled && !item.hidden_from_overlay {
                self.overlay_state.push_comment(item.clone()).await;
            }
        }

        // コメント抽選機能が有効かつ受付中の場合のみ自動収集
        let lottery_updated = if flags.comment_lottery_enabled {
            let mut cl = self.comment_lottery.lock().await;
            if lottery::try_collect_comment_entry(&mut cl, &item) {
                Some(cl.clone())
            } else {
                None
            }
        } else {
            None
        };

        // リアルタイム投票の自動集計
        let poll_updated = if flags.poll_enabled {
            let mut pr = self.poll_runtime.lock().await;
            if pr.try_cast_vote(&item.user_id, is_banned, &item.message) {
                Some(pr.state.clone())
            } else {
                None
            }
        } else {
            None
        };

        // 参加型キューの自動登録・辞退
        let queue_updated = if flags.queue_enabled {
            let mut qr = self.queue_runtime.lock().await;
            if qr.process_comment(
                &item.user_id,
                item.platform,
                &item.user_name,
                &item.user_icon_url,
                is_banned,
                is_first_time,
                &item.message,
                item.timestamp_ms,
            ) {
                Some(qr.state.clone())
            } else {
                None
            }
        } else {
            None
        };

        // 歌枠セットリストのリクエスト自動取り込み（!req / !リクエスト）
        let setlist_updated = {
            let mut sl = self.setlist.lock().await;
            if stage_tools::try_collect_setlist_request(
                &mut sl,
                &item.user_name,
                is_banned,
                &item.message,
                item.timestamp_ms,
            ) {
                Some(sl.clone())
            } else {
                None
            }
        };

        // キュー・セットリストの永続化は DB ロック取得とトランザクションを 1 回にまとめる
        // （MOD スクリプト / OBS 連動による後続の変更を古い状態で上書きしないよう、それらの評価前に書き込む）
        if queue_updated.is_some() || setlist_updated.is_some() {
            let db = self.db.lock().await;
            let _ = db.in_savepoint("comment_stage_state", |db| {
                if let Some(ref q_state) = queue_updated {
                    db.set_queue_state(q_state)?;
                }
                if let Some(ref sl_state) = setlist_updated {
                    db.set_setlist_state(sl_state)?;
                }
                Ok(())
            });
        }

        // 特定ワード反応演出（WordParty）評価
        let media_triggers = if let Some(ref m_rules) = media_rules {
            if !m_rules.is_empty() {
                let allow_multiple = self.media_config.lock().await.allow_multiple_match;
                let mut cd = self.media_cooldown.lock().await;
                cd.evaluate_rules(
                    m_rules,
                    &MediaEvalContext {
                        user_name: &item.user_name,
                        is_banned,
                        is_first_time,
                        message: &item.message,
                        event_kind: item.event_kind,
                        amount_micros: raw.amount_micros,
                        now_ms: item.timestamp_ms,
                        allow_multiple_match: allow_multiple,
                    },
                )
            } else {
                Vec::new()
            }
        } else {
            Vec::new()
        };

        if flags.user_tracking_enabled {
            self.notify_user_commented(&item.user_id, item.platform);
        }

        if let Some(ft_state) = updated_ft_state {
            if flags.obs_overlay_enabled {
                self.overlay_state
                    .update_first_time(ft_state.clone(), flags.first_time_counter_enabled)
                    .await;
            }
            self.emit(AppEvent::first_time_updated(ft_state));
        }

        if let Some(counters) = updated_counters {
            if flags.obs_overlay_enabled {
                self.overlay_state.update_counters(counters.clone()).await;
            }
            self.emit(AppEvent::counters_updated(counters));
        }

        if let Some(cl_state) = lottery_updated {
            self.emit(AppEvent::comment_lottery_updated(cl_state));
        }

        if let Some(m_item) = new_monetization {
            if flags.obs_overlay_enabled {
                self.overlay_state
                    .push_monetization(
                        m_item.clone(),
                        flags.superchat_enabled,
                        MONETIZATION_LIST_LIMIT,
                    )
                    .await;
            }
            self.emit(AppEvent::monetization_added(m_item));
        }

        if let Some(p_state) = poll_updated {
            if flags.obs_overlay_enabled {
                self.overlay_state
                    .update_poll(p_state.clone(), flags.poll_enabled)
                    .await;
            }
            self.emit(AppEvent::poll_updated(p_state));
        }

        if let Some(q_state) = queue_updated {
            if flags.obs_overlay_enabled {
                self.overlay_state
                    .update_queue(q_state.clone(), flags.queue_enabled)
                    .await;
            }
            self.emit(AppEvent::queue_updated(q_state));
        }

        if let Some(sl_state) = setlist_updated {
            if flags.obs_overlay_enabled {
                self.overlay_state.update_setlist(sl_state.clone()).await;
            }
            self.emit(AppEvent::setlist_updated(sl_state));
        }

        for trig in media_triggers {
            if flags.obs_overlay_enabled {
                self.overlay_state.trigger_media(trig.clone());
            }
            self.emit(AppEvent::media_triggered(trig));
        }

        // OBS WebSocket 自動連動ルールの評価（非同期実行）
        self.evaluate_obs_rules_for_comment(&item, raw.amount_micros, is_first_time)
            .await;

        // MOD ロジックスクリプト（.rhai）のイベント評価
        self.evaluate_mod_scripts_for_comment(&item, raw.amount_micros, is_first_time)
            .await;

        // ステージタイマー達成ゲージの自動連動（コメント数 / 初見数）
        if !is_banned {
            let timer_updated = {
                let mut t = self.stage_timer.lock().await;
                let should_inc = t.goal_enabled
                    && (t.goal_auto_link == "comments"
                        || (t.goal_auto_link == "first_time" && is_first_time));
                if should_inc {
                    stage_tools::adjust_goal_value(&mut t, 1);
                    Some(t.clone())
                } else {
                    None
                }
            };
            if let Some(t_state) = timer_updated {
                if flags.obs_overlay_enabled {
                    self.overlay_state.update_stage_timer(t_state.clone()).await;
                }
                self.emit(AppEvent::stage_timer_updated(t_state));
            }
        }

        // チャットミニゲーム（!おみくじ / !ダイス / !じゃんけん）自動判定
        let arcade_updated = {
            let mut arcade = self.stage_arcade.lock().await;
            let mut cd = self.minigame_cooldowns.lock().await;
            if stage_tools::try_process_minigame_comment(
                &mut arcade,
                &mut cd,
                &item.user_id,
                &item.user_name,
                &item.user_icon_url,
                is_banned,
                &item.message,
                item.timestamp_ms,
            )
            .is_some()
            {
                Some(arcade.clone())
            } else {
                None
            }
        };
        if let Some(arcade_state) = arcade_updated {
            if flags.obs_overlay_enabled {
                self.overlay_state
                    .update_stage_arcade(arcade_state.clone())
                    .await;
            }
            self.emit(AppEvent::stage_arcade_updated(arcade_state));
        }

        Ok(())
    }

    /// 新しい配信セッションへ切り替わった際の初見カウンター自動リセット判定
    async fn maybe_auto_reset_first_time_for_session(&self, session_id: &str) {
        if !self.feature_flags.read().await.first_time_counter_enabled {
            return;
        }
        let mut last = self.last_session_id.lock().await;
        if *last != session_id {
            let is_switch = !last.is_empty();
            *last = session_id.to_string();
            drop(last);

            if is_switch {
                let mut ft = self.first_time_state.lock().await;
                if ft.config.auto_reset_on_new_stream {
                    ft.count = 0;
                    ft.recent_users.clear();
                    let snapshot = ft.clone();
                    drop(ft);
                    let enabled = self.feature_flags.read().await.first_time_counter_enabled;
                    self.overlay_state
                        .update_first_time(snapshot.clone(), enabled)
                        .await;
                    self.emit(AppEvent::first_time_updated(snapshot));
                }
            }
        }
    }

    pub async fn save_first_time_config(
        &self,
        config: FirstTimeCounterConfig,
    ) -> Result<FirstTimeCounterState> {
        {
            let db = self.db.lock().await;
            db.set_first_time_config(&config)?;
        }
        let snapshot = {
            let mut ft = self.first_time_state.lock().await;
            ft.config = config;
            ft.clone()
        };
        let enabled = self.feature_flags.read().await.first_time_counter_enabled;
        self.overlay_state
            .update_first_time(snapshot.clone(), enabled)
            .await;
        self.emit(AppEvent::first_time_updated(snapshot.clone()));
        Ok(snapshot)
    }

    pub async fn reset_first_time_session_count(&self) -> Result<FirstTimeCounterState> {
        let snapshot = {
            let mut ft = self.first_time_state.lock().await;
            ft.count = 0;
            ft.recent_users.clear();
            ft.clone()
        };
        let enabled = self.feature_flags.read().await.first_time_counter_enabled;
        self.overlay_state
            .update_first_time(snapshot.clone(), enabled)
            .await;
        self.emit(AppEvent::first_time_updated(snapshot.clone()));
        Ok(snapshot)
    }

    pub async fn reset_first_time_all_history(&self) -> Result<FirstTimeCounterState> {
        {
            let db = self.db.lock().await;
            db.reset_all_first_time_history()?;
        }
        let snapshot = {
            let mut ft = self.first_time_state.lock().await;
            ft.count = 0;
            ft.total_detected_all_time = 0;
            ft.recent_users.clear();
            ft.clone()
        };
        let enabled = self.feature_flags.read().await.first_time_counter_enabled;
        self.overlay_state
            .update_first_time(snapshot.clone(), enabled)
            .await;
        self.emit(AppEvent::first_time_updated(snapshot.clone()));
        Ok(snapshot)
    }

    pub async fn adjust_first_time_count(&self, delta: i64) -> Result<FirstTimeCounterState> {
        let snapshot = {
            let mut ft = self.first_time_state.lock().await;
            let next = (ft.count as i64 + delta).max(0) as u64;
            ft.count = next;
            ft.clone()
        };
        let enabled = self.feature_flags.read().await.first_time_counter_enabled;
        self.overlay_state
            .update_first_time(snapshot.clone(), enabled)
            .await;
        self.emit(AppEvent::first_time_updated(snapshot.clone()));
        Ok(snapshot)
    }

    /// 既存コメント一覧上のユーザーメモも即時更新する
    pub async fn refresh_memo_in_recent_comments(&self, user_id: &str, memo: &str) {
        let show_memo = self.feature_flags.read().await.user_memo_display_enabled;
        let updated = {
            let mut list = self.recent_comments.write().await;
            let mut changed = false;
            for c in list.iter_mut() {
                if c.user_id == user_id {
                    c.user_memo = if show_memo {
                        memo.to_string()
                    } else {
                        String::new()
                    };
                    changed = true;
                }
            }
            if changed {
                Some(list.iter().cloned().collect())
            } else {
                None
            }
        };
        if let Some(comments) = updated {
            self.emit(AppEvent::comments_replaced(comments));
        }
    }

    pub async fn delete_user(&self, user_id: &str, platform: PlatformKind) -> Result<Vec<UserRecord>> {
        let total_ft = {
            let db = self.db.lock().await;
            db.delete_user(user_id, platform)?;
            db.count_all_time_first_timers()?
        };
        self.user_lottery_won_ids.lock().await.remove(user_id);
        let ft_snapshot = {
            let mut ft = self.first_time_state.lock().await;
            ft.total_detected_all_time = total_ft;
            ft.recent_users.retain(|u| u.user_id != user_id);
            ft.clone()
        };
        let ft_enabled = self.feature_flags.read().await.first_time_counter_enabled;
        self.overlay_state
            .update_first_time(ft_snapshot.clone(), ft_enabled)
            .await;
        self.emit(AppEvent::first_time_updated(ft_snapshot));
        self.notify_users_changed();
        self.list_users().await
    }

    pub async fn reset_users(&self, keep_banned: bool) -> Result<Vec<UserRecord>> {
        let total_ft = {
            let db = self.db.lock().await;
            db.reset_users(keep_banned)?;
            db.count_all_time_first_timers()?
        };
        self.user_lottery_won_ids.lock().await.clear();
        let ft_snapshot = {
            let mut ft = self.first_time_state.lock().await;
            ft.total_detected_all_time = total_ft;
            ft.recent_users.clear();
            ft.clone()
        };
        let ft_enabled = self.feature_flags.read().await.first_time_counter_enabled;
        self.overlay_state
            .update_first_time(ft_snapshot.clone(), ft_enabled)
            .await;
        self.emit(AppEvent::first_time_updated(ft_snapshot));
        self.notify_users_changed();
        self.list_users().await
    }

    /// 各機能の ON/OFF 設定を更新・永続化し、OBS サーバー起動停止や受付停止を即時反映する
    pub async fn update_feature_flags(&self, new_flags: FeatureFlags) -> Result<FeatureFlags> {
        {
            let db = self.db.lock().await;
            db.set_feature_flags(&new_flags)?;
        }
        *self.feature_flags.write().await = new_flags.clone();

        // OBS オーバーレイ / LAN サーバーの起動 / 停止を即時反映
        let allow_lan = self.remote_config.read().await.allow_lan_access;
        let mut port_changed_cfg: Option<OverlayConfig> = None;
        if new_flags.obs_overlay_enabled || allow_lan {
            let mut srv_guard = self.overlay_server.lock().await;
            let need_start = srv_guard
                .as_ref()
                .map(|h| !h.is_alive())
                .unwrap_or(true);
            if need_start {
                if let Some(mut old) = srv_guard.take() {
                    old.stop();
                }
                let mut cfg = self.overlay_state.config.read().await.clone();
                let handle = match start_overlay_server_with_retry(
                    cfg.port,
                    allow_lan,
                    Arc::clone(&self.overlay_state),
                )
                .await
                {
                    Ok(h) => h,
                    Err(_) => {
                        start_overlay_server(0, allow_lan, Arc::clone(&self.overlay_state)).await?
                    }
                };
                if handle.port != cfg.port {
                    cfg.port = handle.port;
                    self.overlay_state.update_config(cfg.clone()).await;
                    let db = self.db.lock().await;
                    let _ = db.set_overlay_config(&cfg);
                    port_changed_cfg = Some(cfg);
                }
                self.server_restart_count.fetch_add(1, Ordering::Relaxed);
                self.diag_log.record(
                    "info",
                    "server",
                    "started_by_feature_flags",
                    format!("port={} lan={}", handle.port, allow_lan),
                );
                *srv_guard = Some(handle);
            }
        } else {
            let mut srv_guard = self.overlay_server.lock().await;
            if let Some(ref mut old) = *srv_guard {
                old.stop();
                self.diag_log
                    .record("info", "server", "stopped_by_feature_flags", "ok");
            }
            *srv_guard = None;
        }
        if let Some(updated_cfg) = port_changed_cfg {
            self.emit(AppEvent::overlay_config_updated(updated_cfg));
        }

        // OBS オーバーレイ有効状態を即時反映（OFF 時は接続中の全 OBS WebSocket を即切断・/overlay/* を遮断）
        self.overlay_state
            .set_obs_overlay_enabled(new_flags.obs_overlay_enabled);

        // 投票・参加型キュー・コメント抽選を OFF にしたら進行中の受付も自動停止する
        let poll_snapshot = {
            let mut pr = self.poll_runtime.lock().await;
            let stopped = !new_flags.poll_enabled && pr.state.is_active;
            if stopped {
                pr.stop();
            }
            (pr.state.clone(), stopped)
        };
        if poll_snapshot.1 {
            self.emit(AppEvent::poll_updated(poll_snapshot.0.clone()));
        }

        let queue_snapshot = {
            let mut qr = self.queue_runtime.lock().await;
            let stopped = !new_flags.queue_enabled && qr.state.config.is_accepting;
            if stopped {
                qr.state.config.is_accepting = false;
            }
            (qr.state.clone(), stopped)
        };
        if queue_snapshot.1 {
            {
                let db = self.db.lock().await;
                let _ = db.set_queue_state(&queue_snapshot.0);
            }
            self.emit(AppEvent::queue_updated(queue_snapshot.0.clone()));
        }

        if !new_flags.comment_lottery_enabled {
            let mut cl = self.comment_lottery.lock().await;
            if cl.is_accepting {
                cl.is_accepting = false;
                cl.ended_at_ms = Some(Utc::now().timestamp_millis());
                let updated = cl.clone();
                drop(cl);
                self.emit(AppEvent::comment_lottery_updated(updated));
            }
        }

        // OBS オーバーレイが有効な場合のみ各オーバーレイ状態を最新同期（OFF 時は不要なロック・DB 読込を省略）
        if new_flags.obs_overlay_enabled {
            // ワードカウント OFF 時は OBS オーバーレイ側を非表示、ON 復帰時は最新カウントを再同期
            if new_flags.word_counter_enabled {
                if let Ok(list) = self.list_word_counters().await {
                    self.overlay_state.update_counters(list).await;
                }
            } else {
                self.overlay_state.update_counters(Vec::new()).await;
            }

            // 初見カウンター ON/OFF を OBS オーバーレイへ即時同期
            {
                let ft = self.first_time_state.lock().await.clone();
                self.overlay_state
                    .update_first_time(ft, new_flags.first_time_counter_enabled)
                    .await;
            }

            // スパチャ・投票・ピックアップ・参加型キュー・メディア演出の ON/OFF も OBS へ即時同期
            let m_list = if new_flags.superchat_enabled {
                let db = self.db.lock().await;
                db.list_monetization_events(150).unwrap_or_default()
            } else {
                Vec::new()
            };
            self.overlay_state
                .update_monetization(m_list, new_flags.superchat_enabled)
                .await;

            self.overlay_state
                .update_poll(poll_snapshot.0, new_flags.poll_enabled)
                .await;

            let picked_snapshot = self.picked_comment.lock().await.clone();
            self.overlay_state
                .update_picked_comment(picked_snapshot, new_flags.pickup_enabled)
                .await;

            self.overlay_state
                .update_queue(queue_snapshot.0, new_flags.queue_enabled)
                .await;

            let media_cfg = self.media_config.lock().await.clone();
            self.overlay_state
                .update_media_config(media_cfg, new_flags.media_reaction_enabled)
                .await;
            if !new_flags.media_reaction_enabled {
                self.overlay_state.clear_media();
            }
        }

        self.emit(AppEvent::feature_flags_updated(new_flags.clone()));
        Ok(new_flags)
    }

    pub async fn list_active_connections(&self) -> Vec<ActiveStreamConnection> {
        let mut list = Vec::new();
        let primary = self.connection_state.read().await.clone();
        if matches!(
            primary.status,
            ConnectionStatus::Connected
                | ConnectionStatus::Connecting
                | ConnectionStatus::Reconnecting
        ) && !primary.stream_id.is_empty()
        {
            let primary_is_other = self
                .active_provider
                .lock()
                .await
                .as_ref()
                .is_some_and(|p| p.is_other_channel);
            list.push(ActiveStreamConnection {
                is_other_channel: primary_is_other,
                connection_id: make_connection_id(primary.platform, &primary.stream_id),
                status: primary.status,
                platform: primary.platform,
                mode: primary.mode,
                stream_title: primary.stream_title,
                stream_id: primary.stream_id,
                can_post_chat: primary.can_post_chat,
                reconnect_attempt: primary.reconnect_attempt,
                error_message: primary.error_message,
                connected_at_ms: 0,
            });
        }
        let mut extras: Vec<ActiveStreamConnection> = self
            .extra_providers
            .lock()
            .await
            .values()
            .map(|s| s.info.clone())
            .collect();
        extras.sort_by_key(|a| a.connected_at_ms);
        list.extend(extras);
        list
    }

    async fn emit_active_connections(&self) {
        let list = self.list_active_connections().await;
        let any_postable = list.iter().any(|c| c.can_post_chat);
        {
            let mut st = self.connection_state.write().await;
            if st.can_post_chat != any_postable {
                st.can_post_chat = any_postable;
                let dto = st.clone();
                drop(st);
                self.emit(AppEvent::connection_changed(dto));
            }
        }
        self.emit(AppEvent::active_connections_updated(list));
    }

    pub async fn disconnect_current(&self) {
        self.connection_gen.fetch_add(1, Ordering::AcqRel);
        self.extra_slot_gen.fetch_add(1, Ordering::AcqRel);
        if let Some(prev) = self.active_provider.lock().await.take() {
            prev.stop();
        }
        {
            let mut extras = self.extra_providers.lock().await;
            for (_, slot) in extras.drain() {
                slot.provider.stop();
            }
        }
        let mut st = self.connection_state.write().await;
        st.status = ConnectionStatus::Disconnected;
        st.error_message = None;
        st.can_post_chat = false;
        let dto = st.clone();
        drop(st);
        self.emit(AppEvent::connection_changed(dto));
        self.emit(AppEvent::active_connections_updated(Vec::new()));
    }

    pub async fn connect_youtube(&self, input: &str, mode: ConnectionMode) -> Result<ConnectionStateDto> {
        if mode == ConnectionMode::TwitchIrc {
            return self.connect_twitch(input).await;
        }
        if mode == ConnectionMode::NiconicoLive {
            return self.connect_niconico(input).await;
        }
        if matches!(
            mode,
            ConnectionMode::TwitCastingPublic | ConnectionMode::TwitCastingApi
        ) {
            return self.connect_twitcasting(input, mode).await;
        }
        let resolved = youtube::resolve_youtube_live_target(input).await?;
        let video_id = resolved.video_id.clone();
        self.disconnect_current().await;
        let my_gen = self.connection_gen.fetch_add(1, Ordering::AcqRel) + 1;

        {
            let mut st = self.connection_state.write().await;
            st.status = ConnectionStatus::Connecting;
            st.platform = PlatformKind::YouTube;
            st.mode = mode;
            st.stream_id = video_id.clone();
            st.error_message = None;
            st.reconnect_attempt = 0;
            let dto = st.clone();
            drop(st);
            self.emit(AppEvent::connection_changed(dto));
        }

        let runtime_ev = self.event_tx.clone();
        let on_error = move |msg: String| {
            let _ = runtime_ev.send(AppEvent::system_notice("error", msg));
        };

        let on_status = move |status: ConnectionStatus, attempt: u32, err_msg: Option<String>| {
            if let Ok(rt) = get_runtime() {
                tokio::spawn(async move {
                    if rt.connection_gen.load(Ordering::Acquire) != my_gen {
                        return;
                    }
                    let dto = {
                        let mut st = rt.connection_state.write().await;
                        if rt.connection_gen.load(Ordering::Acquire) != my_gen {
                            return;
                        }
                        if st.status == ConnectionStatus::Disconnected
                            && status == ConnectionStatus::Reconnecting
                        {
                            return;
                        }
                        st.status = status;
                        st.reconnect_attempt = attempt;
                        st.error_message = err_msg.clone();
                        st.clone()
                    };
                    rt.emit(AppEvent::connection_changed(dto));
                    if status == ConnectionStatus::Connected && attempt == 0 {
                        rt.emit(AppEvent::system_notice(
                            "success",
                            "YouTube チャットへの自動再接続が完了しました",
                        ));
                    }
                });
            }
        };

        let (scoped_tx, scope_decision) = self.channel_scoped_comment_tx();
        let conn_res = match mode {
            ConnectionMode::YouTubeDataApi => {
                youtube::connect_youtube_data_api(
                    &video_id,
                    Arc::clone(&self.db),
                    scoped_tx,
                    on_error,
                    on_status,
                )
                .await
            }
            _ => {
                youtube::connect_youtube_innertube(
                    &video_id,
                    Arc::clone(&self.db),
                    scoped_tx,
                    on_error,
                    on_status,
                )
                .await
            }
        };

        match conn_res {
            Ok(mut conn) => {
                let primary_is_other = self.apply_channel_scope(&mut conn, scope_decision).await;
                // 接続待機中に切断または別接続が割り込んだ場合は即停止してリークを防止
                if self.connection_gen.load(Ordering::Acquire) != my_gen {
                    conn.stop();
                    return Err(anyhow!("配信接続がキャンセルされました"));
                }
                let now_ms = Utc::now().timestamp_millis();
                let session_id = {
                    let db = self.db.lock().await;
                    let sid = db.get_or_create_session(
                        PlatformKind::YouTube,
                        &conn.stream_id,
                        &conn.stream_title,
                        now_ms,
                    )?;
                    let hist = ConnectionHistoryItem {
                        id: format!("yt:{}", conn.stream_id),
                        platform: PlatformKind::YouTube,
                        stream_id: conn.stream_id.clone(),
                        input_url: input.trim().to_string(),
                        stream_title: conn.stream_title.clone(),
                        mode,
                        last_connected_ms: now_ms,
                        is_favorite: false,
                    };
                    let _ = db.upsert_connection_history(&hist);
                    sid
                };
                let dto = ConnectionStateDto {
                    status: ConnectionStatus::Connected,
                    platform: PlatformKind::YouTube,
                    mode,
                    stream_title: conn.stream_title.clone(),
                    stream_id: conn.stream_id.clone(),
                    session_id,
                    error_message: None,
                    can_post_chat: conn.can_post_chat,
                    reconnect_attempt: 0,
                };
                {
                    let mut guard = self.active_provider.lock().await;
                    if self.connection_gen.load(Ordering::Acquire) != my_gen {
                        conn.stop();
                        return Err(anyhow!("配信接続がキャンセルされました"));
                    }
                    if let Some(prev) = guard.replace(conn) {
                        prev.stop();
                    }
                }
                *self.connection_state.write().await = dto.clone();
                if !primary_is_other {
                    self.maybe_auto_reset_first_time_for_session(&dto.session_id)
                        .await;
                }
                self.emit(AppEvent::connection_changed(dto.clone()));
                self.emit_active_connections().await;
                self.emit(AppEvent::connection_history_updated());
                self.notify_users_changed();
                Ok(dto)
            }
            Err(e) => {
                if self.connection_gen.load(Ordering::Acquire) == my_gen {
                    let dto = ConnectionStateDto {
                        status: ConnectionStatus::Error,
                        platform: PlatformKind::YouTube,
                        mode,
                        stream_title: String::new(),
                        stream_id: video_id,
                        session_id: String::new(),
                        error_message: Some(e.to_string()),
                        can_post_chat: false,
                        reconnect_attempt: 0,
                    };
                    *self.connection_state.write().await = dto.clone();
                    self.emit(AppEvent::connection_changed(dto));
                }
                Err(e)
            }
        }
    }

    pub async fn connect_twitch(&self, input: &str) -> Result<ConnectionStateDto> {
        let channel = crate::platform::extract_twitch_channel(input)?;
        self.disconnect_current().await;
        let my_gen = self.connection_gen.fetch_add(1, Ordering::AcqRel) + 1;

        {
            let mut st = self.connection_state.write().await;
            st.status = ConnectionStatus::Connecting;
            st.platform = PlatformKind::Twitch;
            st.mode = ConnectionMode::TwitchIrc;
            st.stream_id = channel.clone();
            st.stream_title = format!("Twitch: #{channel}");
            st.error_message = None;
            st.reconnect_attempt = 0;
            let dto = st.clone();
            drop(st);
            self.emit(AppEvent::connection_changed(dto));
        }

        let runtime_ev = self.event_tx.clone();
        let on_error = move |msg: String| {
            let _ = runtime_ev.send(AppEvent::system_notice("error", msg));
        };

        let on_status = move |status: ConnectionStatus, attempt: u32, err_msg: Option<String>| {
            if let Ok(rt) = get_runtime() {
                tokio::spawn(async move {
                    if rt.connection_gen.load(Ordering::Acquire) != my_gen {
                        return;
                    }
                    let dto = {
                        let mut st = rt.connection_state.write().await;
                        if rt.connection_gen.load(Ordering::Acquire) != my_gen {
                            return;
                        }
                        if st.status == ConnectionStatus::Disconnected
                            && status == ConnectionStatus::Reconnecting
                        {
                            return;
                        }
                        st.status = status;
                        st.reconnect_attempt = attempt;
                        st.error_message = err_msg.clone();
                        st.clone()
                    };
                    rt.emit(AppEvent::connection_changed(dto));
                    if status == ConnectionStatus::Connected && attempt == 0 {
                        rt.emit(AppEvent::system_notice(
                            "success",
                            "Twitch チャットへの自動再接続が完了しました",
                        ));
                    }
                });
            }
        };

        let (scoped_tx, scope_decision) = self.channel_scoped_comment_tx();
        match twitch::connect_twitch_irc(&channel, scoped_tx, on_error, on_status)
            .await
        {
            Ok(mut conn) => {
                let primary_is_other = self.apply_channel_scope(&mut conn, scope_decision).await;
                if self.connection_gen.load(Ordering::Acquire) != my_gen {
                    conn.stop();
                    return Err(anyhow!("配信接続がキャンセルされました"));
                }
                let now_ms = Utc::now().timestamp_millis();
                let session_id = {
                    let db = self.db.lock().await;
                    let sid = db.get_or_create_session(
                        PlatformKind::Twitch,
                        &conn.stream_id,
                        &conn.stream_title,
                        now_ms,
                    )?;
                    let hist = ConnectionHistoryItem {
                        id: format!("tw:{}", conn.stream_id),
                        platform: PlatformKind::Twitch,
                        stream_id: conn.stream_id.clone(),
                        input_url: input.trim().to_string(),
                        stream_title: conn.stream_title.clone(),
                        mode: ConnectionMode::TwitchIrc,
                        last_connected_ms: now_ms,
                        is_favorite: false,
                    };
                    let _ = db.upsert_connection_history(&hist);
                    sid
                };
                let dto = ConnectionStateDto {
                    status: ConnectionStatus::Connected,
                    platform: PlatformKind::Twitch,
                    mode: ConnectionMode::TwitchIrc,
                    stream_title: conn.stream_title.clone(),
                    stream_id: conn.stream_id.clone(),
                    session_id,
                    error_message: None,
                    can_post_chat: conn.can_post_chat,
                    reconnect_attempt: 0,
                };
                {
                    let mut guard = self.active_provider.lock().await;
                    if self.connection_gen.load(Ordering::Acquire) != my_gen {
                        conn.stop();
                        return Err(anyhow!("配信接続がキャンセルされました"));
                    }
                    if let Some(prev) = guard.replace(conn) {
                        prev.stop();
                    }
                }
                *self.connection_state.write().await = dto.clone();
                if !primary_is_other {
                    self.maybe_auto_reset_first_time_for_session(&dto.session_id)
                        .await;
                }
                self.emit(AppEvent::connection_changed(dto.clone()));
                self.emit_active_connections().await;
                self.emit(AppEvent::connection_history_updated());
                self.notify_users_changed();
                Ok(dto)
            }
            Err(e) => {
                if self.connection_gen.load(Ordering::Acquire) == my_gen {
                    let dto = ConnectionStateDto {
                        status: ConnectionStatus::Error,
                        platform: PlatformKind::Twitch,
                        mode: ConnectionMode::TwitchIrc,
                        stream_title: String::new(),
                        stream_id: channel,
                        session_id: String::new(),
                        error_message: Some(e.to_string()),
                        can_post_chat: false,
                        reconnect_attempt: 0,
                    };
                    *self.connection_state.write().await = dto.clone();
                    self.emit(AppEvent::connection_changed(dto));
                }
                Err(e)
            }
        }
    }

    pub async fn connect_niconico(&self, input: &str) -> Result<ConnectionStateDto> {
        let live_id = crate::platform::extract_niconico_live_id(input)?;
        self.disconnect_current().await;
        let my_gen = self.connection_gen.fetch_add(1, Ordering::AcqRel) + 1;

        {
            let mut st = self.connection_state.write().await;
            st.status = ConnectionStatus::Connecting;
            st.platform = PlatformKind::Niconico;
            st.mode = ConnectionMode::NiconicoLive;
            st.stream_id = live_id.clone();
            st.stream_title = format!("ニコニコ生放送: {live_id}");
            st.error_message = None;
            st.reconnect_attempt = 0;
            let dto = st.clone();
            drop(st);
            self.emit(AppEvent::connection_changed(dto));
        }

        let runtime_ev = self.event_tx.clone();
        let on_error = move |msg: String| {
            let _ = runtime_ev.send(AppEvent::system_notice("error", msg));
        };

        let on_status = move |status: ConnectionStatus, attempt: u32, err_msg: Option<String>| {
            if let Ok(rt) = get_runtime() {
                tokio::spawn(async move {
                    if rt.connection_gen.load(Ordering::Acquire) != my_gen {
                        return;
                    }
                    let dto = {
                        let mut st = rt.connection_state.write().await;
                        if rt.connection_gen.load(Ordering::Acquire) != my_gen {
                            return;
                        }
                        if st.status == ConnectionStatus::Disconnected
                            && status == ConnectionStatus::Reconnecting
                        {
                            return;
                        }
                        st.status = status;
                        st.reconnect_attempt = attempt;
                        st.error_message = err_msg.clone();
                        st.clone()
                    };
                    rt.emit(AppEvent::connection_changed(dto));
                    if status == ConnectionStatus::Connected && attempt == 0 {
                        rt.emit(AppEvent::system_notice(
                            "success",
                            "ニコニコ生放送への自動再接続が完了しました",
                        ));
                    }
                });
            }
        };

        let (scoped_tx, scope_decision) = self.channel_scoped_comment_tx();
        match niconico::connect_niconico_live(&live_id, scoped_tx, on_error, on_status)
            .await
        {
            Ok(mut conn) => {
                let primary_is_other = self.apply_channel_scope(&mut conn, scope_decision).await;
                if self.connection_gen.load(Ordering::Acquire) != my_gen {
                    conn.stop();
                    return Err(anyhow!("配信接続がキャンセルされました"));
                }
                let now_ms = Utc::now().timestamp_millis();
                let session_id = {
                    let db = self.db.lock().await;
                    let sid = db.get_or_create_session(
                        PlatformKind::Niconico,
                        &conn.stream_id,
                        &conn.stream_title,
                        now_ms,
                    )?;
                    let hist = ConnectionHistoryItem {
                        id: format!("nico:{}", conn.stream_id),
                        platform: PlatformKind::Niconico,
                        stream_id: conn.stream_id.clone(),
                        input_url: input.trim().to_string(),
                        stream_title: conn.stream_title.clone(),
                        mode: ConnectionMode::NiconicoLive,
                        last_connected_ms: now_ms,
                        is_favorite: false,
                    };
                    let _ = db.upsert_connection_history(&hist);
                    sid
                };
                let dto = ConnectionStateDto {
                    status: ConnectionStatus::Connected,
                    platform: PlatformKind::Niconico,
                    mode: ConnectionMode::NiconicoLive,
                    stream_title: conn.stream_title.clone(),
                    stream_id: conn.stream_id.clone(),
                    session_id,
                    error_message: None,
                    can_post_chat: conn.can_post_chat,
                    reconnect_attempt: 0,
                };
                {
                    let mut guard = self.active_provider.lock().await;
                    if self.connection_gen.load(Ordering::Acquire) != my_gen {
                        conn.stop();
                        return Err(anyhow!("配信接続がキャンセルされました"));
                    }
                    if let Some(prev) = guard.replace(conn) {
                        prev.stop();
                    }
                }
                *self.connection_state.write().await = dto.clone();
                if !primary_is_other {
                    self.maybe_auto_reset_first_time_for_session(&dto.session_id)
                        .await;
                }
                self.emit(AppEvent::connection_changed(dto.clone()));
                self.emit_active_connections().await;
                self.emit(AppEvent::connection_history_updated());
                self.notify_users_changed();
                Ok(dto)
            }
            Err(e) => {
                if self.connection_gen.load(Ordering::Acquire) == my_gen {
                    let dto = ConnectionStateDto {
                        status: ConnectionStatus::Error,
                        platform: PlatformKind::Niconico,
                        mode: ConnectionMode::NiconicoLive,
                        stream_title: String::new(),
                        stream_id: live_id,
                        session_id: String::new(),
                        error_message: Some(e.to_string()),
                        can_post_chat: false,
                        reconnect_attempt: 0,
                    };
                    *self.connection_state.write().await = dto.clone();
                    self.emit(AppEvent::connection_changed(dto));
                }
                Err(e)
            }
        }
    }

    pub async fn connect_twitcasting(
        &self,
        input: &str,
        mode: ConnectionMode,
    ) -> Result<ConnectionStateDto> {
        let target = crate::platform::extract_twitcasting_target(input)?;
        let effective_mode = if mode == ConnectionMode::TwitCastingApi {
            ConnectionMode::TwitCastingApi
        } else {
            ConnectionMode::TwitCastingPublic
        };
        self.disconnect_current().await;
        let my_gen = self.connection_gen.fetch_add(1, Ordering::AcqRel) + 1;

        {
            let mut st = self.connection_state.write().await;
            st.status = ConnectionStatus::Connecting;
            st.platform = PlatformKind::TwitCasting;
            st.mode = effective_mode;
            st.stream_id = target.user_id.clone();
            st.stream_title = format!("ツイキャス: {}", target.user_id);
            st.error_message = None;
            st.reconnect_attempt = 0;
            let dto = st.clone();
            drop(st);
            self.emit(AppEvent::connection_changed(dto));
        }

        let runtime_ev = self.event_tx.clone();
        let on_error = move |msg: String| {
            let _ = runtime_ev.send(AppEvent::system_notice("error", msg));
        };

        let on_status = move |status: ConnectionStatus, attempt: u32, err_msg: Option<String>| {
            if let Ok(rt) = get_runtime() {
                tokio::spawn(async move {
                    if rt.connection_gen.load(Ordering::Acquire) != my_gen {
                        return;
                    }
                    let dto = {
                        let mut st = rt.connection_state.write().await;
                        if rt.connection_gen.load(Ordering::Acquire) != my_gen {
                            return;
                        }
                        if st.status == ConnectionStatus::Disconnected
                            && status == ConnectionStatus::Reconnecting
                        {
                            return;
                        }
                        st.status = status;
                        st.reconnect_attempt = attempt;
                        st.error_message = err_msg.clone();
                        st.clone()
                    };
                    rt.emit(AppEvent::connection_changed(dto));
                    if status == ConnectionStatus::Connected && attempt == 0 {
                        rt.emit(AppEvent::system_notice(
                            "success",
                            "ツイキャスへの自動再接続が完了しました",
                        ));
                    }
                });
            }
        };

        let (scoped_tx, scope_decision) = self.channel_scoped_comment_tx();
        let conn_res = match effective_mode {
            ConnectionMode::TwitCastingApi => {
                twitcasting::connect_twitcasting_api(
                    input,
                    Arc::clone(&self.db),
                    scoped_tx,
                    on_error,
                    on_status,
                )
                .await
            }
            _ => {
                twitcasting::connect_twitcasting_public(
                    input,
                    scoped_tx,
                    on_error,
                    on_status,
                )
                .await
            }
        };

        match conn_res {
            Ok(mut conn) => {
                let primary_is_other = self.apply_channel_scope(&mut conn, scope_decision).await;
                if self.connection_gen.load(Ordering::Acquire) != my_gen {
                    conn.stop();
                    return Err(anyhow!("配信接続がキャンセルされました"));
                }
                let now_ms = Utc::now().timestamp_millis();
                let session_id = {
                    let db = self.db.lock().await;
                    let sid = db.get_or_create_session(
                        PlatformKind::TwitCasting,
                        &conn.stream_id,
                        &conn.stream_title,
                        now_ms,
                    )?;
                    let hist = ConnectionHistoryItem {
                        id: format!("tc:{}", target.user_id),
                        platform: PlatformKind::TwitCasting,
                        stream_id: target.user_id.clone(),
                        input_url: input.trim().to_string(),
                        stream_title: conn.stream_title.clone(),
                        mode: effective_mode,
                        last_connected_ms: now_ms,
                        is_favorite: false,
                    };
                    let _ = db.upsert_connection_history(&hist);
                    sid
                };
                let dto = ConnectionStateDto {
                    status: ConnectionStatus::Connected,
                    platform: PlatformKind::TwitCasting,
                    mode: effective_mode,
                    stream_title: conn.stream_title.clone(),
                    stream_id: conn.stream_id.clone(),
                    session_id,
                    error_message: None,
                    can_post_chat: conn.can_post_chat,
                    reconnect_attempt: 0,
                };
                {
                    let mut guard = self.active_provider.lock().await;
                    if self.connection_gen.load(Ordering::Acquire) != my_gen {
                        conn.stop();
                        return Err(anyhow!("配信接続がキャンセルされました"));
                    }
                    if let Some(prev) = guard.replace(conn) {
                        prev.stop();
                    }
                }
                *self.connection_state.write().await = dto.clone();
                if !primary_is_other {
                    self.maybe_auto_reset_first_time_for_session(&dto.session_id)
                        .await;
                }
                self.emit(AppEvent::connection_changed(dto.clone()));
                self.emit_active_connections().await;
                self.emit(AppEvent::connection_history_updated());
                self.notify_users_changed();
                Ok(dto)
            }
            Err(e) => {
                if self.connection_gen.load(Ordering::Acquire) == my_gen {
                    let dto = ConnectionStateDto {
                        status: ConnectionStatus::Error,
                        platform: PlatformKind::TwitCasting,
                        mode: effective_mode,
                        stream_title: String::new(),
                        stream_id: target.user_id,
                        session_id: String::new(),
                        error_message: Some(e.to_string()),
                        can_post_chat: false,
                        reconnect_attempt: 0,
                    };
                    *self.connection_state.write().await = dto.clone();
                    self.emit(AppEvent::connection_changed(dto));
                }
                Err(e)
            }
        }
    }

    pub async fn get_twitcasting_auth_status(&self) -> Result<TwitCastingAuthStatus> {
        let db = self.db.lock().await;
        Ok(TwitCastingAuthStatus {
            has_access_token: db.get_twitcasting_access_token()?.is_some(),
        })
    }

    pub async fn save_twitcasting_access_token(
        &self,
        access_token: Option<String>,
    ) -> Result<TwitCastingAuthStatus> {
        let db = self.db.lock().await;
        db.set_twitcasting_access_token(access_token.as_deref())?;
        Ok(TwitCastingAuthStatus {
            has_access_token: db.get_twitcasting_access_token()?.is_some(),
        })
    }

    pub async fn connect_demo(&self, session_name: &str, auto_generate: bool) -> Result<ConnectionStateDto> {
        self.disconnect_current().await;
        let my_gen = self.connection_gen.fetch_add(1, Ordering::AcqRel) + 1;
        let stream_id = if session_name.trim().is_empty() {
            format!("demo-{}", Utc::now().format("%Y%m%d-%H%M%S"))
        } else {
            session_name.trim().to_string()
        };

        let conn = demo::connect_demo(&stream_id, auto_generate, self.comment_tx.clone());
        let now_ms = Utc::now().timestamp_millis();
        let session_id = {
            let db = self.db.lock().await;
            db.get_or_create_session(PlatformKind::Demo, &conn.stream_id, &conn.stream_title, now_ms)?
        };

        let dto = ConnectionStateDto {
            status: ConnectionStatus::Connected,
            platform: PlatformKind::Demo,
            mode: ConnectionMode::Demo,
            stream_title: conn.stream_title.clone(),
            stream_id: conn.stream_id.clone(),
            session_id,
            error_message: None,
            can_post_chat: true,
            reconnect_attempt: 0,
        };
        {
            let mut guard = self.active_provider.lock().await;
            if self.connection_gen.load(Ordering::Acquire) != my_gen {
                conn.stop();
                return Err(anyhow!("デモ接続がキャンセルされました"));
            }
            if let Some(prev) = guard.replace(conn) {
                prev.stop();
            }
        }
        *self.connection_state.write().await = dto.clone();
        self.maybe_auto_reset_first_time_for_session(&dto.session_id)
            .await;
        self.emit(AppEvent::connection_changed(dto.clone()));
        self.emit_active_connections().await;
        self.notify_users_changed();
        Ok(dto)
    }

    /// 既存接続を維持したまま追加の配信チャットへ同時接続する（マルチストリーマー向け）
    pub async fn add_stream_connection(
        &self,
        input: &str,
        selected_mode: ConnectionMode,
    ) -> Result<Vec<ActiveStreamConnection>> {
        let trimmed = input.trim();
        if trimmed.is_empty() {
            return Err(anyhow!("追加接続する配信URL・ID・チャンネル名を入力してください"));
        }

        let effective_mode = resolve_multistream_mode(trimmed, selected_mode);

        // まだ 1 件も接続していない場合は通常のプライマリ接続として開始
        let has_primary = {
            let st = self.connection_state.read().await;
            matches!(
                st.status,
                ConnectionStatus::Connected | ConnectionStatus::Reconnecting
            ) && !st.stream_id.is_empty()
        };
        if !has_primary {
            match effective_mode {
                ConnectionMode::TwitchIrc => {
                    self.connect_twitch(trimmed).await?;
                }
                ConnectionMode::NiconicoLive => {
                    self.connect_niconico(trimmed).await?;
                }
                ConnectionMode::TwitCastingPublic | ConnectionMode::TwitCastingApi => {
                    self.connect_twitcasting(trimmed, effective_mode).await?;
                }
                ConnectionMode::Demo => {
                    self.connect_demo(trimmed, true).await?;
                }
                ConnectionMode::YouTubeInnerTube | ConnectionMode::YouTubeDataApi => {
                    self.connect_youtube(trimmed, effective_mode).await?;
                }
            }
            return Ok(self.list_active_connections().await);
        }

        let current_list = self.list_active_connections().await;
        if current_list.len() >= MAX_SIMULTANEOUS_STREAMS {
            return Err(anyhow!(
                "同時接続は最大 {MAX_SIMULTANEOUS_STREAMS} 配信までです。不要な接続を切断してから追加してください。"
            ));
        }

        let slot_gen = self.extra_slot_gen.fetch_add(1, Ordering::AcqRel) + 1;
        let runtime_ev = self.event_tx.clone();
        let on_error = move |msg: String| {
            let _ = runtime_ev.send(AppEvent::system_notice("error", msg));
        };

        // 接続先を事前解決して重複接続を防止
        let (target_platform, target_stream_id) = match effective_mode {
            ConnectionMode::TwitchIrc => (
                PlatformKind::Twitch,
                crate::platform::extract_twitch_channel(trimmed)?,
            ),
            ConnectionMode::NiconicoLive => (
                PlatformKind::Niconico,
                crate::platform::extract_niconico_live_id(trimmed)?,
            ),
            ConnectionMode::TwitCastingPublic | ConnectionMode::TwitCastingApi => {
                let t = crate::platform::extract_twitcasting_target(trimmed)?;
                (
                    PlatformKind::TwitCasting,
                    t.movie_id.unwrap_or(t.user_id),
                )
            }
            ConnectionMode::Demo => (PlatformKind::Demo, trimmed.to_string()),
            ConnectionMode::YouTubeInnerTube | ConnectionMode::YouTubeDataApi => {
                let resolved = youtube::resolve_youtube_live_target(trimmed).await?;
                (PlatformKind::YouTube, resolved.video_id)
            }
        };

        let expected_conn_id = make_connection_id(target_platform, &target_stream_id);
        if current_list.iter().any(|c| c.connection_id == expected_conn_id) {
            return Err(anyhow!("この配信はすでに同時接続中です"));
        }

        let conn_id_for_cb = expected_conn_id.clone();
        let on_status = move |status: ConnectionStatus, attempt: u32, err_msg: Option<String>| {
            if let Ok(rt) = get_runtime() {
                let cid = conn_id_for_cb.clone();
                tokio::spawn(async move {
                    let changed = {
                        let mut extras = rt.extra_providers.lock().await;
                        if let Some(slot) = extras.get_mut(&cid) {
                            if slot.slot_gen != slot_gen {
                                false
                            } else {
                                slot.info.status = status;
                                slot.info.reconnect_attempt = attempt;
                                slot.info.error_message = err_msg;
                                true
                            }
                        } else {
                            false
                        }
                    };
                    if changed {
                        rt.emit_active_connections().await;
                    }
                });
            }
        };

        let (scoped_tx, scope_decision) = self.channel_scoped_comment_tx();
        let mut conn = match effective_mode {
            ConnectionMode::TwitchIrc => {
                twitch::connect_twitch_irc(
                    &target_stream_id,
                    scoped_tx,
                    on_error,
                    on_status,
                )
                .await?
            }
            ConnectionMode::NiconicoLive => {
                niconico::connect_niconico_live(
                    &target_stream_id,
                    scoped_tx,
                    on_error,
                    on_status,
                )
                .await?
            }
            ConnectionMode::TwitCastingPublic => {
                twitcasting::connect_twitcasting_public(
                    trimmed,
                    scoped_tx,
                    on_error,
                    on_status,
                )
                .await?
            }
            ConnectionMode::TwitCastingApi => {
                twitcasting::connect_twitcasting_api(
                    trimmed,
                    Arc::clone(&self.db),
                    scoped_tx,
                    on_error,
                    on_status,
                )
                .await?
            }
            ConnectionMode::Demo => {
                demo::connect_demo(&target_stream_id, true, scoped_tx)
            }
            ConnectionMode::YouTubeDataApi => {
                youtube::connect_youtube_data_api(
                    &target_stream_id,
                    Arc::clone(&self.db),
                    scoped_tx,
                    on_error,
                    on_status,
                )
                .await?
            }
            ConnectionMode::YouTubeInnerTube => {
                youtube::connect_youtube_innertube(
                    &target_stream_id,
                    Arc::clone(&self.db),
                    scoped_tx,
                    on_error,
                    on_status,
                )
                .await?
            }
        };

        self.apply_channel_scope(&mut conn, scope_decision).await;

        let actual_conn_id = make_connection_id(conn.platform, &conn.stream_id);
        let now_ms = Utc::now().timestamp_millis();

        // 接続履歴へも記録
        {
            let db = self.db.lock().await;
            let hist_id = format!("{}:{}", conn.platform.as_str(), conn.stream_id);
            let hist = ConnectionHistoryItem {
                id: hist_id,
                platform: conn.platform,
                stream_id: conn.stream_id.clone(),
                input_url: trimmed.to_string(),
                stream_title: conn.stream_title.clone(),
                mode: effective_mode,
                last_connected_ms: now_ms,
                is_favorite: false,
            };
            let _ = db.upsert_connection_history(&hist);
        }

        let info = ActiveStreamConnection {
            is_other_channel: conn.is_other_channel,
            connection_id: actual_conn_id.clone(),
            status: ConnectionStatus::Connected,
            platform: conn.platform,
            mode: effective_mode,
            stream_title: conn.stream_title.clone(),
            stream_id: conn.stream_id.clone(),
            can_post_chat: conn.can_post_chat,
            reconnect_attempt: 0,
            error_message: None,
            connected_at_ms: now_ms,
        };

        {
            let mut extras = self.extra_providers.lock().await;
            if let Some(prev) = extras.insert(
                actual_conn_id,
                ExtraProviderSlot {
                    provider: conn,
                    info,
                    slot_gen,
                },
            ) {
                prev.provider.stop();
            }
        }

        self.emit(AppEvent::connection_history_updated());
        self.emit_active_connections().await;
        Ok(self.list_active_connections().await)
    }

    /// 同時接続中の特定の 1 配信だけを切断する（プライマリ切断時は残存ストリームを自動昇格）
    pub async fn disconnect_stream_by_id(
        &self,
        connection_id: &str,
    ) -> Result<Vec<ActiveStreamConnection>> {
        // 1. 追加スロットに含まれている場合はそれだけ停止
        let removed_extra = {
            let mut extras = self.extra_providers.lock().await;
            extras.remove(connection_id)
        };
        if let Some(slot) = removed_extra {
            slot.provider.stop();
            self.emit_active_connections().await;
            return Ok(self.list_active_connections().await);
        }

        // 2. プライマリ接続と一致する場合は停止し、残りの追加スロットがあれば最古を昇格
        let primary_matches = {
            let st = self.connection_state.read().await;
            !st.stream_id.is_empty()
                && make_connection_id(st.platform, &st.stream_id) == connection_id
        };
        if primary_matches {
            self.connection_gen.fetch_add(1, Ordering::AcqRel);
            if let Some(prev) = self.active_provider.lock().await.take() {
                prev.stop();
            }

            let promoted = {
                let mut extras = self.extra_providers.lock().await;
                let oldest_key = extras
                    .iter()
                    .min_by_key(|(_, s)| s.info.connected_at_ms)
                    .map(|(k, _)| k.clone());
                oldest_key.and_then(|k| extras.remove(&k))
            };

            if let Some(slot) = promoted {
                let session_id = self.connection_state.read().await.session_id.clone();
                let dto = ConnectionStateDto {
                    status: slot.info.status,
                    platform: slot.info.platform,
                    mode: slot.info.mode,
                    stream_title: slot.info.stream_title,
                    stream_id: slot.info.stream_id,
                    session_id,
                    error_message: slot.info.error_message,
                    can_post_chat: slot.info.can_post_chat,
                    reconnect_attempt: slot.info.reconnect_attempt,
                };
                *self.active_provider.lock().await = Some(slot.provider);
                *self.connection_state.write().await = dto.clone();
                self.emit(AppEvent::connection_changed(dto));
                self.emit_active_connections().await;
            } else {
                let mut st = self.connection_state.write().await;
                st.status = ConnectionStatus::Disconnected;
                st.error_message = None;
                st.can_post_chat = false;
                let dto = st.clone();
                drop(st);
                self.emit(AppEvent::connection_changed(dto));
                self.emit(AppEvent::active_connections_updated(Vec::new()));
            }
        }

        Ok(self.list_active_connections().await)
    }

    /// 配信チャットへコメントを投稿する（YouTube Data API v3 / ツイキャス公式 API v2 / デモモード）
    pub async fn post_chat_message(&self, text: &str) -> Result<String> {
        let trimmed = text.trim();
        if trimmed.is_empty() {
            return Err(anyhow!("投稿メッセージが空です"));
        }

        // プライマリまたは追加接続の中から投稿可能なプロバイダを探す
        let target_provider = {
            let guard = self.active_provider.lock().await;
            let primary_choice = guard
                .as_ref()
                .map(|p| (p.platform, p.live_chat_id.clone(), p.can_post_chat));
            drop(guard);

            match primary_choice {
                Some((plat, cid, true)) => Some((plat, cid)),
                fallback => {
                    let extras = self.extra_providers.lock().await;
                    extras
                        .values()
                        .find(|s| s.provider.can_post_chat)
                        .map(|s| (s.provider.platform, s.provider.live_chat_id.clone()))
                        .or_else(|| fallback.map(|(p, c, _)| (p, c)))
                }
            }
        };

        let (platform, live_chat_id) =
            target_provider.ok_or_else(|| anyhow!("配信に接続していません"))?;

        match platform {
            PlatformKind::Demo => {
                // デモモードでは配信者コメントとして即座にストリームへ流す
                let raw = RawIncomingComment {
                    from_other_channel: false,
                    id: uuid::Uuid::new_v4().to_string(),
                    platform: PlatformKind::Demo,
                    user_id: "demo-owner".to_string(),
                    user_name: "配信者（Stosup）".to_string(),
                    user_icon_url: demo::make_svg_avatar("%23f59e0b", "主"),
                    message: trimmed.to_string(),
                    message_runs: Vec::new(),
                    timestamp_ms: Utc::now().timestamp_millis(),
                    is_owner: true,
                    is_moderator: false,
                    is_member: false,
                    event_kind: None,
                    amount_display: None,
                    amount_micros: 0,
                    currency: String::new(),
                    tier_color: None,
                };
                let _ = self.comment_tx.send(raw);
                Ok("デモチャットへコメントを投稿しました".to_string())
            }
            PlatformKind::YouTube => {
                let cid = live_chat_id.ok_or_else(|| {
                    anyhow!(
                        "YouTube チャット投稿には設定画面での Google OAuth 認証およびライブチャットIDの取得が必要です"
                    )
                })?;
                youtube::post_live_chat_message(Arc::clone(&self.db), &cid, trimmed).await?;
                Ok("YouTube チャットへコメントを投稿しました".to_string())
            }
            PlatformKind::Twitch => Err(anyhow!(
                "Twitch 接続（ログイン不要 IRC モード）はチャット読み取り専用です。コメントの投稿は Twitch 本体のチャット欄から行ってください。"
            )),
            PlatformKind::Niconico => Err(anyhow!(
                "ニコニコ生放送接続（ログイン不要 NDGR モード）はコメント読み取り専用です。コメント投稿はニコ生本体から行ってください。"
            )),
            PlatformKind::TwitCasting => {
                let mid = live_chat_id.ok_or_else(|| {
                    anyhow!(
                        "ツイキャスへのコメント投稿には、設定画面での公式 API v2 アクセストークン登録および公式 API v2 モードでの接続が必要です。"
                    )
                })?;
                twitcasting::post_twitcasting_comment(Arc::clone(&self.db), &mid, trimmed).await?;
                Ok("ツイキャスへコメントを投稿しました".to_string())
            }
        }
    }

    pub async fn save_overlay_config_and_restart(&self, cfg: OverlayConfig) -> Result<OverlayConfig> {
        // 高頻度のスタイル編集・保存要求を直列化し、サーバー状態・配信設定・DB・UIイベントの順序逆転を防ぐ
        let _cfg_lock = self.overlay_config_lock.lock().await;
        let obs_enabled = self.feature_flags.read().await.obs_overlay_enabled;
        let allow_lan = self.remote_config.read().await.allow_lan_access;

        let mut final_cfg = cfg.clone();
        if obs_enabled || allow_lan {
            let mut srv_guard = self.overlay_server.lock().await;
            let need_restart = match srv_guard.as_ref() {
                None => true,
                Some(h) => !h.is_alive() || h.port != cfg.port || h.allow_lan_access != allow_lan,
            };
            if need_restart {
                let prev_binding = srv_guard.as_ref().map(|h| (h.port, h.allow_lan_access));
                if let Some(mut old) = srv_guard.take() {
                    old.stop();
                }
                match start_overlay_server_with_retry(
                    cfg.port,
                    allow_lan,
                    Arc::clone(&self.overlay_state),
                )
                .await
                {
                    Ok(new_handle) => {
                        final_cfg.port = new_handle.port;
                        self.server_restart_count.fetch_add(1, Ordering::Relaxed);
                        self.diag_log.record(
                            "info",
                            "server",
                            "restarted_by_overlay_config",
                            format!("port={} lan={}", new_handle.port, allow_lan),
                        );
                        *srv_guard = Some(new_handle);
                    }
                    Err(bind_err) => {
                        self.diag_log.record(
                            "error",
                            "server",
                            "bind_failed_overlay_config",
                            format!("port={} err={}", cfg.port, bind_err),
                        );
                        // 新設定のバインドに失敗した場合は旧設定で自動ロールバック復旧しサーバー停止残留を防ぐ
                        if let Some((old_port, old_allow_lan)) = prev_binding {
                            if let Ok(recovered) = start_overlay_server_with_retry(
                                old_port,
                                old_allow_lan,
                                Arc::clone(&self.overlay_state),
                            )
                            .await
                            {
                                self.diag_log.record(
                                    "warn",
                                    "server",
                                    "rollback_recovered",
                                    format!("port={} lan={}", old_port, old_allow_lan),
                                );
                                *srv_guard = Some(recovered);
                            }
                        }
                        return Err(anyhow!(
                            "オーバーレイサーバーのポート {} での起動に失敗しました（他のアプリが使用中の可能性があります）: {}",
                            cfg.port,
                            bind_err
                        ));
                    }
                }
            }
        }

        self.overlay_state.update_config(final_cfg.clone()).await;
        {
            let db = self.db.lock().await;
            db.set_overlay_config(&final_cfg)?;
        }
        self.emit(AppEvent::overlay_config_updated(final_cfg.clone()));
        Ok(final_cfg)
    }

    // ==================== ローカルネットワーク接続・Web リモコン ====================

    pub async fn get_remote_access_status(&self) -> RemoteAccessStatus {
        let cfg = self.remote_config.read().await.clone();
        let (running, port) = {
            let srv = self.overlay_server.lock().await;
            match srv.as_ref() {
                Some(h) if h.is_alive() => (true, h.port),
                _ => (false, self.overlay_state.config.read().await.port),
            }
        };
        // ipconfig 起動を含む LAN IP 検出をブロッキングプールへ逃がし、Tokio ワーカースレッドを占有しない
        let cfg_clone = cfg.clone();
        tokio::task::spawn_blocking(move || {
            remote::build_remote_access_status(cfg_clone, running, port)
        })
        .await
        .unwrap_or_else(|_| remote::build_remote_access_status(cfg, running, port))
    }

    pub async fn save_remote_access_config(
        &self,
        mut cfg: RemoteAccessConfig,
    ) -> Result<RemoteAccessStatus> {
        if cfg.pin_code.trim().is_empty() {
            cfg.pin_code = remote::generate_pin_code();
        } else {
            cfg.pin_code = cfg.pin_code.trim().to_string();
        }

        {
            let db = self.db.lock().await;
            db.set_remote_access_config(&cfg)?;
        }
        *self.remote_config.write().await = cfg.clone();
        self.overlay_state.update_remote_config(cfg.clone()).await;

        // バインド先 (127.0.0.1 <-> 0.0.0.0) または起動状態の切り替えを即時反映
        let obs_enabled = self.feature_flags.read().await.obs_overlay_enabled;
        let need_server = obs_enabled || cfg.allow_lan_access;
        let desired_port = self.overlay_state.config.read().await.port;

        let mut srv_guard = self.overlay_server.lock().await;
        let mut port_changed_cfg: Option<OverlayConfig> = None;
        if !need_server {
            if let Some(ref mut old) = *srv_guard {
                old.stop();
            }
            *srv_guard = None;
        } else {
            let need_restart = match srv_guard.as_ref() {
                None => true,
                Some(h) => !h.is_alive() || h.allow_lan_access != cfg.allow_lan_access,
            };
            if need_restart {
                if let Some(mut old) = srv_guard.take() {
                    old.stop();
                }
                let new_handle = match start_overlay_server_with_retry(
                    desired_port,
                    cfg.allow_lan_access,
                    Arc::clone(&self.overlay_state),
                )
                .await
                {
                    Ok(h) => h,
                    Err(_) => {
                        start_overlay_server(
                            0,
                            cfg.allow_lan_access,
                            Arc::clone(&self.overlay_state),
                        )
                        .await?
                    }
                };
                if new_handle.port != desired_port {
                    let mut oc = self.overlay_state.config.read().await.clone();
                    oc.port = new_handle.port;
                    self.overlay_state.update_config(oc.clone()).await;
                    let db = self.db.lock().await;
                    let _ = db.set_overlay_config(&oc);
                    port_changed_cfg = Some(oc);
                }
                self.server_restart_count.fetch_add(1, Ordering::Relaxed);
                self.diag_log.record(
                    "info",
                    "server",
                    "restarted_by_remote_config",
                    format!("port={} lan={}", new_handle.port, cfg.allow_lan_access),
                );
                *srv_guard = Some(new_handle);
            }
        }
        drop(srv_guard);
        if let Some(updated_cfg) = port_changed_cfg {
            self.emit(AppEvent::overlay_config_updated(updated_cfg));
        }

        Ok(self.get_remote_access_status().await)
    }

    pub async fn regenerate_remote_pin(&self) -> Result<RemoteAccessStatus> {
        let mut cfg = self.remote_config.read().await.clone();
        cfg.pin_code = remote::generate_pin_code();
        self.save_remote_access_config(cfg).await
    }

    pub async fn get_startup_release_notes(&self) -> Result<ReleaseNotesInfo> {
        let after_update = *self.launched_after_update.read().await;
        let prev = {
            let db = self.db.lock().await;
            let p = db.get_setting("last_launched_version")?;
            // 完全初回起動（記録なし）の場合は現在バージョンを初期記録しておく
            if p.is_none() && !after_update {
                let _ = updater::record_last_launched_version(&db);
            }
            p
        };
        Ok(updater::get_startup_release_notes(prev, after_update).await)
    }

    pub async fn check_license_status(&self, check_online: bool) -> Result<crate::models::LicenseAgreementStatus> {
        let remote = if check_online {
            license::fetch_remote_license_md().await
        } else {
            None
        };
        let db = self.db.lock().await;
        license::build_license_status_with_remote(&db, remote)
    }

    pub async fn accept_license_agreement(
        &self,
        content_hash: &str,
        revision_label: &str,
    ) -> Result<crate::models::LicenseAgreementStatus> {
        let db = self.db.lock().await;
        license::record_license_acceptance(&db, content_hash, revision_label)?;
        license::build_license_status_with_remote(&db, None)
    }

    // ユーティリティメソッド（API層から委譲）
    pub async fn list_users(&self) -> Result<Vec<UserRecord>> {
        let sid = self.connection_state.read().await.session_id.clone();
        let db = self.db.lock().await;
        db.list_users(if sid.is_empty() { None } else { Some(&sid) })
    }

    /// ユーザー一覧が全体的に変わった（BAN・削除・メモ・セッション切替など）ことを通知する。
    /// 次回の差分取得は全件取得になる
    pub fn notify_users_changed(&self) {
        if let Ok(mut t) = self.users_delta.lock() {
            t.mark_full();
        }
        self.emit(AppEvent::users_updated());
    }

    /// コメント受信で特定ユーザーの記録が変わったことを通知する（差分取得の対象に加える）
    fn notify_user_commented(&self, user_id: &str, platform: PlatformKind) {
        if let Ok(mut t) = self.users_delta.lock() {
            t.mark_user(user_id, platform);
        }
        self.emit(AppEvent::users_updated());
    }

    /// 前回取得以降に変化したユーザーのみを返す（force_full または全体変更があった場合は全件）。
    /// 追跡状態は DB 参照前にリセットするため、取得中に届いた変更は次回の差分に必ず含まれる
    pub async fn take_users_delta(&self, force_full: bool) -> Result<UsersDelta> {
        let keys = match self.users_delta.lock() {
            Ok(mut t) => t.take(force_full),
            Err(_) => None,
        };
        let sid = self.connection_state.read().await.session_id.clone();
        let sid_opt = if sid.is_empty() { None } else { Some(sid.as_str()) };
        let db = self.db.lock().await;
        match keys {
            None => Ok(UsersDelta {
                full: true,
                users: db.list_users(sid_opt)?,
            }),
            Some(keys) => Ok(UsersDelta {
                full: false,
                users: if keys.is_empty() {
                    Vec::new()
                } else {
                    db.get_users_by_keys(sid_opt, &keys)?
                },
            }),
        }
    }

    pub async fn count_users(&self) -> Result<usize> {
        let db = self.db.lock().await;
        db.count_users()
    }

    pub async fn list_highlight_rules(&self) -> Result<Vec<HighlightRule>> {
        Ok((**self.cached_highlight_rules.read().await).clone())
    }

    pub async fn save_highlight_rule(&self, mut rule: HighlightRule) -> Result<Vec<HighlightRule>> {
        if rule.id.trim().is_empty() {
            rule.id = uuid::Uuid::new_v4().to_string();
        }
        let list = {
            let db = self.db.lock().await;
            db.upsert_highlight_rule(&rule)?;
            db.list_highlight_rules()?
        };
        *self.cached_highlight_rules.write().await = Arc::new(list.clone());
        self.emit(AppEvent::highlight_rules_updated(list.clone()));
        Ok(list)
    }

    pub async fn delete_highlight_rule(&self, id: &str) -> Result<Vec<HighlightRule>> {
        let list = {
            let db = self.db.lock().await;
            db.delete_highlight_rule(id)?;
            db.list_highlight_rules()?
        };
        *self.cached_highlight_rules.write().await = Arc::new(list.clone());
        self.emit(AppEvent::highlight_rules_updated(list.clone()));
        Ok(list)
    }

    pub async fn list_word_counters(&self) -> Result<Vec<WordCounterConfig>> {
        Ok((**self.cached_word_counters.read().await).clone())
    }

    async fn sync_counters_to_overlay_and_clients(&self, list: Vec<WordCounterConfig>) {
        let flags = self.feature_flags.read().await.clone();
        if flags.word_counter_enabled && flags.obs_overlay_enabled {
            self.overlay_state.update_counters(list.clone()).await;
        }
        self.emit(AppEvent::counters_updated(list));
    }

    pub async fn save_word_counter(
        &self,
        mut counter: WordCounterConfig,
    ) -> Result<Vec<WordCounterConfig>> {
        if counter.id.trim().is_empty() {
            counter.id = uuid::Uuid::new_v4().to_string();
        }
        let list = {
            let db = self.db.lock().await;
            db.upsert_word_counter(&counter)?;
            let list = db.list_word_counters()?;
            // コメント処理側の加算反映と順序を揃えるため、DB ロック保持中にキャッシュを更新する
            *self.cached_word_counters.write().await = Arc::new(list.clone());
            list
        };
        self.sync_counters_to_overlay_and_clients(list.clone())
            .await;
        Ok(list)
    }

    pub async fn delete_word_counter(&self, id: &str) -> Result<Vec<WordCounterConfig>> {
        let list = {
            let db = self.db.lock().await;
            db.delete_word_counter(id)?;
            let list = db.list_word_counters()?;
            // コメント処理側の加算反映と順序を揃えるため、DB ロック保持中にキャッシュを更新する
            *self.cached_word_counters.write().await = Arc::new(list.clone());
            list
        };
        self.sync_counters_to_overlay_and_clients(list.clone())
            .await;
        Ok(list)
    }

    pub async fn reset_word_counter(&self, id: &str) -> Result<Vec<WordCounterConfig>> {
        let list = {
            let db = self.db.lock().await;
            db.reset_word_counter(id)?;
            let list = db.list_word_counters()?;
            // コメント処理側の加算反映と順序を揃えるため、DB ロック保持中にキャッシュを更新する
            *self.cached_word_counters.write().await = Arc::new(list.clone());
            list
        };
        self.sync_counters_to_overlay_and_clients(list.clone())
            .await;
        Ok(list)
    }

    pub async fn adjust_word_counter(
        &self,
        id: &str,
        delta: i64,
    ) -> Result<Vec<WordCounterConfig>> {
        let list = {
            let db = self.db.lock().await;
            db.adjust_word_counter(id, delta)?;
            let list = db.list_word_counters()?;
            // コメント処理側の加算反映と順序を揃えるため、DB ロック保持中にキャッシュを更新する
            *self.cached_word_counters.write().await = Arc::new(list.clone());
            list
        };
        self.sync_counters_to_overlay_and_clients(list.clone())
            .await;
        Ok(list)
    }

    pub async fn draw_user_lottery(&self, req: UserLotteryRequest) -> Result<LotteryResult> {
        let flags = self.feature_flags.read().await.clone();
        if !flags.user_lottery_enabled {
            return Err(anyhow!(
                "ドローボックス（ユーザー抽選）は現在オフになっています。機能を有効にしてから実行してください。"
            ));
        }
        let users = self.list_users().await?;
        let (result, won_ids) = {
            let mut won = self.user_lottery_won_ids.lock().await;
            let res = lottery::draw_user_lottery(&users, &req, &mut won)?;
            let ids: Vec<String> = won.iter().cloned().collect();
            (res, ids)
        };
        {
            let db = self.db.lock().await;
            db.save_lottery_result(&result)?;
        }
        if flags.obs_overlay_enabled {
            self.overlay_state.show_lottery(result.clone()).await;
        }
        self.evaluate_obs_rules_for_lottery().await;
        self.evaluate_mod_scripts_for_lottery(&result).await;
        self.emit(AppEvent::user_lottery_winners_updated(won_ids));
        self.emit(AppEvent::lottery_drawn(result.clone()));
        Ok(result)
    }

    pub async fn start_comment_lottery(&self, config: CommentLotteryConfig) -> Result<CommentLotteryState> {
        if !self.feature_flags.read().await.comment_lottery_enabled {
            return Err(anyhow!(
                "ドローボックス（コメント抽選）は現在オフになっています。機能を有効にしてから開始してください。"
            ));
        }
        let mut post_status = None;
        if config.post_to_chat && !config.start_message.trim().is_empty() {
            match self.post_chat_message(&config.start_message).await {
                Ok(msg) => post_status = Some(msg),
                Err(e) => {
                    post_status = Some(format!("開始コメント投稿スキップ/失敗: {}", e));
                }
            }
        }

        let state = {
            let mut cl = self.comment_lottery.lock().await;
            cl.config = config;
            cl.is_accepting = true;
            cl.started_at_ms = Some(Utc::now().timestamp_millis());
            cl.ended_at_ms = None;
            cl.entries.clear();
            cl.last_result = None;
            cl.last_post_status = post_status;
            cl.clone()
        };

        self.emit(AppEvent::comment_lottery_updated(state.clone()));
        Ok(state)
    }

    pub async fn stop_comment_lottery(&self) -> Result<CommentLotteryState> {
        let (should_post, end_msg) = {
            let cl = self.comment_lottery.lock().await;
            (cl.config.post_to_chat, cl.config.end_message.clone())
        };

        let mut post_status = None;
        if should_post && !end_msg.trim().is_empty() {
            match self.post_chat_message(&end_msg).await {
                Ok(msg) => post_status = Some(msg),
                Err(e) => {
                    post_status = Some(format!("終了コメント投稿スキップ/失敗: {}", e));
                }
            }
        }

        let state = {
            let mut cl = self.comment_lottery.lock().await;
            cl.is_accepting = false;
            cl.ended_at_ms = Some(Utc::now().timestamp_millis());
            cl.last_post_status = post_status;
            cl.clone()
        };

        self.emit(AppEvent::comment_lottery_updated(state.clone()));
        Ok(state)
    }

    pub async fn draw_comment_lottery(&self) -> Result<LotteryResult> {
        let flags = self.feature_flags.read().await.clone();
        if !flags.comment_lottery_enabled {
            return Err(anyhow!(
                "ドローボックス（コメント抽選）は現在オフになっています。機能を有効にしてから実行してください。"
            ));
        }
        let banned_ids = {
            let db = self.db.lock().await;
            db.get_banned_user_ids()?
        };

        let (result, updated_state) = {
            let mut cl = self.comment_lottery.lock().await;
            let res = lottery::draw_comment_lottery(&mut cl, &banned_ids)?;
            (res, cl.clone())
        };

        {
            let db = self.db.lock().await;
            db.save_lottery_result(&result)?;
        }

        if flags.obs_overlay_enabled {
            self.overlay_state.show_lottery(result.clone()).await;
        }
        self.evaluate_obs_rules_for_lottery().await;
        self.evaluate_mod_scripts_for_lottery(&result).await;
        self.emit(AppEvent::comment_lottery_updated(updated_state));
        self.emit(AppEvent::lottery_drawn(result.clone()));
        Ok(result)
    }

    // ==================== スパチャ / メンバーシップ管理 ====================

    pub async fn list_monetization_events(&self, limit: usize) -> Result<Vec<MonetizationItem>> {
        let db = self.db.lock().await;
        db.list_monetization_events(limit)
    }

    pub async fn set_monetization_checked(
        &self,
        id: &str,
        checked: bool,
    ) -> Result<Vec<MonetizationItem>> {
        let now_ms = Utc::now().timestamp_millis();
        let list = {
            let db = self.db.lock().await;
            db.set_monetization_checked(id, checked, now_ms)?;
            db.list_monetization_events(150)?
        };
        let enabled = self.feature_flags.read().await.superchat_enabled;
        self.overlay_state
            .update_monetization(list.clone(), enabled)
            .await;
        self.emit(AppEvent::monetization_updated(list.clone()));
        Ok(list)
    }

    pub async fn mark_all_monetization_checked(&self) -> Result<Vec<MonetizationItem>> {
        let now_ms = Utc::now().timestamp_millis();
        let list = {
            let db = self.db.lock().await;
            db.mark_all_monetization_checked(now_ms)?;
            db.list_monetization_events(150)?
        };
        let enabled = self.feature_flags.read().await.superchat_enabled;
        self.overlay_state
            .update_monetization(list.clone(), enabled)
            .await;
        self.emit(AppEvent::monetization_updated(list.clone()));
        Ok(list)
    }

    pub async fn delete_monetization_event(&self, id: &str) -> Result<Vec<MonetizationItem>> {
        let list = {
            let db = self.db.lock().await;
            db.delete_monetization_event(id)?;
            db.list_monetization_events(150)?
        };
        let enabled = self.feature_flags.read().await.superchat_enabled;
        self.overlay_state
            .update_monetization(list.clone(), enabled)
            .await;
        self.emit(AppEvent::monetization_updated(list.clone()));
        Ok(list)
    }

    pub async fn clear_monetization_events(
        &self,
        checked_only: bool,
    ) -> Result<Vec<MonetizationItem>> {
        let list = {
            let db = self.db.lock().await;
            db.clear_monetization_events(checked_only)?;
            db.list_monetization_events(150)?
        };
        let enabled = self.feature_flags.read().await.superchat_enabled;
        self.overlay_state
            .update_monetization(list.clone(), enabled)
            .await;
        self.emit(AppEvent::monetization_updated(list.clone()));
        Ok(list)
    }

    pub async fn send_demo_monetization(
        &self,
        kind: MonetizationEventKind,
        user_name: &str,
        amount_display: &str,
        message: &str,
    ) -> Result<Vec<MonetizationItem>> {
        let flags = self.feature_flags.read().await.clone();
        if !flags.superchat_enabled {
            return Err(anyhow!(
                "エールボックス機能は現在オフになっています。機能を有効にしてから実行してください。"
            ));
        }
        let now_ms = Utc::now().timestamp_millis();
        let name = if user_name.trim().is_empty() {
            "応援リスナー".to_string()
        } else {
            user_name.trim().to_string()
        };
        let initial = name.chars().next().unwrap_or('応').to_string();
        let amount = if amount_display.trim().is_empty() {
            match kind {
                MonetizationEventKind::SuperChat => "¥1,000".to_string(),
                MonetizationEventKind::SuperSticker => "¥500".to_string(),
                MonetizationEventKind::MembershipNew => "新規メンバー加入".to_string(),
                MonetizationEventKind::MembershipMilestone => "メンバー 6ヶ月継続".to_string(),
                MonetizationEventKind::MembershipGift => "メンバーシップギフト 5件".to_string(),
            }
        } else {
            amount_display.trim().to_string()
        };
        let tier_color = match kind {
            MonetizationEventKind::SuperChat => "#FFCA28".to_string(),
            MonetizationEventKind::SuperSticker => "#E91E63".to_string(),
            MonetizationEventKind::MembershipNew
            | MonetizationEventKind::MembershipMilestone
            | MonetizationEventKind::MembershipGift => "#0F9D58".to_string(),
        };
        let msg = if message.trim().is_empty() {
            "テスト送信の応援メッセージです！".to_string()
        } else {
            message.trim().to_string()
        };

        let session_id = {
            let sid = self.connection_state.read().await.session_id.clone();
            if sid.is_empty() {
                "demo-local".to_string()
            } else {
                sid
            }
        };

        let item = MonetizationItem {
            id: uuid::Uuid::new_v4().to_string(),
            session_id: session_id.clone(),
            platform: PlatformKind::Demo,
            kind,
            user_id: format!("demo-sc-{}", name),
            user_name: name.clone(),
            user_icon_url: demo::make_svg_avatar("%23f59e0b", &initial),
            amount_display: amount.clone(),
            amount_micros: 1_000_000_000,
            currency: "JPY".to_string(),
            tier_color: tier_color.clone(),
            message: msg.clone(),
            message_runs: Vec::new(),
            timestamp_ms: now_ms,
            is_checked: false,
            checked_at_ms: None,
        };

        let list = {
            let db = self.db.lock().await;
            db.insert_monetization_event(&item)?;
            db.list_monetization_events(150)?
        };

        if flags.obs_overlay_enabled {
            self.overlay_state
                .update_monetization(list.clone(), flags.superchat_enabled)
                .await;
        }
        self.emit(AppEvent::monetization_updated(list.clone()));

        // コメント欄へも同期表示（配信未接続でもテスト表示可能）
        if flags.comment_display_enabled {
            let c_item = CommentItem {
                from_other_channel: false,
                id: item.id.clone(),
                session_id,
                platform: PlatformKind::Demo,
                user_id: item.user_id.clone(),
                user_name: name,
                user_icon_url: item.user_icon_url.clone(),
                user_memo: String::new(),
                is_first_time: false,
                message: msg,
                message_runs: Vec::new(),
                timestamp_ms: now_ms,
                is_owner: false,
                is_moderator: false,
                is_member: matches!(
                    kind,
                    MonetizationEventKind::MembershipNew
                        | MonetizationEventKind::MembershipMilestone
                        | MonetizationEventKind::MembershipGift
                ),
                is_banned: false,
                is_ng_masked: false,
                hidden_from_overlay: false,
                highlight_rule_id: None,
                bubble_bg_color: None,
                bubble_text_color: None,
                bubble_border_color: None,
                event_kind: Some(kind),
                amount_display: Some(amount),
                event_accent_color: Some(tier_color),
            };
            {
                let mut list_c = self.recent_comments.write().await;
                list_c.push_back(c_item.clone());
                while list_c.len() > 300 {
                    list_c.pop_front();
                }
            }
            self.emit(AppEvent::comment_received(c_item.clone()));
            if flags.obs_overlay_enabled {
                self.overlay_state.push_comment(c_item).await;
            }
        }

        Ok(list)
    }

    // ==================== リアルタイム投票 ====================

    pub async fn get_poll_state(&self) -> PollState {
        self.poll_runtime.lock().await.state.clone()
    }

    pub async fn save_poll_config(&self, config: PollConfig) -> Result<PollState> {
        let state = {
            let mut pr = self.poll_runtime.lock().await;
            pr.update_config(config)
        };
        {
            let db = self.db.lock().await;
            db.set_poll_config(&state.config)?;
        }
        let enabled = self.feature_flags.read().await.poll_enabled;
        self.overlay_state.update_poll(state.clone(), enabled).await;
        self.emit(AppEvent::poll_updated(state.clone()));
        Ok(state)
    }

    pub async fn start_poll(&self, config: PollConfig) -> Result<PollState> {
        if !self.feature_flags.read().await.poll_enabled {
            return Err(anyhow!(
                "ライブアンケート機能は現在オフになっています。機能を有効にしてから開始してください。"
            ));
        }
        if config.options.len() < 2 {
            return Err(anyhow!("選択肢は2つ以上設定してください"));
        }
        {
            let db = self.db.lock().await;
            db.set_poll_config(&config)?;
        }
        let state = {
            let mut pr = self.poll_runtime.lock().await;
            pr.start(config)
        };
        self.overlay_state.update_poll(state.clone(), true).await;
        self.emit(AppEvent::poll_updated(state.clone()));
        Ok(state)
    }

    pub async fn stop_poll(&self) -> PollState {
        let state = {
            let mut pr = self.poll_runtime.lock().await;
            pr.stop()
        };
        let enabled = self.feature_flags.read().await.poll_enabled;
        self.overlay_state.update_poll(state.clone(), enabled).await;
        self.emit(AppEvent::poll_updated(state.clone()));
        state
    }

    pub async fn reset_poll(&self) -> PollState {
        let state = {
            let mut pr = self.poll_runtime.lock().await;
            pr.reset()
        };
        let enabled = self.feature_flags.read().await.poll_enabled;
        self.overlay_state.update_poll(state.clone(), enabled).await;
        self.emit(AppEvent::poll_updated(state.clone()));
        state
    }

    pub async fn clear_overlay_poll(&self) {
        self.overlay_state.clear_poll().await;
    }

    // ==================== コメントピックアップ ====================

    pub async fn get_picked_comment(&self) -> PickedCommentState {
        self.picked_comment.lock().await.clone()
    }

    pub async fn pick_comment(&self, comment: CommentItem) -> Result<PickedCommentState> {
        if !self.feature_flags.read().await.pickup_enabled {
            return Err(anyhow!(
                "スポットテロップ機能は現在オフになっています。機能を有効にしてください。"
            ));
        }
        let state = PickedCommentState {
            comment: Some(comment),
            picked_at_ms: Some(Utc::now().timestamp_millis()),
        };
        *self.picked_comment.lock().await = state.clone();
        self.overlay_state
            .update_picked_comment(state.clone(), true)
            .await;
        self.emit(AppEvent::picked_comment_updated(state.clone()));
        Ok(state)
    }

    pub async fn clear_picked_comment(&self) -> PickedCommentState {
        let state = PickedCommentState::default();
        *self.picked_comment.lock().await = state.clone();
        let enabled = self.feature_flags.read().await.pickup_enabled;
        self.overlay_state
            .update_picked_comment(state.clone(), enabled)
            .await;
        self.emit(AppEvent::picked_comment_updated(state.clone()));
        state
    }

    // ==================== 参加型キュー ====================

    async fn persist_and_broadcast_queue(&self, state: QueueState) {
        {
            let db = self.db.lock().await;
            let _ = db.set_queue_state(&state);
        }
        let enabled = self.feature_flags.read().await.queue_enabled;
        self.overlay_state
            .update_queue(state.clone(), enabled)
            .await;
        self.emit(AppEvent::queue_updated(state));
    }

    pub async fn get_queue_state(&self) -> QueueState {
        self.queue_runtime.lock().await.state.clone()
    }

    pub async fn save_queue_config(&self, config: QueueConfig) -> QueueState {
        let state = {
            let mut qr = self.queue_runtime.lock().await;
            qr.update_config(config)
        };
        self.persist_and_broadcast_queue(state.clone()).await;
        state
    }

    pub async fn queue_add_manual(&self, user_name: &str, note: &str) -> QueueState {
        let state = {
            let mut qr = self.queue_runtime.lock().await;
            qr.add_manual(user_name, note)
        };
        self.persist_and_broadcast_queue(state.clone()).await;
        state
    }

    pub async fn queue_set_status(&self, user_id: &str, status: QueueEntryStatus) -> QueueState {
        let state = {
            let mut qr = self.queue_runtime.lock().await;
            qr.set_status(user_id, status)
        };
        self.persist_and_broadcast_queue(state.clone()).await;
        state
    }

    pub async fn queue_promote_next(&self) -> QueueState {
        let state = {
            let mut qr = self.queue_runtime.lock().await;
            qr.promote_next()
        };
        self.persist_and_broadcast_queue(state.clone()).await;
        state
    }

    pub async fn queue_rotate_active(&self) -> QueueState {
        let state = {
            let mut qr = self.queue_runtime.lock().await;
            qr.rotate_active()
        };
        self.persist_and_broadcast_queue(state.clone()).await;
        state
    }

    pub async fn queue_move_entry(&self, user_id: &str, delta: i32) -> QueueState {
        let state = {
            let mut qr = self.queue_runtime.lock().await;
            qr.move_entry(user_id, delta)
        };
        self.persist_and_broadcast_queue(state.clone()).await;
        state
    }

    pub async fn queue_remove_entry(&self, user_id: &str) -> QueueState {
        let state = {
            let mut qr = self.queue_runtime.lock().await;
            qr.remove_entry(user_id)
        };
        self.persist_and_broadcast_queue(state.clone()).await;
        state
    }

    pub async fn queue_reset(&self, reset_play_counts: bool) -> QueueState {
        let state = {
            let mut qr = self.queue_runtime.lock().await;
            qr.reset(reset_play_counts)
        };
        self.persist_and_broadcast_queue(state.clone()).await;
        state
    }

    // ==================== 特定ワード反応メディアアニメーション ====================

    pub async fn list_media_reaction_rules(&self) -> Result<Vec<MediaReactionRule>> {
        Ok((**self.cached_media_rules.read().await).clone())
    }

    pub async fn save_media_reaction_rule(
        &self,
        mut rule: MediaReactionRule,
    ) -> Result<Vec<MediaReactionRule>> {
        if rule.id.trim().is_empty() {
            rule.id = uuid::Uuid::new_v4().to_string();
        }
        let (list, unused_files) = {
            let db = self.db.lock().await;
            let orphans = db.upsert_media_reaction_rule(&rule)?;
            (db.list_media_reaction_rules()?, orphans)
        };
        for fname in unused_files {
            media::remove_stored_media_file(&self.media_dir, &fname);
        }
        *self.cached_media_rules.write().await = Arc::new(list.clone());
        self.emit(AppEvent::media_rules_updated(list.clone()));
        Ok(list)
    }

    pub async fn delete_media_reaction_rule(&self, id: &str) -> Result<Vec<MediaReactionRule>> {
        let (list, unused_files) = {
            let db = self.db.lock().await;
            let files = db.delete_media_reaction_rule(id)?;
            (db.list_media_reaction_rules()?, files)
        };
        for fname in unused_files {
            media::remove_stored_media_file(&self.media_dir, &fname);
        }
        *self.cached_media_rules.write().await = Arc::new(list.clone());
        self.emit(AppEvent::media_rules_updated(list.clone()));
        Ok(list)
    }

    pub async fn get_media_reaction_config(&self) -> MediaReactionConfig {
        self.media_config.lock().await.clone()
    }

    pub async fn save_media_reaction_config(
        &self,
        config: MediaReactionConfig,
    ) -> Result<MediaReactionConfig> {
        {
            let db = self.db.lock().await;
            db.set_media_reaction_config(&config)?;
        }
        *self.media_config.lock().await = config.clone();
        let enabled = self.feature_flags.read().await.media_reaction_enabled;
        self.overlay_state
            .update_media_config(config.clone(), enabled)
            .await;
        self.emit(AppEvent::media_config_updated(config.clone()));
        Ok(config)
    }

    pub async fn test_media_reaction_rule(&self, id: &str) -> Result<()> {
        let flags = self.feature_flags.read().await.clone();
        if !flags.media_reaction_enabled {
            return Err(anyhow!(
                "リアクションステージ機能は現在オフになっています。機能を有効にしてから実行してください。"
            ));
        }
        let rule = {
            self.cached_media_rules
                .read()
                .await
                .iter()
                .find(|r| r.id == id)
                .cloned()
                .ok_or_else(|| anyhow!("指定された演出ルールが見つかりません"))?
        };
        if !rule_has_playable_content(&rule) {
            return Err(anyhow!(
                "再生する画像・動画・音声ファイル、またはテロップを設定してください"
            ));
        }
        let now_ms = Utc::now().timestamp_millis();
        let sample_msg = rule.pattern.lines().next().unwrap_or(&rule.name);
        let trig = build_trigger_event(&rule, "テスト視聴者", sample_msg, now_ms);
        if flags.obs_overlay_enabled {
            self.overlay_state.trigger_media(trig.clone());
        }
        self.emit(AppEvent::media_triggered(trig));
        Ok(())
    }

    pub fn clear_overlay_media(&self) {
        self.overlay_state.clear_media();
    }

    // ==================== 接続履歴・お気に入りチャンネル・自動検出 ====================

    pub async fn resolve_youtube_live(&self, input: &str) -> Result<ResolvedYouTubeLive> {
        youtube::resolve_youtube_live_target(input).await
    }

    pub async fn list_connection_history(&self) -> Result<Vec<ConnectionHistoryItem>> {
        let db = self.db.lock().await;
        db.list_connection_history()
    }

    pub async fn toggle_connection_history_favorite(
        &self,
        id: &str,
        favorite: bool,
    ) -> Result<Vec<ConnectionHistoryItem>> {
        let list = {
            let db = self.db.lock().await;
            db.toggle_connection_history_favorite(id, favorite)?;
            db.list_connection_history()?
        };
        self.emit(AppEvent::connection_history_updated());
        Ok(list)
    }

    pub async fn delete_connection_history(&self, id: &str) -> Result<Vec<ConnectionHistoryItem>> {
        let list = {
            let db = self.db.lock().await;
            db.delete_connection_history(id)?;
            db.list_connection_history()?
        };
        self.emit(AppEvent::connection_history_updated());
        Ok(list)
    }

    pub async fn list_saved_channels(&self) -> Result<Vec<SavedChannelItem>> {
        let db = self.db.lock().await;
        db.get_saved_channels()
    }

    pub async fn save_saved_channel(
        &self,
        mut item: SavedChannelItem,
    ) -> Result<Vec<SavedChannelItem>> {
        if item.channel_input.trim().is_empty() {
            return Err(anyhow!("チャンネル URL または @ハンドルを入力してください"));
        }
        if item.id.trim().is_empty() {
            item.id = uuid::Uuid::new_v4().to_string();
        }
        if item.label.trim().is_empty() {
            item.label = item.channel_input.trim().to_string();
        }
        let db = self.db.lock().await;
        let mut list = db.get_saved_channels()?;
        if let Some(existing) = list.iter_mut().find(|c| c.id == item.id) {
            *existing = item;
        } else {
            list.push(item);
        }
        db.set_saved_channels(&list)?;
        Ok(list)
    }

    pub async fn delete_saved_channel(&self, id: &str) -> Result<Vec<SavedChannelItem>> {
        let db = self.db.lock().await;
        let mut list = db.get_saved_channels()?;
        list.retain(|c| c.id != id);
        db.set_saved_channels(&list)?;
        Ok(list)
    }

    // ==================== NG ワード防御ルール ====================

    pub async fn list_ng_word_rules(&self) -> Vec<NgWordRule> {
        (**self.cached_ng_word_rules.read().await).clone()
    }

    pub async fn save_ng_word_rule(&self, mut rule: NgWordRule) -> Result<Vec<NgWordRule>> {
        if rule.pattern.trim().is_empty() {
            return Err(anyhow!("NG ワードのパターンを入力してください"));
        }
        if rule.id.trim().is_empty() {
            rule.id = uuid::Uuid::new_v4().to_string();
        }
        let list = {
            let db = self.db.lock().await;
            db.upsert_ng_word_rule(&rule)?;
            db.list_ng_word_rules()?
        };
        *self.cached_ng_word_rules.write().await = Arc::new(list.clone());
        self.emit(AppEvent::ng_word_rules_updated(list.clone()));
        Ok(list)
    }

    pub async fn delete_ng_word_rule(&self, id: &str) -> Result<Vec<NgWordRule>> {
        let list = {
            let db = self.db.lock().await;
            db.delete_ng_word_rule(id)?;
            db.list_ng_word_rules()?
        };
        *self.cached_ng_word_rules.write().await = Arc::new(list.clone());
        self.emit(AppEvent::ng_word_rules_updated(list.clone()));
        Ok(list)
    }

    // ==================== OBS WebSocket v5 連携 ====================

    pub async fn get_obs_ws_config(&self) -> ObsWsConfig {
        self.obs_ws_config.read().await.clone()
    }

    pub async fn save_obs_ws_config(&self, cfg: ObsWsConfig) -> Result<ObsWsConfig> {
        {
            let db = self.db.lock().await;
            db.set_obs_ws_config(&cfg)?;
        }
        *self.obs_ws_config.write().await = cfg.clone();
        if !cfg.enabled {
            self.obs_ws.disconnect().await;
            let st = self.obs_ws.get_status().await;
            self.emit(AppEvent::obs_ws_status_changed(st));
        }
        Ok(cfg)
    }

    pub async fn get_obs_ws_status(&self) -> ObsWsStatus {
        self.obs_ws.get_status().await
    }

    pub async fn connect_obs_ws(&self) -> Result<ObsWsStatus> {
        let cfg = self.obs_ws_config.read().await.clone();
        self.obs_ws
            .connect(cfg, self.obs_ws_event_tx.clone())
            .await?;
        let st = self.obs_ws.get_status().await;
        Ok(st)
    }

    pub async fn disconnect_obs_ws(&self) -> ObsWsStatus {
        self.obs_ws.disconnect().await;
        let st = self.obs_ws.get_status().await;
        self.emit(AppEvent::obs_ws_status_changed(st.clone()));
        st
    }

    pub async fn refresh_obs_scenes(&self) -> Result<()> {
        self.obs_ws.refresh_scenes().await
    }

    async fn execute_obs_rule_with(
        obs: Arc<ObsWsManager>,
        rule: &ObsAutomationRule,
    ) -> Result<()> {
        match rule.action_type {
            ObsActionType::SwitchScene => {
                obs.switch_scene(&rule.target_scene).await?;
            }
            ObsActionType::SetSceneItemVisible => {
                let applied = obs
                    .set_scene_item_visible(
                        &rule.target_scene,
                        &rule.target_source,
                        Some(rule.set_visible),
                    )
                    .await?;
                if rule.auto_revert_ms > 0 {
                    let scene = rule.target_scene.clone();
                    let source = rule.target_source.clone();
                    let delay = rule.auto_revert_ms as u64;
                    tokio::spawn(async move {
                        tokio::time::sleep(Duration::from_millis(delay)).await;
                        let _ = obs
                            .set_scene_item_visible(&scene, &source, Some(!applied))
                            .await;
                    });
                }
            }
            ObsActionType::ToggleSceneItem => {
                let applied = obs
                    .set_scene_item_visible(&rule.target_scene, &rule.target_source, None)
                    .await?;
                if rule.auto_revert_ms > 0 {
                    let scene = rule.target_scene.clone();
                    let source = rule.target_source.clone();
                    let delay = rule.auto_revert_ms as u64;
                    tokio::spawn(async move {
                        tokio::time::sleep(Duration::from_millis(delay)).await;
                        let _ = obs
                            .set_scene_item_visible(&scene, &source, Some(!applied))
                            .await;
                    });
                }
            }
        }
        Ok(())
    }

    async fn execute_obs_rule(&self, rule: &ObsAutomationRule) -> Result<()> {
        Self::execute_obs_rule_with(Arc::clone(&self.obs_ws), rule).await
    }

    pub async fn test_obs_rule(&self, rule_id: &str) -> Result<()> {
        let rule = self
            .obs_ws_config
            .read()
            .await
            .rules
            .iter()
            .find(|r| r.id == rule_id)
            .cloned()
            .ok_or_else(|| anyhow!("指定された OBS 連動ルールが見つかりません"))?;
        self.execute_obs_rule(&rule).await
    }

    async fn evaluate_obs_rules_for_comment(
        &self,
        item: &CommentItem,
        amount_micros: u64,
        is_first_time: bool,
    ) {
        // OBS 未接続時はロックもクローンも行わず即座にスキップ
        if !self.obs_ws.is_connected() {
            return;
        }
        let amount_jpy = amount_micros / 1_000_000;
        let matched_rules: Vec<ObsAutomationRule> = {
            let cfg = self.obs_ws_config.read().await;
            if !cfg.enabled || cfg.rules.is_empty() {
                return;
            }
            cfg.rules
                .iter()
                .filter(|rule| {
                    if !rule.enabled {
                        return false;
                    }
                    match rule.trigger_type {
                        ObsTriggerType::SuperChatMinAmount => {
                            matches!(
                                item.event_kind,
                                Some(
                                    MonetizationEventKind::SuperChat
                                        | MonetizationEventKind::SuperSticker
                                )
                            ) && amount_jpy >= rule.min_amount_jpy
                        }
                        ObsTriggerType::Membership => matches!(
                            item.event_kind,
                            Some(
                                MonetizationEventKind::MembershipNew
                                    | MonetizationEventKind::MembershipMilestone
                                    | MonetizationEventKind::MembershipGift
                            )
                        ),
                        ObsTriggerType::FirstTime => is_first_time,
                        ObsTriggerType::Keyword => {
                            !rule.pattern.trim().is_empty()
                                && matches_pattern(
                                    &item.message,
                                    &rule.pattern,
                                    MatchMode::Contains,
                                    false,
                                )
                        }
                        ObsTriggerType::LotteryWinner | ObsTriggerType::Manual => false,
                    }
                })
                .cloned()
                .collect()
        };

        if matched_rules.is_empty() {
            return;
        }
        // OBS WebSocket の応答待ちでコメント処理ループが詰まらないよう非同期タスクへ分離
        let obs = Arc::clone(&self.obs_ws);
        tokio::spawn(async move {
            for rule in matched_rules {
                let _ = Self::execute_obs_rule_with(Arc::clone(&obs), &rule).await;
            }
        });
    }

    async fn evaluate_obs_rules_for_lottery(&self) {
        if !self.obs_ws.is_connected() {
            return;
        }
        let matched_rules: Vec<ObsAutomationRule> = {
            let cfg = self.obs_ws_config.read().await;
            if !cfg.enabled || cfg.rules.is_empty() {
                return;
            }
            cfg.rules
                .iter()
                .filter(|rule| rule.enabled && rule.trigger_type == ObsTriggerType::LotteryWinner)
                .cloned()
                .collect()
        };
        if matched_rules.is_empty() {
            return;
        }
        let obs = Arc::clone(&self.obs_ws);
        tokio::spawn(async move {
            for rule in matched_rules {
                let _ = Self::execute_obs_rule_with(Arc::clone(&obs), &rule).await;
            }
        });
    }

    // ==================== グローバルホットキー ＆ Stream Deck アクション実行 ====================

    pub async fn list_hotkey_bindings(&self) -> Vec<HotkeyBinding> {
        self.hotkey_bindings.read().await.clone()
    }

    pub async fn save_hotkey_bindings(
        &self,
        mut bindings: Vec<HotkeyBinding>,
    ) -> Result<Vec<HotkeyBinding>> {
        for b in bindings.iter_mut() {
            if b.id.trim().is_empty() {
                b.id = uuid::Uuid::new_v4().to_string();
            }
            b.key = b.key.trim().to_ascii_uppercase();
        }
        {
            let db = self.db.lock().await;
            db.set_hotkey_bindings(&bindings)?;
        }
        *self.hotkey_bindings.write().await = bindings.clone();
        self.hotkey_manager.update_bindings(bindings.clone());
        Ok(bindings)
    }

    pub async fn execute_hotkey_by_id(&self, binding_id: &str) -> Result<String> {
        let binding = self
            .hotkey_bindings
            .read()
            .await
            .iter()
            .find(|b| b.id == binding_id)
            .cloned()
            .ok_or_else(|| anyhow!("指定されたホットキー設定が見つかりません"))?;
        self.execute_automation_action(
            binding.action,
            &binding.target_id,
            &binding.secondary_target,
        )
        .await
    }

    pub async fn execute_automation_action(
        &self,
        action: AutomationActionKind,
        target_id: &str,
        secondary_target: &str,
    ) -> Result<String> {
        match action {
            AutomationActionKind::ClearPickup => {
                self.clear_picked_comment().await;
                Ok("スポットテロップを解除しました".to_string())
            }
            AutomationActionKind::PickLatestComment => {
                let latest = self
                    .recent_comments
                    .read()
                    .await
                    .iter()
                    .rev()
                    .find(|c| !c.hidden_from_overlay)
                    .cloned()
                    .ok_or_else(|| anyhow!("表示できる最新コメントがありません"))?;
                self.pick_comment(latest).await?;
                Ok("最新コメントをスポットテロップに表示しました".to_string())
            }
            AutomationActionKind::TriggerMediaRule => {
                self.test_media_reaction_rule(target_id).await?;
                Ok("リアクションステージを発動しました".to_string())
            }
            AutomationActionKind::ClearMedia => {
                self.clear_overlay_media();
                Ok("リアクションステージをクリアしました".to_string())
            }
            AutomationActionKind::EndPoll => {
                self.stop_poll().await;
                Ok("ライブアンケートを締め切りました".to_string())
            }
            AutomationActionKind::AdvanceQueue => {
                self.queue_promote_next().await;
                Ok("エントリーレーンの次メンバーを繰り上げました".to_string())
            }
            AutomationActionKind::ResetFirstTime => {
                self.reset_first_time_session_count().await?;
                Ok("ウェルカムカウンターをリセットしました".to_string())
            }
            AutomationActionKind::ToggleFeature => {
                let mut f = self.feature_flags.read().await.clone();
                match target_id {
                    "comment_display" => f.comment_display_enabled = !f.comment_display_enabled,
                    "word_highlight" => f.word_highlight_enabled = !f.word_highlight_enabled,
                    "word_counter" => f.word_counter_enabled = !f.word_counter_enabled,
                    "first_time_counter" => {
                        f.first_time_counter_enabled = !f.first_time_counter_enabled
                    }
                    "superchat" => f.superchat_enabled = !f.superchat_enabled,
                    "poll" => f.poll_enabled = !f.poll_enabled,
                    "pickup" => f.pickup_enabled = !f.pickup_enabled,
                    "queue" => f.queue_enabled = !f.queue_enabled,
                    "media_reaction" => f.media_reaction_enabled = !f.media_reaction_enabled,
                    "ng_word_filter" => f.ng_word_filter_enabled = !f.ng_word_filter_enabled,
                    "obs_overlay" => f.obs_overlay_enabled = !f.obs_overlay_enabled,
                    _ => return Err(anyhow!("不明な機能キー: {}", target_id)),
                }
                self.update_feature_flags(f).await?;
                Ok(format!("機能 ({}) の ON/OFF を切り替えました", target_id))
            }
            AutomationActionKind::ObsSwitchScene => {
                self.obs_ws.switch_scene(target_id).await?;
                Ok(format!("OBS シーンを「{}」へ切り替えました", target_id))
            }
            AutomationActionKind::ObsToggleSource => {
                let vis = self
                    .obs_ws
                    .set_scene_item_visible(target_id, secondary_target, None)
                    .await?;
                Ok(format!(
                    "OBS ソース「{}」を{}にしました",
                    secondary_target,
                    if vis { "表示" } else { "非表示" }
                ))
            }
        }
    }

    // ==================== 配信プロファイル切替 ====================

    pub async fn list_stream_profiles(&self) -> Result<Vec<StreamProfileSummary>> {
        let active_id = self.active_profile_id.read().await.clone();
        let db = self.db.lock().await;
        let list = db.list_stream_profiles()?;
        Ok(list
            .into_iter()
            .map(|p| StreamProfileSummary {
                is_active: !active_id.is_empty() && p.id == active_id,
                id: p.id,
                name: p.name,
                description: p.description,
                updated_at_ms: p.updated_at_ms,
            })
            .collect())
    }

    pub async fn save_current_as_profile(
        &self,
        id: Option<String>,
        name: &str,
        description: &str,
    ) -> Result<Vec<StreamProfileSummary>> {
        let trimmed = name.trim();
        if trimmed.is_empty() {
            return Err(anyhow!("プロファイル名を入力してください"));
        }
        let prof_id = id
            .filter(|s| !s.trim().is_empty())
            .unwrap_or_else(|| uuid::Uuid::new_v4().to_string());
        let flags = self.feature_flags.read().await.clone();
        let overlay = self.overlay_state.config.read().await.clone();
        let highlight_enabled_map: HashMap<String, bool> = self
            .cached_highlight_rules
            .read()
            .await
            .iter()
            .map(|r| (r.id.clone(), r.enabled))
            .collect();
        let counter_enabled_map: HashMap<String, bool> = self
            .cached_word_counters
            .read()
            .await
            .iter()
            .map(|c| (c.id.clone(), c.enabled))
            .collect();
        let media_enabled_map: HashMap<String, bool> = self
            .cached_media_rules
            .read()
            .await
            .iter()
            .map(|r| (r.id.clone(), r.enabled))
            .collect();
        let ng_word_enabled_map: HashMap<String, bool> = self
            .cached_ng_word_rules
            .read()
            .await
            .iter()
            .map(|r| (r.id.clone(), r.enabled))
            .collect();

        let prof = StreamProfile {
            id: prof_id.clone(),
            name: trimmed.to_string(),
            description: description.trim().to_string(),
            feature_flags: flags,
            overlay_config: overlay,
            highlight_enabled_map,
            counter_enabled_map,
            media_enabled_map,
            ng_word_enabled_map,
            updated_at_ms: Utc::now().timestamp_millis(),
        };
        {
            let db = self.db.lock().await;
            db.upsert_stream_profile(&prof)?;
            db.set_active_profile_id(&prof_id)?;
        }
        *self.active_profile_id.write().await = prof_id;
        let summaries = self.list_stream_profiles().await?;
        self.emit(AppEvent::profiles_updated(summaries.clone()));
        Ok(summaries)
    }

    pub async fn create_template_profile(
        &self,
        template_id: &str,
        name: &str,
    ) -> Result<Vec<StreamProfileSummary>> {
        let prof = profile::build_preset_profile(template_id, name);
        {
            let db = self.db.lock().await;
            db.upsert_stream_profile(&prof)?;
        }
        let summaries = self.list_stream_profiles().await?;
        self.emit(AppEvent::profiles_updated(summaries.clone()));
        Ok(summaries)
    }

    pub async fn apply_stream_profile(&self, id: &str) -> Result<Vec<StreamProfileSummary>> {
        let prof = {
            let db = self.db.lock().await;
            db.get_stream_profile(id)?
                .ok_or_else(|| anyhow!("指定されたプロファイルが見つかりません"))?
        };
        {
            let db = self.db.lock().await;
            db.apply_rule_enabled_maps(
                &prof.highlight_enabled_map,
                &prof.counter_enabled_map,
                &prof.media_enabled_map,
                &prof.ng_word_enabled_map,
            )?;
            db.set_active_profile_id(&prof.id)?;
        }
        *self.active_profile_id.write().await = prof.id.clone();

        // キャッシュを最新化
        let (h_rules, c_list, m_rules, ng_rules) = {
            let db = self.db.lock().await;
            (
                db.list_highlight_rules()?,
                db.list_word_counters()?,
                db.list_media_reaction_rules()?,
                db.list_ng_word_rules()?,
            )
        };
        *self.cached_highlight_rules.write().await = Arc::new(h_rules.clone());
        *self.cached_word_counters.write().await = Arc::new(c_list.clone());
        *self.cached_media_rules.write().await = Arc::new(m_rules.clone());
        *self.cached_ng_word_rules.write().await = Arc::new(ng_rules.clone());

        // オーバーレイと機能フラグを反映（ポート番号と先行版更新アナウンス設定は現在の値を維持）
        let mut next_overlay = prof.overlay_config.clone();
        next_overlay.port = self.overlay_state.config.read().await.port;
        self.save_overlay_config_and_restart(next_overlay).await?;
        let mut next_flags = prof.feature_flags.clone();
        next_flags.include_prerelease_updates =
            self.feature_flags.read().await.include_prerelease_updates;
        self.update_feature_flags(next_flags).await?;

        self.emit(AppEvent::highlight_rules_updated(h_rules));
        self.emit(AppEvent::counters_updated(c_list));
        self.emit(AppEvent::media_rules_updated(m_rules));
        self.emit(AppEvent::ng_word_rules_updated(ng_rules));

        let summaries = self.list_stream_profiles().await?;
        self.emit(AppEvent::profiles_updated(summaries.clone()));
        self.emit(AppEvent::system_notice(
            "success",
            format!("配信プロファイル「{}」へ切り替えました", prof.name),
        ));
        Ok(summaries)
    }

    pub async fn delete_stream_profile(&self, id: &str) -> Result<Vec<StreamProfileSummary>> {
        {
            let db = self.db.lock().await;
            db.delete_stream_profile(id)?;
            if *self.active_profile_id.read().await == id {
                db.set_active_profile_id("")?;
            }
        }
        if *self.active_profile_id.read().await == id {
            self.active_profile_id.write().await.clear();
        }
        let summaries = self.list_stream_profiles().await?;
        self.emit(AppEvent::profiles_updated(summaries.clone()));
        Ok(summaries)
    }

    // ==================== バックアップ / 引っ越し (ZIP) ====================

    pub async fn export_backup_zip(&self, dest_path: &str) -> Result<BackupExportResult> {
        // DB ロックは整合性スナップショット作成時のみ保持し、ZIP 圧縮・メディアコピーはロック外で並列実行
        let (temp_dir, temp_db) = {
            let db = self.db.lock().await;
            backup::stage_db_snapshot_for_export(&db)?
        };
        let media_dir = self.media_dir.clone();
        let dest = PathBuf::from(dest_path);
        tokio::task::spawn_blocking(move || {
            backup::finalize_backup_zip_from_snapshot(&temp_dir, &temp_db, &media_dir, &dest)
        })
        .await
        .map_err(|e| anyhow!("バックアップ出力タスクに失敗しました: {}", e))?
    }

    pub async fn import_backup_zip(&self, zip_path: &str) -> Result<BackupImportResult> {
        // ZIP 展開・SHA-256・整合性チェックは DB ロック外かつブロッキングスレッドで実行
        let zip_buf = PathBuf::from(zip_path);
        let staged = tokio::task::spawn_blocking(move || {
            backup::stage_and_validate_backup_zip(&zip_buf)
        })
        .await
        .map_err(|e| anyhow!("バックアップ検証タスクに失敗しました: {}", e))??;

        let res = {
            let mut db = self.db.lock().await;
            backup::apply_staged_backup_zip(&mut db, &self.db_path, &self.media_dir, staged)?
        };
        // DB 復元後に全ランタイム状態・キャッシュ・OBS オーバーレイを再同期
        let (
            overlay_cfg,
            mut remote_cfg,
            flags,
            h_rules,
            c_list,
            m_rules,
            ng_rules,
            obs_cfg,
            hotkeys,
            m_cfg,
            ft_cfg,
            total_ft,
            mon_items,
            poll_cfg,
            q_state,
            active_prof,
        ) = {
            let db = self.db.lock().await;
            let mut r_cfg = db.get_remote_access_config()?;
            // バックアップ復元によって無認証 LAN 公開状態になることを防止（安全側へ自動補正）
            if r_cfg.allow_lan_access
                && (!r_cfg.require_pin || r_cfg.pin_code.trim().is_empty())
            {
                r_cfg.require_pin = true;
                if r_cfg.pin_code.trim().is_empty() {
                    r_cfg.pin_code = crate::remote::generate_pin_code();
                }
                let _ = db.set_remote_access_config(&r_cfg);
            }
            (
                db.get_overlay_config()?,
                r_cfg,
                db.get_feature_flags()?,
                db.list_highlight_rules()?,
                db.list_word_counters()?,
                db.list_media_reaction_rules()?,
                db.list_ng_word_rules()?,
                db.get_obs_ws_config()?,
                db.get_hotkey_bindings()?,
                db.get_media_reaction_config()?,
                db.get_first_time_config()?,
                db.count_all_time_first_timers()?,
                db.list_monetization_events(150)?,
                db.get_poll_config()?,
                db.get_queue_state()?,
                db.get_active_profile_id()?,
            )
        };
        if remote_cfg.pin_code.trim().is_empty() {
            remote_cfg.pin_code = crate::remote::generate_pin_code();
        }

        *self.remote_config.write().await = remote_cfg.clone();
        self.overlay_state.update_remote_config(remote_cfg).await;
        *self.cached_highlight_rules.write().await = Arc::new(h_rules.clone());
        *self.cached_word_counters.write().await = Arc::new(c_list.clone());
        *self.cached_media_rules.write().await = Arc::new(m_rules.clone());
        *self.cached_ng_word_rules.write().await = Arc::new(ng_rules.clone());
        let obs_enabled = obs_cfg.enabled;
        *self.obs_ws_config.write().await = obs_cfg;
        if !obs_enabled {
            self.obs_ws.disconnect().await;
        }
        *self.hotkey_bindings.write().await = hotkeys.clone();
        self.hotkey_manager.update_bindings(hotkeys);
        *self.media_config.lock().await = m_cfg.clone();
        *self.active_profile_id.write().await = active_prof;
        let ft_snapshot = {
            let mut ft = self.first_time_state.lock().await;
            ft.config = ft_cfg;
            ft.total_detected_all_time = total_ft;
            ft.clone()
        };
        let poll_snapshot = {
            let mut pr = self.poll_runtime.lock().await;
            pr.state.config = poll_cfg;
            pr.state.clone()
        };
        *self.queue_runtime.lock().await = QueueRuntime::from_state(q_state.clone());

        self.save_overlay_config_and_restart(overlay_cfg).await?;
        self.update_feature_flags(flags).await?;

        self.emit(AppEvent::highlight_rules_updated(h_rules));
        self.emit(AppEvent::counters_updated(c_list));
        self.emit(AppEvent::media_rules_updated(m_rules));
        self.emit(AppEvent::media_config_updated(m_cfg));
        self.emit(AppEvent::ng_word_rules_updated(ng_rules));
        self.emit(AppEvent::first_time_updated(ft_snapshot));
        self.emit(AppEvent::poll_updated(poll_snapshot));
        self.emit(AppEvent::monetization_updated(mon_items));
        self.emit(AppEvent::queue_updated(q_state));
        self.notify_users_changed();
        if let Ok(profs) = self.list_stream_profiles().await {
            self.emit(AppEvent::profiles_updated(profs));
        }
        let _ = self.reload_mods().await;

        Ok(res)
    }

    // ==================== 演出 MOD 管理（リアクション / テーマ / 独自オーバーレイ） ====================

    pub async fn list_installed_mods(&self) -> Vec<InstalledMod> {
        self.installed_mods.read().await.clone()
    }

    pub fn mods_folder_path_string(&self) -> String {
        self.mods_dir.to_string_lossy().to_string()
    }

    pub async fn reload_mods(&self) -> Result<Vec<InstalledMod>> {
        let states = {
            let db = self.db.lock().await;
            db.get_mod_states()?
        };
        let mods_dir = self.mods_dir.clone();
        let scanned = tokio::task::spawn_blocking(move || mods::scan_installed_mods(&mods_dir, &states))
            .await
            .map_err(|e| anyhow!("MOD スキャンに失敗しました: {}", e))?;
        *self.installed_mods.write().await = scanned.clone();
        {
            let mut script_rt = self.mod_script_runtime.lock().await;
            script_rt.reload_from_mods(&self.mods_dir, &scanned);
            self.has_active_mod_scripts
                .store(script_rt.has_any_scripts(), Ordering::Relaxed);
        }
        self.overlay_state.update_mods(scanned.clone()).await;
        self.emit(AppEvent::mods_updated(scanned.clone()));
        Ok(scanned)
    }

    pub async fn import_mod_archive(&self, archive_path: &str) -> Result<InstalledMod> {
        let _mod_lock = self.mod_states_lock.lock().await;
        let mut states = {
            let db = self.db.lock().await;
            db.get_mod_states()?
        };
        let mods_dir = self.mods_dir.clone();
        let archive = PathBuf::from(archive_path.trim().trim_matches('"'));
        let (imported, updated_states) = tokio::task::spawn_blocking(move || {
            let m = mods::import_mod_archive(&mods_dir, &archive, &mut states)?;
            Ok::<(InstalledMod, HashMap<String, ModSavedState>), anyhow::Error>((m, states))
        })
        .await
        .map_err(|e| anyhow!("MOD 導入処理に失敗しました: {}", e))??;

        {
            let db = self.db.lock().await;
            db.set_mod_states(&updated_states)?;
        }
        let _ = self.reload_mods().await?;
        Ok(imported)
    }

    pub async fn set_mod_enabled(&self, mod_id: &str, enabled: bool) -> Result<Vec<InstalledMod>> {
        let _mod_lock = self.mod_states_lock.lock().await;
        let mut states = {
            let db = self.db.lock().await;
            db.get_mod_states()?
        };
        let entry = states.entry(mod_id.to_string()).or_insert(ModSavedState {
            enabled,
            installed_at_ms: Utc::now().timestamp_millis(),
        });
        entry.enabled = enabled;
        {
            let db = self.db.lock().await;
            db.set_mod_states(&states)?;
        }
        self.reload_mods().await
    }

    pub async fn uninstall_mod(&self, mod_id: &str) -> Result<Vec<InstalledMod>> {
        let _mod_lock = self.mod_states_lock.lock().await;
        let mut states = {
            let db = self.db.lock().await;
            db.get_mod_states()?
        };
        let mods_dir = self.mods_dir.clone();
        let id = mod_id.to_string();
        let updated_states = tokio::task::spawn_blocking(move || {
            mods::uninstall_mod(&mods_dir, &id, &mut states)?;
            Ok::<HashMap<String, ModSavedState>, anyhow::Error>(states)
        })
        .await
        .map_err(|e| anyhow!("MOD 削除処理に失敗しました: {}", e))??;

        {
            let db = self.db.lock().await;
            db.set_mod_states(&updated_states)?;
        }
        self.reload_mods().await
    }

    pub async fn test_mod_reaction_effect(
        &self,
        mod_id: &str,
        effect_id: &str,
        params_json: &str,
        preview_only: bool,
    ) -> Result<()> {
        let (mod_name, ef_name, default_dur) = {
            let mods = self.installed_mods.read().await;
            let m = mods
                .iter()
                .find(|x| x.id == mod_id && x.enabled && x.load_error.is_none())
                .ok_or_else(|| anyhow!("有効な MOD が見つかりません: {}", mod_id))?;
            let ef = m
                .reaction_effects
                .iter()
                .find(|e| e.effect_id == effect_id)
                .ok_or_else(|| anyhow!("指定された演出が見つかりません: {}", effect_id))?;
            (m.name.clone(), ef.name.clone(), ef.default_duration_ms)
        };

        let now_ms = Utc::now().timestamp_millis();
        let trigger = crate::models::MediaTriggerEvent {
            event_id: format!("mod-test-{}", uuid::Uuid::new_v4()),
            rule_id: format!("mod-test:{}:{}", mod_id, effect_id),
            rule_name: format!("{} / {}", mod_name, ef_name),
            effect_type: crate::models::MediaEffectType::Mod,
            media_url: String::new(),
            media_kind: crate::models::MediaKind::Image,
            sound_url: None,
            sound_volume: 85,
            animation: crate::models::MediaAnimationKind::PopIn,
            position: crate::models::MediaPosition::Center,
            duration_ms: default_dur,
            width_percent: 45,
            volume: 80,
            particle_count: 24,
            particle_size: 64,
            particle_speed: 100,
            gravity: 100,
            particle_text: String::new(),
            ambient_preset: "snow".to_string(),
            caption: format!("{} テスト再生", ef_name),
            triggered_by: "テスト配信者".to_string(),
            triggered_at_ms: now_ms,
            mod_id: mod_id.to_string(),
            mod_effect_id: effect_id.to_string(),
            mod_params_json: if params_json.trim().is_empty() {
                "{}".to_string()
            } else {
                params_json.to_string()
            },
        };

        if preview_only {
            self.overlay_state.trigger_preview_media(trigger);
        } else {
            self.overlay_state.trigger_media(trigger.clone());
            self.emit(AppEvent::media_triggered(trigger));
        }
        Ok(())
    }

    /// コメント・スパチャ・初見イベントに対する MOD ロジックスクリプト評価
    async fn evaluate_mod_scripts_for_comment(
        &self,
        item: &CommentItem,
        amount_micros: u64,
        is_first_time: bool,
    ) {
        let actions = {
            let mut rt = self.mod_script_runtime.lock().await;
            if !rt.has_any_scripts() {
                return;
            }
            rt.dispatch_comment(item, amount_micros, is_first_time)
        };
        if !actions.is_empty() {
            self.execute_mod_script_actions(actions, Some(item), false)
                .await;
        }
    }

    /// 抽選当選イベントに対する MOD ロジックスクリプト評価
    async fn evaluate_mod_scripts_for_lottery(&self, result: &LotteryResult) {
        let actions = {
            let mut rt = self.mod_script_runtime.lock().await;
            if !rt.has_any_scripts() {
                return;
            }
            rt.dispatch_lottery(result)
        };
        if !actions.is_empty() {
            self.execute_mod_script_actions(actions, None, false).await;
        }
    }

    /// ロジックスクリプトが生成したアクション群を安全に Stosup 各機能へ反映する
    async fn execute_mod_script_actions(
        &self,
        actions: Vec<ModScriptAction>,
        source_comment: Option<&CommentItem>,
        preview_only: bool,
    ) {
        let flags = self.feature_flags.read().await.clone();
        let now_ms = Utc::now().timestamp_millis();
        let triggered_by = source_comment
            .map(|c| c.user_name.clone())
            .unwrap_or_else(|| "MOD スクリプト".to_string());

        for action in actions {
            match action {
                ModScriptAction::TriggerModEffect {
                    mod_id,
                    effect_id,
                    params_json,
                    caption,
                    duration_ms,
                } => {
                    let found = {
                        let mods = self.installed_mods.read().await;
                        mods.iter()
                            .find(|m| m.id == mod_id && m.enabled && m.load_error.is_none())
                            .and_then(|m| {
                                m.reaction_effects
                                    .iter()
                                    .find(|e| e.effect_id == effect_id)
                                    .map(|e| (m.name.clone(), e.name.clone(), e.default_duration_ms))
                            })
                    };
                    let Some((mod_name, ef_name, default_dur)) = found else {
                        continue;
                    };
                    let trigger = MediaTriggerEvent {
                        event_id: format!("mod-script-{}", uuid::Uuid::new_v4()),
                        rule_id: format!("mod-script:{}:{}", mod_id, effect_id),
                        rule_name: format!("{} / {}", mod_name, ef_name),
                        effect_type: MediaEffectType::Mod,
                        media_url: String::new(),
                        media_kind: MediaKind::Image,
                        sound_url: None,
                        sound_volume: 85,
                        animation: MediaAnimationKind::PopIn,
                        position: MediaPosition::Center,
                        duration_ms: duration_ms.unwrap_or(default_dur),
                        width_percent: 45,
                        volume: 80,
                        particle_count: 24,
                        particle_size: 64,
                        particle_speed: 100,
                        gravity: 100,
                        particle_text: String::new(),
                        ambient_preset: "snow".to_string(),
                        caption,
                        triggered_by: triggered_by.clone(),
                        triggered_at_ms: now_ms,
                        mod_id,
                        mod_effect_id: effect_id,
                        mod_params_json: params_json,
                    };
                    if preview_only {
                        self.overlay_state.trigger_preview_media(trigger);
                    } else if flags.media_reaction_enabled {
                        if flags.obs_overlay_enabled {
                            self.overlay_state.trigger_media(trigger.clone());
                        }
                        self.emit(AppEvent::media_triggered(trigger));
                    }
                }
                ModScriptAction::TriggerBuiltinEffect {
                    effect_type,
                    caption,
                    particle_text,
                    particle_count,
                    duration_ms,
                } => {
                    let parsed = match MediaEffectType::from_str_lossy(&effect_type) {
                        MediaEffectType::Mod => MediaEffectType::Confetti,
                        other => other,
                    };
                    let p_text = if particle_text.is_empty() {
                        "🎉,✨,★,👏".to_string()
                    } else {
                        particle_text
                    };
                    let trigger = MediaTriggerEvent {
                        event_id: format!("mod-script-builtin-{}", uuid::Uuid::new_v4()),
                        rule_id: format!("mod-script-builtin:{}", parsed.as_str()),
                        rule_name: format!("MOD スクリプト ({})", parsed.as_str()),
                        effect_type: parsed,
                        media_url: String::new(),
                        media_kind: MediaKind::Image,
                        sound_url: None,
                        sound_volume: 85,
                        animation: MediaAnimationKind::PopIn,
                        position: MediaPosition::Center,
                        duration_ms: duration_ms.unwrap_or(4200),
                        width_percent: 42,
                        volume: 80,
                        particle_count: particle_count.unwrap_or(36),
                        particle_size: 40,
                        particle_speed: 80,
                        gravity: 70,
                        particle_text: p_text,
                        ambient_preset: "sparkle".to_string(),
                        caption,
                        triggered_by: triggered_by.clone(),
                        triggered_at_ms: now_ms,
                        mod_id: String::new(),
                        mod_effect_id: String::new(),
                        mod_params_json: "{}".to_string(),
                    };
                    if preview_only {
                        self.overlay_state.trigger_preview_media(trigger);
                    } else if flags.media_reaction_enabled {
                        if flags.obs_overlay_enabled {
                            self.overlay_state.trigger_media(trigger.clone());
                        }
                        self.emit(AppEvent::media_triggered(trigger));
                    }
                }
                ModScriptAction::TriggerMediaRule { rule_name_or_id } => {
                    let needle = rule_name_or_id.to_lowercase();
                    let found_rule = {
                        self.cached_media_rules
                            .read()
                            .await
                            .iter()
                            .find(|r| r.id == rule_name_or_id || r.name.to_lowercase() == needle)
                            .cloned()
                    };
                    if let Some(rule) = found_rule {
                        if rule_has_playable_content(&rule) {
                            let sample_msg = source_comment
                                .map(|c| c.message.as_str())
                                .unwrap_or(&rule.name);
                            let trig = build_trigger_event(&rule, &triggered_by, sample_msg, now_ms);
                            if preview_only {
                                self.overlay_state.trigger_preview_media(trig);
                            } else if flags.media_reaction_enabled {
                                if flags.obs_overlay_enabled {
                                    self.overlay_state.trigger_media(trig.clone());
                                }
                                self.emit(AppEvent::media_triggered(trig));
                            }
                        }
                    }
                }
                ModScriptAction::ClearMedia => {
                    if !preview_only {
                        self.overlay_state.clear_media();
                    }
                }
                ModScriptAction::PickupCurrentComment => {
                    if let Some(c) = source_comment {
                        if preview_only {
                            self.overlay_state
                                .update_preview_picked_comment(PickedCommentState {
                                    comment: Some(c.clone()),
                                    picked_at_ms: Some(now_ms),
                                })
                                .await;
                        } else if flags.pickup_enabled {
                            let _ = self.pick_comment(c.clone()).await;
                        }
                    }
                }
                ModScriptAction::ClearPickup => {
                    if !preview_only && flags.pickup_enabled {
                        let _ = self.clear_picked_comment().await;
                    }
                }
                ModScriptAction::ObsSwitchScene { scene_name } => {
                    if !preview_only && self.obs_ws.is_connected() {
                        if let Ok(permit) = Arc::clone(&self.obs_pulse_semaphore).try_acquire_owned()
                        {
                            let obs = Arc::clone(&self.obs_ws);
                            tokio::spawn(async move {
                                let _permit = permit;
                                let _ = obs.switch_scene(&scene_name).await;
                            });
                        }
                    }
                }
                ModScriptAction::ObsSetSourceVisible {
                    scene_name,
                    source_name,
                    visible,
                } => {
                    if !preview_only && self.obs_ws.is_connected() {
                        if let Ok(permit) = Arc::clone(&self.obs_pulse_semaphore).try_acquire_owned()
                        {
                            let obs = Arc::clone(&self.obs_ws);
                            tokio::spawn(async move {
                                let _permit = permit;
                                let _ = obs
                                    .set_scene_item_visible(&scene_name, &source_name, Some(visible))
                                    .await;
                            });
                        }
                    }
                }
                ModScriptAction::ObsPulseSource {
                    scene_name,
                    source_name,
                    duration_ms,
                } => {
                    if !preview_only && self.obs_ws.is_connected() {
                        if let Ok(permit) = Arc::clone(&self.obs_pulse_semaphore).try_acquire_owned()
                        {
                            let obs = Arc::clone(&self.obs_ws);
                            tokio::spawn(async move {
                                let _permit = permit;
                                if obs
                                    .set_scene_item_visible(&scene_name, &source_name, Some(true))
                                    .await
                                    .is_ok()
                                {
                                    tokio::time::sleep(Duration::from_millis(duration_ms)).await;
                                    let _ = obs
                                        .set_scene_item_visible(
                                            &scene_name,
                                            &source_name,
                                            Some(false),
                                        )
                                        .await;
                                }
                            });
                        }
                    }
                }
                ModScriptAction::Notify { level, message } => {
                    self.emit(AppEvent::system_notice(level, message));
                }
            }
        }
    }

    /// ロジックスクリプト（.rhai）を手動テスト実行し、発生したアクション説明一覧を返す
    pub async fn test_mod_logic_script(
        &self,
        mod_id: &str,
        script_id: &str,
        sample_message: &str,
        preview_only: bool,
    ) -> Result<Vec<String>> {
        let now_ms = Utc::now().timestamp_millis();
        let msg = if sample_message.trim().is_empty() {
            "草 www テストコメント！".to_string()
        } else {
            sample_message.trim().to_string()
        };
        let sample_comment = CommentItem {
            from_other_channel: false,
            id: format!("mod-script-test-{}", now_ms),
            session_id: "mod-script-test".to_string(),
            platform: PlatformKind::Demo,
            user_id: "mod-test-user".to_string(),
            user_name: "テスト視聴者".to_string(),
            user_icon_url: demo::make_svg_avatar("%2338bdf8", "テ"),
            user_memo: String::new(),
            is_first_time: false,
            message: msg,
            message_runs: Vec::new(),
            timestamp_ms: now_ms,
            is_owner: false,
            is_moderator: false,
            is_member: true,
            is_banned: false,
            is_ng_masked: false,
            hidden_from_overlay: false,
            highlight_rule_id: None,
            bubble_bg_color: None,
            bubble_text_color: None,
            bubble_border_color: None,
            event_kind: None,
            amount_display: None,
            event_accent_color: None,
        };

        let actions = {
            let mut rt = self.mod_script_runtime.lock().await;
            rt.test_script(mod_id, script_id, &sample_comment, 0)
                .map_err(|e| anyhow!(e))?
        };
        let descriptions: Vec<String> = actions.iter().map(|a| a.describe()).collect();
        if !actions.is_empty() {
            self.execute_mod_script_actions(actions, Some(&sample_comment), preview_only)
                .await;
        }
        Ok(descriptions)
    }

    pub async fn list_mod_script_logs(&self, limit: usize) -> Vec<ModScriptLogEntry> {
        self.mod_script_runtime.lock().await.list_logs(limit)
    }

    pub async fn clear_mod_script_logs(&self) {
        self.mod_script_runtime.lock().await.clear_logs();
    }

    // ==================== オンエアレポート ====================

    pub async fn list_stream_sessions(&self, limit: usize) -> Result<Vec<StreamSessionSummary>> {
        let db = self.db.lock().await;
        db.list_stream_session_summaries(limit)
    }

    pub async fn get_on_air_report(&self, session_id: &str) -> Result<OnAirReportDto> {
        // DB 読み出し直後にロックを解放し、重いトークン集計・ソートはブロッキングスレッドへ逃がす
        let (summary, rows) = {
            let db = self.db.lock().await;
            let summary = db
                .get_stream_session_summary(session_id)?
                .ok_or_else(|| anyhow!("指定された配信セッションが見つかりません"))?;
            let rows = db.list_session_comments(session_id)?;
            (summary, rows)
        };
        tokio::task::spawn_blocking(move || report::build_on_air_report_from_rows(summary, &rows))
            .await
            .map_err(|e| anyhow!("レポート集計タスクに失敗しました: {}", e))
    }

    pub async fn delete_stream_session(&self, session_id: &str) -> Result<Vec<StreamSessionSummary>> {
        let db = self.db.lock().await;
        db.delete_stream_session(session_id)?;
        db.list_stream_session_summaries(50)
    }

    pub async fn export_report_csv(&self, session_id: &str, dest_path: &str) -> Result<String> {
        let rows = {
            let db = self.db.lock().await;
            db.list_session_comments(session_id)?
        };
        let dest = PathBuf::from(dest_path);
        tokio::task::spawn_blocking(move || report::write_session_csv_from_rows(&rows, &dest))
            .await
            .map_err(|e| anyhow!("CSV 出力タスクに失敗しました: {}", e))?
    }

    pub async fn export_report_json(&self, session_id: &str, dest_path: &str) -> Result<String> {
        let (summary, rows) = {
            let db = self.db.lock().await;
            let summary = db
                .get_stream_session_summary(session_id)?
                .ok_or_else(|| anyhow!("指定された配信セッションが見つかりません"))?;
            let rows = db.list_session_comments(session_id)?;
            (summary, rows)
        };
        let dest = PathBuf::from(dest_path);
        tokio::task::spawn_blocking(move || {
            report::write_session_json_from_rows(summary, &rows, &dest)
        })
        .await
        .map_err(|e| anyhow!("JSON 出力タスクに失敗しました: {}", e))?
    }

    // ==================== オーバーレイスタジオ: プレビュー専用テスト演出送信 ====================

    /// デザイン調整時にプレビュー専用環境（/overlay/preview/*）へサンプルデータを即時送信する。
    /// 本番オーバーレイ（/overlay/*）や本番の配信データ・DB には一切影響しない。
    pub async fn send_overlay_test_event(&self, target: &str) -> Result<String> {
        let now_ms = Utc::now().timestamp_millis();
        let seq = {
            let mut store = self.overlay_state.preview_store.write().await;
            store.sample_seq = store.sample_seq.wrapping_add(1);
            store.sample_seq
        };

        match target {
            "comments" => {
                let (user_name, color, initial, msg, is_first, is_member, stamp_bg, stamp_glyph) =
                    match seq % 3 {
                        0 => (
                            "スタジオ視聴者",
                            "%232563eb",
                            "視",
                            "プレビュー確認用のコメントです！文字の縁取りや背景の透過をチェックできます。",
                            false,
                            true,
                            "%23eab308",
                            "OK",
                        ),
                        1 => (
                            "初見のねこ",
                            "%23f59e0b",
                            "ね",
                            "初見です！レイアウトめっちゃ見やすいですね！",
                            true,
                            false,
                            "%2310b981",
                            "GG",
                        ),
                        _ => (
                            "さくらもち",
                            "%23ec4899",
                            "さ",
                            "スタンプ混在コメントの表示バランス確認テストです！",
                            false,
                            true,
                            "%23ec4899",
                            "★",
                        ),
                    };
                let stamp_url = format!(
                    "data:image/svg+xml;utf8,<svg xmlns='http://www.w3.org/2000/svg' viewBox='0 0 48 48'>\
                     <rect width='48' height='48' rx='10' fill='{}'/>\
                     <text x='50%25' y='55%25' dominant-baseline='middle' text-anchor='middle' \
                     fill='white' font-family='sans-serif' font-weight='bold' font-size='20'>{}</text></svg>",
                    stamp_bg, stamp_glyph
                );
                let sample = CommentItem {
                    from_other_channel: false,
                    id: format!("preview-c-{}-{}", now_ms, seq),
                    session_id: "preview".to_string(),
                    platform: PlatformKind::Demo,
                    user_id: format!("preview-user-{}", seq % 3),
                    user_name: user_name.to_string(),
                    user_icon_url: demo::make_svg_avatar(color, initial),
                    user_memo: String::new(),
                    is_first_time: is_first,
                    message: format!("{} :preview_stamp:", msg),
                    message_runs: vec![
                        MessageRun {
                            kind: MessageRunKind::Text,
                            text: format!("{} ", msg),
                            emoji_url: None,
                            alt: None,
                            is_custom_emoji: false,
                        },
                        MessageRun {
                            kind: MessageRunKind::Emoji,
                            text: ":preview_stamp:".to_string(),
                            emoji_url: Some(stamp_url),
                            alt: Some("プレビュースタンプ".to_string()),
                            is_custom_emoji: true,
                        },
                    ],
                    timestamp_ms: now_ms,
                    is_owner: false,
                    is_moderator: false,
                    is_member,
                    is_banned: false,
                    is_ng_masked: false,
                    hidden_from_overlay: false,
                    highlight_rule_id: None,
                    bubble_bg_color: None,
                    bubble_text_color: None,
                    bubble_border_color: None,
                    event_kind: None,
                    amount_display: None,
                    event_accent_color: None,
                };
                self.overlay_state.push_preview_comment(sample).await;
                Ok("プレビュー環境 (/overlay/preview/comments) へテストコメントを送信しました（本番には影響しません）".to_string())
            }
            "pickup" => {
                let text = if seq % 2 == 0 {
                    "質問です！今日の配信で一番おすすめしたいポイントはどこですか？"
                } else {
                    "デザイン確認用のスポットテロップです！読みやすさと余白を確認できます。"
                };
                let sample = CommentItem {
                    from_other_channel: false,
                    id: format!("preview-p-{}-{}", now_ms, seq),
                    session_id: "preview".to_string(),
                    platform: PlatformKind::Demo,
                    user_id: "preview-user".to_string(),
                    user_name: if seq % 2 == 0 {
                        "たこやき太郎".to_string()
                    } else {
                        "さくらもち".to_string()
                    },
                    user_icon_url: demo::make_svg_avatar(
                        if seq % 2 == 0 { "%230ea5e9" } else { "%23ec4899" },
                        if seq % 2 == 0 { "た" } else { "さ" },
                    ),
                    user_memo: String::new(),
                    is_first_time: false,
                    message: text.to_string(),
                    message_runs: Vec::new(),
                    timestamp_ms: now_ms,
                    is_owner: false,
                    is_moderator: false,
                    is_member: true,
                    is_banned: false,
                    is_ng_masked: false,
                    hidden_from_overlay: false,
                    highlight_rule_id: None,
                    bubble_bg_color: None,
                    bubble_text_color: None,
                    bubble_border_color: None,
                    event_kind: None,
                    amount_display: None,
                    event_accent_color: None,
                };
                let picked = PickedCommentState {
                    comment: Some(sample),
                    picked_at_ms: Some(now_ms),
                };
                self.overlay_state
                    .update_preview_picked_comment(picked)
                    .await;
                Ok("プレビュー環境 (/overlay/preview/pickup) へテストテロップを送信しました（本番には影響しません）".to_string())
            }
            "superchat" => {
                let (kind, name, avatar_bg, initial, amount, micros, tier, msg) = match seq % 3 {
                    0 => (
                        MonetizationEventKind::SuperChat,
                        "さくらもち",
                        "%23ec4899",
                        "さ",
                        "¥1,000",
                        1_000_000_000,
                        "#FFCA28",
                        "プレビュー用の応援スーパーチャットです！",
                    ),
                    1 => (
                        MonetizationEventKind::SuperChat,
                        "たこやき太郎",
                        "%23ef4444",
                        "た",
                        "¥10,000",
                        10_000_000_000,
                        "#E62117",
                        "赤スパチャ表示テスト！文字の視認性とカード装飾を確認できます！",
                    ),
                    _ => (
                        MonetizationEventKind::MembershipNew,
                        "夜ふかし勢",
                        "%2322c55e",
                        "夜",
                        "メンバー加入",
                        0,
                        "#2BA640",
                        "新しくメンバーシップに参加しました！（プレビュー）",
                    ),
                };
                let sample = MonetizationItem {
                    id: format!("preview-sc-{}-{}", now_ms, seq),
                    session_id: "preview".to_string(),
                    platform: PlatformKind::Demo,
                    kind,
                    user_id: format!("preview-sc-{}", seq % 3),
                    user_name: name.to_string(),
                    user_icon_url: demo::make_svg_avatar(avatar_bg, initial),
                    amount_display: amount.to_string(),
                    amount_micros: micros,
                    currency: "JPY".to_string(),
                    tier_color: tier.to_string(),
                    message: msg.to_string(),
                    message_runs: Vec::new(),
                    timestamp_ms: now_ms,
                    is_checked: false,
                    checked_at_ms: None,
                };
                let mut items = self
                    .overlay_state
                    .preview_store
                    .read()
                    .await
                    .monetization_items
                    .clone();
                items.insert(0, sample);
                items.truncate(8);
                self.overlay_state.update_preview_monetization(items).await;
                Ok("プレビュー環境 (/overlay/preview/superchat) へテストスパチャを送信しました（本番には影響しません）".to_string())
            }
            "lottery" => {
                let sample = LotteryResult {
                    id: format!("preview-lot-{}-{}", now_ms, seq),
                    kind: "プレビュー抽選".to_string(),
                    winners: vec![LotteryWinner {
                        user_id: format!("preview-w-{}", seq),
                        user_name: if seq % 2 == 0 {
                            "ラッキー視聴者".to_string()
                        } else {
                            "たこやき太郎".to_string()
                        },
                        user_icon_url: demo::make_svg_avatar("%23eab308", "当"),
                        comment_text: Some(
                            "参加希望します！当たりますように！（プレビューテスト）".to_string(),
                        ),
                        won_at_ms: now_ms,
                    }],
                    candidate_count: 24 + (seq % 10) as u32,
                    drawn_at_ms: now_ms,
                };
                self.overlay_state.show_preview_lottery(sample).await;
                Ok("プレビュー環境 (/overlay/preview/lottery) へテスト当選結果を送信しました（本番には影響しません）".to_string())
            }
            "poll" => {
                let mut sample = self
                    .overlay_state
                    .preview_store
                    .read()
                    .await
                    .poll_state
                    .clone();
                sample.is_active = true;
                sample.started_at_ms = Some(now_ms);
                if sample.config.options.len() >= 3 {
                    let idx = (seq as usize) % 3;
                    sample.config.options[idx].vote_count += 5;
                    sample.total_votes = sample
                        .config
                        .options
                        .iter()
                        .map(|o| o.vote_count)
                        .sum();
                }
                self.overlay_state.update_preview_poll(sample).await;
                Ok("プレビュー環境 (/overlay/preview/poll) へテスト投票データを送信しました（本番には影響しません）".to_string())
            }
            "first_time" => {
                let mut ft = self
                    .overlay_state
                    .preview_store
                    .read()
                    .await
                    .first_time
                    .clone();
                ft.count += 1;
                ft.total_detected_all_time += 1;
                ft.config.show_first_timer_profile = true;
                ft.recent_users.insert(
                    0,
                    FirstTimeUser {
                        user_id: format!("preview-ft-{}", seq),
                        user_name: format!("プレビュー初見さん#{}", ft.count),
                        user_icon_url: demo::make_svg_avatar("%2338bdf8", "初"),
                        trigger_reason: "初見ワード".to_string(),
                        detected_at_ms: now_ms,
                    },
                );
                ft.recent_users.truncate(5);
                self.overlay_state.update_preview_first_time(ft).await;
                Ok("プレビュー環境 (/overlay/preview/first_time) へテスト初見カウントを送信しました（本番には影響しません）".to_string())
            }
            "counter" => {
                let mut counters = self
                    .overlay_state
                    .preview_store
                    .read()
                    .await
                    .counters
                    .clone();
                for (i, c) in counters.iter_mut().enumerate() {
                    c.total_count += if i == 0 { 3 } else { 1 };
                    c.unique_user_count += 1;
                }
                self.overlay_state.update_preview_counters(counters).await;
                Ok("プレビュー環境 (/overlay/preview/counter) へテストカウントを送信しました（本番には影響しません）".to_string())
            }
            "queue" => {
                let mut q = self
                    .overlay_state
                    .preview_store
                    .read()
                    .await
                    .queue_state
                    .clone();
                q.config.is_accepting = true;
                // プレビュー上で順番待ちの動きが見えるよう待機列をローテーション
                if q.entries.len() > 2 {
                    let tail = q.entries.pop().unwrap();
                    q.entries.insert(2, tail);
                }
                self.overlay_state.update_preview_queue(q).await;
                Ok("プレビュー環境 (/overlay/preview/queue) へテスト順番待ちデータを送信しました（本番には影響しません）".to_string())
            }
            "media" => {
                let effect = match seq % 3 {
                    0 => MediaEffectType::Confetti,
                    1 => MediaEffectType::Cracker,
                    _ => MediaEffectType::Drop,
                };
                let trigger = MediaTriggerEvent {
                    event_id: format!("preview-media-{}-{}", now_ms, seq),
                    rule_id: "preview-rule".to_string(),
                    rule_name: "プレビュー演出テスト".to_string(),
                    effect_type: effect,
                    media_url: String::new(),
                    media_kind: MediaKind::Image,
                    sound_url: None,
                    sound_volume: 0,
                    animation: MediaAnimationKind::PopIn,
                    position: MediaPosition::Center,
                    duration_ms: 4200,
                    width_percent: 36,
                    volume: 0,
                    particle_count: 40,
                    particle_size: 28,
                    particle_speed: 60,
                    gravity: 50,
                    particle_text: "🎉,✨,★,👏".to_string(),
                    ambient_preset: "sparkle".to_string(),
                    caption: format!("プレビュー演出テスト #{seq}（本番には表示されません）"),
                    triggered_by: "プレビュー視聴者".to_string(),
                    triggered_at_ms: now_ms,
                    mod_id: String::new(),
                    mod_effect_id: String::new(),
                    mod_params_json: "{}".to_string(),
                };
                self.overlay_state.trigger_preview_media(trigger);
                Ok("プレビュー環境 (/overlay/preview/media) へテスト演出を送信しました（本番には影響しません）".to_string())
            }
            _ => Ok("プレビュー環境を更新しました".to_string()),
        }
    }

    // ==================== v0.6.2 使い勝手設定・OBS接続数・暗号化診断レポート ====================

    pub async fn get_overlay_client_stats(&self) -> OverlayClientStats {
        let (running, port) = {
            let srv = self.overlay_server.lock().await;
            match srv.as_ref() {
                Some(h) if h.is_alive() => (true, h.port),
                _ => (false, self.overlay_state.config.read().await.port),
            }
        };
        self.overlay_state.client_stats(running, port)
    }

    pub async fn get_ui_preferences(&self) -> UiPreferences {
        self.ui_preferences.read().await.clone()
    }

    pub async fn save_ui_preferences(&self, mut prefs: UiPreferences) -> Result<UiPreferences> {
        prefs.comment_font_scale = match prefs.comment_font_scale.trim() {
            "sm" | "md" | "lg" => prefs.comment_font_scale.trim().to_string(),
            _ => "md".to_string(),
        };
        {
            let db = self.db.lock().await;
            db.set_ui_preferences(&prefs)?;
        }
        *self.ui_preferences.write().await = prefs.clone();
        if let Some(data_dir) = self.db_path.parent() {
            sync_window_state_ini(data_dir, prefs.remember_window_bounds);
        }
        self.diag_log.record(
            "info",
            "ui",
            "preferences_saved",
            format!(
                "remember_window={} sidebar_collapsed={} font_scale={} live_sync={}",
                prefs.remember_window_bounds,
                prefs.sidebar_collapsed,
                prefs.comment_font_scale,
                prefs.overlay_live_sync
            ),
        );
        Ok(prefs)
    }

    /// 開発者専用公開鍵で暗号化された詳細診断レポートを生成する（個人情報・機密値は一切含めない）
    pub async fn generate_encrypted_diagnostic_report(
        &self,
        client_meta_json: &str,
    ) -> Result<String> {
        let now_ms = Utc::now().timestamp_millis();
        let uptime_sec = ((now_ms - self.started_at_ms).max(0) / 1000) as u64;
        let diag_id = format!(
            "DIAG-{}-{}",
            Utc::now().format("%Y%m%d%H%M%S"),
            uuid::Uuid::new_v4().simple().to_string()[..6].to_uppercase()
        );

        let client_stats = self.get_overlay_client_stats().await;
        let (prod_by_ch, prev_by_ch) = self.overlay_state.channel_breakdown();
        let overlay_cfg = self.overlay_state.config.read().await.clone();
        let flags = self.feature_flags.read().await.clone();
        let remote_cfg = self.remote_config.read().await.clone();
        let ui_prefs = self.ui_preferences.read().await.clone();
        let conn_state = self.connection_state.read().await.clone();
        let obs_cfg = self.obs_ws_config.read().await.clone();
        let obs_status = self.obs_ws.get_status().await;
        let installed_mods = self.installed_mods.read().await.clone();
        let recent_comments_len = self.recent_comments.read().await.len();
        let highlight_rules_count = self.cached_highlight_rules.read().await.len();
        let word_counters_count = self.cached_word_counters.read().await.len();
        let media_rules_count = self.cached_media_rules.read().await.len();
        let ng_rules_count = self.cached_ng_word_rules.read().await.len();
        let hotkey_count = self.hotkey_bindings.read().await.len();
        let queue_entries_count = self.queue_runtime.lock().await.state.entries.len();
        let poll_active = self.poll_runtime.lock().await.state.is_active;
        let script_log_count = self.mod_script_runtime.lock().await.list_logs(200).len();

        let (users_total, profiles_count, oauth_summary) = {
            let db = self.db.lock().await;
            let u_cnt = db.count_users().unwrap_or(0);
            let p_cnt = db.list_stream_profiles().map(|v| v.len()).unwrap_or(0);
            let oauth_val = match youtube_oauth::get_oauth_status(&db) {
                Ok(st) => serde_json::json!({
                    "has_client_id": !st.client_id.trim().is_empty(),
                    "has_client_secret": st.has_client_secret,
                    "is_authenticated": st.is_authenticated,
                    "token_expired": st.expires_at_ms.map(|e| e < now_ms).unwrap_or(false),
                }),
                Err(_) => serde_json::json!({ "error": "status_unavailable" }),
            };
            (u_cnt, p_cnt, oauth_val)
        };

        // ファイルサイズ集計はブロッキングプール上で安全に実行
        let db_path = self.db_path.clone();
        let media_dir = self.media_dir.clone();
        let (db_size_bytes, db_wal_size_bytes, media_file_count, media_total_bytes) =
            tokio::task::spawn_blocking(move || {
                let db_sz = std::fs::metadata(&db_path).map(|m| m.len()).unwrap_or(0);
                let mut wal_os = db_path.as_os_str().to_os_string();
                wal_os.push("-wal");
                let wal_sz = std::fs::metadata(PathBuf::from(wal_os))
                    .map(|m| m.len())
                    .unwrap_or(0);
                let mut m_cnt: u64 = 0;
                let mut m_bytes: u64 = 0;
                if let Ok(rd) = std::fs::read_dir(&media_dir) {
                    for entry in rd.flatten() {
                        if let Ok(meta) = entry.metadata() {
                            if meta.is_file() {
                                m_cnt += 1;
                                m_bytes = m_bytes.saturating_add(meta.len());
                            }
                        }
                    }
                }
                (db_sz, wal_sz, m_cnt, m_bytes)
            })
            .await
            .unwrap_or((0, 0, 0, 0));

        let mods_diag: Vec<serde_json::Value> = installed_mods
            .iter()
            .map(|m| {
                serde_json::json!({
                    "id": m.id,
                    "version": m.version,
                    "enabled": m.enabled,
                    "has_load_error": m.load_error.is_some(),
                    "load_error": m.load_error.as_deref().map(diagnostics::sanitize_diag_text),
                    "reaction_effects": m.reaction_effects.len(),
                    "overlay_themes": m.overlay_themes.len(),
                    "custom_overlays": m.custom_overlays.len(),
                    "logic_scripts": m.logic_scripts.len(),
                })
            })
            .collect();

        let font_family_set_count = [
            &overlay_cfg.comments_font_family,
            &overlay_cfg.lottery_font_family,
            &overlay_cfg.counter_font_family,
            &overlay_cfg.first_time_font_family,
            &overlay_cfg.superchat_font_family,
            &overlay_cfg.poll_font_family,
            &overlay_cfg.pickup_font_family,
            &overlay_cfg.queue_font_family,
            &overlay_cfg.media_font_family,
        ]
        .iter()
        .filter(|s| !s.trim().is_empty())
        .count();

        let mut visual_keys: Vec<String> = overlay_cfg.visual_styles.keys().cloned().collect();
        visual_keys.sort();

        // Flutter 側クライアントメタ JSON をサイズ・深度上限付きで安全にサニタイズしながら取り込む
        const MAX_CLIENT_META_BYTES: usize = 64 * 1024;
        let safe_client_meta = if client_meta_json.len() > MAX_CLIENT_META_BYTES {
            serde_json::json!({ "truncated": true, "reason": "client_meta_too_large" })
        } else {
            match serde_json::from_str::<serde_json::Value>(client_meta_json) {
                Ok(v) => sanitize_json_value(v),
                Err(_) => serde_json::json!({ "parse_error": true }),
            }
        };

        let detail = serde_json::json!({
            "schema_version": 1,
            "diag_id": diag_id,
            "app_version": crate::updater::CURRENT_APP_VERSION,
            "os": std::env::consts::OS,
            "arch": std::env::consts::ARCH,
            "started_at_ms": self.started_at_ms,
            "generated_at_ms": now_ms,
            "uptime_sec": uptime_sec,
            "storage": {
                "db_size_bytes": db_size_bytes,
                "db_wal_size_bytes": db_wal_size_bytes,
                "media_file_count": media_file_count,
                "media_total_bytes": media_total_bytes,
            },
            "overlay": {
                "server_running": client_stats.server_running,
                "port": client_stats.port,
                "allow_lan_access": remote_cfg.allow_lan_access,
                "remote_control_enabled": remote_cfg.remote_control_enabled,
                "require_pin": remote_cfg.require_pin,
                "server_restart_count": self.server_restart_count.load(Ordering::Relaxed),
                "production_clients": client_stats.production_clients,
                "preview_clients": client_stats.preview_clients,
                "production_by_channel": prod_by_ch,
                "preview_by_channel": prev_by_ch,
                "tx_receiver_count": self.overlay_state.tx.receiver_count(),
                "preview_tx_receiver_count": self.overlay_state.preview_tx.receiver_count(),
                "ws_lagged_count": client_stats.ws_lagged_count,
                "ws_send_timeout_count": client_stats.ws_send_timeout_count,
                "ws_idle_timeout_count": client_stats.ws_idle_timeout_count,
                "config_update_count": client_stats.config_update_count,
                "themes": {
                    "comments": overlay_cfg.comments_theme,
                    "superchat": overlay_cfg.superchat_theme,
                    "pickup": overlay_cfg.pickup_theme,
                    "poll": overlay_cfg.poll_theme,
                    "queue": overlay_cfg.queue_theme,
                    "media": overlay_cfg.media_theme,
                    "lottery": overlay_cfg.lottery_theme,
                    "counter": overlay_cfg.counter_theme,
                    "first_time": overlay_cfg.first_time_theme,
                },
                "custom_css_lens": {
                    "comments": overlay_cfg.comments_custom_css.len(),
                    "superchat": overlay_cfg.superchat_custom_css.len(),
                    "pickup": overlay_cfg.pickup_custom_css.len(),
                    "poll": overlay_cfg.poll_custom_css.len(),
                    "queue": overlay_cfg.queue_custom_css.len(),
                    "media": overlay_cfg.media_custom_css.len(),
                    "lottery": overlay_cfg.lottery_custom_css.len(),
                    "counter": overlay_cfg.counter_custom_css.len(),
                    "first_time": overlay_cfg.first_time_custom_css.len(),
                },
                "visual_styles_count": overlay_cfg.visual_styles.len(),
                "visual_styles_keys": visual_keys,
                "font_family_set_count": font_family_set_count,
            },
            "feature_flags": flags,
            "ui_preferences": ui_prefs,
            "connection": {
                "status": format!("{:?}", conn_state.status),
                "platform": format!("{:?}", conn_state.platform),
                "mode": format!("{:?}", conn_state.mode),
                "can_post_chat": conn_state.can_post_chat,
                "reconnect_attempt": conn_state.reconnect_attempt,
                "has_error": conn_state.error_message.is_some(),
                "error_sanitized": conn_state.error_message.as_deref().map(diagnostics::sanitize_diag_text),
            },
            "obs_ws": {
                "enabled": obs_cfg.enabled,
                "auto_connect": obs_cfg.auto_connect,
                "connected": obs_status.connected,
                "connecting": obs_status.connecting,
                "is_streaming": obs_status.is_streaming,
                "obs_version": obs_status.obs_version,
                "scene_count": obs_status.scenes.len(),
                "rule_count": obs_cfg.rules.len(),
                "last_error": obs_status.last_error.as_deref().map(diagnostics::sanitize_diag_text),
            },
            "oauth": oauth_summary,
            "counts": {
                "recent_comments_in_memory": recent_comments_len,
                "highlight_rules": highlight_rules_count,
                "word_counters": word_counters_count,
                "media_rules": media_rules_count,
                "ng_word_rules": ng_rules_count,
                "hotkey_bindings": hotkey_count,
                "profiles": profiles_count,
                "users_total": users_total,
                "queue_entries": queue_entries_count,
                "poll_active": poll_active,
                "event_tx_receivers": self.event_tx.receiver_count(),
                "has_active_mod_scripts": self.has_active_mod_scripts.load(Ordering::Relaxed),
                "mod_script_log_count": script_log_count,
            },
            "mods": mods_diag,
            "diag_logs": self.diag_log.snapshot(),
            "client_meta": safe_client_meta,
        });

        diagnostics::format_diagnostic_report(
            crate::updater::CURRENT_APP_VERSION,
            &diag_id,
            &detail,
        )
    }
}

const MAX_DIAG_JSON_DEPTH: usize = 8;

fn sanitize_json_value(v: serde_json::Value) -> serde_json::Value {
    sanitize_json_value_depth(v, 0)
}

fn sanitize_json_value_depth(v: serde_json::Value, depth: usize) -> serde_json::Value {
    if depth >= MAX_DIAG_JSON_DEPTH {
        return serde_json::Value::String("[DEPTH_LIMIT]".to_string());
    }
    match v {
        serde_json::Value::String(s) => serde_json::Value::String(diagnostics::sanitize_diag_text(&s)),
        serde_json::Value::Array(arr) => serde_json::Value::Array(
            arr.into_iter()
                .take(64)
                .map(|x| sanitize_json_value_depth(x, depth + 1))
                .collect(),
        ),
        serde_json::Value::Object(map) => {
            let mut out = serde_json::Map::new();
            for (k, val) in map.into_iter().take(64) {
                let lower = k.to_ascii_lowercase();
                if lower.contains("token")
                    || lower.contains("secret")
                    || lower.contains("password")
                    || lower.contains("pin")
                    || lower.contains("memo")
                    || lower.contains("cookie")
                    || lower.contains("authorization")
                {
                    continue;
                }
                out.insert(k, sanitize_json_value_depth(val, depth + 1));
            }
            serde_json::Value::Object(out)
        }
        other => other,
    }
}

// ============================================================================
// パック1〜3: 既読チェック / オンエアデッキ / ステージ企画 操作メソッド
// ============================================================================
impl AppRuntime {
    // ---------- パック1: 読了チェック（既読スタンプ） ----------

    pub async fn get_read_comment_ids(&self) -> Vec<String> {
        self.read_comment_ids.read().await.iter().cloned().collect()
    }

    pub async fn toggle_comment_read(&self, comment_id: String) -> Vec<String> {
        let mut set = self.read_comment_ids.write().await;
        if !set.remove(&comment_id) {
            if set.len() >= 5000 {
                set.clear();
            }
            set.insert(comment_id);
        }
        let ids: Vec<String> = set.iter().cloned().collect();
        drop(set);
        self.emit(AppEvent::read_comments_updated(ids.clone()));
        ids
    }

    pub async fn mark_comments_read(&self, comment_ids: Vec<String>) -> Vec<String> {
        let mut set = self.read_comment_ids.write().await;
        for id in comment_ids {
            if set.len() < 5000 {
                set.insert(id);
            }
        }
        let ids: Vec<String> = set.iter().cloned().collect();
        drop(set);
        self.emit(AppEvent::read_comments_updated(ids.clone()));
        ids
    }

    pub async fn clear_read_comments(&self) -> Vec<String> {
        self.read_comment_ids.write().await.clear();
        let ids = Vec::new();
        self.emit(AppEvent::read_comments_updated(ids.clone()));
        ids
    }

    // ---------- パック2: オンエアティッカー＆札 ----------

    pub async fn get_on_air_ticker(&self) -> OnAirTickerConfig {
        self.on_air_ticker.lock().await.clone()
    }

    pub async fn save_on_air_ticker(&self, mut cfg: OnAirTickerConfig) -> Result<OnAirTickerConfig> {
        cfg.ticker_speed_sec = cfg.ticker_speed_sec.clamp(10, 120);
        {
            let db = self.db.lock().await;
            db.set_on_air_ticker_config(&cfg)?;
        }
        *self.on_air_ticker.lock().await = cfg.clone();
        self.overlay_state.update_on_air_ticker(cfg.clone()).await;
        self.emit(AppEvent::on_air_ticker_updated(cfg.clone()));
        Ok(cfg)
    }

    pub async fn reset_on_air_ticker_elapsed(&self) -> Result<OnAirTickerConfig> {
        let mut cfg = self.on_air_ticker.lock().await.clone();
        cfg.elapsed_started_at_ms = Some(Utc::now().timestamp_millis());
        self.save_on_air_ticker(cfg).await
    }

    // ---------- パック2: ステージタイマー＆達成ゲージ ----------

    pub async fn get_stage_timer(&self) -> StageTimerState {
        self.stage_timer.lock().await.clone()
    }

    async fn commit_stage_timer(&self, st: StageTimerState) -> Result<StageTimerState> {
        {
            let db = self.db.lock().await;
            db.set_stage_timer_state(&st)?;
        }
        self.overlay_state.update_stage_timer(st.clone()).await;
        self.emit(AppEvent::stage_timer_updated(st.clone()));
        Ok(st)
    }

    pub async fn save_stage_timer(&self, mut st: StageTimerState) -> Result<StageTimerState> {
        st.pomodoro_work_min = st.pomodoro_work_min.clamp(1, 180);
        st.pomodoro_break_min = st.pomodoro_break_min.clamp(1, 60);
        st.goal_target = st.goal_target.max(1);
        st.goal_current = st.goal_current.max(0);
        *self.stage_timer.lock().await = st.clone();
        self.commit_stage_timer(st).await
    }

    pub async fn stage_timer_start(&self) -> Result<StageTimerState> {
        let st = {
            let mut guard = self.stage_timer.lock().await;
            stage_tools::start_timer(&mut guard, Utc::now().timestamp_millis());
            guard.clone()
        };
        self.commit_stage_timer(st).await
    }

    pub async fn stage_timer_pause(&self) -> Result<StageTimerState> {
        let st = {
            let mut guard = self.stage_timer.lock().await;
            stage_tools::pause_timer(&mut guard, Utc::now().timestamp_millis());
            guard.clone()
        };
        self.commit_stage_timer(st).await
    }

    pub async fn stage_timer_reset(&self) -> Result<StageTimerState> {
        let st = {
            let mut guard = self.stage_timer.lock().await;
            stage_tools::reset_timer(&mut guard);
            guard.clone()
        };
        self.commit_stage_timer(st).await
    }

    pub async fn stage_timer_adjust_seconds(&self, delta_sec: i64) -> Result<StageTimerState> {
        let st = {
            let mut guard = self.stage_timer.lock().await;
            stage_tools::adjust_timer_seconds(&mut guard, delta_sec);
            guard.clone()
        };
        self.commit_stage_timer(st).await
    }

    pub async fn stage_timer_next_pomodoro(&self) -> Result<StageTimerState> {
        let st = {
            let mut guard = self.stage_timer.lock().await;
            stage_tools::next_pomodoro_phase(&mut guard, Utc::now().timestamp_millis());
            guard.clone()
        };
        self.commit_stage_timer(st).await
    }

    pub async fn stage_timer_adjust_goal(&self, delta: i64) -> Result<StageTimerState> {
        let st = {
            let mut guard = self.stage_timer.lock().await;
            stage_tools::adjust_goal_value(&mut guard, delta);
            guard.clone()
        };
        self.commit_stage_timer(st).await
    }

    // ---------- パック2: ワンタップ SE パッド ----------

    pub async fn list_sound_pads(&self) -> Vec<SoundPadItem> {
        self.sound_pads.lock().await.clone()
    }

    pub async fn upsert_sound_pad(&self, mut item: SoundPadItem) -> Result<Vec<SoundPadItem>> {
        if item.name.trim().is_empty() {
            return Err(anyhow!("SE パッド名を入力してください"));
        }
        if !media::is_safe_stored_file_name(&item.stored_file_name) {
            return Err(anyhow!("音声ファイルが不正です。音声ファイルを取り込んでください"));
        }
        if item.id.trim().is_empty() {
            item.id = uuid::Uuid::new_v4().to_string();
        }
        item.volume = item.volume.min(100);
        let pads = {
            let mut guard = self.sound_pads.lock().await;
            if let Some(pos) = guard.iter().position(|p| p.id == item.id) {
                guard[pos] = item;
            } else {
                guard.push(item);
            }
            guard.clone()
        };
        {
            let db = self.db.lock().await;
            db.set_sound_pads(&pads)?;
        }
        self.emit(AppEvent::sound_pads_updated(pads.clone()));
        Ok(pads)
    }

    pub async fn delete_sound_pad(&self, id: String) -> Result<Vec<SoundPadItem>> {
        let pads = {
            let mut guard = self.sound_pads.lock().await;
            guard.retain(|p| p.id != id);
            guard.clone()
        };
        {
            let db = self.db.lock().await;
            db.set_sound_pads(&pads)?;
        }
        self.emit(AppEvent::sound_pads_updated(pads.clone()));
        Ok(pads)
    }

    pub async fn trigger_sound_pad(&self, id: String) -> Result<()> {
        let pad = {
            let guard = self.sound_pads.lock().await;
            guard
                .iter()
                .find(|p| p.id == id)
                .cloned()
                .ok_or_else(|| anyhow!("指定された SE パッドが見つかりません"))?
        };
        if !media::is_safe_stored_file_name(&pad.stored_file_name) {
            return Err(anyhow!("SE 音声ファイル名が不正です"));
        }
        let trigger = MediaTriggerEvent {
            event_id: uuid::Uuid::new_v4().to_string(),
            rule_id: format!("soundpad:{}", pad.id),
            rule_name: pad.name.clone(),
            effect_type: MediaEffectType::Fixed,
            media_url: format!("/media/{}", pad.stored_file_name),
            media_kind: MediaKind::Audio,
            sound_url: None,
            sound_volume: pad.volume.min(100),
            animation: MediaAnimationKind::None,
            position: MediaPosition::Center,
            duration_ms: 0,
            width_percent: 0,
            volume: pad.volume.min(100),
            particle_count: 0,
            particle_size: 48,
            particle_speed: 100,
            gravity: 100,
            particle_text: String::new(),
            ambient_preset: String::new(),
            caption: String::new(),
            triggered_by: "SEパッド".to_string(),
            triggered_at_ms: Utc::now().timestamp_millis(),
            mod_id: String::new(),
            mod_effect_id: String::new(),
            mod_params_json: "{}".to_string(),
        };
        self.overlay_state.trigger_media(trigger.clone());
        self.emit(AppEvent::media_triggered(trigger));
        Ok(())
    }

    // ---------- パック3: クレジットロール（エンドロール自動生成） ----------

    pub async fn get_credits_roll(&self) -> CreditsRollState {
        self.credits_roll.lock().await.clone()
    }

    async fn commit_credits_roll(&self, st: CreditsRollState) -> Result<CreditsRollState> {
        {
            let db = self.db.lock().await;
            db.set_credits_roll_state(&st)?;
        }
        self.overlay_state.update_credits_roll(st.clone()).await;
        self.emit(AppEvent::credits_roll_updated(st.clone()));
        Ok(st)
    }

    pub async fn save_credits_roll(&self, mut st: CreditsRollState) -> Result<CreditsRollState> {
        st.scroll_duration_sec = st.scroll_duration_sec.clamp(10, 180);
        *self.credits_roll.lock().await = st.clone();
        self.commit_credits_roll(st).await
    }

    /// 現在の配信セッション（未接続時は直近セッション）からクレジット一覧を自動集計する
    pub async fn build_credits_from_session(&self) -> Result<CreditsRollState> {
        let active_session = self.connection_state.read().await.session_id.clone();
        let rows = {
            let db = self.db.lock().await;
            let sid = if !active_session.is_empty() {
                active_session
            } else {
                db.list_stream_session_summaries(1)
                    .ok()
                    .and_then(|v| v.into_iter().next())
                    .map(|s| s.session_id)
                    .unwrap_or_default()
            };
            if sid.is_empty() {
                Vec::new()
            } else {
                db.list_session_comments(&sid).unwrap_or_default()
            }
        };

        let st = {
            let mut guard = self.credits_roll.lock().await;
            guard.sections = stage_tools::build_credits_sections(&guard, &rows);
            guard.clone()
        };
        self.commit_credits_roll(st).await
    }

    pub async fn play_credits_roll(&self) -> Result<CreditsRollState> {
        let st = {
            let mut guard = self.credits_roll.lock().await;
            guard.is_playing = true;
            guard.playback_seq = guard.playback_seq.saturating_add(1);
            guard.clone()
        };
        self.commit_credits_roll(st).await
    }

    pub async fn stop_credits_roll(&self) -> Result<CreditsRollState> {
        let st = {
            let mut guard = self.credits_roll.lock().await;
            guard.is_playing = false;
            guard.clone()
        };
        self.commit_credits_roll(st).await
    }

    // ---------- パック3: 歌枠セットリストボード ----------

    pub async fn get_setlist(&self) -> SetlistState {
        self.setlist.lock().await.clone()
    }

    async fn commit_setlist(&self, st: SetlistState) -> Result<SetlistState> {
        {
            let db = self.db.lock().await;
            db.set_setlist_state(&st)?;
        }
        self.overlay_state.update_setlist(st.clone()).await;
        self.emit(AppEvent::setlist_updated(st.clone()));
        Ok(st)
    }

    pub async fn save_setlist(&self, mut st: SetlistState) -> Result<SetlistState> {
        st.max_requests = st.max_requests.clamp(1, 200);
        *self.setlist.lock().await = st.clone();
        self.commit_setlist(st).await
    }

    pub async fn setlist_set_current_song(
        &self,
        title: String,
        artist: String,
        requester: String,
    ) -> Result<SetlistState> {
        let title = title.trim().to_string();
        if title.is_empty() {
            return Err(anyhow!("曲名を入力してください"));
        }
        let song = SetlistSong {
            id: uuid::Uuid::new_v4().to_string(),
            title,
            artist: artist.trim().to_string(),
            requester: requester.trim().to_string(),
            added_at_ms: Utc::now().timestamp_millis(),
        };
        let st = {
            let mut guard = self.setlist.lock().await;
            stage_tools::set_current_song(&mut guard, song);
            guard.clone()
        };
        self.commit_setlist(st).await
    }

    pub async fn setlist_add_request(
        &self,
        title: String,
        artist: String,
        requester: String,
    ) -> Result<SetlistState> {
        let title = title.trim().to_string();
        if title.is_empty() {
            return Err(anyhow!("曲名を入力してください"));
        }
        let song = SetlistSong {
            id: uuid::Uuid::new_v4().to_string(),
            title,
            artist: artist.trim().to_string(),
            requester: requester.trim().to_string(),
            added_at_ms: Utc::now().timestamp_millis(),
        };
        let st = {
            let mut guard = self.setlist.lock().await;
            guard.requests.push(song);
            guard.clone()
        };
        self.commit_setlist(st).await
    }

    pub async fn setlist_promote_request(&self, song_id: String) -> Result<SetlistState> {
        let st = {
            let mut guard = self.setlist.lock().await;
            stage_tools::promote_request(&mut guard, &song_id);
            guard.clone()
        };
        self.commit_setlist(st).await
    }

    pub async fn setlist_finish_current(&self) -> Result<SetlistState> {
        let st = {
            let mut guard = self.setlist.lock().await;
            stage_tools::finish_current_song(&mut guard);
            guard.clone()
        };
        self.commit_setlist(st).await
    }

    pub async fn setlist_remove_request(&self, song_id: String) -> Result<SetlistState> {
        let st = {
            let mut guard = self.setlist.lock().await;
            guard.requests.retain(|s| s.id != song_id);
            guard.clone()
        };
        self.commit_setlist(st).await
    }

    pub async fn setlist_remove_sung(&self, song_id: String) -> Result<SetlistState> {
        let st = {
            let mut guard = self.setlist.lock().await;
            guard.sung_songs.retain(|s| s.id != song_id);
            guard.clone()
        };
        self.commit_setlist(st).await
    }

    pub async fn setlist_clear_all(&self) -> Result<SetlistState> {
        let st = {
            let mut guard = self.setlist.lock().await;
            guard.current_song = None;
            guard.sung_songs.clear();
            guard.requests.clear();
            guard.clone()
        };
        self.commit_setlist(st).await
    }

    // ---------- パック3: トピックルーレット＆チャットミニゲーム ----------

    pub async fn get_stage_arcade(&self) -> StageArcadeState {
        self.stage_arcade.lock().await.clone()
    }

    async fn commit_stage_arcade(&self, st: StageArcadeState) -> Result<StageArcadeState> {
        {
            let db = self.db.lock().await;
            db.set_stage_arcade_state(&st)?;
        }
        self.overlay_state.update_stage_arcade(st.clone()).await;
        self.emit(AppEvent::stage_arcade_updated(st.clone()));
        Ok(st)
    }

    pub async fn save_stage_arcade(&self, mut st: StageArcadeState) -> Result<StageArcadeState> {
        st.cooldown_sec = st.cooldown_sec.min(300);
        *self.stage_arcade.lock().await = st.clone();
        self.commit_stage_arcade(st).await
    }

    pub async fn spin_topic_roulette(&self) -> Result<StageArcadeState> {
        let st = {
            let mut guard = self.stage_arcade.lock().await;
            if stage_tools::spin_topic_roulette(&mut guard, Utc::now().timestamp_millis()).is_none()
            {
                return Err(anyhow!("ルーレット項目を1件以上登録してください"));
            }
            guard.clone()
        };
        self.commit_stage_arcade(st).await
    }

    pub async fn clear_stage_arcade_display(&self) -> Result<StageArcadeState> {
        let st = {
            let mut guard = self.stage_arcade.lock().await;
            guard.last_roulette = None;
            guard.recent_results.clear();
            guard.clone()
        };
        self.commit_stage_arcade(st).await
    }
}

#[cfg(test)]
mod state_v062_tests {
    use super::*;

    #[test]
    fn test_sync_window_state_ini_preserves_bounds_and_toggles_enabled() {
        let dir = tempfile::tempdir().unwrap();
        let ini_path = dir.path().join("window_state.ini");
        std::fs::write(
            &ini_path,
            "[Window]\r\nenabled=1\r\nx=120\r\ny=80\r\nwidth=1440\r\nheight=900\r\nmaximized=0\r\n",
        )
        .unwrap();

        sync_window_state_ini(dir.path(), false);
        let content_off = std::fs::read_to_string(&ini_path).unwrap();
        assert!(content_off.contains("enabled=0"));
        assert!(content_off.contains("x=120"));
        assert!(content_off.contains("width=1440"));

        sync_window_state_ini(dir.path(), true);
        let content_on = std::fs::read_to_string(&ini_path).unwrap();
        assert!(content_on.contains("enabled=1"));
        assert!(content_on.contains("height=900"));
        assert!(!content_on.contains("enabled=0"));
    }

    #[test]
    fn test_sanitize_json_value_strips_sensitive_keys_and_masks_paths() {
        let input = serde_json::json!({
            "active_tab": "overlay",
            "access_token": "should_be_removed",
            "pin_code": "123456",
            "user_memo": "private",
            "note": r"C:\Users\Bob\Desktop\test.txt"
        });
        let safe = sanitize_json_value(input);
        assert!(safe.get("access_token").is_none());
        assert!(safe.get("pin_code").is_none());
        assert!(safe.get("user_memo").is_none());
        assert_eq!(safe["active_tab"], "overlay");
        assert!(safe["note"].as_str().unwrap().contains(r"C:\Users\<USER>"));
        assert!(!safe["note"].as_str().unwrap().contains("Bob"));
    }

    fn raw_comment(id: &str) -> RawIncomingComment {
        RawIncomingComment {
            id: id.to_string(),
            platform: PlatformKind::Twitch,
            user_id: "u".into(),
            user_name: "n".into(),
            user_icon_url: String::new(),
            message: "m".into(),
            message_runs: Vec::new(),
            timestamp_ms: 0,
            is_owner: false,
            is_moderator: false,
            is_member: false,
            event_kind: None,
            amount_display: None,
            amount_micros: 0,
            currency: String::new(),
            tier_color: None,
            from_other_channel: false,
        }
    }

    #[tokio::test]
    async fn test_channel_scoped_forwarder_holds_until_decided_then_tags() {
        let (out_tx, mut out_rx) = mpsc::unbounded_channel();
        let (tx, decision) = spawn_channel_scoped_forwarder(out_tx);
        // 判定前に届いたコメントは保留される
        tx.send(raw_comment("a")).unwrap();
        tokio::time::sleep(std::time::Duration::from_millis(30)).await;
        assert!(out_rx.try_recv().is_err());
        // 他チャンネルと確定すると、保留分も含めて印付きで流れる
        decision.send(true).unwrap();
        tx.send(raw_comment("b")).unwrap();
        let a = out_rx.recv().await.unwrap();
        let b = out_rx.recv().await.unwrap();
        assert_eq!((a.id.as_str(), a.from_other_channel), ("a", true));
        assert_eq!((b.id.as_str(), b.from_other_channel), ("b", true));
    }

    #[tokio::test]
    async fn test_channel_scoped_forwarder_drops_when_connection_failed() {
        let (out_tx, mut out_rx) = mpsc::unbounded_channel();
        let (tx, decision) = spawn_channel_scoped_forwarder(out_tx);
        tx.send(raw_comment("a")).unwrap();
        drop(decision); // 接続失敗で判定されないまま破棄
        tokio::time::sleep(std::time::Duration::from_millis(30)).await;
        assert!(out_rx.recv().await.is_none());
    }

    #[test]
    fn test_users_delta_tracker_keys_full_and_overflow() {
        let mut t = UsersDeltaTracker::default();
        // 何も変化がなければ空の差分
        assert_eq!(t.take(false), Some(Vec::new()));

        t.mark_user("u1", PlatformKind::YouTube);
        t.mark_user("u1", PlatformKind::YouTube);
        t.mark_user("u1", PlatformKind::Twitch);
        let mut keys = t.take(false).unwrap();
        keys.sort_by(|a, b| a.1.as_str().cmp(b.1.as_str()));
        assert_eq!(
            keys,
            vec![
                ("u1".to_string(), PlatformKind::Twitch),
                ("u1".to_string(), PlatformKind::YouTube),
            ]
        );
        // 取り出し後はリセットされる
        assert_eq!(t.take(false), Some(Vec::new()));

        // 全体変更は全件取得（None）になり、その後のユーザー単位の記録は無視される
        t.mark_full();
        t.mark_user("u2", PlatformKind::YouTube);
        assert_eq!(t.take(false), None);
        assert_eq!(t.take(false), Some(Vec::new()));

        // force_full は記録を破棄して全件
        t.mark_user("u3", PlatformKind::YouTube);
        assert_eq!(t.take(true), None);
        assert_eq!(t.take(false), Some(Vec::new()));

        // 上限を超えると全件取得へ切り替わる
        for i in 0..=USERS_DELTA_MAX_KEYS {
            t.mark_user(&format!("u{}", i), PlatformKind::YouTube);
        }
        assert_eq!(t.take(false), None);
    }

    #[test]
    fn test_multistream_mode_auto_resolution_and_connection_id() {
        assert_eq!(
            resolve_multistream_mode("https://www.twitch.tv/shroud", ConnectionMode::YouTubeInnerTube),
            ConnectionMode::TwitchIrc
        );
        assert_eq!(
            resolve_multistream_mode("https://live.nicovideo.jp/watch/lv123456", ConnectionMode::YouTubeInnerTube),
            ConnectionMode::NiconicoLive
        );
        assert_eq!(
            resolve_multistream_mode("lv998877", ConnectionMode::YouTubeInnerTube),
            ConnectionMode::NiconicoLive
        );
        assert_eq!(
            resolve_multistream_mode("https://twitcasting.tv/c:singer", ConnectionMode::YouTubeInnerTube),
            ConnectionMode::TwitCastingPublic
        );
        assert_eq!(
            resolve_multistream_mode("https://twitcasting.tv/c:singer", ConnectionMode::TwitCastingApi),
            ConnectionMode::TwitCastingApi
        );
        // リンクのドメインは選択中の方式より優先される
        assert_eq!(
            resolve_multistream_mode("https://www.youtube.com/watch?v=dQw4w9WgXcQ", ConnectionMode::TwitchIrc),
            ConnectionMode::YouTubeInnerTube
        );
        assert_eq!(
            resolve_multistream_mode("https://www.twitch.tv/shroud", ConnectionMode::NiconicoLive),
            ConnectionMode::TwitchIrc
        );
        assert_eq!(
            resolve_multistream_mode("shroud", ConnectionMode::TwitchIrc),
            ConnectionMode::TwitchIrc
        );
        assert_eq!(
            make_connection_id(PlatformKind::Twitch, "shroud"),
            "twitch:shroud"
        );
    }
}
