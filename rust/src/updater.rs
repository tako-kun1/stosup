use std::cmp::Ordering;
use std::collections::HashMap;
use std::io::Read as _;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::Duration;

use anyhow::{anyhow, Context, Result};
use futures_util::StreamExt;
use once_cell::sync::Lazy;
use semver::Version;
use serde::Deserialize;
use sha2::{Digest, Sha256};
use tokio::io::AsyncWriteExt;

use crate::db::Database;
use crate::models::{ReleaseNotesInfo, UpdateDownloadProgress, UpdateInfo};

pub const GITHUB_REPO_OWNER: &str = "tako-kun1";
pub const GITHUB_REPO_NAME: &str = "stosup";
pub const CURRENT_APP_VERSION: &str = env!("CARGO_PKG_VERSION");

/// ダウンロードを許可するインストーラー最大サイズ（512 MB）
const MAX_INSTALLER_DOWNLOAD_BYTES: u64 = 512 * 1024 * 1024;
/// SHA-256 チェックサムファイルの最大サイズ（1 MB）
const MAX_CHECKSUM_BYTES: usize = 1024 * 1024;

/// ダウンロード＋SHA-256 検証を通過したインストーラーのみを登録するレジストリ（任意ファイル実行・TOCTOU 差し替え防止）
static VERIFIED_INSTALLERS: Lazy<Mutex<HashMap<PathBuf, String>>> =
    Lazy::new(|| Mutex::new(HashMap::new()));

/// アプリ本体に同梱された CHANGELOG.md（オフライン時のフォールバックに使用）
const BUNDLED_CHANGELOG: &str = include_str!("../../CHANGELOG.md");

#[derive(Debug, Clone, Deserialize)]
struct GitHubRelease {
    tag_name: String,
    name: Option<String>,
    body: Option<String>,
    published_at: Option<String>,
    html_url: String,
    #[serde(default)]
    draft: bool,
    #[serde(default)]
    prerelease: bool,
    #[serde(default)]
    assets: Vec<GitHubAsset>,
}

#[derive(Debug, Clone, Deserialize)]
struct GitHubAsset {
    name: String,
    browser_download_url: String,
}

fn github_client(timeout_secs: u64) -> Result<reqwest::Client> {
    reqwest::Client::builder()
        .https_only(true)
        .user_agent(format!("Stosup/{}", CURRENT_APP_VERSION))
        .timeout(Duration::from_secs(timeout_secs))
        .build()
        .context("HTTPクライアントの作成に失敗しました")
}

/// バージョン文字列（`v0.5.1`, `0.5.1-pre`, `0.5.1pre1`, `0.5.1_pre` 等）を SemVer へ正規化パースする
pub fn parse_version(raw: &str) -> Option<Version> {
    let trimmed = raw
        .trim()
        .trim_start_matches('v')
        .trim_start_matches('V');
    if let Ok(v) = Version::parse(trimmed) {
        return Some(v);
    }

    // ハイフン無し・アンダースコア・ドット区切りで pre 等が続く表記（例: 0.5.1pre, 0.5.1_pre, 0.5.1.pre1）を正規化
    let mut split_idx = None;
    let mut dot_count = 0usize;
    for (idx, ch) in trimmed.char_indices() {
        if ch.is_ascii_digit() {
            continue;
        }
        if ch == '.' && dot_count < 2 {
            dot_count += 1;
            continue;
        }
        split_idx = Some(idx);
        break;
    }

    if let Some(idx) = split_idx {
        let (core, rest) = trimmed.split_at(idx);
        let rest_clean = rest.trim_start_matches(['-', '_', '.']);
        if !core.is_empty() && !rest_clean.is_empty() {
            let normalized_pre = rest_clean.replace('_', "-");
            let candidate = format!("{}-{}", core, normalized_pre);
            if let Ok(v) = Version::parse(&candidate) {
                return Some(v);
            }
        }
    }
    None
}

/// タグ・バージョン文字列に pre（または SemVer プレリリース識別子）が付いているか判定する
pub fn is_pre_version_tag(version_or_tag: &str) -> bool {
    let lower = version_or_tag.trim().to_ascii_lowercase();
    if lower.contains("pre") {
        return true;
    }
    parse_version(version_or_tag)
        .map(|v| !v.pre.is_empty())
        .unwrap_or(false)
}

fn is_release_prerelease(release: &GitHubRelease) -> bool {
    release.prerelease || is_pre_version_tag(&release.tag_name)
}

/// 同一ナンバリング（major.minor.patch）では pre 無し正式版を常に上位とする比較
/// 例: 0.5.1-pre < 0.5.1 / 0.5.0 < 0.5.1-pre < 0.5.1
fn compare_version_with_pre(
    a_ver: &Version,
    a_is_pre: bool,
    b_ver: &Version,
    b_is_pre: bool,
) -> Ordering {
    (a_ver.major, a_ver.minor, a_ver.patch, !a_is_pre)
        .cmp(&(b_ver.major, b_ver.minor, b_ver.patch, !b_is_pre))
        .then_with(|| a_ver.cmp(b_ver))
}

/// セマンティックバージョンを比較して latest > current か判定する（例: 0.5.1-pre < 0.5.1）
pub fn is_newer_version(current: &str, latest_tag: &str) -> bool {
    let cur_pre = is_pre_version_tag(current);
    let lat_pre = is_pre_version_tag(latest_tag);
    match (parse_version(current), parse_version(latest_tag)) {
        (Some(cv), Some(lv)) => {
            compare_version_with_pre(&lv, lat_pre, &cv, cur_pre) == Ordering::Greater
        }
        _ => false,
    }
}

