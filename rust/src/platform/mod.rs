pub mod demo;
pub mod niconico;
pub mod twitcasting;
pub mod twitch;
pub mod youtube;
pub mod youtube_oauth;

use anyhow::{anyhow, Result};
use regex::Regex;
use tokio::sync::mpsc;

use crate::models::{OwnChannelConfig, PlatformKind, RawIncomingComment};

/// 将来の他プラットフォーム拡張（Twitch / ニコニコ生放送 / ツイキャス等）を見据えた共通インターフェース
pub struct ProviderConnection {
    pub platform: PlatformKind,
    pub stream_id: String,
    pub stream_title: String,
    pub live_chat_id: Option<String>,
    pub can_post_chat: bool,
    pub cancel_tx: tokio::sync::watch::Sender<bool>,
    /// 配信者（チャンネル）を表す ID 群。自分のチャンネル判定に使う
    /// （YouTube: UC… / Twitch: ログイン名 / ニコ生: ユーザー ID・ch…・co… / ツイキャス: ユーザー ID）
    pub owner_channel_ids: Vec<String>,
    /// 自分のチャンネル以外の配信か（接続確定後に AppRuntime が設定する）
    pub is_other_channel: bool,
}

impl ProviderConnection {
    pub fn stop(&self) {
        let _ = self.cancel_tx.send(true);
    }
}

/// コメント受信チャネル送信側エイリアス
pub type IncomingCommentTx = mpsc::UnboundedSender<RawIncomingComment>;

fn is_youtube_domain(host: &str) -> bool {
    let lower = host.to_ascii_lowercase();
    lower == "youtube.com" || lower.ends_with(".youtube.com")
}

fn is_youtu_be_domain(host: &str) -> bool {
    let lower = host.to_ascii_lowercase();
    lower == "youtu.be" || lower.ends_with(".youtu.be")
}

fn is_twitch_domain(host: &str) -> bool {
    let lower = host.to_ascii_lowercase();
    lower == "twitch.tv" || lower.ends_with(".twitch.tv")
}

fn is_valid_twitch_login(login: &str) -> bool {
    !login.is_empty()
        && login.len() <= 25
        && login
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_')
}

/// Twitch の配信URLまたはチャンネル名から正規化済みチャンネルログイン名（小文字）を抽出する
pub fn extract_twitch_channel(input: &str) -> Result<String> {
    let trimmed = input.trim();
    if trimmed.is_empty() {
        return Err(anyhow!(
            "Twitch チャンネルURL または チャンネル名を入力してください"
        ));
    }

    // URL 形式（https://www.twitch.tv/<channel> / popout/<channel>/chat 等）
    if let Ok(parsed) = url::Url::parse(trimmed) {
        let host = parsed.host_str().unwrap_or("");
        if matches!(parsed.scheme(), "https" | "http") && is_twitch_domain(host) {
            let segs: Vec<&str> = parsed
                .path_segments()
                .map(|s| s.filter(|p| !p.is_empty()).collect())
                .unwrap_or_default();
            let candidate = if matches!(segs.first().copied(), Some("popout" | "embed"))
                && segs.len() >= 2
            {
                Some(segs[1])
            } else {
                segs.first().copied()
            };
            if let Some(raw_ch) = candidate {
                let lower = raw_ch.to_ascii_lowercase();
                if is_valid_twitch_login(&lower)
                    && !matches!(
                        lower.as_str(),
                        "directory" | "videos" | "settings" | "subscriptions" | "inventory"
                    )
                {
                    return Ok(lower);
                }
            }
        }
        return Err(anyhow!(
            "有効な Twitch チャンネルURL を認識できませんでした: {}",
            trimmed
        ));
    }

    // 直接入力（shroud / @shroud / #shroud）
    let stripped = trimmed
        .trim_start_matches('@')
        .trim_start_matches('#')
        .trim_end_matches('/');
    let lower = stripped.to_ascii_lowercase();
    if is_valid_twitch_login(&lower) {
        return Ok(lower);
    }

    Err(anyhow!(
        "有効な Twitch チャンネル名（半角英数字・アンダースコア 25 文字以内）または URL を入力してください: {}",
        trimmed
    ))
}

