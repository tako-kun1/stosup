use std::collections::{HashMap, HashSet, VecDeque};
use std::time::Duration;

use anyhow::{anyhow, Context, Result};
use chrono::Utc;
use futures_util::{SinkExt, StreamExt};
use rand::Rng;
use tokio::sync::watch;
use tokio_tungstenite::tungstenite::Message;
use uuid::Uuid;

use crate::models::{
    ConnectionStatus, MessageRun, MessageRunKind, MonetizationEventKind, PlatformKind,
    RawIncomingComment,
};
use crate::platform::{demo, extract_twitch_channel, IncomingCommentTx, ProviderConnection};

const TWITCH_IRC_WSS_URL: &str = "wss://irc-ws.chat.twitch.tv:443";
const MAX_SEEN_IDS: usize = 4096;
const MAX_RECONNECT_ATTEMPTS: u32 = 10;

/// FIFO 上限付き重複排除セット（メモリ無制限膨張を防止）
struct BoundedIdSet {
    set: HashSet<String>,
    order: VecDeque<String>,
    capacity: usize,
}

impl BoundedIdSet {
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

/// IRCv3 タグ値のエスケープを解除する
fn unescape_irc_tag(val: &str) -> String {
    let mut out = String::with_capacity(val.len());
    let mut chars = val.chars();
    while let Some(c) = chars.next() {
        if c == '\\' {
            match chars.next() {
                Some('s') => out.push(' '),
                Some(':') => out.push(';'),
                Some('\\') => out.push('\\'),
                Some('r') | Some('n') => {}
                Some(other) => out.push(other),
                None => {}
            }
        } else {
            out.push(c);
        }
    }
    out
}

/// IRCv3 `@k1=v1;k2=v2` タグ部をパースする
fn parse_irc_tags(tag_section: &str) -> HashMap<String, String> {
    let mut map = HashMap::new();
    for pair in tag_section.split(';') {
        if pair.is_empty() {
            continue;
        }
        if let Some((k, v)) = pair.split_once('=') {
            map.insert(k.to_string(), unescape_irc_tag(v));
        } else {
            map.insert(pair.to_string(), String::new());
        }
    }
    map
}

/// Twitch の `badges` タグを分解する（例: `"broadcaster/1,subscriber/12,vip/1"`）
fn parse_twitch_badges(badges_raw: &str) -> (bool, bool, bool) {
    let mut is_owner = false;
    let mut is_moderator = false;
    let mut is_member = false;
    for entry in badges_raw.split(',') {
        let name = entry.split('/').next().unwrap_or("").trim();
        match name {
            "broadcaster" => is_owner = true,
            "moderator" | "lead_moderator" | "staff" | "admin" => is_moderator = true,
            "subscriber" | "founder" => is_member = true,
            _ => {}
        }
    }
    (is_owner, is_moderator, is_member)
}

/// 安全な Twitch エモート ID 文字のみ許可（URL パスインジェクション防止）
fn is_safe_emote_id(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= 64
        && id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
}

/// Twitch IRC の `emotes` タグ（Unicode コードポイント範囲）から `MessageRun` 列を構築する
pub fn build_twitch_message_runs(message: &str, emotes_tag: &str) -> Vec<MessageRun> {
    if emotes_tag.trim().is_empty()
        || message.is_empty()
        || emotes_tag.contains("..")
        || emotes_tag.contains('\\')
    {
        return Vec::new();
    }

    let chars: Vec<char> = message.chars().collect();
    let total_chars = chars.len();
    let mut spans: Vec<(usize, usize, String)> = Vec::new();

    for group in emotes_tag.split('/') {
        let Some((emote_id, ranges_str)) = group.split_once(':') else {
            continue;
        };
        if !is_safe_emote_id(emote_id) {
            continue;
        }
        for range in ranges_str.split(',') {
            let Some((s_str, e_str)) = range.split_once('-') else {
                continue;
            };
            let (Ok(start), Ok(end)) = (s_str.parse::<usize>(), e_str.parse::<usize>()) else {
                continue;
            };
            if start <= end && end < total_chars {
                spans.push((start, end, emote_id.to_string()));
            }
        }
    }

    if spans.is_empty() {
        return Vec::new();
    }

    spans.sort_by_key(|(start, _, _)| *start);

    let mut runs: Vec<MessageRun> = Vec::new();
    let mut cursor = 0usize;

    for (start, end, emote_id) in spans {
        if start < cursor {
            // 重複・不正な重複範囲は安全にスキップ
            continue;
        }
        if start > cursor {
            let seg: String = chars[cursor..start].iter().collect();
            if !seg.is_empty() {
                runs.push(MessageRun {
                    kind: MessageRunKind::Text,
                    text: seg,
                    emoji_url: None,
                    alt: None,
                    is_custom_emoji: false,
                });
            }
        }
        let code: String = chars[start..=end].iter().collect();
        let url = format!(
            "https://static-cdn.jtvnw.net/emoticons/v2/{}/default/dark/2.0",
            emote_id
        );
        runs.push(MessageRun {
            kind: MessageRunKind::Emoji,
            text: code.clone(),
            emoji_url: Some(url),
            alt: Some(code),
            is_custom_emoji: true,
        });
        cursor = end + 1;
    }

    if cursor < total_chars {
        let tail: String = chars[cursor..].iter().collect();
        if !tail.is_empty() {
            runs.push(MessageRun {
                kind: MessageRunKind::Text,
                text: tail,
                emoji_url: None,
                alt: None,
                is_custom_emoji: false,
            });
        }
    }

    runs
}

/// Twitch Bits の金額ティアに応じた強調カラー
fn bits_tier_color(bits: u64) -> &'static str {
    if bits >= 10_000 {
        "#EF4444"
    } else if bits >= 5_000 {
        "#3B82F6"
    } else if bits >= 1_000 {
        "#10B981"
    } else if bits >= 100 {
        "#9146FF"
    } else {
        "#94A3B8"
    }
}