fn build_update_info_from_release(
    current_version: &str,
    release: &GitHubRelease,
    has_update: bool,
    is_prerelease: bool,
) -> UpdateInfo {
    let latest_clean = release
        .tag_name
        .trim()
        .trim_start_matches('v')
        .trim_start_matches('V')
        .to_string();

    // pre 版も含め、ソフト内からの手動ダウンロード＆SHA-256 検証付き更新に利用するアセット情報を解決する
    // （pre 版の自動更新抑止および事前注意表示は is_prerelease フラグで制御する）
    let installer_asset = release
        .assets
        .iter()
        .find(|a| a.name.to_lowercase().ends_with(".msi"))
        .or_else(|| {
            release
                .assets
                .iter()
                .find(|a| a.name.to_lowercase().ends_with(".exe") && a.name.contains("Setup"))
        })
        .or_else(|| {
            release
                .assets
                .iter()
                .find(|a| a.name.to_lowercase().ends_with(".exe"))
        });

    let checksum_asset = release
        .assets
        .iter()
        .find(|a| a.name.to_uppercase().contains("SHA256"));

    let (installer_url, installer_name, checksum_url) = (
        installer_asset.map(|a| a.browser_download_url.clone()),
        installer_asset.map(|a| a.name.clone()),
        checksum_asset.map(|a| a.browser_download_url.clone()),
    );

    UpdateInfo {
        current_version: current_version.to_string(),
        latest_version: latest_clean,
        has_update,
        is_prerelease,
        release_name: release
            .name
            .clone()
            .filter(|n| !n.trim().is_empty())
            .unwrap_or_else(|| release.tag_name.clone()),
        release_notes: release.body.clone().unwrap_or_default(),
        published_at: release.published_at.clone().unwrap_or_default(),
        installer_url,
        installer_name,
        checksum_url,
        html_url: sanitize_release_html_url(&release.html_url),
    }
}

fn sanitize_release_html_url(raw: &str) -> String {
    let fallback = format!(
        "https://github.com/{}/{}/releases",
        GITHUB_REPO_OWNER, GITHUB_REPO_NAME
    );
    let trimmed = raw.trim();
    if trimmed.is_empty() || trimmed.chars().any(|c| c.is_control()) {
        return fallback;
    }
    let Ok(parsed) = url::Url::parse(trimmed) else {
        return fallback;
    };
    let expected_prefix = format!("/{}/{}/", GITHUB_REPO_OWNER, GITHUB_REPO_NAME);
    if parsed.scheme() == "https"
        && parsed.host_str().map(|h| h.eq_ignore_ascii_case("github.com")).unwrap_or(false)
        && parsed.port().is_none()
        && parsed.username().is_empty()
        && parsed.password().is_none()
        && parsed.path().starts_with(&expected_prefix)
    {
        parsed.to_string()
    } else {
        fallback
    }
}

fn empty_update_info(current_version: &str) -> UpdateInfo {
    UpdateInfo {
        current_version: current_version.to_string(),
        latest_version: current_version.to_string(),
        has_update: false,
        is_prerelease: false,
        release_name: format!("v{}", current_version),
        release_notes: extract_changelog_section(BUNDLED_CHANGELOG, current_version),
        published_at: String::new(),
        installer_url: None,
        installer_name: None,
        checksum_url: None,
        html_url: format!(
            "https://github.com/{}/{}/releases",
            GITHUB_REPO_OWNER, GITHUB_REPO_NAME
        ),
    }
}

/// 複数リリース一覧から最適な更新候補を選定する
/// - 同一ナンバリングに pre 無し正式版がある場合は必ず正式版が優先される（0.5.1-pre < 0.5.1）
/// - 現在より新しい正式版がある場合は自動更新可能な正式版を最優先する
/// - `include_prerelease` が true かつ新しい正式版がなく、新しい pre 版のみ存在する場合はアナウンス専用（is_prerelease = true）として返す
/// - `include_prerelease` が false の場合は pre 版を更新・アナウンス対象に含めない
fn select_update_from_releases(
    current_version: &str,
    releases: &[GitHubRelease],
    include_prerelease: bool,
) -> UpdateInfo {
    let cur_ver = parse_version(current_version);
    let cur_is_pre = is_pre_version_tag(current_version);

    let mut candidates: Vec<(&GitHubRelease, Version, bool)> = releases
        .iter()
        .filter(|r| !r.draft)
        .filter_map(|r| {
            let ver = parse_version(&r.tag_name)?;
            let is_pre = is_release_prerelease(r);
            Some((r, ver, is_pre))
        })
        .collect();

    if candidates.is_empty() {
        return empty_update_info(current_version);
    }

    // 高いバージョン順（同一ナンバリングは pre 無し正式版が上位）へ降順ソート
    candidates.sort_by(|(_, av, ap), (_, bv, bp)| compare_version_with_pre(bv, *bp, av, *ap));

    if let Some(ref cv) = cur_ver {
        // 1. 現在より新しい正式版（pre 無し）があれば最優先で自動更新対象とする
        if let Some((rel, _, _)) = candidates.iter().find(|(_, ver, is_pre)| {
            !*is_pre && compare_version_with_pre(ver, false, cv, cur_is_pre) == Ordering::Greater
        }) {
            return build_update_info_from_release(current_version, rel, true, false);
        }

        // 2. 設定が ON の場合のみ、新しい正式版がなく現在より新しい pre 版があればアナウンス専用として通知する
        if include_prerelease {
            if let Some((rel, _, _)) = candidates.iter().find(|(_, ver, is_pre)| {
                *is_pre && compare_version_with_pre(ver, true, cv, cur_is_pre) == Ordering::Greater
            }) {
                return build_update_info_from_release(current_version, rel, true, true);
            }
        }
    }

    // 3. 更新なし（正式版が存在すればそれを最新情報として返し、pre 版のみかつ設定 OFF なら現在版情報を返す）
    if let Some((best_rel, _, _)) = candidates.iter().find(|(_, _, is_pre)| !*is_pre) {
        return build_update_info_from_release(current_version, best_rel, false, false);
    }
    if include_prerelease {
        let (best_rel, _, best_is_pre) = candidates[0];
        return build_update_info_from_release(current_version, best_rel, false, best_is_pre);
    }
    empty_update_info(current_version)
}

