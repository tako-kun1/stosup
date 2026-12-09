use std::collections::{HashSet, VecDeque};
use std::sync::Arc;
use std::time::Duration;

use anyhow::{anyhow, Context, Result};
use chrono::Utc;
use futures_util::{SinkExt, StreamExt};
use serde_json::Value;
use tokio::sync::{watch, Mutex};
use tokio_tungstenite::tungstenite::Message;
use uuid::Uuid;

use crate::db::Database;
use crate::models::{ConnectionStatus, MonetizationEventKind, PlatformKind, RawIncomingComment};
use crate::platform::{demo, extract_twitcasting_target, IncomingCommentTx, ProviderConnection};

const USER_AGENT: &str =
    "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/131.0.0.0 Safari/537.36";
const TWITCASTING_API_V2_BASE: &str = "https://apiv2.twitcasting.tv";
const MAX_SEEN_IDS: usize = 4096;
const MAX_RECONNECT_ATTEMPTS: u32 = 10;

struct TcIdSet {
    set: HashSet<String>,
    order: VecDeque<String>,
    capacity: usize,
}

impl TcIdSet {
    fn new(capacity: usize) -> Self {
        Self {
            set: HashSet::with_capacity(capacity.min(1024)),
            order: VecDeque::with_capacity(capacity.min(1024)),
            capacity: capacity.max(1),
        }
    }

    fn insert(&mut self, id: String) -> bool {
        if self.set.contains(&id) {
            return false;
        }
        if self.order.len() >= self.capacity {
            if let Some(oldest) = self.order.pop_front() {
                self.set.remove(&oldest);
            }
        }
        self.set.insert(id.clone());
        self.order.push_back(id);
        true
    }
}

fn is_allowed_twitcasting_wss(raw_url: &str) -> bool {
    let Ok(parsed) = url::Url::parse(raw_url) else {
        return false;
    };
    if parsed.scheme() != "wss" {
        return false;
    }
    let host = parsed.host_str().unwrap_or("").to_ascii_lowercase();
    host == "twitcasting.tv" || host.ends_with(".twitcasting.tv")
}

fn sanitize_avatar_url(raw: &str, user_key: &str, display_name: &str) -> String {
    let trimmed = raw.trim();
    if let Ok(parsed) = url::Url::parse(trimmed) {
        if matches!(parsed.scheme(), "https" | "http") {
            return trimmed.to_string();
        }
    }
    let hash = user_key
        .bytes()
        .fold(0usize, |acc, b| acc.wrapping_mul(31).wrapping_add(b as usize));
    const COLORS: &[&str] = &["#0EA5E9", "#10B981", "#F59E0B", "#EC4899", "#6366F1"];
    let hex = COLORS[hash % COLORS.len()].replacen('#', "%23", 1);
    let initial = display_name
        .chars()
        .next()
        .map(|c| c.to_string())
        .unwrap_or_else(|| "T".to_string());
    demo::make_svg_avatar(&hex, &initial)
}

