use std::collections::{HashMap, HashSet};

use rand::Rng;
use uuid::Uuid;

use crate::db::SessionCommentRow;
use crate::models::{
    CreditsRollState, CreditsSection, MiniGameResult, RouletteSpinResult, SetlistSong,
    SetlistState, StageArcadeState, StageTimerMode, StageTimerState,
};

const MAX_RECENT_MINIGAME_RESULTS: usize = 10;
const MAX_DICE_COUNT: u32 = 20;
const MAX_DICE_SIDES: u32 = 10_000;
const MAX_SONG_TITLE_CHARS: usize = 120;
const MAX_SONG_ARTIST_CHARS: usize = 80;

// ============================================================================
// ステージタイマー制御ロジック
// ============================================================================

/// タイマーを開始する（既に稼働中なら何もしない）
pub fn start_timer(state: &mut StageTimerState, now_ms: i64) {
    if state.is_running {
        return;
    }
    state.is_running = true;
    state.started_at_ms = Some(now_ms);
}

/// タイマーを一時停止し、ここまでの経過時間を `accumulated_ms` へ確定させる
pub fn pause_timer(state: &mut StageTimerState, now_ms: i64) {
    if !state.is_running {
        return;
    }
    if let Some(started) = state.started_at_ms {
        let delta = (now_ms - started).max(0);
        state.accumulated_ms = state.accumulated_ms.saturating_add(delta);
    }
    state.is_running = false;
    state.started_at_ms = None;
}

/// タイマーを初期位置へリセットする
pub fn reset_timer(state: &mut StageTimerState) {
    state.is_running = false;
    state.started_at_ms = None;
    state.accumulated_ms = 0;
    if state.mode == StageTimerMode::Pomodoro {
        state.pomodoro_is_break = false;
        state.pomodoro_cycle = 1;
    }
}

/// カウントダウン目標秒数を増減する（稼働中でも即反映）
pub fn adjust_timer_seconds(state: &mut StageTimerState, delta_sec: i64) {
    let cur = state.target_duration_sec as i64;
    let next = (cur + delta_sec).clamp(0, 86_400 * 7) as u64;
    state.target_duration_sec = next;
}

/// ポモドーロの作業／休憩フェーズを切り替える
pub fn next_pomodoro_phase(state: &mut StageTimerState, now_ms: i64) {
    let was_running = state.is_running;
    if state.pomodoro_is_break {
        state.pomodoro_is_break = false;
        state.pomodoro_cycle = state.pomodoro_cycle.saturating_add(1);
    } else {
        state.pomodoro_is_break = true;
    }
    state.accumulated_ms = 0;
    state.started_at_ms = if was_running { Some(now_ms) } else { None };
}

/// 達成ゲージの現在値を増減する
pub fn adjust_goal_value(state: &mut StageTimerState, delta: i64) {
    state.goal_current = state.goal_current.saturating_add(delta).max(0);
}

// ============================================================================
// 歌枠セットリスト（チャットからのリクエスト自動取り込み）
// ============================================================================

/// コメント本文から曲リクエストを抽出する（例: `!req 夜に駆ける / YOASOBI`、`!リクエスト 紅蓮華`）
pub fn try_parse_song_request(message: &str, custom_prefix: &str) -> Option<(String, String)> {
    let trimmed = message.trim();
    if trimmed.is_empty() {
        return None;
    }

    // 半角 ! と全角 ！ の両方を許容
    let normalized = if let Some(rest) = trimmed.strip_prefix('！') {
        format!("!{rest}")
    } else {
        trimmed.to_string()
    };

    let lower = normalized.to_lowercase();
    let custom_clean = custom_prefix.trim().to_lowercase();
    let mut prefixes: Vec<String> = Vec::new();
    if !custom_clean.is_empty() {
        prefixes.push(custom_clean);
    }
    for builtin in ["!req", "!request", "!リクエスト"] {
        if !prefixes.iter().any(|p| p == builtin) {
            prefixes.push(builtin.to_string());
        }
    }

    let mut matched_body: Option<&str> = None;
    for p in &prefixes {
        if lower.starts_with(p.as_str()) {
            let after = &normalized[p.len()..];
            // プレフィックスの直後は空白または全角スペース必須
            let mut chars = after.chars();
            match chars.next() {
                Some(c) if c.is_whitespace() => {
                    matched_body = Some(after.trim());
                    break;
                }
                _ => continue,
            }
        }
    }

    let body = matched_body?;
    if body.is_empty() {
        return None;
    }

    // "曲名 / アーティスト" または "曲名 ／ アーティスト" または "曲名 - アーティスト" で分割
    let (raw_title, raw_artist) = if let Some((t, a)) = body.split_once(" / ") {
        (t, a)
    } else if let Some((t, a)) = body.split_once('／') {
        (t, a)
    } else if let Some((t, a)) = body.split_once(" - ") {
        (t, a)
    } else {
        (body, "")
    };

    let title: String = raw_title
        .trim()
        .chars()
        .take(MAX_SONG_TITLE_CHARS)
        .collect();
    let artist: String = raw_artist
        .trim()
        .chars()
        .take(MAX_SONG_ARTIST_CHARS)
        .collect();

    if title.is_empty() {
        return None;
    }
    Some((title, artist))
}