/// GitHub Releases のリリース一覧を確認し、正式版優先・pre 版アナウンス専用ルールで判定する
pub async fn check_for_updates(include_prerelease: bool) -> Result<UpdateInfo> {
    let url = format!(
        "https://api.github.com/repos/{}/{}/releases?per_page=30",
        GITHUB_REPO_OWNER, GITHUB_REPO_NAME
    );
    let client = github_client(15)?;
    let resp = client
        .get(&url)
        .header("Accept", "application/vnd.github+json")
        .send()
        .await
        .context("GitHub Releases API への接続に失敗しました")?;

    // リリースがまだ存在しない場合（初回公開前）
    if resp.status().as_u16() == 404 {
        return Ok(select_update_from_releases(
            CURRENT_APP_VERSION,
            &[],
            include_prerelease,
        ));
    }

    if !resp.status().is_success() {
        let status = resp.status();
        let body = resp.text().await.unwrap_or_default();
        return Err(anyhow!(
            "アップデート確認に失敗しました (HTTP {}): {}",
            status,
            body
        ));
    }

    let releases: Vec<GitHubRelease> = resp.json().await?;
    Ok(select_update_from_releases(
        CURRENT_APP_VERSION,
        &releases,
        include_prerelease,
    ))
}

/// アップデート配布元 URL が公式リポジトリの安全な HTTPS URL かを厳格検証する
/// - `allow_cdn == false`: 初期 URL。自リポジトリ (`github.com/{OWNER}/{REPO}/releases/download/...`) のみ許可
/// - `allow_cdn == true`: リダイレクト先。自リポジトリに加え GitHub Releases CDN の完全ホスト一致のみ許可
fn validate_trusted_release_url(raw: &str, allow_cdn: bool) -> Result<url::Url> {
    let trimmed = raw.trim();
    if trimmed.is_empty() || trimmed.chars().any(|c| c.is_control()) {
        return Err(anyhow!("アップデート URL の形式が不正です"));
    }
    let parsed = url::Url::parse(trimmed).context("アップデート URL の形式が不正です")?;
    if parsed.scheme() != "https" {
        return Err(anyhow!("アップデート取得は HTTPS 通信のみ許可されています"));
    }
    if parsed.port().is_some() || !parsed.username().is_empty() || parsed.password().is_some() {
        return Err(anyhow!("アップデート URL に不正なポートまたは認証情報が含まれています"));
    }
    let host = parsed
        .host_str()
        .unwrap_or("")
        .to_ascii_lowercase();

    let repo_download_prefix = format!(
        "/{}/{}/releases/download/",
        GITHUB_REPO_OWNER, GITHUB_REPO_NAME
    );
    let is_official_repo_download =
        host == "github.com" && parsed.path().starts_with(&repo_download_prefix);
    let is_official_release_cdn = allow_cdn
        && matches!(
            host.as_str(),
            "objects.githubusercontent.com" | "release-assets.githubusercontent.com"
        );

    if !is_official_repo_download && !is_official_release_cdn {
        return Err(anyhow!(
            "信頼された公式リリース配布元以外のアップデート URL は許可されていません: {}",
            host
        ));
    }
    Ok(parsed)
}

/// インストーラーファイル名を ASCII 安全文字種と `.msi`/`.exe` 拡張子に厳格制限する
fn validate_installer_filename(raw: &str) -> Result<String> {
    let name = raw.trim();
    if name.len() < 5 || name.len() > 128 {
        return Err(anyhow!("インストーラーファイル名の長さが不正です"));
    }
    if name.starts_with('.') || name.starts_with('-') || name.ends_with('.') || name.contains("..") {
        return Err(anyhow!("インストーラーファイル名に不正な文字が含まれています"));
    }
    if !name
        .bytes()
        .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'-'))
    {
        return Err(anyhow!(
            "インストーラーファイル名に使用できない文字が含まれています: {}",
            name
        ));
    }
    let lower = name.to_ascii_lowercase();
    if !(lower.ends_with(".msi") || lower.ends_with(".exe")) {
        return Err(anyhow!(
            "インストーラーファイルは .msi または .exe のみ許可されています: {}",
            name
        ));
    }
    Ok(name.to_string())
}