fn is_niconico_live_domain(host: &str) -> bool {
    let lower = host.to_ascii_lowercase();
    lower == "live.nicovideo.jp"
        || lower == "live2.nicovideo.jp"
        || lower == "sp.live.nicovideo.jp"
        || lower == "nico.ms"
}

/// ニコニコ生放送のURLまたは放送ID（lvXXXXXXXXX）から正規化済み放送IDを抽出する
pub fn extract_niconico_live_id(input: &str) -> Result<String> {
    let trimmed = input.trim();
    if trimmed.is_empty() {
        return Err(anyhow!(
            "ニコニコ生放送のURL または 放送ID（例: lv123456789）を入力してください"
        ));
    }

    let lv_re = Regex::new(r"^lv[0-9]{1,18}$").unwrap();
    let lower = trimmed.to_ascii_lowercase();
    if lv_re.is_match(&lower) {
        return Ok(lower);
    }

    if let Ok(parsed) = url::Url::parse(trimmed) {
        let host = parsed.host_str().unwrap_or("");
        if matches!(parsed.scheme(), "https" | "http") && is_niconico_live_domain(host) {
            if let Some(segs) = parsed.path_segments() {
                for seg in segs {
                    let candidate = seg.trim().to_ascii_lowercase();
                    if lv_re.is_match(&candidate) {
                        return Ok(candidate);
                    }
                }
            }
        }
    }

    Err(anyhow!(
        "有効なニコニコ生放送URL または 放送ID（lvXXXXXXXXX）を認識できませんでした: {}",
        trimmed
    ))
}

fn is_twitcasting_domain(host: &str) -> bool {
    let lower = host.to_ascii_lowercase();
    lower == "twitcasting.tv" || lower.ends_with(".twitcasting.tv")
}

/// ツイキャス接続先の解析結果（ユーザーID と 任意で直接指定された movie_id）
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TwitCastingTarget {
    pub user_id: String,
    pub movie_id: Option<String>,
}

fn is_valid_twitcasting_user_id(s: &str) -> bool {
    !s.is_empty()
        && s.len() <= 64
        && !s.contains("..")
        && s.bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-' | b':'))
}

/// ツイキャスの配信URL または ユーザーID（例: `c:username` / `username`）を解析する
pub fn extract_twitcasting_target(input: &str) -> Result<TwitCastingTarget> {
    let trimmed = input.trim();
    if trimmed.is_empty() {
        return Err(anyhow!(
            "ツイキャス配信URL または ユーザーID（例: c:username）を入力してください"
        ));
    }

    if let Ok(parsed) = url::Url::parse(trimmed) {
        let host = parsed.host_str().unwrap_or("");
        if matches!(parsed.scheme(), "https" | "http") && is_twitcasting_domain(host) {
            let segs: Vec<&str> = parsed
                .path_segments()
                .map(|s| s.filter(|p| !p.is_empty()).collect())
                .unwrap_or_default();
            if let Some(first) = segs.first() {
                let user = first.trim();
                if is_valid_twitcasting_user_id(user)
                    && !matches!(
                        user.to_ascii_lowercase().as_str(),
                        "index.php" | "search" | "broadcaster" | "login" | "help"
                    )
                {
                    let movie_id = if segs.len() >= 3
                        && segs[1].eq_ignore_ascii_case("movie")
                        && segs[2].bytes().all(|b| b.is_ascii_digit())
                        && !segs[2].is_empty()
                        && segs[2].len() <= 20
                    {
                        Some(segs[2].to_string())
                    } else {
                        None
                    };
                    return Ok(TwitCastingTarget {
                        user_id: user.to_string(),
                        movie_id,
                    });
                }
            }
        }
        return Err(anyhow!(
            "有効なツイキャス配信URL を認識できませんでした: {}",
            trimmed
        ));
    }

    let cleaned = trimmed.trim_start_matches('@').trim_end_matches('/');
    if is_valid_twitcasting_user_id(cleaned) {
        return Ok(TwitCastingTarget {
            user_id: cleaned.to_string(),
            movie_id: None,
        });
    }

    Err(anyhow!(
        "有効なツイキャス配信URL または ユーザーID を入力してください: {}",
        trimmed
    ))
}