/// 視聴者コメントからリクエストキューへの追加を試みる（変更があれば true）
pub fn try_collect_setlist_request(
    state: &mut SetlistState,
    user_name: &str,
    is_banned: bool,
    message: &str,
    now_ms: i64,
) -> bool {
    if !state.accept_chat_requests || is_banned {
        return false;
    }
    if state.requests.len() >= state.max_requests.clamp(1, 200) as usize {
        return false;
    }
    let Some((title, artist)) = try_parse_song_request(message, &state.request_prefix) else {
        return false;
    };

    // 同一曲の重複登録を防止（大文字小文字無視）
    let key = title.to_lowercase();
    if state.requests.iter().any(|s| s.title.to_lowercase() == key) {
        return false;
    }

    state.requests.push(SetlistSong {
        id: Uuid::new_v4().to_string(),
        title,
        artist,
        requester: user_name.to_string(),
        added_at_ms: now_ms,
    });
    true
}

/// 現在の歌唱中曲を歌唱済みへ移動し、新しい曲をセットする
pub fn set_current_song(state: &mut SetlistState, song: SetlistSong) {
    if let Some(prev) = state.current_song.take() {
        state.sung_songs.push(prev);
    }
    state.current_song = Some(song);
}

/// リクエストキューから指定 ID の曲を歌唱中へ昇格させる
pub fn promote_request(state: &mut SetlistState, song_id: &str) -> bool {
    if let Some(idx) = state.requests.iter().position(|s| s.id == song_id) {
        let song = state.requests.remove(idx);
        set_current_song(state, song);
        true
    } else {
        false
    }
}

/// 現在の歌唱中曲を歌唱済みリストへ移動する
pub fn finish_current_song(state: &mut SetlistState) -> bool {
    if let Some(prev) = state.current_song.take() {
        state.sung_songs.push(prev);
        true
    } else {
        false
    }
}

// ============================================================================
// クレジットロール（エンドロール自動生成）
// ============================================================================

