use std::collections::VecDeque;
use std::io::{Read, Write};
use std::sync::Mutex;

use anyhow::{anyhow, Context, Result};
use base64::engine::general_purpose::STANDARD as BASE64;
use base64::Engine;
use chacha20poly1305::aead::{Aead, KeyInit, Payload};
use chacha20poly1305::{ChaCha20Poly1305, Nonce};
use chrono::{SecondsFormat, Utc};
use flate2::read::ZlibDecoder;
use flate2::write::ZlibEncoder;
use flate2::Compression;
use hkdf::Hkdf;
use once_cell::sync::Lazy;
use rand::RngCore;
use regex::Regex;
use serde::{Deserialize, Serialize};
use sha2::Sha256;
use x25519_dalek::{PublicKey, StaticSecret};

pub const DIAG_BEGIN_MARKER: &str = "-----BEGIN STOSUP DIAGNOSTIC-----";
pub const DIAG_END_MARKER: &str = "-----END STOSUP DIAGNOSTIC-----";
const DIAG_FORMAT_PREFIX: &str = "v1.X25519-CHACHA20POLY1305.";
const DIAG_HKDF_INFO: &[u8] = b"stosup-diagnostic-report-v1";
const DIAG_AAD: &[u8] = b"stosup-diag-v1";
const MAX_DIAG_LOG_ENTRIES: usize = 200;
/// 復号時の DoS（巨大レポート / Zlib 展開爆弾）を防ぐサイズ上限
const MAX_ENCRYPTED_PACKET_BYTES: usize = 2 * 1024 * 1024;
const MAX_DECOMPRESSED_DIAG_BYTES: u64 = 4 * 1024 * 1024;

static RE_WIN_USER_PATH: Lazy<Regex> =
    Lazy::new(|| Regex::new(r"(?i)([A-Za-z]:\\Users\\)[^\\/\s]+").unwrap());
static RE_UNIX_USER_PATH: Lazy<Regex> =
    Lazy::new(|| Regex::new(r"(?i)(/Users/|/home/)[^/\s]+").unwrap());
static RE_BEARER: Lazy<Regex> =
    Lazy::new(|| Regex::new(r"(?i)(Bearer\s+)[A-Za-z0-9._\-~+/=]+").unwrap());
static RE_URL_USERINFO: Lazy<Regex> =
    Lazy::new(|| Regex::new(r"(?i)(https?://|wss?://)([^/\s@:]+:[^/\s@]+)@").unwrap());
static RE_SENSITIVE_KV: Lazy<Regex> = Lazy::new(|| {
    Regex::new(
        r#"(?i)((?:"?(?:access_token|refresh_token|client_secret|password|passwd|api_key|apikey|cookie|session_id|pin_code|pin|token|authorization)"?\s*[=:]\s*"?))[^\s&,;"'\}\]]+"#,
    )
    .unwrap()
});

/// 開発者専用の診断暗号化公開鍵（32 バイト X25519 公開鍵の Base64）
/// ※公開鍵のみを埋め込み、対応する秘密鍵は開発者手元（Git 管理外）でのみ保管する。
/// これにより公開リポジトリや配布バイナリから第三者が診断内容を復号することは不可能。
pub const DEVELOPER_DIAG_PUBLIC_KEY_B64: &str =
    "Yv79WmKO21pa77i9mz7Ql+UHUJtf9xaskf/9egSFx2U=";

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DiagLogEntry {
    pub ts_ms: i64,
    pub level: String,
    pub category: String,
    pub event: String,
    pub detail: String,
}

/// 内部診断イベントのリングバッファ（個人情報・コメント本文・トークンは一切記録しない）
pub struct DiagLogBuffer {
    entries: Mutex<VecDeque<DiagLogEntry>>,
}

impl Default for DiagLogBuffer {
    fn default() -> Self {
        Self::new()
    }
}

impl DiagLogBuffer {
    pub fn new() -> Self {
        Self {
            entries: Mutex::new(VecDeque::with_capacity(MAX_DIAG_LOG_ENTRIES)),
        }
    }

