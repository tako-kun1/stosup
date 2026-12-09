import 'package:material_ui/material_ui.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:stosup/screens/comments_screen.dart';
import 'package:stosup/src/rust/models.dart';
import 'package:stosup/state/stosup_controller.dart';
import 'package:stosup/theme/app_theme.dart';

/// 最小ウィンドウ幅（1120px）からサイドバー（212px）を除いた幅
const _narrowSize = Size(900, 900);

Future<void> _pump(WidgetTester tester, StosupController ctrl) async {
  tester.view.physicalSize = _narrowSize;
  tester.view.devicePixelRatio = 1.0;
  addTearDown(tester.view.resetPhysicalSize);
  addTearDown(tester.view.resetDevicePixelRatio);
  await tester.pumpWidget(
    MaterialApp(
      theme: AppTheme.darkTheme(),
      home: Scaffold(body: CommentsScreen(controller: ctrl)),
    ),
  );
  await tester.pumpAndSettle();
}

void main() {
  testWidgets('未接続時はリンク入力と「接続」だけを表示し、履歴・デモ配信はメニューにまとめる', (tester) async {
    final ctrl = StosupController();
    addTearDown(ctrl.dispose);
    await _pump(tester, ctrl);

    expect(find.text('配信ページのリンクを入力...'), findsOneWidget);
    expect(find.text('接続'), findsOneWidget);
    expect(find.text('同時追加'), findsNothing);
    expect(find.text('デモ配信'), findsNothing);
    expect(find.text('切断'), findsNothing);

    await tester.tap(find.byTooltip('その他の操作'));
    await tester.pumpAndSettle();
    expect(
      find.descendant(
        of: find.byType(PopupMenuItem<String>),
        matching: find.text('デモ配信で試す'),
      ),
      findsOneWidget,
    );
    expect(find.text('接続履歴・チャンネル自動検出'), findsOneWidget);
    expect(tester.takeException(), isNull);
  });

  testWidgets('接続中は配信先一覧の隣に追加欄が常に表示され、狭い幅でも収まる', (tester) async {
    final ctrl = StosupController()
      ..connectionState = const ConnectionStateDto(
        status: ConnectionStatus.connected,
        platform: PlatformKind.youTube,
        mode: ConnectionMode.youTubeInnerTube,
        streamTitle: 'とても長い配信タイトルがここに入ります・雑談＆参加型ゲーム配信・初見さん歓迎',
        streamId: 'dQw4w9WgXcQ',
        sessionId: 'sess-1',
        canPostChat: true,
        reconnectAttempt: 0,
      )
      ..activeConnections = const [
        ActiveStreamConnection(
          isOtherChannel: false,
          connectionId: 'youtube:dQw4w9WgXcQ',
          status: ConnectionStatus.connected,
          platform: PlatformKind.youTube,
          mode: ConnectionMode.youTubeInnerTube,
          streamTitle: 'とても長い配信タイトルがここに入ります・雑談＆参加型ゲーム配信・初見さん歓迎',
          streamId: 'dQw4w9WgXcQ',
          canPostChat: true,
          reconnectAttempt: 0,
          connectedAtMs: 0,
        ),
      ];
    addTearDown(ctrl.dispose);
    await _pump(tester, ctrl);

    expect(find.text('配信ページのリンクを入力...'), findsNothing);
    expect(find.text('配信先 1/6'), findsOneWidget);
    expect(find.textContaining('[YT] とても長い配信タイトル'), findsOneWidget);
    expect(find.byKey(const Key('add_destination_field')), findsOneWidget);
    expect(find.text('切断'), findsOneWidget);
    expect(find.text('投稿可'), findsOneWidget);
    // 未入力では「追加」は押せず、「切り替え」も出ない
    final addBtn = tester.widget<FilledButton>(
      find.ancestor(
        of: find.text('追加'),
        matching: find.byWidgetPredicate((w) => w is FilledButton),
      ),
    );
    expect(addBtn.onPressed, isNull);
    expect(find.text('切り替え'), findsNothing);
    expect(tester.takeException(), isNull);

    await tester.enterText(
      find.byKey(const Key('add_destination_field')),
      'https://www.twitch.tv/shroud',
    );
    await tester.pump();
    expect(find.text('追加先: Twitch'), findsOneWidget);
    expect(find.text('切り替え'), findsOneWidget);
    expect(tester.takeException(), isNull);
  });
}