/// ツイキャス PubSub WebSocket 受信 JSON 配列からコメント・ギフト一覧を抽出する
pub fn parse_twitcasting_pubsub_payload(text: &str) -> Vec<RawIncomingComment> {
    let Ok(val) = serde_json::from_str::<Value>(text) else {
        return Vec::new();
    };
    let events: Vec<&Value> = if let Some(arr) = val.as_array() {
        arr.iter().collect()
    } else if val.is_object() {
        vec![&val]
    } else {
        return Vec::new();
    };

    let mut out = Vec::new();
    for ev in events {
        let ev_type = ev.get("type").and_then(|v| v.as_str()).unwrap_or("");
        match ev_type {
            "comment" => {
                let message = ev
                    .get("message")
                    .and_then(|v| v.as_str())
                    .unwrap_or("")
                    .trim()
                    .to_string();
                if message.is_empty() {
                    continue;
                }
                let id = ev
                    .get("id")
                    .map(|v| {
                        v.as_str()
                            .map(|s| s.to_string())
                            .or_else(|| v.as_i64().map(|n| n.to_string()))
                            .unwrap_or_else(|| Uuid::new_v4().to_string())
                    })
                    .unwrap_or_else(|| Uuid::new_v4().to_string());
                let author = ev.get("author");
                let raw_uid = author
                    .and_then(|a| a.get("id"))
                    .and_then(|v| v.as_str())
                    .unwrap_or("");
                let screen = author
                    .and_then(|a| a.get("screenName"))
                    .and_then(|v| v.as_str())
                    .unwrap_or("");
                let name = author
                    .and_then(|a| a.get("name"))
                    .and_then(|v| v.as_str())
                    .filter(|s| !s.trim().is_empty())
                    .unwrap_or(if !screen.is_empty() { screen } else { "ツイキャス視聴者" })
                    .to_string();
                let user_id = if !raw_uid.is_empty() {
                    format!("tc:{raw_uid}")
                } else if !screen.is_empty() {
                    format!("tc:{screen}")
                } else {
                    format!("tc:{name}")
                };
                let icon_raw = author
                    .and_then(|a| a.get("profileImage"))
                    .and_then(|v| v.as_str())
                    .unwrap_or("");
                let timestamp_ms = ev
                    .get("createdAt")
                    .and_then(|v| v.as_i64())
                    .map(|ts| if ts < 10_000_000_000 { ts * 1000 } else { ts })
                    .unwrap_or_else(|| Utc::now().timestamp_millis());

                out.push(RawIncomingComment {
                    from_other_channel: false,
                    id: format!("tc-c-{id}"),
                    platform: PlatformKind::TwitCasting,
                    user_id: user_id.clone(),
                    user_name: name.clone(),
                    user_icon_url: sanitize_avatar_url(icon_raw, &user_id, &name),
                    message,
                    message_runs: Vec::new(),
                    timestamp_ms,
                    is_owner: false,
                    is_moderator: false,
                    is_member: false,
                    event_kind: None,
                    amount_display: None,
                    amount_micros: 0,
                    currency: String::new(),
                    tier_color: None,
                });
            }
            "gift" => {
                let id = ev
                    .get("id")
                    .map(|v| {
                        v.as_str()
                            .map(|s| s.to_string())
                            .or_else(|| v.as_i64().map(|n| n.to_string()))
                            .unwrap_or_else(|| Uuid::new_v4().to_string())
                    })
                    .unwrap_or_else(|| Uuid::new_v4().to_string());
                let sender = ev.get("sender").or_else(|| ev.get("author"));
                let raw_uid = sender
                    .and_then(|a| a.get("id"))
                    .and_then(|v| v.as_str())
                    .unwrap_or("");
                let name = sender
                    .and_then(|a| a.get("name"))
                    .and_then(|v| v.as_str())
                    .filter(|s| !s.trim().is_empty())
                    .unwrap_or("ギフト送信者")
                    .to_string();
                let user_id = if !raw_uid.is_empty() {
                    format!("tc:{raw_uid}")
                } else {
                    format!("tc:gift:{name}")
                };
                let icon_raw = sender
                    .and_then(|a| a.get("profileImage"))
                    .and_then(|v| v.as_str())
                    .unwrap_or("");
                let item_name = ev
                    .pointer("/item/name")
                    .or_else(|| ev.get("itemName"))
                    .and_then(|v| v.as_str())
                    .unwrap_or("アイテム");
                let msg = ev
                    .get("message")
                    .and_then(|v| v.as_str())
                    .unwrap_or("")
                    .trim();
                let body = if msg.is_empty() {
                    format!("{item_name} を贈りました！")
                } else {
                    msg.to_string()
                };
                let timestamp_ms = ev
                    .get("createdAt")
                    .and_then(|v| v.as_i64())
                    .map(|ts| if ts < 10_000_000_000 { ts * 1000 } else { ts })
                    .unwrap_or_else(|| Utc::now().timestamp_millis());

                out.push(RawIncomingComment {
                    from_other_channel: false,
                    id: format!("tc-g-{id}"),
                    platform: PlatformKind::TwitCasting,
                    user_id: user_id.clone(),
                    user_name: name.clone(),
                    user_icon_url: sanitize_avatar_url(icon_raw, &user_id, &name),
                    message: body,
                    message_runs: Vec::new(),
                    timestamp_ms,
                    is_owner: false,
                    is_moderator: false,
                    is_member: false,
                    event_kind: Some(MonetizationEventKind::SuperChat),
                    amount_display: Some(item_name.to_string()),
                    amount_micros: 0,
                    currency: "ITEM".to_string(),
                    tier_color: Some("#0EA5E9".to_string()),
                });
            }
            _ => {}
        }
    }
    out
}