    pub fn record(&self, level: &str, category: &str, event: &str, detail: impl AsRef<str>) {
        let safe_detail = sanitize_diag_text(detail.as_ref());
        let entry = DiagLogEntry {
            ts_ms: Utc::now().timestamp_millis(),
            level: level.to_string(),
            category: category.to_string(),
            event: event.to_string(),
            detail: safe_detail,
        };
        if let Ok(mut guard) = self.entries.lock() {
            if guard.len() >= MAX_DIAG_LOG_ENTRIES {
                guard.pop_front();
            }
            guard.push_back(entry);
        }
    }

    pub fn snapshot(&self) -> Vec<DiagLogEntry> {
        self.entries
            .lock()
            .map(|g| g.iter().cloned().collect())
            .unwrap_or_default()
    }
}

/// Windows ユーザー名を含むファイルパスや認証トークンらしき文字列を診断出力から自動マスクする
pub fn sanitize_diag_text(raw: &str) -> String {
    let mut s = raw.trim().to_string();
    if s.len() > 600 {
        let mut end = 600;
        while !s.is_char_boundary(end) && end > 0 {
            end -= 1;
        }
        s.truncate(end);
        s.push_str("...(truncated)");
    }
    // Windows / Unix ローカルユーザーパスをマスク (C:\Users\<name> -> C:\Users\<USER>)
    s = RE_WIN_USER_PATH.replace_all(&s, "${1}<USER>").into_owned();
    s = RE_UNIX_USER_PATH.replace_all(&s, "${1}<USER>").into_owned();
    // Bearer / URL 認証情報 / クエリおよび JSON 形式の機密キー値をマスク
    s = RE_BEARER.replace_all(&s, "${1}<MASKED>").into_owned();
    s = RE_URL_USERINFO.replace_all(&s, "${1}<MASKED>@").into_owned();
    s = RE_SENSITIVE_KV.replace_all(&s, "${1}<MASKED>").into_owned();
    s
}

/// 新規 X25519 キーペア (秘密鍵 Base64, 公開鍵 Base64) を生成する（開発者鍵生成用）
pub fn generate_keypair_base64() -> (String, String) {
    let mut secret_bytes = [0u8; 32];
    rand::rngs::OsRng.fill_bytes(&mut secret_bytes);
    let secret = StaticSecret::from(secret_bytes);
    let public = PublicKey::from(&secret);
    (
        BASE64.encode(secret.to_bytes()),
        BASE64.encode(public.as_bytes()),
    )
}

pub fn decode_key_32(b64: &str) -> Result<[u8; 32]> {
    let bytes = BASE64
        .decode(b64.trim())
        .context("鍵の Base64 デコードに失敗しました")?;
    if bytes.len() != 32 {
        return Err(anyhow!(
            "鍵の長さが不正です（期待: 32 バイト / 実際: {} バイト）",
            bytes.len()
        ));
    }
    let mut out = [0u8; 32];
    out.copy_from_slice(&bytes);
    Ok(out)
}

fn derive_aead_key(shared_secret: &[u8; 32], ephemeral_pub: &[u8; 32]) -> Result<[u8; 32]> {
    let hk = Hkdf::<Sha256>::new(Some(ephemeral_pub), shared_secret);
    let mut okm = [0u8; 32];
    hk.expand(DIAG_HKDF_INFO, &mut okm)
        .map_err(|_| anyhow!("HKDF 鍵導出に失敗しました"))?;
    Ok(okm)
}