fn sha256_file_sync(path: &Path) -> Result<String> {
    let mut f = std::fs::File::open(path)?;
    let mut hasher = Sha256::new();
    let mut buf = [0u8; 64 * 1024];
    loop {
        let n = f.read(&mut buf)?;
        if n == 0 {
            break;
        }
        hasher.update(&buf[..n]);
    }
    Ok(format!("{:x}", hasher.finalize()))
}

/// インストーラーをダウンロードし、必須の SHA-256 チェックサムを厳格（Fail-Closed）に検証する
pub async fn download_installer(
    installer_url: &str,
    installer_name: &str,
    checksum_url: Option<&str>,
    mut on_progress: impl FnMut(UpdateDownloadProgress),
) -> Result<String> {
    let validated_installer_url = validate_trusted_release_url(installer_url, false)?;
    let cs_raw = checksum_url
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .ok_or_else(|| {
            anyhow!(
                "このリリースには SHA-256 チェックサムが含まれていないため、安全のため自動ダウンロードを中止しました"
            )
        })?;
    let validated_checksum_url = validate_trusted_release_url(cs_raw, false)?;
    let safe_name = validate_installer_filename(installer_name)?;

    // 予測不能なランダム一時ディレクトリへ保存し、固定パスへの事前配置ハイジャックを防止
    let temp_dir = std::env::temp_dir().join(format!("StosupUpdate-{}", uuid::Uuid::new_v4()));
    tokio::fs::create_dir_all(&temp_dir).await?;
    let dest_path = temp_dir.join(&safe_name);

    let client = reqwest::Client::builder()
        .https_only(true)
        .user_agent(format!("Stosup/{}", CURRENT_APP_VERSION))
        .timeout(Duration::from_secs(300))
        .redirect(reqwest::redirect::Policy::custom(|attempt| {
            if attempt.previous().len() >= 10 {
                return attempt.error("リダイレクト回数が上限を超えました");
            }
            if validate_trusted_release_url(attempt.url().as_str(), true).is_err() {
                return attempt.error("信頼された配布元以外へのリダイレクトを拒否しました");
            }
            attempt.follow()
        }))
        .build()
        .context("HTTPクライアントの作成に失敗しました")?;
    let resp = client
        .get(validated_installer_url)
        .send()
        .await
        .context("インストーラーのダウンロード開始に失敗しました")?;
    if !resp.status().is_success() {
        let _ = tokio::fs::remove_dir_all(&temp_dir).await;
        return Err(anyhow!(
            "インストーラーのダウンロードに失敗しました (HTTP {})",
            resp.status()
        ));
    }

    let total_bytes = resp.content_length();
    if let Some(len) = total_bytes {
        if len > MAX_INSTALLER_DOWNLOAD_BYTES {
            let _ = tokio::fs::remove_dir_all(&temp_dir).await;
            return Err(anyhow!(
                "インストーラーのサイズが上限（{} MB）を超えています",
                MAX_INSTALLER_DOWNLOAD_BYTES / (1024 * 1024)
            ));
        }
    }

    let mut file = tokio::fs::File::create(&dest_path).await?;
    let mut stream = resp.bytes_stream();
    let mut hasher = Sha256::new();
    let mut downloaded: u64 = 0;

    on_progress(UpdateDownloadProgress {
        downloaded_bytes: 0,
        total_bytes,
        status: "downloading".to_string(),
        file_path: None,
        error: None,
    });

    while let Some(chunk) = stream.next().await {
        let chunk = match chunk {
            Ok(c) => c,
            Err(e) => {
                drop(file);
                let _ = tokio::fs::remove_dir_all(&temp_dir).await;
                return Err(e).context("ダウンロード中に通信が中断されました");
            }
        };
        downloaded = downloaded.saturating_add(chunk.len() as u64);
        if downloaded > MAX_INSTALLER_DOWNLOAD_BYTES {
            drop(file);
            let _ = tokio::fs::remove_dir_all(&temp_dir).await;
            return Err(anyhow!(
                "インストーラーのサイズが上限（{} MB）を超えたため中止しました",
                MAX_INSTALLER_DOWNLOAD_BYTES / (1024 * 1024)
            ));
        }
        hasher.update(&chunk);
        file.write_all(&chunk).await?;
        on_progress(UpdateDownloadProgress {
            downloaded_bytes: downloaded,
            total_bytes,
            status: "downloading".to_string(),
            file_path: None,
            error: None,
        });
    }
    file.flush().await?;
    drop(file);

    // SHA-256 チェックサム検証（Fail-Closed 必須）
    on_progress(UpdateDownloadProgress {
        downloaded_bytes: downloaded,
        total_bytes,
        status: "verifying".to_string(),
        file_path: None,
        error: None,
    });

    let actual_hash = format!("{:x}", hasher.finalize());
    let cs_resp = match client.get(validated_checksum_url).send().await {
        Ok(r) if r.status().is_success() => r,
        Ok(r) => {
            let _ = tokio::fs::remove_dir_all(&temp_dir).await;
            return Err(anyhow!(
                "SHA-256 チェックサムファイルの取得に失敗しました (HTTP {})",
                r.status()
            ));
        }
        Err(e) => {
            let _ = tokio::fs::remove_dir_all(&temp_dir).await;
            return Err(anyhow!(
                "SHA-256 チェックサムファイルの取得に失敗しました: {}",
                e
            ));
        }
    };
    let mut cs_bytes = Vec::new();
    let mut cs_stream = cs_resp.bytes_stream();
    while let Some(chunk) = cs_stream.next().await {
        let chunk = match chunk {
            Ok(c) => c,
            Err(e) => {
                let _ = tokio::fs::remove_dir_all(&temp_dir).await;
                return Err(anyhow!(
                    "SHA-256 チェックサムファイルの読み取りに失敗しました: {}",
                    e
                ));
            }
        };
        if cs_bytes.len().saturating_add(chunk.len()) > MAX_CHECKSUM_BYTES {
            let _ = tokio::fs::remove_dir_all(&temp_dir).await;
            return Err(anyhow!("SHA-256 チェックサムファイルが上限サイズを超えています"));
        }
        cs_bytes.extend_from_slice(&chunk);
    }
    let cs_text = match String::from_utf8(cs_bytes) {
        Ok(t) => t,
        Err(e) => {
            let _ = tokio::fs::remove_dir_all(&temp_dir).await;
            return Err(anyhow!(
                "SHA-256 チェックサムファイルが有効な UTF-8 ではありません: {}",
                e
            ));
        }
    };
    let Some(expected_hash) = parse_sha256_for_file(&cs_text, &safe_name) else {
        let _ = tokio::fs::remove_dir_all(&temp_dir).await;
        return Err(anyhow!(
            "SHA-256 チェックサム一覧に対象ファイル ({}) が見つかりませんでした",
            safe_name
        ));
    };
    if expected_hash.len() != 64 || !expected_hash.bytes().all(|b| b.is_ascii_hexdigit()) {
        let _ = tokio::fs::remove_dir_all(&temp_dir).await;
        return Err(anyhow!("SHA-256 チェックサム形式が不正です"));
    }
    if !actual_hash.eq_ignore_ascii_case(&expected_hash) {
        let _ = tokio::fs::remove_dir_all(&temp_dir).await;
        return Err(anyhow!(
            "インストーラーの SHA-256 検証に失敗しました（ファイルが破損している可能性があります）"
        ));
    }

    let canon_dest = std::fs::canonicalize(&dest_path).unwrap_or_else(|_| dest_path.clone());
    if let Ok(mut reg) = VERIFIED_INSTALLERS.lock() {
        if reg.len() > 16 {
            reg.clear();
        }
        reg.insert(canon_dest.clone(), actual_hash);
    }

    let path_str = canon_dest.to_string_lossy().to_string();
    on_progress(UpdateDownloadProgress {
        downloaded_bytes: downloaded,
        total_bytes,
        status: "ready".to_string(),
        file_path: Some(path_str.clone()),
        error: None,
    });

    Ok(path_str)
}

