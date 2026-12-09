import '../src/rust/models.dart';

/// 配信URL・ID文字列から接続先を自動判別する。
///
/// - YouTube: 常に InnerTube（クォータ消費なし。OAuth 認証済みならコメント投稿も可能）
/// - ツイキャス: アクセストークン保存済みなら公式 API v2、未保存ならログイン不要の公開接続
/// - 判別できない場合は null を返す
ConnectionMode? detectConnectionMode(
  String input, {
  bool hasTwitCastingToken = false,
}) {
  final platform = detectPlatform(input);
  switch (platform) {
    case PlatformKind.youTube:
      return ConnectionMode.youTubeInnerTube;
    case PlatformKind.twitch:
      return ConnectionMode.twitchIrc;
    case PlatformKind.niconico:
      return ConnectionMode.niconicoLive;
    case PlatformKind.twitCasting:
      return hasTwitCastingToken
          ? ConnectionMode.twitCastingApi
          : ConnectionMode.twitCastingPublic;
    case PlatformKind.demo:
    case null:
      return null;
  }
}

final _nicoLiveIdRe = RegExp(r'^lv[0-9]{1,18}$', caseSensitive: false);
final _youTubeVideoIdRe = RegExp(r'^[A-Za-z0-9_-]{11}$');
final _youTubeChannelIdRe = RegExp(r'^UC[A-Za-z0-9_-]{22}$');
final _youTubeHandleRe = RegExp(r'^@[A-Za-z0-9._-]{1,100}/?$');
// ツイキャスの ID 接頭辞（c: = Twitter 以外, g: = Google, f: = Facebook, ig: = Instagram）
final _twitCastingPrefixedIdRe =
    RegExp(r'^(c|g|f|ig):[A-Za-z0-9_-]{1,60}$', caseSensitive: false);

/// 入力文字列のリンク（ドメイン）またはID形式から配信プラットフォームを判別する
PlatformKind? detectPlatform(String input) {
  final trimmed = input.trim();
  if (trimmed.isEmpty) return null;

  final host = _extractHost(trimmed);
  if (host != null) {
    if (_hostIs(host, 'youtube.com') || _hostIs(host, 'youtu.be')) {
      return PlatformKind.youTube;
    }
    if (_hostIs(host, 'twitch.tv')) return PlatformKind.twitch;
    if (host == 'live.nicovideo.jp' ||
        host == 'live2.nicovideo.jp' ||
        host == 'sp.live.nicovideo.jp' ||
        host == 'nico.ms') {
      return PlatformKind.niconico;
    }
    if (_hostIs(host, 'twitcasting.tv')) return PlatformKind.twitCasting;
    return null;
  }

  // URL 以外の ID 直接入力
  if (_nicoLiveIdRe.hasMatch(trimmed)) return PlatformKind.niconico;
  if (_twitCastingPrefixedIdRe.hasMatch(trimmed)) {
    return PlatformKind.twitCasting;
  }
  if (_youTubeHandleRe.hasMatch(trimmed) ||
      _youTubeChannelIdRe.hasMatch(trimmed) ||
      _youTubeVideoIdRe.hasMatch(trimmed)) {
    return PlatformKind.youTube;
  }
  return null;
}

/// スキーム省略形のリンク（`www.twitch.tv/xxx` 等）に https:// を補って返す
String normalizeConnectionInput(String input) {
  final trimmed = input.trim();
  if (trimmed.isEmpty ||
      RegExp(r'^[A-Za-z][A-Za-z0-9+.-]*://').hasMatch(trimmed)) {
    return trimmed;
  }
  return _extractHost(trimmed) != null ? 'https://$trimmed' : trimmed;
}

bool _hostIs(String host, String domain) =>
    host == domain || host.endsWith('.$domain');

/// URL（スキーム省略形 `www.twitch.tv/xxx` も含む）からホスト名を小文字で取り出す
String? _extractHost(String s) {
  var candidate = s;
  final hasScheme = RegExp(r'^[A-Za-z][A-Za-z0-9+.-]*://').hasMatch(s);
  if (!hasScheme) {
    // ドメインらしき形（ドットを含み、最初の / より前にある）ならスキームを補う
    final firstSlash = s.indexOf('/');
    final head = firstSlash < 0 ? s : s.substring(0, firstSlash);
    if (!head.contains('.') || head.contains(':') || head.contains('@')) {
      return null;
    }
    candidate = 'https://$s';
  }
  final uri = Uri.tryParse(candidate);
  if (uri == null || !(uri.scheme == 'https' || uri.scheme == 'http')) {
    return null;
  }
  final host = uri.host.toLowerCase();
  return host.isEmpty ? null : host;
}

/// 判別結果の表示名
String platformDisplayName(PlatformKind platform) {
  switch (platform) {
    case PlatformKind.youTube:
      return 'YouTube';
    case PlatformKind.twitch:
      return 'Twitch';
    case PlatformKind.niconico:
      return 'ニコニコ生放送';
    case PlatformKind.twitCasting:
      return 'ツイキャス';
    case PlatformKind.demo:
      return 'デモ';
  }
}