/// 入力リンクのドメイン、または ID 形式から配信プラットフォームを判別する（判別不能なら None）
pub fn detect_platform_from_input(input: &str) -> Option<PlatformKind> {
    let trimmed = input.trim();
    if trimmed.is_empty() {
        return None;
    }
    let parsed = url::Url::parse(trimmed)
        .ok()
        .filter(|u| matches!(u.scheme(), "https" | "http"))
        .or_else(|| {
            // スキーム省略形（www.twitch.tv/xxx 等）
            let head = trimmed.split('/').next().unwrap_or("");
            if head.contains('.') && !head.contains(':') && !head.contains('@') {
                url::Url::parse(&format!("https://{trimmed}")).ok()
            } else {
                None
            }
        });
    if let Some(u) = parsed {
        let host = u.host_str().unwrap_or("");
        if is_youtube_domain(host) || is_youtu_be_domain(host) {
            return Some(PlatformKind::YouTube);
        }
        if is_twitch_domain(host) {
            return Some(PlatformKind::Twitch);
        }
        if is_niconico_live_domain(host) {
            return Some(PlatformKind::Niconico);
        }
        if is_twitcasting_domain(host) {
            return Some(PlatformKind::TwitCasting);
        }
        return None;
    }

    let lower = trimmed.to_ascii_lowercase();
    if Regex::new(r"^lv[0-9]{1,18}$").unwrap().is_match(&lower) {
        return Some(PlatformKind::Niconico);
    }
    if Regex::new(r"^(c|g|f|ig):[a-z0-9_-]{1,60}$").unwrap().is_match(&lower) {
        return Some(PlatformKind::TwitCasting);
    }
    if Regex::new(r"^@[A-Za-z0-9._-]{1,100}/?$").unwrap().is_match(trimmed)
        || Regex::new(r"^UC[A-Za-z0-9_-]{22}$").unwrap().is_match(trimmed)
        || Regex::new(r"^[A-Za-z0-9_-]{11}$").unwrap().is_match(trimmed)
    {
        return Some(PlatformKind::YouTube);
    }
    None
}

/// 接続した配信が自分のチャンネルの配信かを判定する。
/// - 自分のチャンネルを 1 つも登録していなければ、従来どおりすべて自分の配信として扱う
/// - 1 つでも登録していれば、登録チャンネルと一致する配信だけを自分の配信とし、
///   未登録のサイトの配信はすべて他チャンネルとして扱う
pub fn is_own_channel(
    platform: PlatformKind,
    owner_channel_ids: &[String],
    cfg: &OwnChannelConfig,
) -> bool {
    let own = match platform {
        PlatformKind::YouTube => cfg.youtube_channel_id.trim(),
        PlatformKind::Twitch => cfg.twitch_login.trim(),
        PlatformKind::Niconico => cfg.niconico_id.trim(),
        PlatformKind::TwitCasting => cfg.twitcasting_user_id.trim(),
        PlatformKind::Demo => return true,
    };
    if !has_any_own_channel(cfg) {
        return true;
    }
    if own.is_empty() {
        return false;
    }
    // 登録済みのサイトで配信者を特定できなかった場合は、自分の配信の機能が止まらないよう自分の配信として扱う
    if owner_channel_ids.iter().all(|id| id.trim().is_empty()) {
        return true;
    }
    owner_channel_ids
        .iter()
        .any(|id| id.trim().eq_ignore_ascii_case(own))
}