/// ダウンロード＋SHA-256 検証済みの Windows インストーラー（.msi / .exe）のみを起動する
pub fn launch_installer(installer_path: &str, silent: bool) -> Result<()> {
    let path = PathBuf::from(installer_path);
    if !path.is_file() {
        return Err(anyhow!(
            "インストーラーファイルが見つかりません: {}",
            installer_path
        ));
    }
    let canon_path = std::fs::canonicalize(&path)
        .context("インストーラーパスの正規化に失敗しました")?;

    // 1. 事前に download_installer で SHA-256 検証・登録済みのパスのみ起動を許可
    let expected_hash = VERIFIED_INSTALLERS
        .lock()
        .ok()
        .and_then(|reg| reg.get(&canon_path).cloned())
        .ok_or_else(|| {
            anyhow!("セキュリティ保護のため、Stosup により検証されていないインストーラーは起動できません")
        })?;

    // 2. 起動直前に SHA-256 を再計算して TOCTOU 差し替えを検知
    let current_hash = sha256_file_sync(&canon_path)
        .context("インストーラーの最終整合性検証に失敗しました")?;
    if !current_hash.eq_ignore_ascii_case(&expected_hash) {
        return Err(anyhow!(
            "インストーラーの最終 SHA-256 検証に失敗しました（ダウンロード後に変更された可能性があります）"
        ));
    }

    let ext = canon_path
        .extension()
        .and_then(|e| e.to_str())
        .map(|e| e.to_ascii_lowercase())
        .unwrap_or_default();
    if ext != "msi" && ext != "exe" {
        return Err(anyhow!("許可されていないインストーラー拡張子です"));
    }

    let is_msi = ext == "msi";

    if is_msi {
        if silent {
            // 動的文字列補間を一切行わない固定 PowerShell スクリプト＋環境変数渡しでインジェクションを構造的に根絶
            use base64::Engine as _;
            const FIXED_PS_SCRIPT: &str = "\
$ErrorActionPreference = 'SilentlyContinue'\n\
Start-Sleep -Seconds 2\n\
$msi = $env:STOSUP_MSI_PATH\n\
$cur = $env:STOSUP_CURRENT_EXE\n\
if (-not $msi -or -not (Test-Path -LiteralPath $msi)) { exit 1 }\n\
$msiexec = Join-Path $env:SystemRoot 'System32\\msiexec.exe'\n\
$p = Start-Process -FilePath $msiexec -ArgumentList @('/i', $msi, '/qn', '/norestart') -Wait -PassThru\n\
$fallback = Join-Path $env:LOCALAPPDATA 'Stosup\\stosup.exe'\n\
if ($cur -and (Test-Path -LiteralPath $cur)) {\n\
  Start-Process -FilePath $cur -ArgumentList @('--after-update')\n\
} elseif (Test-Path -LiteralPath $fallback) {\n\
  Start-Process -FilePath $fallback -ArgumentList @('--after-update')\n\
}\n";
            let utf16_bytes: Vec<u8> = FIXED_PS_SCRIPT
                .encode_utf16()
                .flat_map(|u| u.to_le_bytes())
                .collect();
            let encoded = base64::engine::general_purpose::STANDARD.encode(utf16_bytes);

            let current_exe = std::env::current_exe().unwrap_or_default();
            #[cfg(target_os = "windows")]
            let ps_exe = crate::secret_store::windows_system32_exe(
                "WindowsPowerShell\\v1.0\\powershell.exe",
            );
            #[cfg(not(target_os = "windows"))]
            let ps_exe = PathBuf::from("powershell.exe");

            let mut cmd = std::process::Command::new(ps_exe);
            cmd.env("STOSUP_MSI_PATH", &canon_path)
                .env("STOSUP_CURRENT_EXE", &current_exe)
                .args([
                    "-NoProfile",
                    "-NonInteractive",
                    "-WindowStyle",
                    "Hidden",
                    "-ExecutionPolicy",
                    "Bypass",
                    "-EncodedCommand",
                    &encoded,
                ]);
            #[cfg(target_os = "windows")]
            {
                use std::os::windows::process::CommandExt;
                const CREATE_NO_WINDOW: u32 = 0x08000000;
                cmd.creation_flags(CREATE_NO_WINDOW);
            }
            cmd.spawn()
                .context("MSI 自動アップデートの起動に失敗しました")?;
        } else {
            #[cfg(target_os = "windows")]
            let msiexec_exe = crate::secret_store::windows_system32_exe("msiexec.exe");
            #[cfg(not(target_os = "windows"))]
            let msiexec_exe = PathBuf::from("msiexec");
            std::process::Command::new(msiexec_exe)
                .arg("/i")
                .arg(&canon_path)
                .spawn()
                .context("MSI インストーラーの起動に失敗しました")?;
        }
        return Ok(());
    }

    let mut cmd = std::process::Command::new(&canon_path);
    if silent {
        cmd.args(["/SILENT", "/CLOSEAPPLICATIONS", "/AUTOUPDATE"]);
    }
    cmd.spawn()
        .context("インストーラーの起動に失敗しました")?;
    Ok(())
}

