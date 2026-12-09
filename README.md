<div align="center">

<img src="./docs/images/app-icon.png" alt="Stosup アイコン" width="76" height="76" />

# Stosup

**配信の裏方を、ひとつの卓に。Windows 向け配信者補助ソフトウェア**

[![Latest Release](https://img.shields.io/github/v/release/tako-kun1/stosup?label=Latest&color=2563eb&style=flat-square)](https://github.com/tako-kun1/stosup/releases/latest)
[![Platform](https://img.shields.io/badge/Platform-Windows%2010%20%2F%2011%20(64bit)-0f172a?style=flat-square)](https://github.com/tako-kun1/stosup/releases/latest)
[![Live](https://img.shields.io/badge/Streaming-YouTube%20%7C%20Twitch%20%7C%20NicoLive%20%7C%20TwitCasting-e11d48?style=flat-square)](#かんたんな使い方)
[![License](https://img.shields.io/badge/License-Custom%20EULA-475569?style=flat-square)](./License.md)

[ダウンロード（MSI）](https://github.com/tako-kun1/stosup/releases/latest) ・
[実画面ギャラリー](#実画面ギャラリー) ・
[OBS オーバーレイ](#obs-studio-配信画面オーバーレイ) ・
[スマホ連携](#ポケットスイッチャースマホタブレット操作) ・
[演出 MOD（.smod）](#演出-mod-拡張smod--zip) ・
[使い方](#かんたんな使い方)

<br />

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="./docs/images/app-comments-dark.png" />
  <source media="(prefers-color-scheme: light)" srcset="./docs/images/app-comments-light.png" />
  <img src="./docs/images/app-comments-dark.png" alt="Stosup トークモニター実画面" width="920" />
</picture>

*Stosup トークモニター（YouTube メンバースタンプ表示・初見検知・名前メモ・色分け強調・NG ワード防御・OBS 連携までを 1 画面に集約）*

</div>

---

**Stosup** は、YouTube Live・Twitch・ニコニコ生放送・ツイキャスのライブ配信をもっと楽しく・スムーズに運営するための Windows 向け配信者補助ソフトウェアです。
最大 6 配信の同時接続コメント管理、14 種類の OBS Studio 用オーバーレイ、コード入力なしの見た目エディタ、オンエアデッキ＆ステージ企画、OBS 自動連携、スマホリモコン、配信後の振り返りレポート、ユーザー作成の演出 MOD（`.smod`）までを 1 つのアプリで完結できます。

> **対応プラットフォーム**: **YouTube Live**（ログイン不要 InnerTube / OAuth 2.0 投稿対応）、**Twitch**（ログイン不要 IRC・公式エモート／Bits／サブスク対応）、**ニコニコ生放送**（ログイン不要・ギフト／ニコニ広告対応）、**ツイキャス**（ログイン不要／公式 API v2 投稿対応）に対応し、最大 6 配信の同時接続や自チャンネル登録による他配信の閲覧専用モードも利用できます。

---

## 実画面ギャラリー

### ライト / ダークモード ＆ GUI デザイン編集

<table>
  <tr>
    <td width="50%" valign="top">
      <img src="./docs/images/app-comments-light.png" alt="トークモニター（ライトモード）" />
      <br />
      <strong>トークモニター（ライト / ダーク切替対応）</strong><br />
      配信 URL やチャンネル <code>@ハンドル</code> からライブ枠を自動検出。本文・名前・メモの即時検索、7 種フィルタ、3 段階の NG ワード防御、名前メモ編集、ワンクリックのスポットテロップ表示に対応します。
    </td>
    <td width="50%" valign="top">
      <img src="./docs/images/app-overlay-studio.png" alt="オーバーレイスタジオ（GUI スタイルエディタ）" />
      <br />
      <strong>オーバーレイスタジオ（CSS 不要の見た目調整）</strong><br />
      文字サイズ・2 色グラデーション・袋文字・テキストエッジ発光・カード透明度・登場アニメーションをスライダーで編集。本番に干渉しない専用プレビュー環境、OBS 接続数バッジ、スタイル JSON の共有にも対応します。
    </td>
  </tr>
  <tr>
    <td width="50%" valign="top">
      <img src="./docs/images/app-superchat.png" alt="エールボックス（スパチャ・メンバー管理）" />
      <br />
      <strong>エールボックス（スパチャ・メンバーお礼管理）</strong><br />
      スーパーチャット・ステッカー・メンバー加入を未読フィルタと「お礼済みチェック」で管理。1 クリックで OBS のスポットテロップへ大きく表示できます。
    </td>
    <td width="50%" valign="top">
      <img src="./docs/images/app-poll.png" alt="ライブアンケート（リアルタイム投票）" />
      <br />
      <strong>ライブアンケート（リアルタイム集計）</strong><br />
      視聴者がコメントで番号やキーワードを打つだけで 1 アカウント 1 票を自動集計。投票変更の可否や BAN ユーザー除外もスイッチ 1 つで設定できます。
    </td>
  </tr>
  <tr>
    <td width="50%" valign="top">
      <img src="./docs/images/app-automation.png" alt="連携・オートメーション（OBS WebSocket / ホットキー / Stream Deck）" />
      <br />
      <strong>連携・オートメーション（OBS WS / ホットキー / Stream Deck）</strong><br />
      スパチャや抽選当選に合わせた OBS シーン／ソース自動切替（自動復帰タイマー付き）、配信開始時リセット、ゲーム中も効くグローバルホットキー、Stream Deck 向けローカル HTTP トリガーに対応します。
    </td>
    <td width="50%" valign="top">
      <img src="./docs/images/app-report.png" alt="オンエアレポート（盛り上がりグラフ・ピーク TOP 5）" />
      <br />
      <strong>オンエアレポート（配信後の振り返り ＆ 切り抜き支援）</strong><br />
      1 分刻みの盛り上がり推移グラフ、ピーク TOP 5 のタイムスタンプと代表コメント、頻出ワード TOP 15 を自動集計。Excel 互換 CSV / JSON で書き出せます。
    </td>
  </tr>
</table>

---

## OBS Studio 配信画面オーバーレイ

OBS の「ブラウザ」ソースにローカル URL を貼るだけで、背景透過の配信画面パーツを利用できます。全 9 種類のパーツすべてで **6 種類のスタジオプリセット** と **GUI スタイルエディタ** を利用できます。

### 6 系統スタジオプリセット（代表例）

<table>
  <tr>
    <td width="50%" valign="top">
      <img src="./docs/images/overlay-theme-edge-glow.png" alt="エッジ・グロウ" />
      <br />
      <strong>エッジ・グロウ</strong> — 暗いゲーム画面でも文字の輪郭がくっきり発光して読みやすい標準高視認デザイン
    </td>
    <td width="50%" valign="top">
      <img src="./docs/images/overlay-theme-broadcast.png" alt="オンエア・テロップ" />
      <br />
      <strong>オンエア・テロップ</strong> — 情報番組のテロップを参考にした、ジャンルを問わず馴染む定番スタイル
    </td>
  </tr>
  <tr>
    <td width="50%" valign="top">
      <img src="./docs/images/overlay-theme-editorial.png" alt="クリーン・マガジン" />
      <br />
      <strong>クリーン・マガジン</strong> — やわらかい紙色と細い罫線でまとめた雑談・お絵描き・ラジオ枠向けスタイル
    </td>
    <td width="50%" valign="top">
      <img src="./docs/images/overlay-theme-tactical.png" alt="タクティカル・HUD" />
      <br />
      <strong>タクティカル・HUD</strong> — 斜めカットとシャープな枠線の FPS・対戦ゲーム配信向け計器スタイル
    </td>
  </tr>
</table>

> このほか **バラエティ・テロップ**、**シネマ・クリア字幕**（背景なしの縁取り字幕）を加えた全 6 系統に加え、MOD によるオリジナルテーマ追加にも対応しています。

### 企画向け専用パーツ（OBS 透過表示）

<table>
  <tr>
    <td width="33%" valign="top">
      <img src="./docs/images/overlay-poll.png" alt="ライブアンケート OBS 画面" />
      <br />
      <strong>ライブアンケート</strong><br />
      投票数に応じて棒グラフが滑らかに伸縮し、視聴者向け投票案内も自動表示。
    </td>
    <td width="33%" valign="top">
      <img src="./docs/images/overlay-queue.png" alt="エントリーレーン OBS 画面" />
      <br />
      <strong>エントリーレーン（参加型）</strong><br />
      参加中・待機中リストを自動更新。初見優先・参加回数少なめ優先の並び替え対応。
    </td>
    <td width="33%" valign="top">
      <img src="./docs/images/overlay-lottery.png" alt="ドローボックス OBS 画面" />
      <br />
      <strong>ドローボックス（抽選発表）</strong><br />
      ルーレット演出後に当選者のアイコン・名前・応募コメントを大きく発表。
    </td>
  </tr>
</table>

<details>
<summary>内蔵 OBS オーバーレイ URL 一覧（全 14 種類・本番非干渉プレビュー対応）</summary>

| パーツ名 | 本番用 OBS URL | 主な用途 |
|---|---|---|
| **トークモニター** | `http://127.0.0.1:18765/overlay/comments` | リアルタイムコメント・スタンプ・配信サイトアイコン・4 種表示モード・フレーム演出 |
| **エールボックス** | `http://127.0.0.1:18765/overlay/superchat` | スパチャ・Bits・ギフト・メンバー一覧（`?unread_only=1` 対応） |
| **スポットテロップ** | `http://127.0.0.1:18765/overlay/pickup` | 選んだコメント・スパチャのピン留め表示 |
| **ライブアンケート** | `http://127.0.0.1:18765/overlay/poll` | コメント投票のリアルタイム棒グラフ |
| **エントリーレーン** | `http://127.0.0.1:18765/overlay/queue` | 参加型配信の順番待ちリスト |
| **リアクションステージ** | `http://127.0.0.1:18765/overlay/media` | 画像・GIF・透過動画・効果音・SE パッド・紙吹雪・MOD 演出 |
| **ドローボックス** | `http://127.0.0.1:18765/overlay/lottery` | ユーザー抽選・コメント抽選のルーレット当選発表 |
| **コールカウンター** | `http://127.0.0.1:18765/overlay/counter` | 「草」「ナイス」など特定ワードの集計表示 |
| **ウェルカムカウンター** | `http://127.0.0.1:18765/overlay/first_time` | 初見さん人数カウント・任意プロフィール表示 |
| **オンエアティッカー** | `http://127.0.0.1:18765/overlay/ticker` | 配信ステータス札・お知らせテロップスクロール |
| **ステージタイマー** | `http://127.0.0.1:18765/overlay/timer` | カウントダウン／RTA ストップウォッチ／ポモドーロ ＆ 耐久目標ゲージ |
| **クレジットロール** | `http://127.0.0.1:18765/overlay/credits` | 配信参加者・スパチャ支援者などのエンドロール自動生成 |
| **歌枠セットリスト** | `http://127.0.0.1:18765/overlay/setlist` | 現在の曲名・リクエスト（`!req` 自動収集）の歌枠ボード |
| **ルーレット＆ミニゲーム** | `http://127.0.0.1:18765/overlay/arcade` | 話題ルーレット・`!おみくじ` / `!dice` / `!じゃんけん` の結果演出 |

※ 本番データに影響せず動作確認できる専用プレビュー環境（`/overlay/preview/*`）も用意しています。

</details>

---

## ポケットスイッチャー（スマホ・タブレット操作）

<table>
  <tr>
    <td width="34%" align="center" valign="middle">
      <img src="./docs/images/remote-mobile.png" alt="ポケットスイッチャー（スマホ操作画面）" width="240" />
    </td>
    <td width="66%" valign="top">
      <h3>手元のスマホやタブレットが、配信リモコンに</h3>
      <p>
        同じ Wi-Fi / LAN 内のスマートフォン・タブレット・サブ PC のブラウザから Stosup をリアルタイム操作できます。モニターが 1 台だけの環境やゲーム機配信でも、画面を切り替えずに演出・お礼・投票を操作可能です。
      </p>
      <ul>
        <li><strong>自宅 LAN 限定 ＆ PIN 認証で安心</strong> — 外部インターネット IP からのアクセスは常に遮断し、6 桁 PIN コードと試行回数ロックで保護します。</li>
        <li><strong>QR コード読み取りですぐ接続</strong> — 専用アプリ不要。設定画面の QR コードをスマホで読むだけで開けます。</li>
        <li><strong>双方向リアルタイム同期</strong> — スポットテロップ、チャット投稿、スパチャお礼チェック、リアクション発動・編集・素材アップロード、アンケート、参加型、抽選、機能 ON/OFF まで手元から即時反映されます。</li>
      </ul>
    </td>
  </tr>
</table>

---

## 主な機能一覧

| カテゴリ | 機能名 | 概要 |
|---|---|---|
| **コメント管理** | **トークモニター ＆ ハイライトサイン** | YouTube・Twitch・ニコ生・ツイキャス対応（最大 6 配信同時接続・配信先自動判別）、スタンプ／1:1 配信サイトアイコン表示、読了チェック、自チャンネル登録による閲覧専用分離、検索＆各種フィルタ、3 段階 NG ワード防御 |
| **コメント管理** | **リスナー名簿 ＆ アプリ内 BAN** | 配信サイト別フィルタ・人数集計、視聴回数・コメント回数の自動記録、名前メモ編集、迷惑ユーザーの抽選・集計からの自動除外 |
| **収益・注目** | **エールボックス ＆ スポットテロップ** | スパチャ・Bits・ギフト・メンバー一覧とお礼済みチェック、任意コメントの 1 クリック OBS ピン留め |
| **集計** | **コールカウンター ＆ ウェルカムカウンター** | 特定ワード集計（上限なし / 1 人 n 回）、初見さん 1 人 1 回検知（配信ごとリセット可） |
| **配信進行** | **オンエアデッキ ＆ ステージ企画** | オンエアティッカー＆ステータス札、ステージタイマー（カウントダウン／RTA／ポモドーロ）＆達成ゲージ、ワンタップ SE パッド、クレジットロール、歌枠セットリスト（`!req` 自動収集）、話題ルーレット＆チャットミニゲーム |
| **参加・企画** | **ライブアンケート / エントリーレーン / ドローボックス** | 1 人 1 票コメント投票、参加型順番待ち管理、ユーザー抽選＆コメント抽選（チャット自動投稿対応） |
| **演出** | **リアクションステージ** | ワード・スパチャ・初見連動の画像 / GIF / 透過 WebM・MP4 / 効果音 / クラッカー・紙吹雪・環境演出、透過／クロマキー背景切替 |
| **連携・操作** | **OBS WebSocket v5 / ホットキー / Stream Deck** | 配信開始時自動リセット、イベント連動の OBS シーン／ソース切替、グローバルホットキー、ローカル HTTP トリガー |
| **振り返り** | **オンエアレポート** | 1 分間隔盛り上がりグラフ、切り抜きピーク TOP 5、頻出ワード TOP 15、CSV / JSON エクスポート |
| **管理・安心** | **プロファイル / バックアップ / 自動更新 / 診断レポート** | 企画別プロファイル 1 クリック切替、ZIP バックアップ＆PC 引っ越し（自動退避＆5 世代自動保存）、SHA-256 検証付き自動更新、暗号化トラブルシュート診断レポート、サイドバー折りたたみ＆ショートカット（`Ctrl+S/F/Z/Y`） |

<details>
<summary>セキュリティ ＆ プライバシー保護の仕組み</summary>

- **秘密情報の OS 保護**: OBS WebSocket パスワードや YouTube OAuth トークン／シークレットは Windows DPAPI で暗号化保存され、バックアップ ZIP 書き出し時には自動で除外されます。
- **ローカルサーバー多層防御**: DNS Rebinding 防止（`Host` ヘッダ検証）、クロスサイト攻撃（CSRF / CSWSH）遮断、PIN レートリミット、オーバーレイ／MOD ページの厳格な CSP により権限昇格を防止します。
- **安全なアップデート ＆ MOD サンドボックス**: 自動アップデーターは公式リポジトリ＆SHA-256 チェックサム検証を必須化。Rhai スクリプトは 50,000 操作・50 ms 実時間上限のサンドボックスで動作し、外部通信やファイルアクセスは一切できません。

</details>

---

## 演出 MOD 拡張（`.smod` / `.zip`）

専用画面 **「MOD 管理」** から `.smod`（または `.zip`）パッケージを導入するか、`%APPDATA%\Stosup\mods\` フォルダへ配置して再読み込みするだけで、**コンパイル不要・テキストエディタだけ** で Stosup の演出とロジックを拡張できます。

1. **リアクション独自演出 (`reaction_effects`)** — Canvas / CSS / 動画・音声エフェクト追加（GUI パラメータ自動生成対応）
2. **オーバーレイ追加テーマ (`overlay_themes`)** — 全 9 種 OBS オーバーレイ向けカスタムデザイン追加
3. **独立カスタムオーバーレイ (`custom_overlays`)** — `/overlay/mod/{mod_id}/{overlay_id}` ＋ `window.StosupMod` JS SDK
4. **ロジックスクリプト (`logic_scripts` / `.rhai`)** — 内蔵 Rhai サンドボックスによるコンボ集計・状態管理・動的演出発火・OBS 自動操作

制作者向けドキュメント・実働サンプル集：
- [演出 MOD 開発公式ガイド](./docs/MOD_DEVELOPMENT.md)
- [ロジックスクリプト開発ガイド（.rhai）](./docs/MOD_SCRIPT_GUIDE.md)
- [MOD API & オーバーレイリファレンス](./docs/MOD_API_REFERENCE.md)
- [実働サンプル MOD 集](./examples/mods/README.md)

---

## 動作環境 ＆ インストール方法

- **対応 OS**: Windows 10 / Windows 11（64-bit）
- **管理者権限**: 不要（ユーザー領域 `%LOCALAPPDATA%\Stosup` へ安全にインストールされます）

1. [GitHub Releases](https://github.com/tako-kun1/stosup/releases/latest) から最新版の `Stosup-vX.Y.Z-x64.msi` をダウンロードします。
2. `.msi` ファイルを実行し、日本語の利用規約を確認・同意のうえインストールします。
3. スタートメニューまたはデスクトップの **「Stosup」** から起動します。

---

## かんたんな使い方

### Step 1: 配信に接続する（またはデモ配信で試す）
- 画面上部の入力欄に **YouTube Live / Twitch / ニコニコ生放送 / ツイキャスの配信 URL**（またはチャンネル `@ハンドル`・ニコ生放送 ID など）を入れて「接続」をクリックします（配信先は自動判別されます）。
- 通常のコメント取得はログイン不要ですぐ使え、接続中も最大 6 配信まで追加接続できます。配信していない時でもメニュー「⋯」→ **「デモ配信」** から全機能を体験できます。

### Step 2: OBS Studio にオーバーレイを追加する（任意）
- Stosup の **「オーバーレイスタジオ」** から使いたいパーツの URL をコピーし、OBS のソース「＋」→「ブラウザ」へ貼り付けます。背景は最初から透過されています。

### Step 3: チャット自動投稿を使う場合（YouTube OAuth 連携）
- コメント抽選の開始／終了コメント自動投稿や配信者チャット送信を使う場合は、「設定」画面の **YouTube アカウント連携 (OAuth 2.0)** で Google アカウントを連携してください。

---

## アップデート方法

1. 新しい正式版が公開されると、起動時または「設定」→「アップデートを確認」から通知されます。
2. 変更内容を確認して「ダウンロードしてアップデート」をクリックすると、SHA-256 検証のうえ自動で更新・再起動します（先行版 `pre` は既定オフ・手動更新のみ対応）。

---

## 利用規約・お問い合わせ

- **利用規約（ライセンス）**: [License.md](./License.md)
- **更新履歴**: [CHANGELOG.md](./CHANGELOG.md)
- **ご要望・不具合報告**: [GitHub Issues](https://github.com/tako-kun1/stosup/issues)