/// 自分のチャンネルを 1 つ以上登録しているか
pub fn has_any_own_channel(cfg: &OwnChannelConfig) -> bool {
    [
        &cfg.youtube_channel_id,
        &cfg.twitch_login,
        &cfg.niconico_id,
        &cfg.twitcasting_user_id,
    ]
    .iter()
    .any(|s| !s.trim().is_empty())
}

/// 自分のチャンネル設定用: ニコニコの URL / ID から ユーザー ID（数字）・ch…・co… を取り出す
pub fn normalize_niconico_owner_id(input: &str) -> Result<String> {
    let trimmed = input.trim();
    if trimmed.is_empty() {
        return Ok(String::new());
    }
    let id_re = Regex::new(r"^(?:[0-9]{1,15}|ch[0-9]{1,15}|co[0-9]{1,15})$").unwrap();
    let lower = trimmed.to_ascii_lowercase();
    let lower = lower.strip_prefix("user/").unwrap_or(&lower).to_string();
    if id_re.is_match(&lower) {
        return Ok(lower);
    }
    if let Ok(u) = url::Url::parse(trimmed) {
        let host = u.host_str().unwrap_or("").to_ascii_lowercase();
        if matches!(u.scheme(), "https" | "http")
            && (host == "nicovideo.jp" || host.ends_with(".nicovideo.jp"))
        {
            let segs: Vec<String> = u
                .path_segments()
                .map(|s| s.filter(|p| !p.is_empty()).map(|p| p.to_ascii_lowercase()).collect())
                .unwrap_or_default();
            // nicovideo.jp/user/12345 / ch.nicovideo.jp/ch12345 / com.nicovideo.jp/community/co12345
            for (i, seg) in segs.iter().enumerate() {
                if seg == "user" {
                    if let Some(next) = segs.get(i + 1) {
                        if next.bytes().all(|b| b.is_ascii_digit()) && !next.is_empty() {
                            return Ok(next.clone());
                        }
                    }
                }
                if (seg.starts_with("ch") || seg.starts_with("co")) && id_re.is_match(seg) {
                    return Ok(seg.clone());
                }
            }
        }
    }
    Err(anyhow!(
        "ニコニコのユーザーページ URL（nicovideo.jp/user/数字）・ユーザー ID・チャンネル ID（ch…）を入力してください: {}",
        trimmed
    ))
}

/// 自分のチャンネル設定用: YouTube のチャンネル入力を「解決済み ID」か「取得が必要なチャンネル URL」に分ける
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum YouTubeOwnerInput {
    ChannelId(String),
    ChannelPageUrl(String),
}

pub fn parse_youtube_owner_input(input: &str) -> Result<YouTubeOwnerInput> {
    let trimmed = input.trim();
    let ch_id_re = Regex::new(r"^UC[A-Za-z0-9_-]{22}$").unwrap();
    if ch_id_re.is_match(trimmed) {
        return Ok(YouTubeOwnerInput::ChannelId(trimmed.to_string()));
    }
    match parse_youtube_input_target(trimmed) {
        Ok(YouTubeInputTarget::ChannelLiveUrl(live_url)) => {
            let base = live_url.trim_end_matches("/live").to_string();
            if let Some(id) = base.strip_prefix("https://www.youtube.com/channel/") {
                if ch_id_re.is_match(id) {
                    return Ok(YouTubeOwnerInput::ChannelId(id.to_string()));
                }
            }
            Ok(YouTubeOwnerInput::ChannelPageUrl(base))
        }
        _ => Err(anyhow!(
            "YouTube のチャンネル URL・@ハンドル・チャンネル ID（UC…）を入力してください（動画の URL ではなくチャンネルを指定してください）: {}",
            trimmed
        )),
    }
}

fn is_safe_youtube_path_token(s: &str) -> bool {
    !s.is_empty()
        && s.len() <= 100
        && !s.contains("..")
        && !s.chars().any(|c| {
            c.is_control()
                || c.is_whitespace()
                || matches!(c, '/' | '\\' | '?' | '#' | '&' | '%' | '"' | '\'' | '<' | '>')
        })
}