/// ユーザー色または決定論的カラーで SVG アバターを生成する
fn make_twitch_avatar(color_tag: &str, user_id: &str, display_name: &str) -> String {
    const FALLBACK_COLORS: &[&str] = &[
        "#9146FF", "#0EA5E9", "#10B981", "#F59E0B", "#EC4899", "#6366F1", "#14B8A6",
    ];
    let raw_hex = color_tag.trim();
    let hex = if raw_hex.len() == 7
        && raw_hex.starts_with('#')
        && raw_hex[1..].bytes().all(|b| b.is_ascii_hexdigit())
    {
        raw_hex
    } else {
        let hash = user_id
            .bytes()
            .fold(0usize, |acc, b| acc.wrapping_mul(31).wrapping_add(b as usize));
        FALLBACK_COLORS[hash % FALLBACK_COLORS.len()]
    };
    let encoded_hex = hex.replacen('#', "%23", 1);
    let initial = display_name
        .chars()
        .next()
        .map(|c| c.to_string())
        .unwrap_or_else(|| "T".to_string());
    demo::make_svg_avatar(&encoded_hex, &initial)
}

/// IRC 1行を解析し、配信コメント／Bits／サブスク通知であれば `RawIncomingComment` を返す
pub fn parse_twitch_irc_line(line: &str) -> Option<RawIncomingComment> {
    let trimmed = line.trim_end_matches(['\r', '\n']);
    if trimmed.is_empty() {
        return None;
    }

    let mut rest = trimmed;
    let tags = if let Some(after_at) = rest.strip_prefix('@') {
        let (tag_str, remaining) = after_at.split_once(' ')?;
        rest = remaining;
        parse_irc_tags(tag_str)
    } else {
        HashMap::new()
    };

    // プレフィックス (:nick!nick@nick.tmi.twitch.tv)
    let prefix_login = if let Some(after_colon) = rest.strip_prefix(':') {
        let (prefix, remaining) = after_colon.split_once(' ')?;
        rest = remaining;
        prefix
            .split('!')
            .next()
            .unwrap_or("")
            .trim()
            .to_string()
    } else {
        String::new()
    };

    // コマンド (PRIVMSG / USERNOTICE)
    let (command, after_cmd) = rest.split_once(' ')?;
    if command != "PRIVMSG" && command != "USERNOTICE" {
        return None;
    }

    // チャンネルと任意メッセージ部 (`#channel :message`)
    let raw_message = if let Some((_, msg_part)) = after_cmd.split_once(" :") {
        msg_part
    } else {
        ""
    };

    let timestamp_ms = tags
        .get("tmi-sent-ts")
        .and_then(|s| s.parse::<i64>().ok())
        .unwrap_or_else(|| Utc::now().timestamp_millis());

    let msg_id = tags
        .get("id")
        .filter(|s| !s.is_empty())
        .cloned()
        .unwrap_or_else(|| Uuid::new_v4().to_string());

    let login = tags
        .get("login")
        .filter(|s| !s.is_empty())
        .cloned()
        .unwrap_or(prefix_login);

    let display_name = tags
        .get("display-name")
        .filter(|s| !s.is_empty())
        .cloned()
        .unwrap_or_else(|| {
            if login.is_empty() {
                "Twitch視聴者".to_string()
            } else {
                login.clone()
            }
        });

    let user_id = tags
        .get("user-id")
        .filter(|s| !s.is_empty())
        .map(|uid| format!("tw:{uid}"))
        .unwrap_or_else(|| format!("tw:{}", login.to_ascii_lowercase()));

    let badges_raw = tags.get("badges").map(|s| s.as_str()).unwrap_or("");
    let (is_owner, is_moderator, is_member) = parse_twitch_badges(badges_raw);
    let color_tag = tags.get("color").map(|s| s.as_str()).unwrap_or("");
    let avatar = make_twitch_avatar(color_tag, &user_id, &display_name);

    if command == "PRIVMSG" {
        // `/me` CTCP ACTION の制御文字を安全に除去
        let cleaned_msg = if let Some(inner) = raw_message
            .strip_prefix("\u{0001}ACTION ")
            .and_then(|s| s.strip_suffix('\u{0001}'))
        {
            inner.to_string()
        } else {
            raw_message.to_string()
        };

        if cleaned_msg.trim().is_empty() {
            return None;
        }

        let emotes_raw = tags.get("emotes").map(|s| s.as_str()).unwrap_or("");
        let message_runs = build_twitch_message_runs(&cleaned_msg, emotes_raw);

        let bits: u64 = tags
            .get("bits")
            .and_then(|s| s.parse::<u64>().ok())
            .unwrap_or(0);

        let (event_kind, amount_display, amount_micros, currency, tier_color) = if bits > 0 {
            (
                Some(MonetizationEventKind::SuperChat),
                Some(format!("{} Bits", bits)),
                bits.saturating_mul(10_000),
                "BITS".to_string(),
                Some(bits_tier_color(bits).to_string()),
            )
        } else {
            (None, None, 0, String::new(), None)
        };

        return Some(RawIncomingComment {
            from_other_channel: false,
            id: msg_id,
            platform: PlatformKind::Twitch,
            user_id,
            user_name: display_name,
            user_icon_url: avatar,
            message: cleaned_msg,
            message_runs,
            timestamp_ms,
            is_owner,
            is_moderator,
            is_member,
            event_kind,
            amount_display,
            amount_micros,
            currency,
            tier_color,
        });
    }

    // USERNOTICE (サブスク加入・継続・ギフト等)
    let notice_kind = tags.get("msg-id").map(|s| s.as_str()).unwrap_or("");
    let (event_kind, amount_display, tier_color) = match notice_kind {
        "sub" => (
            Some(MonetizationEventKind::MembershipNew),
            Some("Twitch サブスク加入".to_string()),
            Some("#9146FF".to_string()),
        ),
        "resub" => {
            let months = tags
                .get("msg-param-cumulative-months")
                .and_then(|s| s.parse::<u32>().ok())
                .unwrap_or(1);
            (
                Some(MonetizationEventKind::MembershipMilestone),
                Some(format!("サブスク {months}か月")),
                Some("#9146FF".to_string()),
            )
        }
        "subgift" | "anonsubgift" => (
            Some(MonetizationEventKind::MembershipGift),
            Some("サブスクギフト".to_string()),
            Some("#A855F7".to_string()),
        ),
        "submysterygift" => {
            let count = tags
                .get("msg-param-mass-gift-count")
                .and_then(|s| s.parse::<u32>().ok())
                .unwrap_or(1);
            (
                Some(MonetizationEventKind::MembershipGift),
                Some(format!("サブスクギフト ×{count}")),
                Some("#A855F7".to_string()),
            )
        }
        _ => return None,
    };

    let sys_msg = tags.get("system-msg").map(|s| s.trim()).unwrap_or("");
    let body = if raw_message.trim().is_empty() {
        if sys_msg.is_empty() {
            amount_display.clone().unwrap_or_default()
        } else {
            sys_msg.to_string()
        }
    } else {
        raw_message.trim().to_string()
    };

    let emotes_raw = tags.get("emotes").map(|s| s.as_str()).unwrap_or("");
    let message_runs = build_twitch_message_runs(&body, emotes_raw);

    Some(RawIncomingComment {
        from_other_channel: false,
        id: msg_id,
        platform: PlatformKind::Twitch,
        user_id,
        user_name: display_name,
        user_icon_url: avatar,
        message: body,
        message_runs,
        timestamp_ms,
        is_owner,
        is_moderator,
        is_member: true,
        event_kind,
        amount_display,
        amount_micros: 0,
        currency: String::new(),
        tier_color,
    })
}