/// 起動時のリリースノート表示要否と内容を取得する
pub async fn get_startup_release_notes(
    db_last_version: Option<String>,
    launched_after_update: bool,
) -> ReleaseNotesInfo {
    let current = CURRENT_APP_VERSION.to_string();
    let should_show = launched_after_update
        || match &db_last_version {
            Some(prev) => prev != &current,
            None => false,
        };

    let markdown_body = fetch_release_notes_body(&current).await;

    ReleaseNotesInfo {
        version: current.clone(),
        should_show_on_startup: should_show,
        title: format!("Stosup v{} アップデート内容", current),
        markdown_body,
        previous_version: db_last_version,
    }
}

/// 現在バージョンのリリースノートを常に取得する（設定画面から手動閲覧用）
pub async fn get_current_release_notes(db_last_version: Option<String>) -> ReleaseNotesInfo {
    let current = CURRENT_APP_VERSION.to_string();
    let markdown_body = fetch_release_notes_body(&current).await;
    ReleaseNotesInfo {
        version: current.clone(),
        should_show_on_startup: false,
        title: format!("Stosup v{} リリースノート", current),
        markdown_body,
        previous_version: db_last_version,
    }
}

pub fn record_last_launched_version(db: &Database) -> Result<()> {
    db.set_setting("last_launched_version", CURRENT_APP_VERSION)
}

async fn fetch_release_notes_body(version: &str) -> String {
    // まず GitHub Releases API から該当タグのリリース本文を取得（タイムアウト短め）
    let tag_url = format!(
        "https://api.github.com/repos/{}/{}/releases/tags/v{}",
        GITHUB_REPO_OWNER, GITHUB_REPO_NAME, version
    );
    if let Ok(client) = github_client(4) {
        if let Ok(resp) = client
            .get(&tag_url)
            .header("Accept", "application/vnd.github+json")
            .send()
            .await
        {
            if resp.status().is_success() {
                if let Ok(rel) = resp.json::<GitHubRelease>().await {
                    if let Some(body) = rel.body {
                        if !body.trim().is_empty() {
                            return body;
                        }
                    }
                }
            }
        }
    }

    // オフラインまたは未公開時は同梱 CHANGELOG.md から該当バージョンを抽出
    extract_changelog_section(BUNDLED_CHANGELOG, version)
}

/// CHANGELOG.md から指定バージョン (`## [X.Y.Z]`) のセクション本文を抽出する
pub fn extract_changelog_section(changelog: &str, version: &str) -> String {
    let target = format!("## [{}]", version.trim().trim_start_matches('v'));
    let mut collecting = false;
    let mut lines = Vec::new();

    for line in changelog.lines() {
        let trimmed = line.trim();
        if trimmed.starts_with("## [") {
            if collecting {
                break;
            }
            if trimmed.starts_with(&target) {
                collecting = true;
                continue;
            }
        } else if collecting {
            lines.push(line);
        }
    }

    let extracted = lines.join("\n").trim().to_string();
    if extracted.is_empty() {
        format!("バージョン v{} へのアップデートが適用されました。", version)
    } else {
        extracted
    }
}