/// ツイキャス公式 API v2 (`GET /movies/{movie_id}/comments`) の JSON からコメント配列を解析する
pub fn parse_twitcasting_api_v2_comments(val: &Value) -> Vec<(String, RawIncomingComment)> {
    let Some(arr) = val.get("comments").and_then(|v| v.as_array()) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    // API v2 は新しい順で返るため古い順へ反転
    for c in arr.iter().rev() {
        let raw_id = c
            .get("id")
            .and_then(|v| v.as_str())
            .filter(|s| !s.is_empty())
            .map(|s| s.to_string())
            .unwrap_or_else(|| Uuid::new_v4().to_string());
        let message = c
            .get("message")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .trim()
            .to_string();
        if message.is_empty() {
            continue;
        }
        let from_user = c.get("from_user");
        let raw_uid = from_user
            .and_then(|u| u.get("id"))
            .and_then(|v| v.as_str())
            .unwrap_or("");
        let screen_id = from_user
            .and_then(|u| u.get("screen_id"))
            .and_then(|v| v.as_str())
            .unwrap_or("");
        let name = from_user
            .and_then(|u| u.get("name"))
            .and_then(|v| v.as_str())
            .filter(|s| !s.trim().is_empty())
            .unwrap_or(if !screen_id.is_empty() {
                screen_id
            } else {
                "ツイキャス視聴者"
            })
            .to_string();
        let user_id = if !raw_uid.is_empty() {
            format!("tc:{raw_uid}")
        } else if !screen_id.is_empty() {
            format!("tc:{screen_id}")
        } else {
            format!("tc:{name}")
        };
        let icon_raw = from_user
            .and_then(|u| u.get("image"))
            .and_then(|v| v.as_str())
            .unwrap_or("");
        let created_sec = c.get("created").and_then(|v| v.as_i64()).unwrap_or(0);
        let timestamp_ms = if created_sec > 0 {
            created_sec * 1000
        } else {
            Utc::now().timestamp_millis()
        };

        out.push((
            raw_id.clone(),
            RawIncomingComment {
                from_other_channel: false,
                id: format!("tc-v2-{raw_id}"),
                platform: PlatformKind::TwitCasting,
                user_id: user_id.clone(),
                user_name: name.clone(),
                user_icon_url: sanitize_avatar_url(icon_raw, &user_id, &name),
                message,
                message_runs: Vec::new(),
                timestamp_ms,
                is_owner: false,
                is_moderator: false,
                is_member: false,
                event_kind: None,
                amount_display: None,
                amount_micros: 0,
                currency: String::new(),
                tier_color: None,
            },
        ));
    }
    out
}

