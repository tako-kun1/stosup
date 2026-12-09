use anyhow::Result;

use crate::db::Database;
use crate::engine::matches_pattern;
use crate::models::WordCounterConfig;

/// 受信コメントに対して有効な全ワードカウンターを評価し、カウントされたものがあれば true を返す
pub fn process_counters_for_comment(
    db: &Database,
    user_id: &str,
    is_banned: bool,
    message: &str,
) -> Result<bool> {
    let counters = db.list_word_counters()?;
    Ok(!process_counters_for_comment_with_list(db, &counters, user_id, is_banned, message)?
        .is_empty())
}

/// 1 コメントで加算されたカウンター（メモリ上のキャッシュへ同じ加算を反映するために使う）
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CounterHit {
    pub counter_id: String,
    /// このユーザーがこのカウンターで初めて数えられた（unique_user_count も +1 する）
    pub new_unique_user: bool,
}

/// キャッシュ済みのワードカウンター一覧を使って評価する（非ヒット時の DB クエリを完全に回避）。
/// 実際に加算されたカウンターの一覧を返す
pub fn process_counters_for_comment_with_list(
    db: &Database,
    counters: &[WordCounterConfig],
    user_id: &str,
    is_banned: bool,
    message: &str,
) -> Result<Vec<CounterHit>> {
    let mut hits = Vec::new();

    for counter in counters {
        if !counter.enabled {
            continue;
        }
        if counter.exclude_banned && is_banned {
            continue;
        }
        if !matches_counter(message, counter) {
            continue;
        }
        if let Some(new_unique_user) =
            db.increment_counter_for_user_detail(&counter.id, user_id, counter.max_per_account)?
        {
            hits.push(CounterHit {
                counter_id: counter.id.clone(),
                new_unique_user,
            });
        }
    }

    Ok(hits)
}

/// 加算結果をカウンター一覧へ反映する（DB 側の加算と同じ値になる）。反映対象があれば true
pub fn apply_counter_hits(counters: &mut [WordCounterConfig], hits: &[CounterHit]) -> bool {
    let mut applied = false;
    for hit in hits {
        if let Some(c) = counters.iter_mut().find(|c| c.id == hit.counter_id) {
            c.total_count += 1;
            if hit.new_unique_user {
                c.unique_user_count += 1;
            }
            applied = true;
        }
    }
    applied
}

pub fn matches_counter(message: &str, counter: &WordCounterConfig) -> bool {
    counter.keywords.iter().any(|kw| {
        matches_pattern(message, kw, counter.match_mode, counter.case_sensitive)
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::models::MatchMode;

    #[test]
    fn test_counter_unlimited_vs_per_account_and_ban() {
        let db = Database::open_in_memory().unwrap();
        let unlimited = WordCounterConfig {
            id: "u".to_string(),
            name: "上限なし".to_string(),
            keywords: vec!["草".to_string()],
            match_mode: MatchMode::Contains,
            case_sensitive: false,
            max_per_account: None,
            exclude_banned: true,
            accent_color: "#22C55E".to_string(),
            enabled: true,
            total_count: 0,
            unique_user_count: 0,
        };
        let limited = WordCounterConfig {
            id: "l".to_string(),
            name: "1回限定".to_string(),
            keywords: vec!["草".to_string()],
            match_mode: MatchMode::Contains,
            case_sensitive: false,
            max_per_account: Some(1),
            exclude_banned: true,
            accent_color: "#38BDF8".to_string(),
            enabled: true,
            total_count: 0,
            unique_user_count: 0,
        };
        db.upsert_word_counter(&unlimited).unwrap();
        db.upsert_word_counter(&limited).unwrap();

        // 同一ユーザーが2回コメント
        assert!(process_counters_for_comment(&db, "user1", false, "大草原").unwrap());
        assert!(process_counters_for_comment(&db, "user1", false, "草すぎ").unwrap());
        // BANユーザーは除外
        assert!(!process_counters_for_comment(&db, "banned_u", true, "草").unwrap());

        let list = db.list_word_counters().unwrap();
        let u_res = list.iter().find(|c| c.id == "u").unwrap();
        let l_res = list.iter().find(|c| c.id == "l").unwrap();
        assert_eq!(u_res.total_count, 2);
        assert_eq!(l_res.total_count, 1);
    }
    #[test]
    fn test_apply_counter_hits_matches_db_recount() {
        let db = Database::open_in_memory().unwrap();
        let mk = |id: &str, max: Option<u32>| WordCounterConfig {
            id: id.to_string(),
            name: id.to_string(),
            keywords: vec!["草".to_string(), "w".to_string()],
            match_mode: MatchMode::Contains,
            case_sensitive: false,
            max_per_account: max,
            exclude_banned: true,
            accent_color: "#22C55E".to_string(),
            enabled: true,
            total_count: 0,
            unique_user_count: 0,
        };
        db.upsert_word_counter(&mk("a", None)).unwrap();
        db.upsert_word_counter(&mk("b", Some(2))).unwrap();
        db.upsert_word_counter(&mk("z", Some(0))).unwrap();

        let mut cache = db.list_word_counters().unwrap();
        let comments = [
            ("u1", false, "草"),
            ("u1", false, "大草原"),
            ("u1", false, "www"),
            ("u2", false, "草"),
            ("u3", true, "草"),
            ("u2", false, "関係ないコメント"),
            ("u4", false, "w"),
        ];
        for (uid, banned, msg) in comments {
            let snapshot = cache.clone();
            let hits =
                process_counters_for_comment_with_list(&db, &snapshot, uid, banned, msg).unwrap();
            apply_counter_hits(&mut cache, &hits);
        }

        let from_db = db.list_word_counters().unwrap();
        for c in &from_db {
            let cached = cache.iter().find(|x| x.id == c.id).unwrap();
            assert_eq!(cached.total_count, c.total_count, "total_count mismatch for {}", c.id);
            assert_eq!(
                cached.unique_user_count, c.unique_user_count,
                "unique_user_count mismatch for {}",
                c.id
            );
        }
        let a = from_db.iter().find(|c| c.id == "a").unwrap();
        let b = from_db.iter().find(|c| c.id == "b").unwrap();
        let z = from_db.iter().find(|c| c.id == "z").unwrap();
        assert_eq!((a.total_count, a.unique_user_count), (5, 3));
        assert_eq!((b.total_count, b.unique_user_count), (4, 3));
        assert_eq!((z.total_count, z.unique_user_count), (0, 0));
    }
}