fn parse_sha256_for_file(checksum_content: &str, file_name: &str) -> Option<String> {
    for line in checksum_content.lines() {
        let parts: Vec<&str> = line.split_whitespace().collect();
        if parts.len() >= 2 {
            let name = parts[1].trim_start_matches('*');
            if name.eq_ignore_ascii_case(file_name) {
                return Some(parts[0].to_string());
            }
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    fn mock_release(tag: &str, prerelease: bool, draft: bool) -> GitHubRelease {
        GitHubRelease {
            tag_name: tag.to_string(),
            name: Some(format!("Stosup {}", tag)),
            body: Some(format!("Notes for {}", tag)),
            published_at: Some("2026-11-28T00:00:00Z".to_string()),
            html_url: format!("https://github.com/tako-kun1/stosup/releases/tag/{}", tag),
            draft,
            prerelease,
            assets: vec![GitHubAsset {
                name: format!("Stosup-{}-x64.msi", tag),
                browser_download_url: format!(
                    "https://github.com/tako-kun1/stosup/releases/download/{}/Stosup-{}-x64.msi",
                    tag, tag
                ),
            }],
        }
    }

    #[test]
    fn test_semver_comparison() {
        assert!(is_newer_version("0.1.0", "v0.1.1"));
        assert!(is_newer_version("0.1.0", "0.2.0"));
        assert!(is_newer_version("0.9.9", "v1.0.0"));
        assert!(!is_newer_version("0.1.0", "v0.1.0"));
        assert!(!is_newer_version("1.0.0", "v0.9.9"));

        // pre バージョン比較: 0.5.0 < 0.5.1-pre < 0.5.1
        assert!(is_newer_version("0.5.0", "v0.5.1-pre"));
        assert!(is_newer_version("0.5.1-pre", "v0.5.1"));
        assert!(!is_newer_version("0.5.1", "v0.5.1-pre"));
        assert!(is_newer_version("0.5.1-pre.1", "v0.5.1-pre.2"));
        assert!(is_newer_version("0.5.1pre", "v0.5.1"));
        assert!(!is_newer_version("0.5.1", "v0.5.1pre"));
        assert!(is_pre_version_tag("v0.5.1-pre"));
        assert!(is_pre_version_tag("0.5.1pre1"));
        assert!(is_pre_version_tag("0.6.0-pre01"));
        assert!(is_pre_version_tag("v0.6.0-pre01"));
        assert!(!is_pre_version_tag("v0.5.1"));
        assert!(is_newer_version("0.5.1", "v0.6.0-pre01"));
        assert!(is_newer_version("0.6.0-pre01", "v0.6.0-pre02"));
        assert!(is_newer_version("0.6.0-pre01", "v0.6.0"));
        assert!(!is_newer_version("0.6.0", "v0.6.0-pre01"));
    }

    #[test]
    fn test_pre_release_is_announcement_only_when_enabled_and_hidden_when_disabled() {
        let releases = vec![
            mock_release("v0.5.1-pre", true, false),
            mock_release("v0.5.0", false, false),
        ];
        // デフォルト（OFF）では pre 版を通知対象に含めない
        let info_disabled = select_update_from_releases("0.5.0", &releases, false);
        assert!(!info_disabled.has_update);
        assert!(!info_disabled.is_prerelease);
        assert_eq!(info_disabled.latest_version, "0.5.0");

        // ON にした場合のみ先行版として通知し、ソフト内から手動ダウンロード更新できるアセット情報も渡す
        let info_enabled = select_update_from_releases("0.5.0", &releases, true);
        assert!(info_enabled.has_update);
        assert!(info_enabled.is_prerelease);
        assert_eq!(info_enabled.latest_version, "0.5.1-pre");
        assert!(info_enabled.installer_url.is_some());
        assert!(info_enabled.installer_name.is_some());

        // pre 版しかリリースされていない状態で OFF の場合は現在版で更新なしを返す
        let only_pre = vec![mock_release("v0.5.1-pre", true, false)];
        let only_pre_off = select_update_from_releases("0.5.0", &only_pre, false);
        assert!(!only_pre_off.has_update);
        assert!(!only_pre_off.is_prerelease);
        assert_eq!(only_pre_off.latest_version, "0.5.0");
    }

    #[test]
    fn test_stable_prioritized_over_same_number_pre() {
        // GitHub 上で prerelease フラグが付いていない 0.5.1-pre が混在しても 0.5.1 を優先する
        let releases = vec![
            mock_release("v0.5.1-pre", false, false),
            mock_release("v0.5.1", false, false),
            mock_release("v0.5.0", false, false),
        ];
        let info = select_update_from_releases("0.5.0", &releases, true);
        assert!(info.has_update);
        assert!(!info.is_prerelease);
        assert_eq!(info.latest_version, "0.5.1");
        assert!(info.installer_url.is_some());

        // 0.5.1-pre 利用中にも同一ナンバリングの正式版 0.5.1 が優先利用される（pre 通知 OFF でも正式版は案内する）
        let from_pre = select_update_from_releases("0.5.1-pre", &releases, false);
        assert!(from_pre.has_update);
        assert!(!from_pre.is_prerelease);
        assert_eq!(from_pre.latest_version, "0.5.1");
        assert!(from_pre.installer_url.is_some());

        // すでに 0.5.1 なら 0.5.1-pre は更新扱いにならない
        let from_stable = select_update_from_releases("0.5.1", &releases, true);
        assert!(!from_stable.has_update);
    }

    #[test]
    fn test_stable_update_prioritized_over_newer_pre_and_ignores_drafts() {
        let releases = vec![
            mock_release("v0.6.0", false, true), // draft は無視
            mock_release("v0.5.2-pre", true, false),
            mock_release("v0.5.1", false, false),
            mock_release("v0.5.0", false, false),
        ];
        // 0.5.0 からはまず自動更新可能な正式版 0.5.1 が優先される
        let from_050 = select_update_from_releases("0.5.0", &releases, true);
        assert!(from_050.has_update);
        assert!(!from_050.is_prerelease);
        assert_eq!(from_050.latest_version, "0.5.1");

        // 0.5.1 へ上げた後、pre 通知 OFF なら 0.5.2-pre は通知しない
        let from_051_off = select_update_from_releases("0.5.1", &releases, false);
        assert!(!from_051_off.has_update);
        assert!(!from_051_off.is_prerelease);
        assert_eq!(from_051_off.latest_version, "0.5.1");

        // 0.5.1 へ上げた後、pre 通知 ON なら 0.5.2-pre が先行版として通知され手動更新用 URL も取得できる
        let from_051 = select_update_from_releases("0.5.1", &releases, true);
        assert!(from_051.has_update);
        assert!(from_051.is_prerelease);
        assert_eq!(from_051.latest_version, "0.5.2-pre");
        assert!(from_051.installer_url.is_some());
    }

    #[test]
    fn test_extract_changelog_section() {
        let md = "\
# 更新履歴

## [0.2.0] - 2026-12-01

### 新機能
- Twitch対応

## [0.1.0] - 2026-11-25

### 新機能
- 初回リリース
";
        let s02 = extract_changelog_section(md, "0.2.0");
        assert!(s02.contains("Twitch対応"));
        assert!(!s02.contains("初回リリース"));

        let s01 = extract_changelog_section(md, "0.1.0");
        assert!(s01.contains("初回リリース"));
        assert!(!s01.contains("Twitch対応"));
    }

    #[test]
    fn test_parse_sha256_file() {
        let txt = "aabbcc112233  Stosup-v0.3.0-x64.msi\n9988776655 *other.zip\n";
        assert_eq!(
            parse_sha256_for_file(txt, "Stosup-v0.3.0-x64.msi").as_deref(),
            Some("aabbcc112233")
        );
        assert_eq!(
            parse_sha256_for_file(txt, "other.zip").as_deref(),
            Some("9988776655")
        );
    }

    #[tokio::test]
    async fn test_updater_url_filename_checksum_and_launch_hardening() {
        // 初期 URL は自リポジトリの releases/download のみ許可
        assert!(validate_trusted_release_url(
            "https://github.com/tako-kun1/stosup/releases/download/v0.6.2/Stosup-v0.6.2-x64.msi",
            false
        )
        .is_ok());
        // 他リポジトリ・raw.githubusercontent.com・HTTP は拒否
        assert!(validate_trusted_release_url(
            "https://github.com/attacker/evil/releases/download/v1.0.0/Stosup.msi",
            false
        )
        .is_err());
        assert!(validate_trusted_release_url(
            "https://raw.githubusercontent.com/attacker/evil/main/Stosup.msi",
            true
        )
        .is_err());
        assert!(validate_trusted_release_url(
            "http://github.com/tako-kun1/stosup/releases/download/v0.6.2/Stosup.msi",
            false
        )
        .is_err());
        // 公式 CDN はリダイレクト先 (allow_cdn=true) のみ許可
        assert!(validate_trusted_release_url(
            "https://objects.githubusercontent.com/github-production-release-asset/123",
            false
        )
        .is_err());
        assert!(validate_trusted_release_url(
            "https://objects.githubusercontent.com/github-production-release-asset/123",
            true
        )
        .is_ok());

        // ファイル名検証（Unicode 引用符・パストラバーサル・非インストーラー拡張子を拒否）
        assert!(validate_installer_filename("Stosup-v0.6.2-x64.msi").is_ok());
        assert!(validate_installer_filename("Stosup\u{2019};calc.msi").is_err());
        assert!(validate_installer_filename("evil.ps1").is_err());
        assert!(validate_installer_filename("../Stosup.msi").is_err());

        // checksum_url 欠如時は Fail-Closed で即エラー
        let no_cs = download_installer(
            "https://github.com/tako-kun1/stosup/releases/download/v0.6.2/Stosup-v0.6.2-x64.msi",
            "Stosup-v0.6.2-x64.msi",
            None,
            |_| {},
        )
        .await;
        assert!(no_cs.is_err());

        // VERIFIED_INSTALLERS 未登録の任意ファイルは launch_installer で起動拒否
        let tmp = tempfile::tempdir().unwrap();
        let fake = tmp.path().join("fake.msi");
        std::fs::write(&fake, b"not-verified").unwrap();
        let launch_err = launch_installer(fake.to_str().unwrap(), true).unwrap_err();
        assert!(
            launch_err.to_string().contains("検証されていない"),
            "未検証インストーラー起動が拒否されること: {}",
            launch_err
        );
    }
}