/// YouTube の配信URLまたは動画ID文字列から11文字の video_id を抽出する
pub fn extract_youtube_video_id(input: &str) -> Result<String> {
    let trimmed = input.trim();
    if trimmed.is_empty() {
        return Err(anyhow!("YouTube 配信URL または 動画ID を入力してください"));
    }

    // すでに11文字の動画IDそのものの場合
    let id_only = Regex::new(r"^[A-Za-z0-9_-]{11}$").unwrap();
    if id_only.is_match(trimmed) {
        return Ok(trimmed.to_string());
    }

    // URLとしてパース（YouTube 公式ドメインかつ http/https のみ許可）
    if let Ok(parsed) = url::Url::parse(trimmed) {
        let host = parsed.host_str().unwrap_or("");
        let valid_scheme = matches!(parsed.scheme(), "https" | "http");
        if valid_scheme && (is_youtube_domain(host) || is_youtu_be_domain(host)) {
            // ?v=XXXXXXXXXXX
            for (k, v) in parsed.query_pairs() {
                if k == "v" && id_only.is_match(&v) {
                    return Ok(v.into_owned());
                }
            }
            // パスセグメントから /live/<id>, /embed/<id>, /video/<id>, /shorts/<id>, youtu.be/<id>
            if let Some(segments) = parsed.path_segments() {
                let segs: Vec<&str> = segments.collect();
                if is_youtu_be_domain(host) {
                    if let Some(first) = segs.first() {
                        if id_only.is_match(first) {
                            return Ok((*first).to_string());
                        }
                    }
                }
                for window in segs.windows(2) {
                    if matches!(window[0], "live" | "embed" | "video" | "shorts")
                        && id_only.is_match(window[1])
                    {
                        return Ok(window[1].to_string());
                    }
                }
            }
        }
    }

    Err(anyhow!(
        "有効な YouTube 動画ID または配信URLを認識できませんでした: {}",
        trimmed
    ))
}

/// YouTube 入力の解析種別（動画ID直接指定 または チャンネルURL/ハンドルからの自動検出）
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum YouTubeInputTarget {
    VideoId(String),
    ChannelLiveUrl(String),
}

