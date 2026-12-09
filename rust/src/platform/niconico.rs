use std::collections::{HashSet, VecDeque};
use std::time::Duration;

use anyhow::{anyhow, Context, Result};
use chrono::Utc;
use futures_util::{SinkExt, StreamExt};
use serde_json::Value;
use tokio::sync::watch;
use tokio_tungstenite::tungstenite::Message;
use uuid::Uuid;

use crate::models::{ConnectionStatus, MonetizationEventKind, PlatformKind, RawIncomingComment};
use crate::platform::{demo, extract_niconico_live_id, IncomingCommentTx, ProviderConnection};

const USER_AGENT: &str =
    "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/131.0.0.0 Safari/537.36";
const MAX_SEEN_IDS: usize = 4096;
const MAX_NDGR_FRAME_BYTES: usize = 4 * 1024 * 1024;
const MAX_RECONNECT_ATTEMPTS: u32 = 10;

struct NicoIdSet {
    set: HashSet<String>,
    order: VecDeque<String>,
    capacity: usize,
}

impl NicoIdSet {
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

fn is_allowed_niconico_host(raw_url: &str, expected_scheme: &str) -> bool {
    let Ok(parsed) = url::Url::parse(raw_url) else {
        return false;
    };
    if parsed.scheme() != expected_scheme {
        return false;
    }
    let host = parsed.host_str().unwrap_or("").to_ascii_lowercase();
    host == "nicovideo.jp" || host.ends_with(".nicovideo.jp")
}

/// HTML 属性値のエンティティをデコードする（`data-props="..."` 解析用）
fn decode_html_entities(raw: &str) -> String {
    raw.replace("&quot;", "\"")
        .replace("&#34;", "\"")
        .replace("&#x22;", "\"")
        .replace("&apos;", "'")
        .replace("&#39;", "'")
        .replace("&#x27;", "'")
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&amp;", "&")
}

/// ニコ生視聴ページ HTML から `embedded-data` の `data-props` JSON を抽出する
pub fn extract_embedded_data_props(html: &str) -> Result<Value> {
    let marker = "id=\"embedded-data\"";
    let start_idx = html
        .find(marker)
        .ok_or_else(|| anyhow!("ニコニコ生放送の番組情報を取得できませんでした（非公開または終了済み番組の可能性があります）"))?;
    let after_marker = &html[start_idx..];
    let props_key = "data-props=\"";
    let props_start = after_marker
        .find(props_key)
        .ok_or_else(|| anyhow!("ニコニコ生放送の data-props 属性が見つかりません"))?
        + props_key.len();
    let rest = &after_marker[props_start..];
    let props_end = rest
        .find('"')
        .ok_or_else(|| anyhow!("ニコニコ生放送の data-props 属性が途中で終了しています"))?;
    let decoded = decode_html_entities(&rest[..props_end]);
    serde_json::from_str(&decoded).context("ニコニコ生放送の番組 JSON 解析に失敗しました")
}

// ============================================================================
// ゼロ依存 Protobuf ワイヤデコーダ（n-air-app/nicolive-comment-protobuf 準拠）
// ============================================================================

/// バイトスライス先頭から Protobuf Varint (u64) を読み取り、(値, 消費バイト数) を返す
fn read_varint(buf: &[u8]) -> Option<(u64, usize)> {
    let mut result: u64 = 0;
    let mut shift = 0u32;
    for (idx, &byte) in buf.iter().enumerate().take(10) {
        result |= ((byte & 0x7f) as u64) << shift;
        if (byte & 0x80) == 0 {
            return Some((result, idx + 1));
        }
        shift += 7;
    }
    None
}

#[derive(Debug)]
enum WireValue<'a> {
    Varint(u64),
    Bytes(&'a [u8]),
    Skip,
}

/// 1つの Protobuf メッセージから `(field_number, WireValue)` を順次読み出す
fn parse_proto_fields(mut buf: &[u8]) -> Vec<(u32, WireValue<'_>)> {
    let mut fields = Vec::new();
    while !buf.is_empty() {
        let Some((tag, tag_len)) = read_varint(buf) else {
            break;
        };
        buf = &buf[tag_len..];
        let field_num = (tag >> 3) as u32;
        let wire_type = (tag & 0x07) as u8;
        match wire_type {
            0 => {
                let Some((v, n)) = read_varint(buf) else {
                    break;
                };
                buf = &buf[n..];
                fields.push((field_num, WireValue::Varint(v)));
            }
            1 => {
                if buf.len() < 8 {
                    break;
                }
                buf = &buf[8..];
                fields.push((field_num, WireValue::Skip));
            }
            2 => {
                let Some((len_u64, n)) = read_varint(buf) else {
                    break;
                };
                buf = &buf[n..];
                let len = len_u64 as usize;
                if len > buf.len() {
                    break;
                }
                let slice = &buf[..len];
                buf = &buf[len..];
                fields.push((field_num, WireValue::Bytes(slice)));
            }
            5 => {
                if buf.len() < 4 {
                    break;
                }
                buf = &buf[4..];
                fields.push((field_num, WireValue::Skip));
            }
            _ => break,
        }
    }
    fields
}

/// ストリームバッファから完成している Length-Delimited Protobuf フレームをすべて取り出す
fn drain_delimited_frames(acc: &mut Vec<u8>) -> Result<Vec<Vec<u8>>> {
    let mut frames = Vec::new();
    let mut offset = 0usize;
    while offset < acc.len() {
        let slice = &acc[offset..];
        let Some((len_u64, varint_len)) = read_varint(slice) else {
            // Varint 自体が未完（10バイト未満なら次のチャンク待ち）
            if slice.len() >= 10 {
                return Err(anyhow!("ニコ生 NDGR ストリームの Varint 形式が不正です"));
            }
            break;
        };
        let frame_len = len_u64 as usize;
        if frame_len > MAX_NDGR_FRAME_BYTES {
            return Err(anyhow!("ニコ生 NDGR フレームサイズが上限を超過しました"));
        }
        if slice.len() < varint_len + frame_len {
            break;
        }
        let payload = slice[varint_len..varint_len + frame_len].to_vec();
        frames.push(payload);
        offset += varint_len + frame_len;
    }
    if offset > 0 {
        acc.drain(0..offset);
    }
    Ok(frames)
}

#[derive(Debug, PartialEq, Eq)]
pub enum DecodedChunkedEntry {
    SegmentUri(String),
    NextAt(i64),
    Other,
}

/// `dwango.nicolive.chat.service.edge.ChunkedEntry` をデコードする
/// - field 1: `segment` (`MessageSegment` -> field 3 `uri`)
/// - field 4: `next` (`ReadyForNext` -> field 1 `at`)
pub fn decode_chunked_entry(buf: &[u8]) -> DecodedChunkedEntry {
    for (num, val) in parse_proto_fields(buf) {
        match (num, val) {
            (1, WireValue::Bytes(seg_bytes)) => {
                for (s_num, s_val) in parse_proto_fields(seg_bytes) {
                    if let (3, WireValue::Bytes(uri_bytes)) = (s_num, s_val) {
                        if let Ok(uri) = std::str::from_utf8(uri_bytes) {
                            if !uri.is_empty() {
                                return DecodedChunkedEntry::SegmentUri(uri.to_string());
                            }
                        }
                    }
                }
            }
            (4, WireValue::Bytes(next_bytes)) => {
                for (n_num, n_val) in parse_proto_fields(next_bytes) {
                    if let (1, WireValue::Varint(at)) = (n_num, n_val) {
                        return DecodedChunkedEntry::NextAt(at as i64);
                    }
                }
            }
            _ => {}
        }
    }
    DecodedChunkedEntry::Other
}

fn decode_timestamp_ms(buf: &[u8]) -> Option<i64> {
    let mut seconds: i64 = 0;
    let mut nanos: i64 = 0;
    let mut found = false;
    for (num, val) in parse_proto_fields(buf) {
        match (num, val) {
            (1, WireValue::Varint(s)) => {
                seconds = s as i64;
                found = true;
            }
            (2, WireValue::Varint(n)) => {
                nanos = n as i64;
                found = true;
            }
            _ => {}
        }
    }
    if found {
        Some(seconds.saturating_mul(1000).saturating_add(nanos / 1_000_000))
    } else {
        None
    }
}

fn make_niconico_avatar(user_key: &str, display_name: &str) -> String {
    const COLORS: &[&str] = &[
        "#252525", "#0EA5E9", "#10B981", "#F59E0B", "#EC4899", "#6366F1", "#14B8A6",
    ];
    let hash = user_key
        .bytes()
        .fold(0usize, |acc, b| acc.wrapping_mul(31).wrapping_add(b as usize));
    let encoded_hex = COLORS[hash % COLORS.len()].replacen('#', "%23", 1);
    let initial = display_name
        .chars()
        .next()
        .map(|c| c.to_string())
        .unwrap_or_else(|| "ニ".to_string());
    demo::make_svg_avatar(&encoded_hex, &initial)
}

/// `dwango.nicolive.chat.service.edge.ChunkedMessage` をデコードしてコメント／ギフト／広告へ変換する
pub fn decode_chunked_message(buf: &[u8]) -> Option<RawIncomingComment> {
    let mut meta_id = String::new();
    let mut timestamp_ms = Utc::now().timestamp_millis();
    let mut msg_bytes: Option<&[u8]> = None;

    for (num, val) in parse_proto_fields(buf) {
        match (num, val) {
            (1, WireValue::Bytes(meta)) => {
                for (m_num, m_val) in parse_proto_fields(meta) {
                    match (m_num, m_val) {
                        (1, WireValue::Bytes(id_b)) => {
                            if let Ok(s) = std::str::from_utf8(id_b) {
                                meta_id = s.to_string();
                            }
                        }
                        (2, WireValue::Bytes(ts_b)) => {
                            if let Some(ts) = decode_timestamp_ms(ts_b) {
                                timestamp_ms = ts;
                            }
                        }
                        _ => {}
                    }
                }
            }
            (2, WireValue::Bytes(m)) => {
                msg_bytes = Some(m);
            }
            _ => {}
        }
    }

    let nicolive_msg = msg_bytes?;
    let id = if meta_id.is_empty() {
        Uuid::new_v4().to_string()
    } else {
        meta_id
    };

    for (num, val) in parse_proto_fields(nicolive_msg) {
        match (num, val) {
            // field 1: Chat / field 20: overflowed_chat
            (1 | 20, WireValue::Bytes(chat_bytes)) => {
                let mut content = String::new();
                let mut name: Option<String> = None;
                let mut account_status: u64 = 0;
                let mut raw_user_id: Option<i64> = None;
                let mut hashed_user_id: Option<String> = None;
                let mut comment_no: i32 = 0;

                for (c_num, c_val) in parse_proto_fields(chat_bytes) {
                    match (c_num, c_val) {
                        (1, WireValue::Bytes(b)) => {
                            content = String::from_utf8_lossy(b).into_owned();
                        }
                        (2, WireValue::Bytes(b)) => {
                            let s = String::from_utf8_lossy(b).trim().to_string();
                            if !s.is_empty() {
                                name = Some(s);
                            }
                        }
                        (4, WireValue::Varint(v)) => account_status = v,
                        (5, WireValue::Varint(v)) => raw_user_id = Some(v as i64),
                        (6, WireValue::Bytes(b)) => {
                            let s = String::from_utf8_lossy(b).trim().to_string();
                            if !s.is_empty() {
                                hashed_user_id = Some(s);
                            }
                        }
                        (8, WireValue::Varint(v)) => comment_no = v as i32,
                        _ => {}
                    }
                }

                if content.trim().is_empty() {
                    return None;
                }

                let user_id = if let Some(uid) = raw_user_id {
                    format!("nico:{uid}")
                } else if let Some(ref hid) = hashed_user_id {
                    format!("nico:184:{hid}")
                } else {
                    format!("nico:anon:{comment_no}")
                };

                let user_name = name.unwrap_or_else(|| {
                    if let Some(uid) = raw_user_id {
                        format!("ID:{uid}")
                    } else if let Some(ref hid) = hashed_user_id {
                        let short: String = hid.chars().take(6).collect();
                        format!("184({short})")
                    } else if comment_no > 0 {
                        format!("コメ#{comment_no}")
                    } else {
                        "ニコ生視聴者".to_string()
                    }
                });

                let avatar = make_niconico_avatar(&user_id, &user_name);
                return Some(RawIncomingComment {
                    from_other_channel: false,
                    id,
                    platform: PlatformKind::Niconico,
                    user_id,
                    user_name,
                    user_icon_url: avatar,
                    message: content,
                    message_runs: Vec::new(),
                    timestamp_ms,
                    is_owner: false,
                    is_moderator: false,
                    is_member: account_status == 1, // プレミアム会員
                    event_kind: None,
                    amount_display: None,
                    amount_micros: 0,
                    currency: String::new(),
                    tier_color: None,
                });
            }
            // field 8: Gift
            (8, WireValue::Bytes(gift_bytes)) => {
                let mut advertiser_user_id: Option<i64> = None;
                let mut advertiser_name = String::new();
                let mut point: i64 = 0;
                let mut message = String::new();
                let mut item_name = String::new();

                for (g_num, g_val) in parse_proto_fields(gift_bytes) {
                    match (g_num, g_val) {
                        (2, WireValue::Varint(v)) => advertiser_user_id = Some(v as i64),
                        (3, WireValue::Bytes(b)) => {
                            advertiser_name = String::from_utf8_lossy(b).trim().to_string();
                        }
                        (4, WireValue::Varint(v)) => point = v as i64,
                        (5, WireValue::Bytes(b)) => {
                            message = String::from_utf8_lossy(b).trim().to_string();
                        }
                        (6, WireValue::Bytes(b)) => {
                            item_name = String::from_utf8_lossy(b).trim().to_string();
                        }
                        _ => {}
                    }
                }

                let user_name = if advertiser_name.is_empty() {
                    "匿名ギフト".to_string()
                } else {
                    advertiser_name
                };
                let user_id = advertiser_user_id
                    .map(|u| format!("nico:{u}"))
                    .unwrap_or_else(|| format!("nico:gift:{user_name}"));
                let amount_display = if !item_name.is_empty() {
                    format!("ギフト {point}pt ({item_name})")
                } else {
                    format!("ギフト {point}pt")
                };
                let body = if message.is_empty() {
                    format!("{} を贈りました！", if item_name.is_empty() { "ギフト" } else { &item_name })
                } else {
                    message
                };
                let avatar = make_niconico_avatar(&user_id, &user_name);
                return Some(RawIncomingComment {
                    from_other_channel: false,
                    id,
                    platform: PlatformKind::Niconico,
                    user_id,
                    user_name,
                    user_icon_url: avatar,
                    message: body,
                    message_runs: Vec::new(),
                    timestamp_ms,
                    is_owner: false,
                    is_moderator: false,
                    is_member: false,
                    event_kind: Some(MonetizationEventKind::SuperChat),
                    amount_display: Some(amount_display),
                    amount_micros: (point.max(0) as u64).saturating_mul(1_000_000),
                    currency: "PT".to_string(),
                    tier_color: Some("#F59E0B".to_string()),
                });
            }
            // field 9: Nicoad（ニコニ広告）
            (9, WireValue::Bytes(ad_bytes)) => {
                let mut advertiser = String::new();
                let mut point: i64 = 0;
                let mut ad_msg = String::new();
                for (a_num, a_val) in parse_proto_fields(ad_bytes) {
                    match (a_num, a_val) {
                        (1, WireValue::Bytes(v0)) => {
                            for (v_num, v_val) in parse_proto_fields(v0) {
                                if let (1, WireValue::Bytes(latest)) = (v_num, v_val) {
                                    for (l_num, l_val) in parse_proto_fields(latest) {
                                        match (l_num, l_val) {
                                            (1, WireValue::Bytes(b)) => {
                                                advertiser = String::from_utf8_lossy(b).trim().to_string();
                                            }
                                            (2, WireValue::Varint(p)) => point = p as i64,
                                            (3, WireValue::Bytes(b)) => {
                                                ad_msg = String::from_utf8_lossy(b).trim().to_string();
                                            }
                                            _ => {}
                                        }
                                    }
                                }
                            }
                        }
                        (2, WireValue::Bytes(v1)) => {
                            for (v_num, v_val) in parse_proto_fields(v1) {
                                match (v_num, v_val) {
                                    (1, WireValue::Varint(p)) => point = p as i64,
                                    (2, WireValue::Bytes(b)) => {
                                        ad_msg = String::from_utf8_lossy(b).trim().to_string();
                                    }
                                    _ => {}
                                }
                            }
                        }
                        _ => {}
                    }
                }
                let user_name = if advertiser.is_empty() {
                    "ニコニ広告".to_string()
                } else {
                    advertiser
                };
                let body = if ad_msg.is_empty() {
                    format!("ニコニ広告で {point}pt 宣伝しました！")
                } else {
                    ad_msg
                };
                let user_id = format!("nico:ad:{user_name}");
                let avatar = make_niconico_avatar(&user_id, &user_name);
                return Some(RawIncomingComment {
                    from_other_channel: false,
                    id,
                    platform: PlatformKind::Niconico,
                    user_id,
                    user_name,
                    user_icon_url: avatar,
                    message: body,
                    message_runs: Vec::new(),
                    timestamp_ms,
                    is_owner: false,
                    is_moderator: false,
                    is_member: false,
                    event_kind: Some(MonetizationEventKind::SuperChat),
                    amount_display: Some(format!("ニコニ広告 {point}pt")),
                    amount_micros: (point.max(0) as u64).saturating_mul(1_000_000),
                    currency: "PT".to_string(),
                    tier_color: Some("#38BDF8".to_string()),
                });
            }
            _ => {}
        }
    }

    None
}

/// 視聴ページの埋め込みデータから 視聴 WebSocket URL・番組タイトル・配信者 ID 群
///（ユーザー番組の programProviderId、チャンネル／コミュニティの ch… / co…）を取り出す
async fn fetch_watch_metadata(
    client: &reqwest::Client,
    live_id: &str,
) -> Result<(String, String, Vec<String>)> {
    let url = format!("https://live.nicovideo.jp/watch/{live_id}");
    let html = client
        .get(&url)
        .header(reqwest::header::USER_AGENT, USER_AGENT)
        .header(reqwest::header::ACCEPT_LANGUAGE, "ja,en;q=0.8")
        .send()
        .await
        .context("ニコニコ生放送ページへの接続に失敗しました")?
        .error_for_status()
        .context("ニコニコ生放送ページの取得に失敗しました（番組IDをご確認ください）")?
        .text()
        .await?;

    let props = extract_embedded_data_props(&html)?;
    let ws_url = props
        .pointer("/site/relive/webSocketUrl")
        .and_then(|v| v.as_str())
        .filter(|s| !s.is_empty())
        .ok_or_else(|| anyhow!("ニコニコ生放送の視聴 WebSocket URL を取得できませんでした（配信終了・ログイン必須枠の可能性があります）"))?
        .to_string();

    if !is_allowed_niconico_host(&ws_url, "wss") {
        return Err(anyhow!("許可されていないニコ生 WebSocket ホストが返却されました"));
    }

    let title = props
        .pointer("/program/title")
        .and_then(|v| v.as_str())
        .filter(|s| !s.is_empty())
        .map(|s| s.to_string())
        .unwrap_or_else(|| format!("ニコニコ生放送: {live_id}"));

    Ok((ws_url, title, extract_owner_ids(&props)))
}

fn extract_owner_ids(props: &serde_json::Value) -> Vec<String> {
    let mut ids = Vec::new();
    for ptr in ["/program/supplier/programProviderId", "/socialGroup/id"] {
        match props.pointer(ptr) {
            Some(serde_json::Value::String(s)) if !s.trim().is_empty() => {
                ids.push(s.trim().to_ascii_lowercase())
            }
            Some(serde_json::Value::Number(n)) => ids.push(n.to_string()),
            _ => {}
        }
    }
    ids
}

async fn fetch_segment_messages(
    client: &reqwest::Client,
    uri: &str,
    seen: &mut NicoIdSet,
    comment_tx: &IncomingCommentTx,
) -> Result<()> {
    if !is_allowed_niconico_host(uri, "https") {
        return Ok(());
    }
    let resp = client
        .get(uri)
        .header(reqwest::header::USER_AGENT, USER_AGENT)
        .send()
        .await?
        .error_for_status()?;
    let mut stream = resp.bytes_stream();
    let mut acc: Vec<u8> = Vec::new();
    while let Some(chunk) = stream.next().await {
        let bytes = chunk?;
        acc.extend_from_slice(&bytes);
        for frame in drain_delimited_frames(&mut acc)? {
            if let Some(item) = decode_chunked_message(&frame) {
                if seen.insert(item.id.clone()) {
                    let _ = comment_tx.send(item);
                }
            }
        }
    }
    Ok(())
}

/// ニコニコ生放送（NDGR 新コメントサーバー）へ接続し、リアルタイムコメント購読タスクを起動する
pub async fn connect_niconico_live(
    input: &str,
    comment_tx: IncomingCommentTx,
    on_error: impl Fn(String) + Send + Sync + 'static,
    on_status: impl Fn(ConnectionStatus, u32, Option<String>) + Send + Sync + 'static,
) -> Result<ProviderConnection> {
    let live_id = extract_niconico_live_id(input)?;
    let client = reqwest::Client::builder()
        .timeout(Duration::from_secs(35))
        .build()?;

    let (initial_ws_url, stream_title, owner_channel_ids) =
        fetch_watch_metadata(&client, &live_id).await?;
    let (cancel_tx, mut cancel_rx) = watch::channel(false);
    let live_id_task = live_id.clone();

    tokio::spawn(async move {
        let mut seen = NicoIdSet::new(MAX_SEEN_IDS);
        let mut ws_url_opt = Some(initial_ws_url);
        let mut reconnect_attempt: u32 = 0;

        loop {
            if *cancel_rx.borrow() {
                break;
            }

            let ws_url = match ws_url_opt.take() {
                Some(u) => u,
                None => {
                    reconnect_attempt += 1;
                    if reconnect_attempt > MAX_RECONNECT_ATTEMPTS {
                        let msg =
                            "ニコニコ生放送への再接続が上限回数に達しました。手動で再接続してください。"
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
                        Some(format!("ニコ生コメント再接続中... ({wait_sec}秒後に再試行)")),
                    );
                    tokio::select! {
                        _ = tokio::time::sleep(Duration::from_secs(wait_sec)) => {}
                        _ = cancel_rx.changed() => break,
                    }
                    if *cancel_rx.borrow() {
                        break;
                    }
                    match fetch_watch_metadata(&client, &live_id_task).await {
                        Ok((u, _, _)) => {
                            reconnect_attempt = 0;
                            on_status(ConnectionStatus::Connected, 0, None);
                            u
                        }
                        Err(_) => continue,
                    }
                }
            };

            let Ok(Ok((mut ws, _))) = tokio::time::timeout(
                Duration::from_secs(12),
                tokio_tungstenite::connect_async(&ws_url),
            )
            .await
            else {
                continue;
            };

            let start_watching = serde_json::json!({
                "type": "startWatching",
                "data": {
                    "stream": {
                        "quality": "abr",
                        "protocol": "hls",
                        "latency": "low",
                        "chasePlay": false
                    },
                    "room": {
                        "protocol": "webSocket",
                        "commentable": true
                    },
                    "reconnect": false
                }
            })
            .to_string();
            if ws.send(Message::Text(start_watching.into())).await.is_err() {
                continue;
            }

            // messageServer の viewUri を受信するまで待機しつつ ping/seat を処理
            let mut view_uri_opt: Option<String> = None;
            let mut keep_interval_sec: u64 = 30;
            let wait_deadline = tokio::time::Instant::now() + Duration::from_secs(15);

            while view_uri_opt.is_none() {
                let remaining = wait_deadline.saturating_duration_since(tokio::time::Instant::now());
                if remaining.is_zero() {
                    break;
                }
                tokio::select! {
                    _ = cancel_rx.changed() => {
                        let _ = ws.close(None).await;
                        return;
                    }
                    _ = tokio::time::sleep(remaining) => break,
                    msg = ws.next() => {
                        match msg {
                            Some(Ok(Message::Text(txt))) => {
                                if let Ok(v) = serde_json::from_str::<Value>(&txt) {
                                    match v.get("type").and_then(|t| t.as_str()) {
                                        Some("ping") => {
                                            let _ = ws.send(Message::Text(r#"{"type":"pong"}"#.into())).await;
                                        }
                                        Some("seat") => {
                                            if let Some(sec) = v.pointer("/data/keepIntervalSec").and_then(|n| n.as_u64()) {
                                                keep_interval_sec = sec.clamp(10, 120);
                                            }
                                        }
                                        Some("messageServer") => {
                                            if let Some(uri) = v.pointer("/data/viewUri").and_then(|s| s.as_str()) {
                                                if is_allowed_niconico_host(uri, "https") {
                                                    view_uri_opt = Some(uri.to_string());
                                                }
                                            }
                                        }
                                        _ => {}
                                    }
                                }
                            }
                            Some(Ok(Message::Close(_))) | Some(Err(_)) | None => break,
                            _ => {}
                        }
                    }
                }
            }

            let Some(view_uri) = view_uri_opt else {
                let _ = ws.close(None).await;
                continue;
            };

            // 視聴セッション WS の keepSeat / ping 応答をバックグラウンドで維持
            let (ws_stop_tx, mut ws_stop_rx) = watch::channel(false);
            let mut cancel_ws = cancel_rx.clone();
            tokio::spawn(async move {
                let mut ticker = tokio::time::interval(Duration::from_secs(keep_interval_sec));
                ticker.tick().await;
                loop {
                    tokio::select! {
                        _ = ws_stop_rx.changed() => break,
                        _ = cancel_ws.changed() => break,
                        _ = ticker.tick() => {
                            if ws.send(Message::Text(r#"{"type":"keepSeat"}"#.into())).await.is_err() {
                                break;
                            }
                        }
                        msg = ws.next() => {
                            match msg {
                                Some(Ok(Message::Text(txt))) => {
                                    if txt.contains("\"ping\"") {
                                        let _ = ws.send(Message::Text(r#"{"type":"pong"}"#.into())).await;
                                    }
                                }
                                Some(Ok(Message::Close(_))) | Some(Err(_)) | None => break,
                                _ => {}
                            }
                        }
                    }
                }
                let _ = ws.close(None).await;
            });

            // NDGR viewUri を `?at=now` -> `?at={next}` で連続ストリーミング購読
            let mut next_at: Option<i64> = None;
            loop {
                if *cancel_rx.borrow() {
                    let _ = ws_stop_tx.send(true);
                    return;
                }
                let req_url = match next_at {
                    Some(at) => {
                        let sep = if view_uri.contains('?') { '&' } else { '?' };
                        format!("{view_uri}{sep}at={at}")
                    }
                    None => {
                        let sep = if view_uri.contains('?') { '&' } else { '?' };
                        format!("{view_uri}{sep}at=now")
                    }
                };

                let resp = tokio::select! {
                    _ = cancel_rx.changed() => {
                        let _ = ws_stop_tx.send(true);
                        return;
                    }
                    r = client.get(&req_url).header(reqwest::header::USER_AGENT, USER_AGENT).send() => r,
                };

                let Ok(resp) = resp else {
                    break;
                };
                if !resp.status().is_success() {
                    break;
                }

                let mut stream = resp.bytes_stream();
                let mut acc: Vec<u8> = Vec::new();
                let mut got_next = false;

                loop {
                    let chunk = tokio::select! {
                        _ = cancel_rx.changed() => {
                            let _ = ws_stop_tx.send(true);
                            return;
                        }
                        c = stream.next() => c,
                    };
                    match chunk {
                        Some(Ok(bytes)) => {
                            acc.extend_from_slice(&bytes);
                            let Ok(frames) = drain_delimited_frames(&mut acc) else {
                                break;
                            };
                            for frame in frames {
                                match decode_chunked_entry(&frame) {
                                    DecodedChunkedEntry::SegmentUri(seg_uri) => {
                                        let _ = fetch_segment_messages(
                                            &client,
                                            &seg_uri,
                                            &mut seen,
                                            &comment_tx,
                                        )
                                        .await;
                                    }
                                    DecodedChunkedEntry::NextAt(at) => {
                                        next_at = Some(at);
                                        got_next = true;
                                    }
                                    DecodedChunkedEntry::Other => {}
                                }
                            }
                        }
                        Some(Err(_)) => {
                            got_next = false;
                            break;
                        }
                        None => break,
                    }
                }

                if !got_next {
                    break;
                }
            }

            let _ = ws_stop_tx.send(true);
        }
    });

    Ok(ProviderConnection {
        platform: PlatformKind::Niconico,
        stream_id: live_id,
        stream_title,
        live_chat_id: None,
        can_post_chat: false,
        cancel_tx,
        owner_channel_ids,
        is_other_channel: false,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn encode_varint(mut v: u64, out: &mut Vec<u8>) {
        loop {
            let mut b = (v & 0x7f) as u8;
            v >>= 7;
            if v != 0 {
                b |= 0x80;
            }
            out.push(b);
            if v == 0 {
                break;
            }
        }
    }

    fn encode_bytes_field(field_num: u32, payload: &[u8], out: &mut Vec<u8>) {
        encode_varint(((field_num as u64) << 3) | 2, out);
        encode_varint(payload.len() as u64, out);
        out.extend_from_slice(payload);
    }

    fn encode_varint_field(field_num: u32, v: u64, out: &mut Vec<u8>) {
        encode_varint((field_num as u64) << 3, out);
        encode_varint(v, out);
    }

    #[test]
    fn test_extract_niconico_live_id() {
        assert_eq!(
            extract_niconico_live_id("https://live.nicovideo.jp/watch/lv345678901?ref=top")
                .unwrap(),
            "lv345678901"
        );
        assert_eq!(
            extract_niconico_live_id("https://nico.ms/lv12345").unwrap(),
            "lv12345"
        );
        assert_eq!(extract_niconico_live_id("LV998877").unwrap(), "lv998877");
        assert!(extract_niconico_live_id("https://evil.example.com/watch/lv12345").is_err());
    }

    #[test]
    fn test_extract_embedded_data_props_unescapes_entities() {
        let html = r#"<html><script id="embedded-data" data-props="{&quot;program&quot;:{&quot;title&quot;:&quot;テスト雑談枠&quot;},&quot;site&quot;:{&quot;relive&quot;:{&quot;webSocketUrl&quot;:&quot;wss://a.live2.nicovideo.jp/wsapi/v2/watch/123&quot;}}}"></script></html>"#;
        let props = extract_embedded_data_props(html).unwrap();
        assert_eq!(
            props.pointer("/program/title").and_then(|v| v.as_str()),
            Some("テスト雑談枠")
        );
        assert!(props
            .pointer("/site/relive/webSocketUrl")
            .and_then(|v| v.as_str())
            .unwrap()
            .starts_with("wss://a.live2.nicovideo.jp/"));
    }

    #[test]
    fn test_decode_ndgr_chunked_entry_and_chat_and_gift() {
        // ChunkedEntry: segment.uri (field 1 -> field 3)
        let mut seg = Vec::new();
        encode_bytes_field(3, b"https://mpn.live.nicovideo.jp/data/seg1", &mut seg);
        let mut entry = Vec::new();
        encode_bytes_field(1, &seg, &mut entry);
        assert_eq!(
            decode_chunked_entry(&entry),
            DecodedChunkedEntry::SegmentUri(
                "https://mpn.live.nicovideo.jp/data/seg1".to_string()
            )
        );

        // ChunkedMessage: Meta + NicoliveMessage(Chat)
        let mut chat = Vec::new();
        encode_bytes_field(1, "わこつ！初見です".as_bytes(), &mut chat);
        encode_bytes_field(2, "ニコ生太郎".as_bytes(), &mut chat);
        encode_varint_field(4, 1, &mut chat); // Premium
        encode_varint_field(5, 424242, &mut chat);

        let mut nl_msg = Vec::new();
        encode_bytes_field(1, &chat, &mut nl_msg);

        let mut meta = Vec::new();
        encode_bytes_field(1, b"nico-msg-1", &mut meta);

        let mut chunked_msg = Vec::new();
        encode_bytes_field(1, &meta, &mut chunked_msg);
        encode_bytes_field(2, &nl_msg, &mut chunked_msg);

        let parsed = decode_chunked_message(&chunked_msg).unwrap();
        assert_eq!(parsed.platform, PlatformKind::Niconico);
        assert_eq!(parsed.id, "nico-msg-1");
        assert_eq!(parsed.user_id, "nico:424242");
        assert_eq!(parsed.user_name, "ニコ生太郎");
        assert_eq!(parsed.message, "わこつ！初見です");
        assert!(parsed.is_member);

        // Gift デコード確認
        let mut gift = Vec::new();
        encode_varint_field(2, 777, &mut gift);
        encode_bytes_field(3, "応援リスナー".as_bytes(), &mut gift);
        encode_varint_field(4, 1000, &mut gift);
        encode_bytes_field(5, "ナイス配信！".as_bytes(), &mut gift);
        encode_bytes_field(6, "花束".as_bytes(), &mut gift);

        let mut nl_gift = Vec::new();
        encode_bytes_field(8, &gift, &mut nl_gift);
        let mut gift_chunk = Vec::new();
        encode_bytes_field(2, &nl_gift, &mut gift_chunk);

        let parsed_gift = decode_chunked_message(&gift_chunk).unwrap();
        assert_eq!(parsed_gift.event_kind, Some(MonetizationEventKind::SuperChat));
        assert_eq!(
            parsed_gift.amount_display.as_deref(),
            Some("ギフト 1000pt (花束)")
        );
        assert_eq!(parsed_gift.message, "ナイス配信！");
    }
}