async fn resolve_public_movie_and_pubsub_url(
    client: &reqwest::Client,
    user_id: &str,
    explicit_movie_id: Option<&str>,
) -> Result<(String, String, String)> {
    let movie_id = if let Some(mid) = explicit_movie_id {
        mid.to_string()
    } else {
        let info_url = format!(
            "https://frontendapi.twitcasting.tv/users/{}/latest-movie",
            user_id
        );
        let resp = client
            .get(&info_url)
            .header(reqwest::header::USER_AGENT, USER_AGENT)
            .send()
            .await
            .context("ツイキャスの最新配信情報取得に失敗しました")?
            .error_for_status()
            .context("ツイキャスのユーザーまたは配信が見つかりませんでした")?;
        let json: Value = resp.json().await?;
        let mid = json
            .pointer("/movie/id")
            .and_then(|v| {
                v.as_str()
                    .map(|s| s.to_string())
                    .or_else(|| v.as_i64().map(|n| n.to_string()))
            })
            .ok_or_else(|| anyhow!("このツイキャスユーザーは現在ライブ配信中ではありません"))?;
        mid
    };

    let pubsub_resp = client
        .post("https://twitcasting.tv/eventpubsuburl.php")
        .header(reqwest::header::USER_AGENT, USER_AGENT)
        .form(&[("movie_id", movie_id.as_str()), ("__n", "1")])
        .send()
        .await
        .context("ツイキャス PubSub 接続先取得に失敗しました")?
        .error_for_status()
        .context("ツイキャス PubSub エンドポイントからエラーが返されました（公式 API v2 モードもご利用いただけます）")?;

    let pubsub_json: Value = pubsub_resp
        .json()
        .await
        .context("ツイキャス PubSub レスポンスの解析に失敗しました")?;
    let ws_url = pubsub_json
        .get("url")
        .and_then(|v| v.as_str())
        .filter(|s| !s.is_empty())
        .ok_or_else(|| {
            anyhow!(
                "ツイキャスのリアルタイム接続 URL を取得できませんでした（配信終了済み、または合言葉限定枠の可能性があります）"
            )
        })?
        .to_string();

    if !is_allowed_twitcasting_wss(&ws_url) {
        return Err(anyhow!("許可されていないツイキャス WebSocket ホストです"));
    }

    let title = format!("ツイキャス: {user_id} (#{movie_id})");
    Ok((movie_id, ws_url, title))
}

/// ツイキャス（ログイン不要 PubSub WebSocket）へ接続する
pub async fn connect_twitcasting_public(
    input: &str,
    comment_tx: IncomingCommentTx,
    on_error: impl Fn(String) + Send + Sync + 'static,
    on_status: impl Fn(ConnectionStatus, u32, Option<String>) + Send + Sync + 'static,
) -> Result<ProviderConnection> {
    let target = extract_twitcasting_target(input)?;
    let owner_user_id = target.user_id.to_ascii_lowercase();
    let client = reqwest::Client::builder()
        .timeout(Duration::from_secs(15))
        .build()?;
    let (movie_id, initial_ws_url, stream_title) = resolve_public_movie_and_pubsub_url(
        &client,
        &target.user_id,
        target.movie_id.as_deref(),
    )
    .await?;

    let (initial_ws, _) = tokio::time::timeout(
        Duration::from_secs(12),
        tokio_tungstenite::connect_async(&initial_ws_url),
    )
    .await
    .map_err(|_| anyhow!("ツイキャス PubSub サーバーへの接続がタイムアウトしました"))?
    .context("ツイキャス PubSub サーバーへ接続できませんでした")?;

    let (cancel_tx, mut cancel_rx) = watch::channel(false);
    let user_id_task = target.user_id.clone();
    let movie_id_task = movie_id.clone();

    tokio::spawn(async move {
        let mut seen = TcIdSet::new(MAX_SEEN_IDS);
        let mut current_ws = Some(initial_ws);
        let mut reconnect_attempt: u32 = 0;

        loop {
            if *cancel_rx.borrow() {
                break;
            }
            let mut ws = match current_ws.take() {
                Some(s) => s,
                None => {
                    reconnect_attempt += 1;
                    if reconnect_attempt > MAX_RECONNECT_ATTEMPTS {
                        let msg =
                            "ツイキャスへの再接続が上限回数に達しました。手動で再接続してください。"
                                .to_string();
                        on_status(ConnectionStatus::Error, reconnect_attempt, Some(msg.clone()));
                        on_error(msg);
                        break;
                    }
                    let wait_sec = match reconnect_attempt {
                        1 => 2,
                        2 => 4,
                        3 => 8,
                        4 => 15,
                        _ => 30,
                    };
                    on_status(
                        ConnectionStatus::Reconnecting,
                        reconnect_attempt,
                        Some(format!("ツイキャス再接続中... ({wait_sec}秒後に再試行)")),
                    );
                    tokio::select! {
                        _ = tokio::time::sleep(Duration::from_secs(wait_sec)) => {}
                        _ = cancel_rx.changed() => break,
                    }
                    if *cancel_rx.borrow() {
                        break;
                    }
                    let Ok((_, next_ws_url, _)) = resolve_public_movie_and_pubsub_url(
                        &client,
                        &user_id_task,
                        Some(&movie_id_task),
                    )
                    .await
                    else {
                        continue;
                    };
                    match tokio::time::timeout(
                        Duration::from_secs(12),
                        tokio_tungstenite::connect_async(&next_ws_url),
                    )
                    .await
                    {
                        Ok(Ok((new_ws, _))) => {
                            reconnect_attempt = 0;
                            on_status(ConnectionStatus::Connected, 0, None);
                            new_ws
                        }
                        _ => continue,
                    }
                }
            };

            loop {
                tokio::select! {
                    _ = cancel_rx.changed() => {
                        let _ = ws.close(None).await;
                        return;
                    }
                    next = ws.next() => {
                        match next {
                            Some(Ok(Message::Text(txt))) => {
                                for item in parse_twitcasting_pubsub_payload(&txt) {
                                    if seen.insert(item.id.clone()) {
                                        let _ = comment_tx.send(item);
                                    }
                                }
                            }
                            Some(Ok(Message::Ping(payload))) => {
                                if ws.send(Message::Pong(payload)).await.is_err() {
                                    break;
                                }
                            }
                            Some(Ok(Message::Close(_))) | Some(Err(_)) | None => break,
                            _ => {}
                        }
                    }
                }
            }
        }
    });

    Ok(ProviderConnection {
        platform: PlatformKind::TwitCasting,
        stream_id: movie_id,
        stream_title,
        live_chat_id: None,
        can_post_chat: false,
        cancel_tx,        owner_channel_ids: vec![owner_user_id],
        is_other_channel: false,
    })
}