/// 詳細 JSON バイト列を圧縮し、開発者公開鍵で認証付きハイブリッド暗号化する
pub fn encrypt_diagnostic_payload_with_pubkey(
    plaintext: &[u8],
    recipient_pub_bytes: [u8; 32],
) -> Result<String> {
    if recipient_pub_bytes.iter().all(|&b| b == 0) {
        return Err(anyhow!("診断用公開鍵が未設定です"));
    }

    // 1. Zlib 圧縮して出力テキストをコンパクト化
    let mut encoder = ZlibEncoder::new(Vec::new(), Compression::default());
    encoder.write_all(plaintext)?;
    let compressed = encoder.finish()?;

    // 2. 毎回使い捨てのエフェメラル X25519 鍵ペアと 12 バイトノンスを生成
    let mut eph_secret_bytes = [0u8; 32];
    let mut nonce_bytes = [0u8; 12];
    rand::rngs::OsRng.fill_bytes(&mut eph_secret_bytes);
    rand::rngs::OsRng.fill_bytes(&mut nonce_bytes);

    let eph_secret = StaticSecret::from(eph_secret_bytes);
    let eph_public = PublicKey::from(&eph_secret);
    let recipient_pub = PublicKey::from(recipient_pub_bytes);

    let shared = eph_secret.diffie_hellman(&recipient_pub);
    if !shared.was_contributory() {
        return Err(anyhow!("無効な診断公開鍵（低位点）のため暗号化を拒否しました"));
    }
    let aead_key = derive_aead_key(shared.as_bytes(), eph_public.as_bytes())?;

    // 3. ChaCha20-Poly1305 (AEAD) で暗号化（AAD 付きで改ざん検知）
    let cipher = ChaCha20Poly1305::new((&aead_key).into());
    let nonce = Nonce::from_slice(&nonce_bytes);
    let ciphertext = cipher
        .encrypt(
            nonce,
            Payload {
                msg: &compressed,
                aad: DIAG_AAD,
            },
        )
        .map_err(|_| anyhow!("診断ペイロードの暗号化に失敗しました"))?;

    // パケット形式: [ephemeral_pub: 32B][nonce: 12B][ciphertext + tag]
    let mut packet = Vec::with_capacity(32 + 12 + ciphertext.len());
    packet.extend_from_slice(eph_public.as_bytes());
    packet.extend_from_slice(&nonce_bytes);
    packet.extend_from_slice(&ciphertext);

    Ok(format!("{}{}", DIAG_FORMAT_PREFIX, BASE64.encode(packet)))
}

/// 診断レポート全文（または暗号化ブロック単体）から暗号化ペイロードを抽出し、秘密鍵で復号する
pub fn decrypt_diagnostic_report(
    report_or_payload: &str,
    recipient_priv_bytes: [u8; 32],
) -> Result<String> {
    let raw_token = if let Some(start_idx) = report_or_payload.find(DIAG_BEGIN_MARKER) {
        let after_begin = &report_or_payload[start_idx + DIAG_BEGIN_MARKER.len()..];
        let end_idx = after_begin
            .find(DIAG_END_MARKER)
            .ok_or_else(|| anyhow!("診断ブロックの終端マーカーが見つかりません"))?;
        after_begin[..end_idx]
            .lines()
            .map(str::trim)
            .collect::<String>()
    } else {
        report_or_payload
            .lines()
            .map(str::trim)
            .collect::<String>()
    };

    let b64_part = raw_token
        .strip_prefix(DIAG_FORMAT_PREFIX)
        .ok_or_else(|| anyhow!("未対応の診断フォーマットバージョンです"))?;

    if b64_part.len() > MAX_ENCRYPTED_PACKET_BYTES * 2 {
        return Err(anyhow!("診断レポートが大きすぎます（上限超過）"));
    }

    let packet = BASE64
        .decode(b64_part)
        .context("暗号化データの Base64 デコードに失敗しました")?;
    if packet.len() < 32 + 12 + 16 || packet.len() > MAX_ENCRYPTED_PACKET_BYTES {
        return Err(anyhow!("暗号化データのサイズが不正です（破損または上限超過）"));
    }

    let mut eph_pub_bytes = [0u8; 32];
    eph_pub_bytes.copy_from_slice(&packet[..32]);
    let nonce_bytes = &packet[32..44];
    let ciphertext = &packet[44..];

    let recipient_secret = StaticSecret::from(recipient_priv_bytes);
    let eph_pub = PublicKey::from(eph_pub_bytes);
    let shared = recipient_secret.diffie_hellman(&eph_pub);
    if !shared.was_contributory() {
        return Err(anyhow!("無効なエフェメラル公開鍵のため復号を拒否しました"));
    }
    let aead_key = derive_aead_key(shared.as_bytes(), &eph_pub_bytes)?;

    let cipher = ChaCha20Poly1305::new((&aead_key).into());
    let nonce = Nonce::from_slice(nonce_bytes);
    let compressed = cipher
        .decrypt(
            nonce,
            Payload {
                msg: ciphertext,
                aad: DIAG_AAD,
            },
        )
        .map_err(|_| anyhow!("復号に失敗しました（秘密鍵が一致しないか、データが改ざん・破損しています）"))?;

    // Zlib 展開爆弾（Decompression Bomb）対策として展開サイズ上限を強制
    let mut limited = ZlibDecoder::new(&compressed[..]).take(MAX_DECOMPRESSED_DIAG_BYTES + 1);
    let mut buf = Vec::new();
    limited
        .read_to_end(&mut buf)
        .context("圧縮データの展開に失敗しました")?;
    if buf.len() as u64 > MAX_DECOMPRESSED_DIAG_BYTES {
        return Err(anyhow!("展開後の診断データがサイズ上限を超過したため拒否しました"));
    }
    let plaintext =
        String::from_utf8(buf).context("展開された診断データが有効な UTF-8 ではありません")?;
    Ok(plaintext)
}