async fn establish_twitch_ws(
    channel: &str,
) -> Result<tokio_tungstenite::WebSocketStream<tokio_tungstenite::MaybeTlsStream<tokio::net::TcpStream>>>
{
    let (mut ws, _) = tokio::time::timeout(
        Duration::from_secs(12),
        tokio_tungstenite::connect_async(TWITCH_IRC_WSS_URL),
    )
    .await
    .map_err(|_| anyhow!("Twitch チャットサーバーへの接続がタイムアウトしました"))?
    .context("Twitch チャットサーバー (wss://irc-ws.chat.twitch.tv) へ接続できませんでした")?;

    let anon_num: u32 = rand::thread_rng().gen_range(10_000..=99_999);
    ws.send(Message::Text(
        "CAP REQ :twitch.tv/tags twitch.tv/commands".into(),
    ))
    .await
    .context("Twitch IRC 機能ネゴシエーション送信に失敗しました")?;
    ws.send(Message::Text("PASS SCHMOOPIIE".into()))
        .await
        .context("Twitch IRC 匿名認証送信に失敗しました")?;
    ws.send(Message::Text(format!("NICK justinfan{anon_num}").into()))
        .await
        .context("Twitch IRC ニックネーム送信に失敗しました")?;
    ws.send(Message::Text(format!("JOIN #{channel}").into()))
        .await
        .context("Twitch チャンネルへの JOIN 送信に失敗しました")?;

    Ok(ws)
}

