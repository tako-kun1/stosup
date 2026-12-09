import 'package:flutter_test/flutter_test.dart';
import 'package:stosup/src/rust/models.dart';
import 'package:stosup/state/connection_detector.dart';

void main() {
  test('リンクのドメインから接続先を判別する', () {
    expect(detectConnectionMode('https://www.youtube.com/watch?v=dQw4w9WgXcQ'),
        ConnectionMode.youTubeInnerTube);
    expect(detectConnectionMode('https://youtu.be/dQw4w9WgXcQ'),
        ConnectionMode.youTubeInnerTube);
    expect(detectConnectionMode('https://www.youtube.com/@takokun_ch/streams'),
        ConnectionMode.youTubeInnerTube);
    expect(detectConnectionMode('https://www.twitch.tv/shroud'),
        ConnectionMode.twitchIrc);
    expect(detectConnectionMode('www.twitch.tv/shroud'),
        ConnectionMode.twitchIrc);
    expect(detectConnectionMode('https://live.nicovideo.jp/watch/lv123456789'),
        ConnectionMode.niconicoLive);
    expect(detectConnectionMode('https://twitcasting.tv/c:singer'),
        ConnectionMode.twitCastingPublic);
    expect(
        detectConnectionMode('https://twitcasting.tv/c:singer',
            hasTwitCastingToken: true),
        ConnectionMode.twitCastingApi);
  });

  test('ID 直接入力を判別する', () {
    expect(detectConnectionMode('lv123456789'), ConnectionMode.niconicoLive);
    expect(detectConnectionMode('c:singer'), ConnectionMode.twitCastingPublic);
    expect(detectConnectionMode('@takokun_ch'), ConnectionMode.youTubeInnerTube);
    expect(detectConnectionMode('dQw4w9WgXcQ'), ConnectionMode.youTubeInnerTube);
  });

  test('判別できない入力・偽装ドメインは null', () {
    expect(detectConnectionMode(''), isNull);
    expect(detectConnectionMode('shroud'), isNull);
    expect(detectConnectionMode('https://evil-youtube.com/watch?v=dQw4w9WgXcQ'),
        isNull);
    expect(detectConnectionMode('https://example.com/twitch.tv/shroud'), isNull);
  });

  test('スキーム省略形に https:// を補う', () {
    expect(normalizeConnectionInput('www.twitch.tv/shroud'),
        'https://www.twitch.tv/shroud');
    expect(normalizeConnectionInput('lv123456789'), 'lv123456789');
    expect(normalizeConnectionInput('https://youtu.be/x'), 'https://youtu.be/x');
  });
}