/// 64 文字ごとに改行整形したユーザー提出用診断レポート全文を組み立てる
pub fn format_diagnostic_report(
    app_version: &str,
    diag_id: &str,
    detail_json: &serde_json::Value,
) -> Result<String> {
    let pubkey = decode_key_32(DEVELOPER_DIAG_PUBLIC_KEY_B64)?;
    format_diagnostic_report_with_pubkey(app_version, diag_id, detail_json, pubkey)
}

pub fn format_diagnostic_report_with_pubkey(
    app_version: &str,
    diag_id: &str,
    detail_json: &serde_json::Value,
    pubkey: [u8; 32],
) -> Result<String> {
    let json_bytes = serde_json::to_vec(detail_json)?;
    let encrypted = encrypt_diagnostic_payload_with_pubkey(&json_bytes, pubkey)?;
    let wrapped = encrypted
        .as_bytes()
        .chunks(72)
        .map(|chunk| std::str::from_utf8(chunk).unwrap_or_default())
        .collect::<Vec<_>>()
        .join("\n");

    let generated_at = Utc::now().to_rfc3339_opts(SecondsFormat::Secs, true);
    let os_arch = format!("{}-{}", std::env::consts::OS, std::env::consts::ARCH);

    Ok(format!(
        "Stosup Diagnostic Report\n\
         Version: v{app_version} ({os_arch}) | Generated: {generated_at} | ID: {diag_id}\n\
         Privacy: OAuth Tokens / PIN / Private Memo / Chat Texts Excluded\n\
         {DIAG_BEGIN_MARKER}\n\
         {wrapped}\n\
         {DIAG_END_MARKER}\n"
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn test_diagnostic_hybrid_encryption_roundtrip_and_tamper_rejection() {
        let (priv_b64, pub_b64) = generate_keypair_base64();
        let priv_key = decode_key_32(&priv_b64).unwrap();
        let pub_key = decode_key_32(&pub_b64).unwrap();

        let payload = json!({
            "version": "0.6.2",
            "overlay": { "port": 18765, "production_clients": 2, "ws_lagged_count": 0 },
            "logs": [{ "event": "save_overlay_config", "elapsed_ms": 4 }]
        });

        let report =
            format_diagnostic_report_with_pubkey("0.6.2", "DIAG-TEST", &payload, pub_key).unwrap();
        assert!(report.contains(DIAG_BEGIN_MARKER));
        assert!(report.contains(DIAG_END_MARKER));
        // 平文の中に詳細JSON中身が露出していないこと
        assert!(!report.contains("ws_lagged_count"));
        assert!(!report.contains("save_overlay_config"));

        // 正しい秘密鍵で復号できること
        let decrypted = decrypt_diagnostic_report(&report, priv_key).unwrap();
        let parsed: serde_json::Value = serde_json::from_str(&decrypted).unwrap();
        assert_eq!(parsed, payload);

        // 別の秘密鍵では絶対に復号できないこと
        let (other_priv_b64, _) = generate_keypair_base64();
        let other_priv = decode_key_32(&other_priv_b64).unwrap();
        assert!(decrypt_diagnostic_report(&report, other_priv).is_err());

        // 暗号文を 1 文字改ざんすると認証エラーで拒否されること
        let mut tampered = report.clone();
        let marker_end = tampered.find(DIAG_END_MARKER).unwrap();
        let target_pos = marker_end - 5;
        let replacement = if tampered.as_bytes()[target_pos] == b'A' {
            "B"
        } else {
            "A"
        };
        tampered.replace_range(target_pos..target_pos + 1, replacement);
        assert!(decrypt_diagnostic_report(&tampered, priv_key).is_err());
    }

    #[test]
    fn test_sanitize_diag_text_masks_paths_and_secrets() {
        let raw = r"Failed reading C:\Users\Alice\AppData\Roaming\Stosup\stosup.db with Bearer secret_abc123 and pin=998877 token=xyz999";
        let sanitized = sanitize_diag_text(raw);
        assert!(!sanitized.contains("Alice"));
        assert!(!sanitized.contains("secret_abc123"));
        assert!(!sanitized.contains("998877"));
        assert!(!sanitized.contains("xyz999"));
        assert!(sanitized.contains(r"C:\Users\<USER>"));
        assert!(sanitized.contains("<MASKED>"));
    }

    #[test]
    fn test_embedded_developer_pubkey_is_valid_and_encrypts() {
        let key = decode_key_32(DEVELOPER_DIAG_PUBLIC_KEY_B64).unwrap();
        assert!(
            key.iter().any(|&b| b != 0),
            "組み込み診断公開鍵がゼロ鍵のままです"
        );
        let payload = json!({ "probe": "embedded_key_check", "ok": true });
        let report = format_diagnostic_report("0.6.2", "DIAG-EMBED", &payload).unwrap();
        assert!(report.contains(DIAG_BEGIN_MARKER));
        assert!(report.contains(DIAG_END_MARKER));
        assert!(!report.contains("embedded_key_check"));
    }

    #[test]
    fn test_decrypt_rejects_zlib_bomb_and_low_order_point() {
        let (priv_b64, pub_b64) = generate_keypair_base64();
        let priv_key = decode_key_32(&priv_b64).unwrap();
        let pub_key = decode_key_32(&pub_b64).unwrap();

        // 5 MB の反復ゼロデータ（圧縮すると数 KB だが展開すると上限 4 MB 超過）
        let huge = vec![b'A'; (MAX_DECOMPRESSED_DIAG_BYTES as usize) + 1024 * 1024];
        let encrypted_bomb = encrypt_diagnostic_payload_with_pubkey(&huge, pub_key).unwrap();
        let err = decrypt_diagnostic_report(&encrypted_bomb, priv_key).unwrap_err();
        assert!(
            err.to_string().contains("上限"),
            "Zlib 展開爆弾が上限超過エラーで拒否されること: {}",
            err
        );

        // X25519 全ゼロ低位点公開鍵での暗号化を拒否
        assert!(encrypt_diagnostic_payload_with_pubkey(b"hello", [0u8; 32]).is_err());

        // 全ゼロエフェメラル公開鍵を埋め込んだパケットの復号も拒否
        let mut fake_packet = vec![0u8; 32 + 12 + 32];
        fake_packet[32] = 1; // nonce 非ゼロ
        let fake_payload = format!("{}{}", DIAG_FORMAT_PREFIX, BASE64.encode(&fake_packet));
        let low_err = decrypt_diagnostic_report(&fake_payload, priv_key).unwrap_err();
        assert!(
            low_err.to_string().contains("無効なエフェメラル公開鍵"),
            "低位点エフェメラル公開鍵が拒否されること: {}",
            low_err
        );
    }

    #[test]
    fn test_sanitize_diag_text_masks_json_secrets_and_url_credentials() {
        let raw = r#"{"access_token":"ya29.supersecret","refresh_token":"1//refreshtok","password":"my_obs_password","cookie":"sid=abc123"} url=https://alice:hunter2@example.com/api"#;
        let sanitized = sanitize_diag_text(raw);
        assert!(!sanitized.contains("ya29.supersecret"));
        assert!(!sanitized.contains("1//refreshtok"));
        assert!(!sanitized.contains("my_obs_password"));
        assert!(!sanitized.contains("sid=abc123"));
        assert!(!sanitized.contains("hunter2"));
        assert!(sanitized.contains("<MASKED>"));
    }
}