/// セッションのコメント履歴からクレジットロール用セクションを自動生成する
pub fn build_credits_sections(
    config: &CreditsRollState,
    rows: &[SessionCommentRow],
) -> Vec<CreditsSection> {
    let mut sections: Vec<CreditsSection> = Vec::new();

    if !config.host_name.trim().is_empty() {
        sections.push(CreditsSection {
            heading: "STREAM HOST".to_string(),
            entries: vec![config.host_name.trim().to_string()],
        });
    }

    let mut seen_superchat: HashSet<String> = HashSet::new();
    let mut superchat_entries: Vec<String> = Vec::new();

    let mut seen_members: HashSet<String> = HashSet::new();
    let mut member_entries: Vec<String> = Vec::new();

    let mut seen_first_time: HashSet<String> = HashSet::new();
    let mut first_time_entries: Vec<String> = Vec::new();

    let mut seen_commenters: HashSet<String> = HashSet::new();
    let mut commenter_entries: Vec<String> = Vec::new();

    for r in rows {
        let name = r.user_name.trim();
        if name.is_empty() {
            continue;
        }
        let uid = if r.user_id.trim().is_empty() {
            name.to_string()
        } else {
            r.user_id.clone()
        };

        if config.include_superchat && r.event_kind.is_some() && seen_superchat.insert(uid.clone())
        {
            if !r.amount_display.trim().is_empty() {
                superchat_entries.push(format!("{} ({})", name, r.amount_display.trim()));
            } else {
                superchat_entries.push(name.to_string());
            }
        }
        if config.include_members && r.is_member && seen_members.insert(uid.clone()) {
            member_entries.push(name.to_string());
        }
        if config.include_first_time && r.is_first_time && seen_first_time.insert(uid.clone()) {
            first_time_entries.push(name.to_string());
        }
        if config.include_commenters && seen_commenters.insert(uid) {
            commenter_entries.push(name.to_string());
        }
    }

    if !superchat_entries.is_empty() {
        sections.push(CreditsSection {
            heading: "SUPER CHAT & MEMBERSHIP SUPPORT".to_string(),
            entries: superchat_entries,
        });
    }
    if !member_entries.is_empty() {
        sections.push(CreditsSection {
            heading: "CHANNEL MEMBERS".to_string(),
            entries: member_entries,
        });
    }
    if !first_time_entries.is_empty() {
        sections.push(CreditsSection {
            heading: "FIRST TIME VISITORS".to_string(),
            entries: first_time_entries,
        });
    }
    if !commenter_entries.is_empty() {
        sections.push(CreditsSection {
            heading: "SPECIAL THANKS (CHAT LISTENERS)".to_string(),
            entries: commenter_entries,
        });
    }

    sections
}

// ============================================================================
// トピックルーレット＆チャットミニゲーム（おみくじ / ダイス / じゃんけん）
// ============================================================================

/// トピックルーレットを回転させて 1 件抽選する
pub fn spin_topic_roulette(
    state: &mut StageArcadeState,
    now_ms: i64,
) -> Option<RouletteSpinResult> {
    let valid_items: Vec<String> = state
        .roulette_items
        .iter()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .collect();
    if valid_items.is_empty() {
        return None;
    }
    let mut rng = rand::thread_rng();
    let idx = rng.gen_range(0..valid_items.len());
    let next_spin_id = state
        .last_roulette
        .as_ref()
        .map(|r| r.spin_id.saturating_add(1))
        .unwrap_or(1);

    let result = RouletteSpinResult {
        spin_id: next_spin_id,
        winner: valid_items[idx].clone(),
        winner_index: idx as u32,
        items_snapshot: valid_items,
        spun_at_ms: now_ms,
    };
    state.last_roulette = Some(result.clone());
    Some(result)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum JankenHand {
    Rock,
    Scissors,
    Paper,
}

impl JankenHand {
    fn label(self) -> &'static str {
        match self {
            JankenHand::Rock => "グー",
            JankenHand::Scissors => "チョキ",
            JankenHand::Paper => "パー",
        }
    }

    fn random(rng: &mut impl Rng) -> Self {
        match rng.gen_range(0..3) {
            0 => JankenHand::Rock,
            1 => JankenHand::Scissors,
            _ => JankenHand::Paper,
        }
    }

    fn parse_token(s: &str) -> Option<Self> {
        let lower = s.trim().to_lowercase();
        if lower.contains("ぐー")
            || lower.contains("グー")
            || lower == "g"
            || lower == "gu"
            || lower == "rock"
        {
            Some(JankenHand::Rock)
        } else if lower.contains("ちょき")
            || lower.contains("チョキ")
            || lower == "c"
            || lower == "choki"
            || lower == "scissors"
        {
            Some(JankenHand::Scissors)
        } else if lower.contains("ぱー")
            || lower.contains("パー")
            || lower == "p"
            || lower == "pa"
            || lower == "paper"
        {
            Some(JankenHand::Paper)
        } else {
            None
        }
    }
}