/// ツイキャス公式 API v2（アクセストークン認証・安定ポーリング＆投稿対応）へ接続する
pub async fn connect_twitcasting_api(
    input: &str,
    db: Arc<Mutex<Database>>,
    comment_tx: IncomingCommentTx,
    on_error: impl Fn(String) + Send + Sync + 'static,
    on_status: impl Fn(ConnectionStatus, u32, Option<String>) + Send + Sync + 'static,
) -> Result<ProviderConnection> {
    let target = extract_twitcasting_target(input)?;
    let owner_user_id = target.user_id.to_ascii_lowercase();
    let token = {
        let guard = db.lock().await;
        guard.get_twitcasting_access_token()?
    }
    .ok_or_else(|| {
        anyhow!(
            "ツイキャス公式 API v2 のアクセストークンが未設定です。設定画面でアクセストークンを登録するか、ログイン不要モードをご利用ください。"
        )
    })?;

    let client = reqwest::Client::builder()
        .timeout(Duration::from_secs(15))
        .build()?;

    let (movie_id, stream_title) = if let Some(mid) = target.movie_id {
        let resp = client
            .get(format!("{TWITCASTING_API_V2_BASE}/movies/{mid}"))
            .header("X-Api-Version", "2.0")
            .bearer_auth(&token)
            .send()
            .await
            .context("ツイキャス API v2 ライブ情報取得に失敗しました")?
            .error_for_status()
            .context("ツイキャス API v2 認証エラーまたはライブ未検出です（トークンをご確認ください）")?;
        let json: Value = resp.json().await?;
        let title = json
            .pointer("/movie/title")
            .and_then(|v| v.as_str())
            .filter(|s| !s.is_empty())
            .map(|s| s.to_string())
            .unwrap_or_else(|| format!("ツイキャス: {} (#{mid})", target.user_id));
        (mid, title)
    } else {
        let resp = client
            .get(format!(
                "{TWITCASTING_API_V2_BASE}/users/{}/current_live",
                target.user_id
            ))
            .header("X-Api-Version", "2.0")
            .bearer_auth(&token)
            .send()
            .await
            .context("ツイキャス API v2 の現在ライブ取得に失敗しました")?
            .error_for_status()
            .context("現在配信中ではないか、アクセストークンが無効です")?;
        let json: Value = resp.json().await?;
        let mid = json
            .pointer("/movie/id")
            .and_then(|v| v.as_str())
            .ok_or_else(|| anyhow!("現在ライブ配信中の movie_id を取得できませんでした"))?
            .to_string();
        let title = json
            .pointer("/movie/title")
            .and_then(|v| v.as_str())
            .filter(|s| !s.is_empty())
            .map(|s| s.to_string())
            .unwrap_or_else(|| format!("ツイキャス: {} (#{mid})", target.user_id));
        (mid, title)
    };

    let (cancel_tx, mut cancel_rx) = watch::channel(false);
    let movie_id_task = movie_id.clone();

    tokio::spawn(async move {
        let mut seen = TcIdSet::new(MAX_SEEN_IDS);
        let mut last_slice_id: Option<String> = None;
        let mut consecutive_errors: u32 = 0;

        loop {
            if *cancel_rx.borrow() {
                break;
            }
            let url = match &last_slice_id {
                Some(sid) => format!(
                    "{TWITCASTING_API_V2_BASE}/movies/{movie_id_task}/comments?limit=50&slice_id={sid}"
                ),
                None => format!(
                    "{TWITCASTING_API_V2_BASE}/movies/{movie_id_task}/comments?limit=25"
                ),
            };

            let res = tokio::select! {
                _ = cancel_rx.changed() => break,
                r = client
                    .get(&url)
                    .header("X-Api-Version", "2.0")
                    .bearer_auth(&token)
                    .send() => r,
            };

            match res {
                Ok(resp) if resp.status().is_success() => {
                    if consecutive_errors > 0 {
                        consecutive_errors = 0;
                        on_status(ConnectionStatus::Connected, 0, None);
                    }
                    if let Ok(json) = resp.json::<Value>().await {
                        let parsed = parse_twitcasting_api_v2_comments(&json);
                        for (raw_id, item) in parsed {
                            last_slice_id = Some(raw_id);
                            if seen.insert(item.id.clone()) {
                                let _ = comment_tx.send(item);
                            }
                        }
                    }
                }
                _ => {
                    consecutive_errors += 1;
                    if consecutive_errors > MAX_RECONNECT_ATTEMPTS {
                        let msg =
                            "ツイキャス API v2 からのコメント取得に連続失敗しました。再接続してください。"
                                .to_string();
                        on_status(ConnectionStatus::Error, consecutive_errors, Some(msg.clone()));
                        on_error(msg);
                        break;
                    }
                    on_status(
                        ConnectionStatus::Reconnecting,
                        consecutive_errors,
                        Some("ツイキャス API v2 再取得中...".to_string()),
                    );
                }
            }

            let wait_ms = if consecutive_errors == 0 {
                2500
            } else {
                (consecutive_errors as u64 * 2500).min(15_000)
            };
            tokio::select! {
                _ = tokio::time::sleep(Duration::from_millis(wait_ms)) => {}
                _ = cancel_rx.changed() => break,
            }
        }
    });

    Ok(ProviderConnection {
        platform: PlatformKind::TwitCasting,
        stream_id: movie_id.clone(),
        stream_title,
        live_chat_id: Some(movie_id),
        can_post_chat: true,
        cancel_tx,        owner_channel_ids: vec![owner_user_id],
        is_other_channel: false,
    })
}

