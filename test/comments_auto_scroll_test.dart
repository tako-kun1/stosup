import 'package:material_ui/material_ui.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:stosup/screens/comments_screen.dart';
import 'package:stosup/src/rust/models.dart';
import 'package:stosup/state/stosup_controller.dart';
import 'package:stosup/theme/app_theme.dart';

CommentItem _comment(int i) => CommentItem(
  fromOtherChannel: false,
  id: 'c-$i',
  sessionId: 's1',
  platform: PlatformKind.demo,
  userId: 'u-$i',
  userName: '視聴者$i',
  userIconUrl: '',
  userMemo: '',
  isFirstTime: false,
  message: 'テストコメント番号 $i です！長い文章でスクロール領域を作ります。',
  messageRuns: const [],
  timestampMs: 1700000000000 + i * 1000,
  isOwner: false,
  isModerator: false,
  isMember: false,
  isBanned: false,
  isNgMasked: false,
  hiddenFromOverlay: false,
);

void main() {
  testWidgets('自動スクロールのアニメーション中に次のコメントが届いても追従が外れない', (tester) async {
    tester.view.physicalSize = const Size(1400, 900);
    tester.view.devicePixelRatio = 1.0;
    addTearDown(tester.view.resetPhysicalSize);
    addTearDown(tester.view.resetDevicePixelRatio);

    final ctrl = StosupController()..comments = List.generate(30, _comment);
    addTearDown(ctrl.dispose);

    await tester.pumpWidget(
      MaterialApp(
        theme: AppTheme.darkTheme(),
        // 実アプリと同様にコントローラーの変更通知で画面を再構築する
        home: Scaffold(
          body: ListenableBuilder(
            listenable: ctrl,
            builder: (_, _) => CommentsScreen(controller: ctrl),
          ),
        ),
      ),
    );
    await tester.pumpAndSettle();
    expect(find.byKey(const Key('jump_to_latest_btn')), findsNothing);

    // スクロールアニメーション（約 0.18 秒）より短い 0.1 秒間隔で、まとまったコメントが続けて届く
    var next = 30;
    for (var round = 0; round < 15; round++) {
      ctrl.comments = [
        ...ctrl.comments,
        for (var k = 0; k < 3; k++) _comment(next++),
      ];
      ctrl.notifyListeners();
      // 実機と同様に約 60fps でフレームを進める
      for (var f = 0; f < 6; f++) {
        await tester.pump(const Duration(milliseconds: 16));
      }
    }
    await tester.pumpAndSettle();

    // 追従は ON のまま（「最新へ」ボタンが出ていない）で、最下部に到達している
    expect(find.byKey(const Key('jump_to_latest_btn')), findsNothing);
    final pos = tester
        .state<ScrollableState>(find.byType(Scrollable).first)
        .position;
    expect(pos.maxScrollExtent - pos.pixels, lessThan(1));
  });
}