/// ダイス記法をパースする（`!dice`, `!ダイス`, `!1d100`, `!2d6`, `!d20`, `!dice 3d6`）
pub fn parse_dice_command(normalized: &str) -> Option<(u32, u32)> {
    let lower = normalized.to_lowercase();
    let tokens: Vec<&str> = lower.split_whitespace().collect();
    let first = *tokens.first()?;

    let spec_str = if first == "!dice" || first == "!ダイス" {
        tokens.get(1).copied().unwrap_or("1d100")
    } else {
        first.strip_prefix('!')?
    };

    let (lhs, rhs) = spec_str.split_once('d')?;
    let count: u32 = if lhs.is_empty() {
        1
    } else {
        lhs.parse().ok()?
    };
    let sides: u32 = rhs.parse().ok()?;
    if count == 0 || count > MAX_DICE_COUNT || !(2..=MAX_DICE_SIDES).contains(&sides) {
        return None;
    }
    Some((count, sides))
}

/// コメントからミニゲームコマンドを判定し、該当すれば結果を生成・追加して返す
#[allow(clippy::too_many_arguments)]
pub fn try_process_minigame_comment(
    state: &mut StageArcadeState,
    cooldowns: &mut HashMap<String, i64>,
    user_id: &str,
    user_name: &str,
    user_icon_url: &str,
    is_banned: bool,
    message: &str,
    now_ms: i64,
) -> Option<MiniGameResult> {
    if !state.minigame_enabled || is_banned {
        return None;
    }
    let trimmed = message.trim();
    if trimmed.is_empty() {
        return None;
    }

    let normalized = if let Some(rest) = trimmed.strip_prefix('！') {
        format!("!{rest}")
    } else {
        trimmed.to_string()
    };
    if !normalized.starts_with('!') {
        return None;
    }

    // ユーザー単位の連打クールダウン確認
    let cd_ms = (state.cooldown_sec as i64) * 1000;
    if cd_ms > 0 {
        if let Some(&last_ms) = cooldowns.get(user_id) {
            if now_ms.saturating_sub(last_ms) < cd_ms {
                return None;
            }
        }
    }

    let lower = normalized.to_lowercase();
    let first_token = lower.split_whitespace().next().unwrap_or("");
    let mut rng = rand::thread_rng();

    let result = if state.allow_omikuji
        && (first_token == "!おみくじ" || first_token == "!omikuji" || first_token == "!fortune")
    {
        const FORTUNES: &[(&str, &str, &str)] = &[
            ("大吉", "最高の一日！配信運も絶好調", "#F59E0B"),
            ("中吉", "いい流れが来ています！強気でOK", "#10B981"),
            ("小吉", "ささやかな幸運あり。のんびり楽しもう", "#38BDF8"),
            ("吉", "安定した運気。コメントが光る日", "#6366F1"),
            ("末吉", "後半から運気上昇の予感！", "#A855F7"),
            ("凶", "今日はネタ枠でオイシイ日かも？", "#EF4444"),
        ];
        const LUCKY_ITEMS: &[&str] = &[
            "アイスコーヒー",
            "ホットココア",
            "ヘッドホン",
            "メモ帳",
            "ポテチ",
            "推しのアクスタ",
            "観葉植物",
            "クッション",
        ];
        let (rank, msg, color) = FORTUNES[rng.gen_range(0..FORTUNES.len())];
        let lucky = LUCKY_ITEMS[rng.gen_range(0..LUCKY_ITEMS.len())];
        Some(MiniGameResult {
            id: Uuid::new_v4().to_string(),
            game_kind: "omikuji".to_string(),
            user_name: user_name.to_string(),
            user_icon_url: user_icon_url.to_string(),
            headline: format!("おみくじ: {rank}"),
            detail: format!("{msg}（ラッキーアイテム: {lucky}）"),
            accent_color: color.to_string(),
            created_at_ms: now_ms,
        })
    } else if state.allow_dice && parse_dice_command(&normalized).is_some() {
        let (count, sides) = parse_dice_command(&normalized)?;
        let rolls: Vec<u32> = (0..count).map(|_| rng.gen_range(1..=sides)).collect();
        let sum: u32 = rolls.iter().sum();
        let detail = if count == 1 {
            format!("{count}d{sides} の出目")
        } else {
            let parts: Vec<String> = rolls.iter().map(|v| v.to_string()).collect();
            format!("{count}d{sides} = [{}] → 合計 {sum}", parts.join(", "))
        };
        Some(MiniGameResult {
            id: Uuid::new_v4().to_string(),
            game_kind: "dice".to_string(),
            user_name: user_name.to_string(),
            user_icon_url: user_icon_url.to_string(),
            headline: format!("ダイス結果: {sum}"),
            detail,
            accent_color: "#38BDF8".to_string(),
            created_at_ms: now_ms,
        })
    } else if state.allow_janken
        && (first_token == "!じゃんけん"
            || first_token == "!janken"
            || first_token == "!ぐー"
            || first_token == "!ちょき"
            || first_token == "!ぱー"
            || first_token == "!グー"
            || first_token == "!チョキ"
            || first_token == "!パー")
    {
        let rest_tokens: String = lower
            .split_whitespace()
            .skip(1)
            .collect::<Vec<_>>()
            .join(" ");
        let player = JankenHand::parse_token(first_token)
            .or_else(|| JankenHand::parse_token(&rest_tokens))
            .unwrap_or_else(|| JankenHand::random(&mut rng));
        let host = JankenHand::random(&mut rng);
        let (outcome, color) = if player == host {
            ("あいこ！", "#94A3B8")
        } else if matches!(
            (player, host),
            (JankenHand::Rock, JankenHand::Scissors)
                | (JankenHand::Scissors, JankenHand::Paper)
                | (JankenHand::Paper, JankenHand::Rock)
        ) {
            ("リスナーの勝ち！", "#10B981")
        } else {
            ("配信側の勝ち！", "#F43F5E")
        };
        Some(MiniGameResult {
            id: Uuid::new_v4().to_string(),
            game_kind: "janken".to_string(),
            user_name: user_name.to_string(),
            user_icon_url: user_icon_url.to_string(),
            headline: format!("じゃんけん: {outcome}"),
            detail: format!("リスナー: {}  vs  配信側: {}", player.label(), host.label()),
            accent_color: color.to_string(),
            created_at_ms: now_ms,
        })
    } else {
        None
    };

    if let Some(res) = result {
        cooldowns.insert(user_id.to_string(), now_ms);
        if cooldowns.len() > 2048 {
            let cutoff = now_ms - cd_ms.max(60_000);
            cooldowns.retain(|_, ts| *ts >= cutoff);
        }
        state.recent_results.insert(0, res.clone());
        state.recent_results.truncate(MAX_RECENT_MINIGAME_RESULTS);
        Some(res)
    } else {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn timer_start_pause_reset_and_pomodoro() {
        let mut t = StageTimerState::default();
        start_timer(&mut t, 1_000);
        assert!(t.is_running);
        assert_eq!(t.started_at_ms, Some(1_000));

        pause_timer(&mut t, 6_500);
        assert!(!t.is_running);
        assert_eq!(t.accumulated_ms, 5_500);

        adjust_timer_seconds(&mut t, 120);
        assert_eq!(t.target_duration_sec, 1920);

        t.mode = StageTimerMode::Pomodoro;
        next_pomodoro_phase(&mut t, 7_000);
        assert!(t.pomodoro_is_break);
        assert_eq!(t.pomodoro_cycle, 1);
        next_pomodoro_phase(&mut t, 8_000);
        assert!(!t.pomodoro_is_break);
        assert_eq!(t.pomodoro_cycle, 2);

        reset_timer(&mut t);
        assert_eq!(t.accumulated_ms, 0);
        assert_eq!(t.pomodoro_cycle, 1);
    }

    #[test]
    fn setlist_request_parser_handles_half_and_full_width() {
        let parsed = try_parse_song_request("!req 夜に駆ける / YOASOBI", "!req");
        assert_eq!(
            parsed,
            Some(("夜に駆ける".to_string(), "YOASOBI".to_string()))
        );

        let parsed2 = try_parse_song_request("！リクエスト アイドル - YOASOBI", "!req");
        assert_eq!(parsed2, Some(("アイドル".to_string(), "YOASOBI".to_string())));

        assert!(try_parse_song_request("!req", "!req").is_none());
        assert!(try_parse_song_request("普通のコメント", "!req").is_none());

        let mut st = SetlistState::default();
        assert!(try_collect_setlist_request(
            &mut st,
            "視聴者A",
            false,
            "!req 紅蓮華 / LiSA",
            1000
        ));
        // 重複は追加されない
        assert!(!try_collect_setlist_request(
            &mut st,
            "視聴者B",
            false,
            "!req 紅蓮華",
            2000
        ));
        assert_eq!(st.requests.len(), 1);
        let id = st.requests[0].id.clone();
        assert!(promote_request(&mut st, &id));
        assert_eq!(st.current_song.as_ref().unwrap().title, "紅蓮華");
        assert!(finish_current_song(&mut st));
        assert!(st.current_song.is_none());
        assert_eq!(st.sung_songs.len(), 1);
    }

    #[test]
    fn minigame_commands_respect_cooldown_and_bounds() {
        assert_eq!(parse_dice_command("!dice"), Some((1, 100)));
        assert_eq!(parse_dice_command("!2d6"), Some((2, 6)));
        assert_eq!(parse_dice_command("!d20"), Some((1, 20)));
        assert_eq!(parse_dice_command("!999d6"), None);
        assert_eq!(parse_dice_command("!1d1"), None);

        let mut arcade = StageArcadeState::default();
        let mut cd = HashMap::new();

        let r1 = try_process_minigame_comment(
            &mut arcade,
            &mut cd,
            "u1",
            "太郎",
            "",
            false,
            "！おみくじ",
            10_000,
        );
        assert!(r1.is_some());
        assert_eq!(r1.unwrap().game_kind, "omikuji");

        // クールダウン中は弾かれる
        let r2 = try_process_minigame_comment(
            &mut arcade,
            &mut cd,
            "u1",
            "太郎",
            "",
            false,
            "!2d6",
            12_000,
        );
        assert!(r2.is_none());

        // クールダウン経過後は通る
        let r3 = try_process_minigame_comment(
            &mut arcade,
            &mut cd,
            "u1",
            "太郎",
            "",
            false,
            "!2d6",
            16_000,
        );
        assert!(r3.is_some());
        assert_eq!(r3.unwrap().game_kind, "dice");

        // じゃんけん
        let r4 = try_process_minigame_comment(
            &mut arcade,
            &mut cd,
            "u2",
            "花子",
            "",
            false,
            "!じゃんけん グー",
            16_000,
        );
        assert!(r4.is_some());
        assert_eq!(r4.unwrap().game_kind, "janken");
    }

    #[test]
    fn credits_sections_deduplicates_participants() {
        let cfg = CreditsRollState {
            host_name: "たこ配信者".to_string(),
            ..Default::default()
        };
        let rows = vec![
            SessionCommentRow {
                user_id: "u1".to_string(),
                user_name: "Alice".to_string(),
                message: "初見です".to_string(),
                timestamp_ms: 1,
                is_first_time: true,
                is_member: false,
                event_kind: None,
                amount_display: String::new(),
                amount_micros: 0,
                currency: String::new(),
            },
            SessionCommentRow {
                user_id: "u2".to_string(),
                user_name: "Bob".to_string(),
                message: "スパチャ！".to_string(),
                timestamp_ms: 2,
                is_first_time: false,
                is_member: true,
                event_kind: Some("super_chat".to_string()),
                amount_display: "¥1,000".to_string(),
                amount_micros: 1_000_000_000,
                currency: "JPY".to_string(),
            },
            SessionCommentRow {
                user_id: "u1".to_string(),
                user_name: "Alice".to_string(),
                message: "2回目コメント".to_string(),
                timestamp_ms: 3,
                is_first_time: false,
                is_member: false,
                event_kind: None,
                amount_display: String::new(),
                amount_micros: 0,
                currency: String::new(),
            },
        ];
        let sections = build_credits_sections(&cfg, &rows);
        assert!(sections.iter().any(|s| s.heading == "STREAM HOST"));
        assert!(sections
            .iter()
            .any(|s| s.heading.contains("SUPER CHAT") && s.entries == vec!["Bob (¥1,000)"]));
        assert!(sections
            .iter()
            .any(|s| s.heading.contains("SPECIAL THANKS") && s.entries.len() == 2));
    }
}
