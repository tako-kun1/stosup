import 'package:flutter_test/flutter_test.dart';
import 'package:stosup/src/rust/models.dart';
import 'package:stosup/state/stosup_controller.dart';

UserRecord _user(
  String id, {
  PlatformKind platform = PlatformKind.youTube,
  bool inSession = true,
  int lastSeen = 0,
  int comments = 1,
}) =>
    UserRecord(
      userId: id,
      platform: platform,
      displayName: id,
      iconUrl: '',
      watchCount: BigInt.one,
      totalCommentCount: BigInt.from(comments),
      sessionCommentCount: BigInt.from(comments),
      inCurrentSession: inSession,
      isBanned: false,
      banReason: '',
      memo: '',
      firstSeenMs: 0,
      lastSeenMs: lastSeen,
    );

MonetizationItem _mon(String id, int ts) => MonetizationItem(
      id: id,
      sessionId: 's',
      platform: PlatformKind.youTube,
      kind: MonetizationEventKind.superChat,
      userId: 'u',
      userName: 'u',
      userIconUrl: '',
      amountDisplay: '¥100',
      amountMicros: BigInt.from(100000000),
      currency: 'JPY',
      tierColor: '#FFB300',
      message: '',
      messageRuns: const [],
      timestampMs: ts,
      isChecked: false,
    );

List<String> _keys(List<UserRecord> list) =>
    list.map((u) => '${u.platform.name}:${u.userId}').toList();

void main() {
  group('mergeUsersDelta', () {
    final current = [
      _user('a', lastSeen: 300),
      _user('b', lastSeen: 200),
      _user('c', lastSeen: 100),
      _user('old1', inSession: false, lastSeen: 900),
      _user('old2', inSession: false, lastSeen: 50),
    ];

    test('コメントしたユーザーは差し替えられ、並び順（参加者優先・新しい順）を保つ', () {
      final merged = StosupController.mergeUsersDelta(current, [
        _user('c', lastSeen: 400, comments: 2),
      ]);
      expect(_keys(merged), [
        'youTube:c',
        'youTube:a',
        'youTube:b',
        'youTube:old1',
        'youTube:old2',
      ]);
      expect(merged.first.totalCommentCount, BigInt.from(2));
      expect(merged.length, current.length);
    });

    test('前回の配信の参加者が今回コメントすると参加者グループへ移動する', () {
      final merged = StosupController.mergeUsersDelta(current, [
        _user('old2', lastSeen: 250),
      ]);
      expect(_keys(merged), [
        'youTube:a',
        'youTube:old2',
        'youTube:b',
        'youTube:c',
        'youTube:old1',
      ]);
    });

    test('新規ユーザーは追加され、同じ ID でも配信サイトが違えば別ユーザー', () {
      final merged = StosupController.mergeUsersDelta(current, [
        _user('a', platform: PlatformKind.twitch, lastSeen: 500),
        _user('new', lastSeen: 150),
      ]);
      expect(_keys(merged), [
        'twitch:a',
        'youTube:a',
        'youTube:b',
        'youTube:new',
        'youTube:c',
        'youTube:old1',
        'youTube:old2',
      ]);
    });

    test('複数ユーザーの差分も正しく合流する（全件ソート結果と一致）', () {
      final changed = [
        _user('b', lastSeen: 1000),
        _user('x', inSession: false, lastSeen: 60),
        _user('y', lastSeen: 10),
      ];
      final merged = StosupController.mergeUsersDelta(current, changed);
      final expected = [
        ...current.where((u) => u.userId != 'b'),
        ...changed,
      ]..sort((p, q) {
          if (p.inCurrentSession != q.inCurrentSession) {
            return p.inCurrentSession ? -1 : 1;
          }
          return q.lastSeenMs.compareTo(p.lastSeenMs);
        });
      expect(_keys(merged), _keys(expected));
    });
  });

  group('insertMonetizationItem', () {
    test('新しい支援イベントは先頭に追加され、同一 ID は重複しない', () {
      var list = [_mon('m2', 200), _mon('m1', 100)];
      list = StosupController.insertMonetizationItem(list, _mon('m3', 300));
      expect(list.map((m) => m.id), ['m3', 'm2', 'm1']);
      list = StosupController.insertMonetizationItem(list, _mon('m3', 300));
      expect(list.map((m) => m.id), ['m3', 'm2', 'm1']);
    });

    test('時刻が古いイベントは新しい順の位置へ挿入される', () {
      final list = StosupController.insertMonetizationItem(
        [_mon('m3', 300), _mon('m1', 100)],
        _mon('m2', 200),
      );
      expect(list.map((m) => m.id), ['m3', 'm2', 'm1']);
    });

    test('上限件数を超えた古いイベントは切り捨てられる', () {
      var list = <MonetizationItem>[];
      for (var i = 0; i < StosupController.monetizationListLimit + 5; i++) {
        list = StosupController.insertMonetizationItem(list, _mon('m$i', i));
      }
      expect(list.length, StosupController.monetizationListLimit);
      expect(list.first.id, 'm${StosupController.monetizationListLimit + 4}');
    });
  });
}