/// Twitch チャンネルへ匿名 IRC (WSS) で接続し、リアルタイムチャット購読タスクを起動する
pub async fn connect_twitch_irc(
    input: &str,
    comment_tx: IncomingCommentTx,
    on_error: impl Fn(String) + Send + Sync + 'static,
    on_status: impl Fn(ConnectionStatus, u32, Option<String>) + Send + Sync + 'static,
) -> Result<ProviderConnection> {
    let channel = extract_twitch_channel(input)?;
    let initial_ws = establish_twitch_ws(&channel).await?;
    let stream_title = format!("Twitch: #{channel}");

    let (cancel_tx, mut cancel_rx) = watch::channel(false);
    let channel_for_task = channel.clone();

    tokio::spawn(async move {
        let mut seen = BoundedIdSet::new(MAX_SEEN_IDS);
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
                            "Twitch チャットへの再接続が上限回数に達しました。手動で再接続してください。"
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
                        Some(format!("Twitch チャット再接続中... ({wait_sec}秒後に再試行)")),
                    );
                    tokio::select! {
                        _ = tokio::time::sleep(Duration::from_secs(wait_sec)) => {}
                        _ = cancel_rx.changed() => break,
                    }
                    if *cancel_rx.borrow() {
                        break;
                    }
                    match establish_twitch_ws(&channel_for_task).await {
                        Ok(new_ws) => {
                            reconnect_attempt = 0;
                            on_status(ConnectionStatus::Connected, 0, None);
                            new_ws
                        }
                        Err(_) => continue,
                    }
                }
            };

            let mut keepalive = tokio::time::interval(Duration::from_secs(240));
            keepalive.tick().await; // 初回即時発火を消費

            let mut should_reconnect = false;
            loop {
                tokio::select! {
                    _ = cancel_rx.changed() => {
                        let _ = ws.close(None).await;
                        return;
                    }
                    _ = keepalive.tick() => {
                        if ws.send(Message::Text("PING :stosup".into())).await.is_err() {
                            should_reconnect = true;
                            break;
                        }
                    }
                    next = ws.next() => {
                        match next {
                            Some(Ok(Message::Text(text))) => {
                                for line in text.split('\n') {
                                    let trimmed = line.trim_end_matches('\r');
                                    if trimmed.is_empty() {
                                        continue;
                                    }
                                    if let Some(rest) = trimmed.strip_prefix("PING") {
                                        let pong = format!("PONG{rest}");
                                        if ws.send(Message::Text(pong.into())).await.is_err() {
                                            should_reconnect = true;
                                            break;
                                        }
                                        continue;
                                    }
                                    if trimmed == "RECONNECT" || trimmed.ends_with(" RECONNECT") {
                                        should_reconnect = true;
                                        break;
                                    }
                                    if let Some(item) = parse_twitch_irc_line(trimmed) {
                                        if seen.insert(item.id.clone()) {
                                            let _ = comment_tx.send(item);
                                        }
                                    }
                                }
                                if should_reconnect {
                                    let _ = ws.close(None).await;
                                    break;
                                }
                            }
                            Some(Ok(Message::Ping(payload))) => {
                                if ws.send(Message::Pong(payload)).await.is_err() {
                                    should_reconnect = true;
                                    break;
                                }
                            }
                            Some(Ok(Message::Close(_))) | Some(Err(_)) | None => {
                                should_reconnect = true;
                                break;
                            }
                            _ => {}
                        }
                    }
                }
            }

            if !should_reconnect || *cancel_rx.borrow() {
                break;
            }
        }
    });

    Ok(ProviderConnection {
        platform: PlatformKind::Twitch,
        owner_channel_ids: vec![channel.clone()],
        stream_id: channel,
        stream_title,
        live_chat_id: None,
        can_post_chat: false,
        cancel_tx,
        is_other_channel: false,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_extract_twitch_channel_variants() {
        assert_eq!(
            extract_twitch_channel("https://www.twitch.tv/Shroud").unwrap(),
            "shroud"
        );
        assert_eq!(
            extract_twitch_channel("https://twitch.tv/popout/kato_junichi0817/chat?popout=")
                .unwrap(),
            "kato_junichi0817"
        );
        assert_eq!(extract_twitch_channel("@fps_shaka").unwrap(), "fps_shaka");
        assert_eq!(extract_twitch_channel("#stylishnoob4").unwrap(), "stylishnoob4");
        assert!(extract_twitch_channel("https://www.twitch.tv/directory").is_err());
        assert!(extract_twitch_channel("https://evil.example.com/shroud").is_err());
        assert!(extract_twitch_channel("invalid name!").is_err());
    }

    #[test]
    fn test_parse_privmsg_with_emotes_badges_and_bits() {
        let line = "@badge-info=;badges=moderator/1,subscriber/12;bits=500;color=#9146FF;display-name=たこ視聴者;emotes=25:5-9;id=abc-123;tmi-sent-ts=1730000000000;user-id=98765 :tako!tako@tako.tmi.twitch.tv PRIVMSG #demo_ch :こんにちはKappa応援してます！";
        let item = parse_twitch_irc_line(line).expect("PRIVMSG を解析できること");
        assert_eq!(item.platform, PlatformKind::Twitch);
        assert_eq!(item.id, "abc-123");
        assert_eq!(item.user_id, "tw:98765");
        assert_eq!(item.user_name, "たこ視聴者");
        assert!(item.is_moderator);
        assert!(item.is_member);
        assert!(!item.is_owner);
        assert_eq!(item.event_kind, Some(MonetizationEventKind::SuperChat));
        assert_eq!(item.amount_display.as_deref(), Some("500 Bits"));
        assert_eq!(item.currency, "BITS");

        // Unicode コードポイント境界でエモート "Kappa" が正確に切り出されること
        assert_eq!(item.message_runs.len(), 3);
        assert_eq!(item.message_runs[0].text, "こんにちは");
        assert_eq!(item.message_runs[1].kind, MessageRunKind::Emoji);
        assert_eq!(item.message_runs[1].text, "Kappa");
        assert!(item.message_runs[1]
            .emoji_url
            .as_deref()
            .unwrap()
            .contains("/emoticons/v2/25/"));
        assert_eq!(item.message_runs[2].text, "応援してます！");
    }

    #[test]
    fn test_parse_action_and_usernotice_resub() {
        let action_line = "@badges=broadcaster/1;display-name=配信者テスト;id=act-1;user-id=111 :host!host@host.tmi.twitch.tv PRIVMSG #ch :\u{0001}ACTION 拍手した\u{0001}";
        let act = parse_twitch_irc_line(action_line).unwrap();
        assert!(act.is_owner);
        assert_eq!(act.message, "拍手した");

        let resub_line = "@badges=subscriber/6;display-name=常連さん;id=sub-1;msg-id=resub;msg-param-cumulative-months=6;system-msg=常連さん\\ssubscribed;user-id=222 :tmi.twitch.tv USERNOTICE #ch :6か月目です！";
        let sub = parse_twitch_irc_line(resub_line).unwrap();
        assert_eq!(
            sub.event_kind,
            Some(MonetizationEventKind::MembershipMilestone)
        );
        assert_eq!(sub.amount_display.as_deref(), Some("サブスク 6か月"));
        assert_eq!(sub.message, "6か月目です！");
        assert!(sub.is_member);
    }

    #[test]
    fn test_malformed_emote_indices_never_panic() {
        let runs = build_twitch_message_runs("短い", "25:0-999/../../evil:0-1/30:5-2");
        assert!(runs.is_empty());
    }
}
