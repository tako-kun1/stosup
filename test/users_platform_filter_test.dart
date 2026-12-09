import 'package:material_ui/material_ui.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:stosup/screens/users_screen.dart';
import 'package:stosup/src/rust/models.dart';
import 'package:stosup/state/stosup_controller.dart';
import 'package:stosup/theme/app_theme.dart';

UserRecord _user(String id, String name, PlatformKind platform) => UserRecord(
      userId: id,
      platform: platform,
      displayName: name,
      iconUrl: '',
      watchCount: BigInt.from(1),
      totalCommentCount: BigInt.from(1),
      sessionCommentCount: BigInt.from(1),
      inCurrentSession: true,
      isBanned: false,
      banReason: '',
      memo: '',
      firstSeenMs: 0,
      lastSeenMs: 1,
    );

void main() {
  testWidgets('リスナー名簿を配信先（配信サイト）で絞り込め、名前検索とも組み合わせられる',
      (tester) async {
    tester.view.physicalSize = const Size(1400, 900);
    tester.view.devicePixelRatio = 1.0;
    addTearDown(tester.view.resetPhysicalSize);
    addTearDown(tester.view.resetDevicePixelRatio);

    final ctrl = StosupController()
      ..users = [
        _user('yt-1', 'ゆーちゅーぶ太郎', PlatformKind.youTube),
        _user('yt-2', 'ゆーちゅーぶ花子', PlatformKind.youTube),
        _user('tw-1', 'ついっち太郎', PlatformKind.twitch),
        _user('nc-1', 'にこにこ太郎', PlatformKind.niconico),
      ];
    addTearDown(ctrl.dispose);

    await tester.pumpWidget(
      MaterialApp(
        theme: AppTheme.darkTheme(),
        home: Scaffold(body: UsersScreen(controller: ctrl)),
      ),
    );
    await tester.pumpAndSettle();

    // 各配信先の人数が表示される
    expect(find.text('すべて (4)'), findsOneWidget);
    expect(find.text('YouTube (2)'), findsOneWidget);
    expect(find.text('Twitch (1)'), findsOneWidget);
    expect(find.text('ニコ生 (1)'), findsOneWidget);
    expect(find.text('ツイキャス (0)'), findsOneWidget);
    expect(find.text('ついっち太郎'), findsOneWidget);

    // YouTube だけに絞り込む
    await tester.tap(find.byKey(const ValueKey('user_platform_filter_youTube')));
    await tester.pumpAndSettle();
    expect(find.text('ゆーちゅーぶ太郎'), findsOneWidget);
    expect(find.text('ゆーちゅーぶ花子'), findsOneWidget);
    expect(find.text('ついっち太郎'), findsNothing);
    expect(find.text('にこにこ太郎'), findsNothing);

    // 名前検索と組み合わせる
    await tester.enterText(find.byType(TextField).first, '太郎');
    await tester.pumpAndSettle();
    expect(find.text('ゆーちゅーぶ太郎'), findsOneWidget);
    expect(find.text('ゆーちゅーぶ花子'), findsNothing);
    expect(find.text('ついっち太郎'), findsNothing);

    // 「すべて」に戻すと他の配信先も出る
    await tester.tap(find.byKey(const ValueKey('user_platform_filter_all')));
    await tester.pumpAndSettle();
    expect(find.text('ついっち太郎'), findsOneWidget);
    expect(find.text('にこにこ太郎'), findsOneWidget);
  });
}