/// ツイキャス公式 API v2 を用いて配信チャットへコメントを投稿する
pub async fn post_twitcasting_comment(
    db: Arc<Mutex<Database>>,
    movie_id: &str,
    comment_text: &str,
) -> Result<()> {
    let token = {
        let guard = db.lock().await;
        guard.get_twitcasting_access_token()?
    }
    .ok_or_else(|| anyhow!("ツイキャス公式 API v2 のアクセストークンが未設定です"))?;

    let client = reqwest::Client::builder()
        .timeout(Duration::from_secs(12))
        .build()?;
    let resp = client
        .post(format!(
            "{TWITCASTING_API_V2_BASE}/movies/{movie_id}/comments"
        ))
        .header("X-Api-Version", "2.0")
        .bearer_auth(&token)
        .json(&serde_json::json!({
            "comment": comment_text,
            "sns": "none"
        }))
        .send()
        .await
        .context("ツイキャスへのコメント投稿通信に失敗しました")?;
    if !resp.status().is_success() {
        return Err(anyhow!(
            "ツイキャスへのコメント投稿が拒否されました (HTTP {})",
            resp.status().as_u16()
        ));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_extract_twitcasting_target_variants() {
        let t1 = extract_twitcasting_target("https://twitcasting.tv/c:tako_live").unwrap();
        assert_eq!(t1.user_id, "c:tako_live");
        assert_eq!(t1.movie_id, None);

        let t2 =
            extract_twitcasting_target("https://twitcasting.tv/demo_user/movie/789012345").unwrap();
        assert_eq!(t2.user_id, "demo_user");
        assert_eq!(t2.movie_id.as_deref(), Some("789012345"));

        let t3 = extract_twitcasting_target("@c:singer01").unwrap();
        assert_eq!(t3.user_id, "c:singer01");

        assert!(extract_twitcasting_target("https://evil.example.com/c:user").is_err());
        assert!(extract_twitcasting_target("https://twitcasting.tv/login").is_err());
    }

    #[test]
    fn test_parse_twitcasting_pubsub_comment_and_gift() {
        let payload = r#"[
          {
            "type": "comment",
            "id": 999001,
            "message": "初見です！応援してます",
            "createdAt": 1730000000000,
            "author": {
              "id": "u123",
              "name": "キャス視聴者",
              "screenName": "cas_user",
              "profileImage": "https://imagegw02.twitcasting.tv/image3s/pbs.twimg.com/avatar.jpg"
            }
          },
          {
            "type": "gift",
            "id": 999002,
            "message": "お茶どうぞ！",
            "createdAt": 1730000005000,
            "item": { "name": "お茶爆100" },
            "sender": {
              "id": "u456",
              "name": "ギフト職人",
              "profileImage": ""
            }
          }
        ]"#;
        let items = parse_twitcasting_pubsub_payload(payload);
        assert_eq!(items.len(), 2);
        assert_eq!(items[0].platform, PlatformKind::TwitCasting);
        assert_eq!(items[0].user_id, "tc:u123");
        assert_eq!(items[0].user_name, "キャス視聴者");
        assert_eq!(items[0].message, "初見です！応援してます");

        assert_eq!(items[1].event_kind, Some(MonetizationEventKind::SuperChat));
        assert_eq!(items[1].amount_display.as_deref(), Some("お茶爆100"));
        assert_eq!(items[1].message, "お茶どうぞ！");
    }

    #[test]
    fn test_parse_twitcasting_api_v2_comments_orders_oldest_first() {
        let json = serde_json::json!({
            "comments": [
                {
                    "id": "200",
                    "message": "2番目のコメント",
                    "created": 1730000010,
                    "from_user": { "id": "u2", "screen_id": "s2", "name": "二番目", "image": "" }
                },
                {
                    "id": "100",
                    "message": "1番目のコメント",
                    "created": 1730000000,
                    "from_user": { "id": "u1", "screen_id": "s1", "name": "一番目", "image": "" }
                }
            ]
        });
        let items = parse_twitcasting_api_v2_comments(&json);
        assert_eq!(items.len(), 2);
        assert_eq!(items[0].0, "100");
        assert_eq!(items[0].1.message, "1番目のコメント");
        assert_eq!(items[1].0, "200");
        assert_eq!(items[1].1.message, "2番目のコメント");
    }
}