/// 入力文字列が 動画ID/配信URL か、チャンネルURL/@ハンドル かを判定する
pub fn parse_youtube_input_target(input: &str) -> Result<YouTubeInputTarget> {
    let trimmed = input.trim();
    if trimmed.is_empty() {
        return Err(anyhow!(
            "YouTube 配信URL・動画ID・またはチャンネルURL（@ハンドル）を入力してください"
        ));
    }

    if let Ok(vid) = extract_youtube_video_id(trimmed) {
        return Ok(YouTubeInputTarget::VideoId(vid));
    }

    // @handle 直接入力
    if trimmed.starts_with('@') {
        let handle = trimmed.trim_end_matches('/');
        if handle.len() >= 2 && is_safe_youtube_path_token(handle) {
            return Ok(YouTubeInputTarget::ChannelLiveUrl(format!(
                "https://www.youtube.com/{}/live",
                handle
            )));
        }
    }

    // UC... チャンネルID直接入力 (24文字)
    let ch_id_re = Regex::new(r"^UC[A-Za-z0-9_-]{22}$").unwrap();
    if ch_id_re.is_match(trimmed) {
        return Ok(YouTubeInputTarget::ChannelLiveUrl(format!(
            "https://www.youtube.com/channel/{}/live",
            trimmed
        )));
    }

    // チャンネルURL (/channel/UC..., /@handle, /c/..., /user/...)
    if let Ok(parsed) = url::Url::parse(trimmed) {
        let host = parsed.host_str().unwrap_or("");
        if matches!(parsed.scheme(), "https" | "http") && is_youtube_domain(host) {
            let segs: Vec<&str> = parsed
                .path_segments()
                .map(|s| s.filter(|p| !p.is_empty()).collect())
                .unwrap_or_default();
            if let Some(first) = segs.first() {
                if first.starts_with('@') && is_safe_youtube_path_token(first) {
                    return Ok(YouTubeInputTarget::ChannelLiveUrl(format!(
                        "https://www.youtube.com/{}/live",
                        first
                    )));
                }
                if matches!(*first, "channel" | "c" | "user")
                    && segs.len() >= 2
                    && is_safe_youtube_path_token(segs[1])
                {
                    return Ok(YouTubeInputTarget::ChannelLiveUrl(format!(
                        "https://www.youtube.com/{}/{}/live",
                        first, segs[1]
                    )));
                }
            }
        }
    }

    Err(anyhow!(
        "有効な YouTube 配信URL・動画ID・またはチャンネルURL（@ハンドル）を認識できませんでした: {}",
        trimmed
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_is_own_channel() {
        let cfg = OwnChannelConfig {
            youtube_channel_id: "UC1234567890123456789012".into(),
            twitch_login: "my_channel".into(),
            ..Default::default()
        };
        assert!(is_own_channel(PlatformKind::YouTube, &["UC1234567890123456789012".into()], &cfg));
        assert!(!is_own_channel(PlatformKind::YouTube, &["UCzzzzzzzzzzzzzzzzzzzzzz".into()], &cfg));
        // 登録済みのサイトで配信者を特定できなかった配信は自分の配信扱い（自分の配信で機能が止まるのを防ぐ）
        assert!(is_own_channel(PlatformKind::YouTube, &[], &cfg));
        assert!(is_own_channel(PlatformKind::Twitch, &["My_Channel".into()], &cfg));
        assert!(!is_own_channel(PlatformKind::Twitch, &["shroud".into()], &cfg));
        // 1 つでも登録していれば、未登録のサイトの配信はすべて他チャンネル扱い
        assert!(!is_own_channel(PlatformKind::Niconico, &["999".into()], &cfg));
        assert!(!is_own_channel(PlatformKind::TwitCasting, &["c:someone".into()], &cfg));
        assert!(!is_own_channel(PlatformKind::Niconico, &[], &cfg));
        // デモ配信は常に自分の配信扱い
        assert!(is_own_channel(PlatformKind::Demo, &[], &cfg));

        // 1 つも登録していなければ、従来どおりすべて自分の配信扱い
        let none = OwnChannelConfig::default();
        assert!(is_own_channel(PlatformKind::Twitch, &["shroud".into()], &none));
        assert!(is_own_channel(PlatformKind::YouTube, &["UCzzzzzzzzzzzzzzzzzzzzzz".into()], &none));
    }

    #[test]
    fn test_owner_input_parsing() {
        assert_eq!(normalize_niconico_owner_id("https://www.nicovideo.jp/user/12345").unwrap(), "12345");
        assert_eq!(normalize_niconico_owner_id("user/12345").unwrap(), "12345");
        assert_eq!(normalize_niconico_owner_id("https://ch.nicovideo.jp/ch2525").unwrap(), "ch2525");
        assert_eq!(normalize_niconico_owner_id("CO1234").unwrap(), "co1234");
        assert_eq!(normalize_niconico_owner_id("").unwrap(), "");
        assert!(normalize_niconico_owner_id("https://evil.example/user/1").is_err());

        assert_eq!(
            parse_youtube_owner_input("UC1234567890123456789012").unwrap(),
            YouTubeOwnerInput::ChannelId("UC1234567890123456789012".into())
        );
        assert_eq!(
            parse_youtube_owner_input("https://www.youtube.com/channel/UC1234567890123456789012/videos").unwrap(),
            YouTubeOwnerInput::ChannelId("UC1234567890123456789012".into())
        );
        assert_eq!(
            parse_youtube_owner_input("@takokun_ch").unwrap(),
            YouTubeOwnerInput::ChannelPageUrl("https://www.youtube.com/@takokun_ch".into())
        );
        assert!(parse_youtube_owner_input("https://www.youtube.com/watch?v=dQw4w9WgXcQ").is_err());
    }

    #[test]
    fn test_detect_platform_from_input() {
        assert_eq!(detect_platform_from_input("https://www.youtube.com/watch?v=dQw4w9WgXcQ"), Some(PlatformKind::YouTube));
        assert_eq!(detect_platform_from_input("youtu.be/dQw4w9WgXcQ"), Some(PlatformKind::YouTube));
        assert_eq!(detect_platform_from_input("@takokun_ch"), Some(PlatformKind::YouTube));
        assert_eq!(detect_platform_from_input("www.twitch.tv/shroud"), Some(PlatformKind::Twitch));
        assert_eq!(detect_platform_from_input("https://live.nicovideo.jp/watch/lv123456789"), Some(PlatformKind::Niconico));
        assert_eq!(detect_platform_from_input("lv123456789"), Some(PlatformKind::Niconico));
        assert_eq!(detect_platform_from_input("https://twitcasting.tv/c:singer"), Some(PlatformKind::TwitCasting));
        assert_eq!(detect_platform_from_input("c:singer"), Some(PlatformKind::TwitCasting));
        assert_eq!(detect_platform_from_input("https://evil-youtube.com/watch?v=dQw4w9WgXcQ"), None);
        assert_eq!(detect_platform_from_input("shroud"), None);
    }

    #[test]
    fn test_extract_youtube_video_id() {
        assert_eq!(
            extract_youtube_video_id("dQw4w9WgXcQ").unwrap(),
            "dQw4w9WgXcQ"
        );
        assert_eq!(
            extract_youtube_video_id("https://www.youtube.com/watch?v=dQw4w9WgXcQ&feature=share")
                .unwrap(),
            "dQw4w9WgXcQ"
        );
        assert_eq!(
            extract_youtube_video_id("https://www.youtube.com/live/dQw4w9WgXcQ?si=abc").unwrap(),
            "dQw4w9WgXcQ"
        );
        assert_eq!(
            extract_youtube_video_id("https://youtu.be/dQw4w9WgXcQ").unwrap(),
            "dQw4w9WgXcQ"
        );
        assert_eq!(
            extract_youtube_video_id("https://studio.youtube.com/video/dQw4w9WgXcQ/livestreaming")
                .unwrap(),
            "dQw4w9WgXcQ"
        );
        assert!(extract_youtube_video_id("https://example.com/not-youtube").is_err());
    }

    #[test]
    fn test_parse_youtube_input_target_channel() {
        assert_eq!(
            parse_youtube_input_target("@takokun_ch").unwrap(),
            YouTubeInputTarget::ChannelLiveUrl("https://www.youtube.com/@takokun_ch/live".to_string())
        );
        assert_eq!(
            parse_youtube_input_target("https://www.youtube.com/@takokun_ch/streams").unwrap(),
            YouTubeInputTarget::ChannelLiveUrl("https://www.youtube.com/@takokun_ch/live".to_string())
        );
        assert_eq!(
            parse_youtube_input_target("UC1234567890123456789012").unwrap(),
            YouTubeInputTarget::ChannelLiveUrl(
                "https://www.youtube.com/channel/UC1234567890123456789012/live".to_string()
            )
        );
        assert_eq!(
            parse_youtube_input_target("dQw4w9WgXcQ").unwrap(),
            YouTubeInputTarget::VideoId("dQw4w9WgXcQ".to_string())
        );

        // 偽装ドメインやパスインジェクション付きハンドルを拒否
        assert!(extract_youtube_video_id("https://evil-youtube.com/watch?v=dQw4w9WgXcQ").is_err());
        assert!(extract_youtube_video_id("https://evil-youtu.be/dQw4w9WgXcQ").is_err());
        assert!(parse_youtube_input_target("https://notyoutube.com/@handle").is_err());
        assert!(parse_youtube_input_target("@bad/../../admin").is_err());
        assert!(parse_youtube_input_target("@bad?foo=bar").is_err());
    }
}
