import 'package:material_ui/material_ui.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:stosup/screens/comments_screen.dart';
import 'package:stosup/screens/settings_screen.dart';
import 'package:stosup/src/rust/models.dart';
import 'package:stosup/state/stosup_controller.dart';
import 'package:stosup/theme/app_theme.dart';
import 'package:stosup/widgets/own_channel_form.dart';

CommentItem _comment(String id, {required bool other}) => CommentItem(
      id: id,
      sessionId: 's1',
      platform: other ? PlatformKind.twitch : PlatformKind.youTube,
      userId: 'u-$id',
      userName: other ? '他チャンネルの視聴者' : '自分の視聴者',
      userIconUrl: '',
      userMemo: '',
      isFirstTime: false,
      message: other ? 'あちらの配信のコメント' : 'こちらの配信のコメント',
      messageRuns: const [],
      timestampMs: 1700000000000,
      isOwner: false,
      isModerator: false,
      isMember: false,
      isBanned: false,
      isNgMasked: false,
      hiddenFromOverlay: other,
      fromOtherChannel: other,
    );

ActiveStreamConnection _conn(String id, PlatformKind platform, String title,
        {required bool other}) =>
    ActiveStreamConnection(
      connectionId: id,
      status: ConnectionStatus.connected,
      platform: platform,
      mode: platform == PlatformKind.twitch
          ? ConnectionMode.twitchIrc
          : ConnectionMode.youTubeInnerTube,
      streamTitle: title,
      streamId: id,
      canPostChat: false,
      reconnectAttempt: 0,
      connectedAtMs: 0,
      isOtherChannel: other,
    );

StosupController _connectedController({required bool withOther}) {
  return StosupController()
    ..connectionState = const ConnectionStateDto(
      status: ConnectionStatus.connected,
      platform: PlatformKind.youTube,
      mode: ConnectionMode.youTubeInnerTube,
      streamTitle: '自分の配信',
      streamId: 'own',
      sessionId: 's1',
      canPostChat: false,
      reconnectAttempt: 0,
    )
    ..activeConnections = [
      _conn('own', PlatformKind.youTube, '自分の配信', other: false),
      if (withOther)
        _conn('friend', PlatformKind.twitch, '友達の配信', other: true),
    ]
    ..comments = [
      _comment('c-own', other: false),
      if (withOther) _comment('c-other', other: true),
    ];
}

Future<void> _pumpScreen(WidgetTester tester, Widget screen) async {
  tester.view.physicalSize = const Size(1400, 900);
  tester.view.devicePixelRatio = 1.0;
  addTearDown(tester.view.resetPhysicalSize);
  addTearDown(tester.view.resetDevicePixelRatio);
  await tester.pumpWidget(
    MaterialApp(theme: AppTheme.darkTheme(), home: Scaffold(body: screen)),
  );
  await tester.pumpAndSettle();
}

void main() {
  testWidgets('他チャンネルの配信と同時表示中は、自分のチャンネルのコメントに色が付き、他チャンネルは表示のみになる',
      (tester) async {
    final ctrl = _connectedController(withOther: true);
    addTearDown(ctrl.dispose);
    await _pumpScreen(tester, CommentsScreen(controller: ctrl));

    // 自分のチャンネルのコメントだけ薄い背景色
    expect(find.byKey(const ValueKey('own_channel_tint_c-own')), findsOneWidget);
    expect(find.byKey(const ValueKey('own_channel_tint_c-other')), findsNothing);
    // 他チャンネルのコメントは「表示のみ」マーク付きで、ピン留め・メモ・BAN の操作は出さない
    expect(find.byKey(const ValueKey('other_channel_mark_c-other')), findsOneWidget);
    expect(find.byKey(const ValueKey('other_channel_mark_c-own')), findsNothing);
    expect(find.byIcon(Icons.more_vert), findsOneWidget);
    // 凡例と配信先チップの「取得のみ」表示
    expect(find.text('色付き = 自分のチャンネルのコメント'), findsOneWidget);
    expect(find.textContaining('友達の配信 · 取得のみ'), findsOneWidget);
    expect(find.textContaining('自分の配信 · 取得のみ'), findsNothing);
  });

  testWidgets('自分のチャンネルの配信だけなら色分けしない', (tester) async {
    final ctrl = _connectedController(withOther: false);
    addTearDown(ctrl.dispose);
    await _pumpScreen(tester, CommentsScreen(controller: ctrl));

    expect(find.byKey(const ValueKey('own_channel_tint_c-own')), findsNothing);
    expect(find.text('色付き = 自分のチャンネルのコメント'), findsNothing);
  });

  testWidgets('初回案内ダイアログは各サイトの入力欄を表示し、「あとで設定する」で閉じて案内済みになる',
      (tester) async {
    final ctrl = StosupController()
      ..ownChannelConfig = const OwnChannelConfig(
        youtubeInput: '',
        youtubeChannelId: '',
        twitchLogin: '',
        niconicoId: '',
        twitcastingUserId: '',
        setupPrompted: false,
      );
    addTearDown(ctrl.dispose);
    await _pumpScreen(
      tester,
      Builder(
        builder: (context) => Center(
          child: FilledButton(
            onPressed: () => showDialog<void>(
              context: context,
              builder: (_) => OwnChannelSetupDialog(controller: ctrl),
            ),
            child: const Text('open'),
          ),
        ),
      ),
    );
    await tester.tap(find.text('open'));
    await tester.pumpAndSettle();

    expect(find.text('自分のチャンネルを登録（任意）'), findsOneWidget);
    for (final key in [
      'own_channel_youtube',
      'own_channel_twitch',
      'own_channel_niconico',
      'own_channel_twitcasting',
    ]) {
      expect(find.byKey(Key(key)), findsOneWidget);
    }

    await tester.tap(find.text('あとで設定する'));
    await tester.pumpAndSettle();
    expect(find.text('自分のチャンネルを登録（任意）'), findsNothing);
    expect(ctrl.ownChannelConfig.setupPrompted, isTrue);
  });

  testWidgets('設定画面に自分のチャンネルの設定欄があり、登録済みの値が入っている', (tester) async {
    final ctrl = StosupController()
      ..ownChannelConfig = const OwnChannelConfig(
        youtubeInput: '@my_channel',
        youtubeChannelId: 'UC1234567890123456789012',
        twitchLogin: 'my_twitch',
        niconicoId: '',
        twitcastingUserId: '',
        setupPrompted: true,
      );
    addTearDown(ctrl.dispose);
    await _pumpScreen(tester, SettingsScreen(controller: ctrl));

    expect(find.text('自分のチャンネル（任意）'), findsOneWidget);
    expect(find.text('@my_channel'), findsOneWidget);
    expect(find.text('my_twitch'), findsOneWidget);
    expect(find.text('チャンネル ID: UC1234567890123456789012'), findsOneWidget);
  });
}
