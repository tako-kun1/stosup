import 'package:material_ui/material_ui.dart';

import '../src/rust/models.dart';
import '../state/connection_detector.dart';
import '../state/stosup_controller.dart';
import '../theme/app_theme.dart';
import '../widgets/feature_toggle_banner.dart';
import '../widgets/rich_comment_text.dart';
import '../widgets/user_avatar.dart';

enum _CommentFilter {
  all,
  unread,
  firstTime,
  member,
  monetization,
  highlighted,
  question,
  ngFlagged,
}

/// コメント表示 ＆ 配信接続画面（ライト/ダーク両対応）
class CommentsScreen extends StatefulWidget {
  const CommentsScreen({super.key, required this.controller});

  final StosupController controller;

  @override
  State<CommentsScreen> createState() => _CommentsScreenState();
}

class _CommentsScreenState extends State<CommentsScreen> {
  final _urlCtrl = TextEditingController();
  final _searchCtrl = TextEditingController();
  final _searchFocusNode = FocusNode();
  final _demoUserCtrl = TextEditingController(text: 'テスト視聴者A');
  final _demoMsgCtrl = TextEditingController();
  final _postChatCtrl = TextEditingController();
  final _scrollCtrl = ScrollController();

  _CommentFilter _filter = _CommentFilter.all;
  /// 接続中に配信先を追加する常設入力欄
  final _addCtrl = TextEditingController();
  final _addFocus = FocusNode();
  PlatformKind? _platformFilter;
  String _searchQuery = '';
  bool _autoScroll = true;
  bool _rightPanelCollapsed = false;
  bool _isProgrammaticScroll = false;
  // 最後に開始した自動スクロールの番号。古いアニメーションが中断されて完了扱いになっても、
  // 実行中の新しいアニメーションの「自動スクロール中」フラグを消さないために使う
  int _programmaticScrollToken = 0;
  int _unreadWhilePaused = 0;
  int _lastCommentCount = 0;
  String? _lastCommentId;

  // フィルタ／検索適用時のみメモ化し、同一コメント内容での再ビルド時に全件再走査を回避
  StosupController? _cachedFilterCtrl;
  int _cachedCommentsRev = -1;
  int _cachedSourceLen = -1;
  String? _cachedSourceLastId;
  _CommentFilter? _cachedFilterMode;
  PlatformKind? _cachedPlatformFilter;
  String _cachedFilterQuery = '';
  List<CommentItem> _cachedFilteredComments = const [];

  @override
  void initState() {
    super.initState();
    _scrollCtrl.addListener(_onScrollChanged);
    _addFocus.addListener(_onAddFocusChanged);
    widget.controller.registerScreenShortcuts(0, onSearch: _focusSearchField);
  }

  @override
  void didUpdateWidget(covariant CommentsScreen oldWidget) {
    super.didUpdateWidget(oldWidget);
    if (oldWidget.controller != widget.controller) {
      oldWidget.controller.unregisterScreenShortcuts(0);
      widget.controller.registerScreenShortcuts(0, onSearch: _focusSearchField);
    }
  }

  @override
  void dispose() {
    widget.controller.unregisterScreenShortcuts(0);
    _scrollCtrl.removeListener(_onScrollChanged);
    _urlCtrl.dispose();
    _addFocus.removeListener(_onAddFocusChanged);
    _addCtrl.dispose();
    _addFocus.dispose();
    _searchCtrl.dispose();
    _searchFocusNode.dispose();
    _demoUserCtrl.dispose();
    _demoMsgCtrl.dispose();
    _postChatCtrl.dispose();
    _scrollCtrl.dispose();
    super.dispose();
  }

  void _onAddFocusChanged() {
    if (mounted) setState(() {});
  }

  void _focusSearchField() {
    if (!mounted) return;
    _searchFocusNode.requestFocus();
    _searchCtrl.selection = TextSelection(
      baseOffset: 0,
      extentOffset: _searchCtrl.text.length,
    );
  }

  void _onScrollChanged() {
    if (!_scrollCtrl.hasClients || _isProgrammaticScroll) return;
    final pos = _scrollCtrl.position;
    final distFromBottom = pos.maxScrollExtent - pos.pixels;
    if (_autoScroll && distFromBottom > 48) {
      setState(() {
        _autoScroll = false;
      });
    } else if (!_autoScroll && distFromBottom <= 16) {
      setState(() {
        _autoScroll = true;
        _unreadWhilePaused = 0;
      });
    }
  }

  void _jumpToLatest() {
    setState(() {
      _autoScroll = true;
      _unreadWhilePaused = 0;
    });
    _animateToBottom(const Duration(milliseconds: 200));
  }

  /// 最下部へ自動スクロールする。アニメーション中に次のコメントが届いて新しいスクロールが始まると
  /// 前のアニメーションは中断され完了扱いになるが、最後に開始したものが終わるまでフラグは維持する
  void _animateToBottom(Duration duration) {
    WidgetsBinding.instance.addPostFrameCallback((_) {
      if (!mounted || !_scrollCtrl.hasClients) return;
      final token = ++_programmaticScrollToken;
      _isProgrammaticScroll = true;
      _scrollCtrl
          .animateTo(
            _scrollCtrl.position.maxScrollExtent,
            duration: duration,
            curve: Curves.easeOut,
          )
          .whenComplete(() {
            if (token == _programmaticScrollToken) {
              _isProgrammaticScroll = false;
            }
          });
    });
  }

  void _maybeScrollToBottom(List<CommentItem> comments) {
    final count = comments.length;
    final lastId = comments.isNotEmpty ? comments.last.id : null;
    if (count == _lastCommentCount && lastId == _lastCommentId) {
      return;
    }
    final delta = (count - _lastCommentCount).clamp(0, 999);
    _lastCommentCount = count;
    _lastCommentId = lastId;

    if (_autoScroll) {
      _animateToBottom(const Duration(milliseconds: 180));
    } else if (delta > 0) {
      _unreadWhilePaused += delta;
    }
  }

  Future<void> _confirmClearComments(StosupController ctrl) async {
    final p = context.palette;
    final ok = await showDialog<bool>(
      context: context,
      builder: (ctx) => AlertDialog(
        title: const Row(
          children: [
            Icon(Icons.delete_sweep_outlined, size: 22),
            SizedBox(width: 8),
            Text('コメント表示をクリアしますか？'),
          ],
        ),
        content: Text(
          'トークモニター画面上のコメント表示（${ctrl.comments.length}件）をすべてクリアします。\n'
          'リスナー名簿・カウント・オンエアレポートの記録は消えません。',
          style: TextStyle(fontSize: 13, color: p.textSecondary, height: 1.5),
        ),
        actions: [
          TextButton(
            onPressed: () => Navigator.pop(ctx, false),
            child: const Text('キャンセル'),
          ),
          FilledButton(
            style: FilledButton.styleFrom(backgroundColor: p.danger),
            onPressed: () => Navigator.pop(ctx, true),
            child: const Text('クリアする'),
          ),
        ],
      ),
    );
    if (ok == true && mounted) {
      setState(() {
        _unreadWhilePaused = 0;
        _autoScroll = true;
      });
      await ctrl.clearComments();
    }
  }

  String _formatTime(int ms) {
    final dt = DateTime.fromMillisecondsSinceEpoch(ms);
    final h = dt.hour.toString().padLeft(2, '0');
    final m = dt.minute.toString().padLeft(2, '0');
    final s = dt.second.toString().padLeft(2, '0');
    return '$h:$m:$s';
  }

  Future<void> _confirmBan(CommentItem c) async {
    final p = context.palette;
    final reasonCtrl = TextEditingController();
    final ok = await showDialog<bool>(
      context: context,
      builder: (ctx) => AlertDialog(
        title: Text('${c.userName} をアプリ内BANしますか？'),
        content: Column(
          mainAxisSize: MainAxisSize.min,
          crossAxisAlignment: CrossAxisAlignment.start,
          children: [
            Text(
              'BANされたユーザーはドローボックス・コールカウンター等に一切参加できなくなります。',
              style: TextStyle(fontSize: 13, color: p.textSecondary),
            ),
            const SizedBox(height: 12),
            TextField(
              controller: reasonCtrl,
              decoration: const InputDecoration(
                labelText: 'BAN 理由メモ（任意）',
                hintText: '例: 荒らし行為',
              ),
            ),
          ],
        ),
        actions: [
          TextButton(
            onPressed: () => Navigator.pop(ctx, false),
            child: const Text('キャンセル'),
          ),
          FilledButton(
            style: FilledButton.styleFrom(backgroundColor: p.danger),
            onPressed: () => Navigator.pop(ctx, true),
            child: const Text('BANする'),
          ),
        ],
      ),
    );
    final reason = reasonCtrl.text.trim();
    WidgetsBinding.instance.addPostFrameCallback((_) => reasonCtrl.dispose());
    if (ok == true && mounted) {
      await widget.controller.setUserBan(
        c.userId,
        c.platform,
        true,
        reason,
      );
    }
  }

  Future<void> _editUserMemo(CommentItem c) async {
    final memoCtrl = TextEditingController(text: c.userMemo);
    final ok = await showDialog<bool>(
      context: context,
      builder: (ctx) => AlertDialog(
        title: Text('${c.userName} の名前メモ'),
        content: TextField(
          controller: memoCtrl,
          maxLines: 2,
          decoration: const InputDecoration(
            labelText: 'コメント欄上に表示するメモ',
            hintText: '例: 常連さん / イラスト担当 / 前回当選者',
          ),
        ),
        actions: [
          TextButton(
            onPressed: () => Navigator.pop(ctx, false),
            child: const Text('キャンセル'),
          ),
          FilledButton(
            onPressed: () => Navigator.pop(ctx, true),
            child: const Text('保存'),
          ),
        ],
      ),
    );
    final memo = memoCtrl.text.trim();
    WidgetsBinding.instance.addPostFrameCallback((_) => memoCtrl.dispose());
    if (ok == true && mounted) {
      await widget.controller.setUserMemo(c.userId, c.platform, memo);
    }
  }

  static const _maxSimultaneousStreams = 6;

  /// 未接続時の配信リンク入力欄と「接続」ボタン
  Widget _buildLinkInputRow(StosupController ctrl, StosupPalette p) {
    void connect() {
      if (ctrl.isConnecting || _urlCtrl.text.trim().isEmpty) return;
      ctrl.connectAuto(_urlCtrl.text);
    }

    return Row(
      crossAxisAlignment: CrossAxisAlignment.start,
      children: [
        Expanded(
          child: ConstrainedBox(
            constraints: const BoxConstraints(maxWidth: 640),
            child: ValueListenableBuilder<TextEditingValue>(
              valueListenable: _urlCtrl,
              builder: (context, value, _) {
                final detected = detectPlatform(value.text);
                final hasText = value.text.trim().isNotEmpty;
                return TextField(
                  controller: _urlCtrl,
                  decoration: InputDecoration(
                    prefixIcon: Icon(
                      Icons.live_tv,
                      color: detected == null
                          ? p.textMuted
                          : _platformBadgeColor(detected, p),
                      size: 19,
                    ),
                    labelText: '配信ページのリンクを入力...',
                    hintText: '例: youtube.com/watch?v=... / twitch.tv/... / live.nicovideo.jp/watch/lv... / twitcasting.tv/...',
                    helperText: !hasText
                        ? null
                        : detected == null
                        ? '接続先を判別できません'
                        : '接続先: ${platformDisplayName(detected)}',
                    helperStyle: TextStyle(
                      fontSize: 11,
                      color: detected == null ? p.warning : p.textSecondary,
                    ),
                  ),
                  onSubmitted: (_) => connect(),
                );
              },
            ),
          ),
        ),
        const SizedBox(width: 8),
        Padding(
          padding: const EdgeInsets.only(top: 6),
          child: Row(
            mainAxisSize: MainAxisSize.min,
            children: [
              FilledButton.icon(
                onPressed: ctrl.isConnecting ? null : connect,
                icon: ctrl.isConnecting
                    ? const SizedBox(
                        width: 15,
                        height: 15,
                        child: CircularProgressIndicator(strokeWidth: 2),
                      )
                    : const Icon(Icons.play_arrow, size: 18),
                label: const Text('接続'),
              ),
              const SizedBox(width: 4),
              _buildConnectionMoreMenu(ctrl),
            ],
          ),
        ),
      ],
    );
  }

  /// 接続中の配信先一覧と、その隣に常設する「＋ 配信先を追加」入力欄
  Widget _buildDestinationStrip(StosupController ctrl, StosupPalette p) {
    final conns = ctrl.activeConnections;
    final atLimit = conns.length >= _maxSimultaneousStreams;

    Future<void> addStream() async {
      if (ctrl.isConnecting || atLimit || _addCtrl.text.trim().isEmpty) return;
      final before = ctrl.activeConnections.length;
      await ctrl.addStreamConnectionAuto(_addCtrl.text);
      if (!mounted) return;
      if (ctrl.activeConnections.length > before) _addCtrl.clear();
    }

    Future<void> switchTo() async {
      if (ctrl.isConnecting || _addCtrl.text.trim().isEmpty) return;
      await ctrl.connectAuto(_addCtrl.text);
      if (!mounted) return;
      final st = ctrl.connectionState.status;
      if (st == ConnectionStatus.connected ||
          st == ConnectionStatus.reconnecting) {
        _addCtrl.clear();
      }
    }

    final addField = ValueListenableBuilder<TextEditingValue>(
      valueListenable: _addCtrl,
      builder: (context, value, _) {
        final detected = detectPlatform(value.text);
        final hasText = value.text.trim().isNotEmpty;
        return Row(
          mainAxisSize: MainAxisSize.min,
          crossAxisAlignment: CrossAxisAlignment.start,
          children: [
            SizedBox(
              width: 340,
              child: TextField(
                key: const Key('add_destination_field'),
                controller: _addCtrl,
                focusNode: _addFocus,
                enabled: !atLimit,
                style: const TextStyle(fontSize: 13),
                decoration: InputDecoration(
                  isDense: true,
                  prefixIcon: Icon(
                    Icons.add_link,
                    size: 18,
                    color: detected == null
                        ? p.accent
                        : _platformBadgeColor(detected, p),
                  ),
                  hintText: atLimit
                      ? '同時接続は最大 $_maxSimultaneousStreams 配信までです'
                      : '配信先を追加（リンクを貼り付けて Enter）',
                  helperText: !hasText
                      ? null
                      : detected == null
                      ? '接続先を判別できません'
                      : '追加先: ${platformDisplayName(detected)}',
                  helperStyle: TextStyle(
                    fontSize: 11,
                    color: detected == null ? p.warning : p.textSecondary,
                  ),
                ),
                onSubmitted: (_) => addStream(),
              ),
            ),
            const SizedBox(width: 6),
            FilledButton.icon(
              onPressed: ctrl.isConnecting || atLimit || !hasText
                  ? null
                  : addStream,
              icon: ctrl.isConnecting
                  ? const SizedBox(
                      width: 14,
                      height: 14,
                      child: CircularProgressIndicator(strokeWidth: 2),
                    )
                  : const Icon(Icons.add, size: 17),
              label: const Text('追加'),
            ),
            if (hasText)
              Tooltip(
                message: '今の接続をすべて切断して、この配信だけに接続し直します',
                child: TextButton(
                  onPressed: ctrl.isConnecting ? null : switchTo,
                  child: const Text('切り替え'),
                ),
              ),
          ],
        );
      },
    );

    return Column(
      crossAxisAlignment: CrossAxisAlignment.start,
      children: [
        Wrap(
          spacing: 6,
          runSpacing: 8,
          crossAxisAlignment: WrapCrossAlignment.center,
          children: [
            Padding(
              padding: const EdgeInsets.only(right: 2),
              child: Text(
                '配信先 ${conns.length}/$_maxSimultaneousStreams',
                style: TextStyle(
                  fontSize: 12,
                  color: p.textSecondary,
                  fontWeight: FontWeight.w700,
                ),
              ),
            ),
            for (final ac in conns)
              InputChip(
                visualDensity: VisualDensity.compact,
                avatar: Container(
                  width: 8,
                  height: 8,
                  decoration: BoxDecoration(
                    shape: BoxShape.circle,
                    color: ac.status == ConnectionStatus.reconnecting
                        ? p.warning
                        : _platformBadgeColor(ac.platform, p),
                  ),
                ),
                tooltip: ac.isOtherChannel
                    ? '自分のチャンネル以外の配信です。コメントの取得・表示のみ行い、エールボックス等の機能には反映しません'
                    : '自分のチャンネルの配信',
                backgroundColor:
                    !ac.isOtherChannel && ctrl.hasOtherChannelConnection
                    ? Color.alphaBlend(p.accent.withValues(alpha: 0.12), p.cardBg)
                    : null,
                label: ConstrainedBox(
                  constraints: const BoxConstraints(maxWidth: 300),
                  child: Text(
                    '[${_platformShortLabel(ac.platform)}] ${ac.streamTitle.isNotEmpty ? ac.streamTitle : ac.streamId}'
                    '${ac.isOtherChannel ? ' · 取得のみ' : ''}',
                    overflow: TextOverflow.ellipsis,
                    style: const TextStyle(fontSize: 11.5),
                  ),
                ),
                deleteButtonTooltipMessage: 'この配信だけ切断',
                onDeleted: () => ctrl.disconnectStreamById(ac.connectionId),
              ),
            addField,
          ],
        ),
        if (_addFocus.hasFocus && !atLimit) _buildQuickConnectChips(ctrl, p),
      ],
    );
  }

  /// 頻度の低い操作（接続履歴・デモ配信）をまとめた「⋯」メニュー
  Widget _buildConnectionMoreMenu(StosupController ctrl) {
    return PopupMenuButton<String>(
      tooltip: 'その他の操作',
      icon: const Icon(Icons.more_horiz),
      onSelected: (v) {
        switch (v) {
          case 'history':
            _openConnectionHistoryDialog(ctrl);
          case 'demo':
            ctrl.connectDemo(autoGenerate: true);
        }
      },
      itemBuilder: (_) => [
        PopupMenuItem(
          value: 'history',
          child: ListTile(
            dense: true,
            contentPadding: EdgeInsets.zero,
            leading: const Icon(Icons.history, size: 18),
            title: Text(
              ctrl.connectionHistory.isEmpty
                  ? '接続履歴・チャンネル自動検出'
                  : '接続履歴・チャンネル自動検出 (${ctrl.connectionHistory.length})',
            ),
          ),
        ),
        PopupMenuItem(
          value: 'demo',
          enabled: !ctrl.isConnecting,
          child: const ListTile(
            dense: true,
            contentPadding: EdgeInsets.zero,
            leading: Icon(Icons.science_outlined, size: 18),
            title: Text('デモ配信で試す'),
          ),
        ),
      ],
    );
  }

  /// 登録チャンネル・お気に入り履歴のクイック接続チップ（なければ何も表示しない）
  Widget _buildQuickConnectChips(StosupController ctrl, StosupPalette p) {
    final favorites = ctrl.connectionHistory
        .where((h) => h.isFavorite)
        .take(5)
        .toList();
    if (ctrl.savedChannels.isEmpty && favorites.isEmpty) {
      return const SizedBox.shrink();
    }
    final connected =
        ctrl.connectionState.status == ConnectionStatus.connected ||
        ctrl.connectionState.status == ConnectionStatus.reconnecting;
    // 接続中はチップを押すと同時追加、未接続なら通常接続
    void open(String input, ConnectionMode? mode) {
      if (connected) {
        final m = mode ?? ctrl.detectModeFor(input);
        if (m == null) {
          ctrl.addStreamConnectionAuto(input);
        } else {
          ctrl.addStreamConnection(input, m);
        }
        _addFocus.unfocus();
        return;
      }
      _urlCtrl.text = input;
      if (mode == null) {
        ctrl.connectAuto(input);
      } else {
        ctrl.connectYouTube(input, mode);
      }
    }

    return Padding(
      padding: const EdgeInsets.only(top: 6),
      child: Wrap(
        spacing: 6,
        runSpacing: 4,
        crossAxisAlignment: WrapCrossAlignment.center,
        children: [
          Text(
            connected ? 'クイック追加:' : 'クイック接続:',
            style: TextStyle(
              fontSize: 11.5,
              color: p.textSecondary,
              fontWeight: FontWeight.w600,
            ),
          ),
          for (final ch in ctrl.savedChannels)
            ActionChip(
              visualDensity: VisualDensity.compact,
              avatar: Icon(Icons.radar, size: 14, color: p.accent),
              label: Text(ch.label, style: const TextStyle(fontSize: 11.5)),
              onPressed: ctrl.isConnecting
                  ? null
                  : () => open(ch.channelInput, null),
            ),
          for (final fav in favorites)
            ActionChip(
              visualDensity: VisualDensity.compact,
              avatar: Icon(Icons.star, size: 14, color: p.warning),
              label: Text(
                fav.streamTitle.isNotEmpty ? fav.streamTitle : fav.streamId,
                overflow: TextOverflow.ellipsis,
                style: const TextStyle(fontSize: 11.5),
              ),
              onPressed: ctrl.isConnecting
                  ? null
                  : () => open(fav.streamId, fav.mode),
            ),
        ],
      ),
    );
  }

  @override
  Widget build(BuildContext context) {
    final p = context.palette;
    final ctrl = widget.controller;
    final conn = ctrl.connectionState;
    final connected = conn.status == ConnectionStatus.connected ||
        conn.status == ConnectionStatus.reconnecting;
    final filteredComments = _applyFilter(ctrl.comments);
    _maybeScrollToBottom(filteredComments);

    return Column(
      children: [
        // 配信接続バー（URL/動画ID/チャンネル自動検出・接続履歴・お気に入りチャンネル対応）
        Container(
          padding: const EdgeInsets.all(12),
          decoration: BoxDecoration(
            color: p.sidebarBg,
            border: Border(bottom: BorderSide(color: p.border)),
          ),
          child: Column(
            crossAxisAlignment: CrossAxisAlignment.start,
            children: [
              if (connected) ...[
                // 接続中: 状態・配信名・主要操作を 1 行に集約し、その下に配信先一覧＋追加欄を常設
                Row(
                  children: [
                    _StatusChip(
                      state: conn,
                      activeCount: ctrl.activeConnections.length,
                    ),
                    const SizedBox(width: 10),
                    Expanded(
                      child: Text(
                        ctrl.activeConnections.length >= 2
                            ? '${ctrl.activeConnections.length} 配信のチャットをリアルタイム統合収集中'
                            : conn.streamTitle,
                        overflow: TextOverflow.ellipsis,
                        style: TextStyle(
                          fontWeight: FontWeight.w600,
                          color: p.textPrimary,
                        ),
                      ),
                    ),
                    const SizedBox(width: 8),
                    Tooltip(
                      message: conn.canPostChat
                          ? 'このアプリから配信チャットへ投稿できます'
                          : 'チャット投稿には OAuth 連携が必要です',
                      child: Chip(
                        visualDensity: VisualDensity.compact,
                        avatar: Icon(
                          conn.canPostChat
                              ? Icons.check_circle_outline
                              : Icons.info_outline,
                          size: 15,
                          color: conn.canPostChat ? p.success : p.warning,
                        ),
                        label: Text(
                          conn.canPostChat ? '投稿可' : '投稿不可',
                          style: const TextStyle(fontSize: 12),
                        ),
                      ),
                    ),
                    const SizedBox(width: 8),
                    _buildConnectionMoreMenu(ctrl),
                    const SizedBox(width: 4),
                    OutlinedButton.icon(
                      style: OutlinedButton.styleFrom(
                        foregroundColor: p.danger,
                        side: BorderSide(color: p.danger),
                      ),
                      onPressed: ctrl.disconnect,
                      icon: const Icon(Icons.stop, size: 17),
                      label: Text(
                        ctrl.activeConnections.length >= 2 ? '全切断' : '切断',
                      ),
                    ),
                  ],
                ),
                const SizedBox(height: 10),
                _buildDestinationStrip(ctrl, p),
              ] else ...[
                // 未接続: リンク入力と「接続」だけを前面に
                _buildLinkInputRow(ctrl, p),
                _buildQuickConnectChips(ctrl, p),
                const SizedBox(height: 8),
                Row(
                  children: [
                    _StatusChip(
                      state: conn,
                      activeCount: ctrl.activeConnections.length,
                    ),
                    const SizedBox(width: 10),
                    Expanded(
                      child: Text(
                        '配信ページのリンクを貼り付けて「接続」を押してください。動作だけ試すときは「⋯」メニューのデモ配信を使えます。',
                        style: TextStyle(
                          color: p.textSecondary,
                          fontSize: 12.5,
                        ),
                      ),
                    ),
                  ],
                ),
              ],
            ],
          ),
        ),

        // メイン領域
        Expanded(
          child: Row(
            children: [
              // コメント一覧
              Expanded(
                flex: 3,
                child: Column(
                  children: [
                    Padding(
                      padding: const EdgeInsets.symmetric(
                          horizontal: 14, vertical: 8),
                      child: Column(
                        crossAxisAlignment: CrossAxisAlignment.start,
                        children: [
                          Row(
                            children: [
                              Icon(Icons.chat_bubble_outline,
                                  size: 17, color: p.textSecondary),
                              const SizedBox(width: 8),
                              Expanded(
                                child: Text(
                                  (_searchQuery.isEmpty &&
                                          _filter == _CommentFilter.all)
                                      ? 'コメント一覧 (${ctrl.comments.length}件)'
                                      : 'コメント一覧 (表示 ${filteredComments.length} / ${ctrl.comments.length}件)',
                                  overflow: TextOverflow.ellipsis,
                                  style: const TextStyle(
                                      fontWeight: FontWeight.bold,
                                      fontSize: 14),
                                ),
                              ),
                              // コメント文字サイズ切替（小 / 標準 / 大）
                              _FontScaleSelector(
                                current: ctrl.uiPreferences.commentFontScale,
                                onSelected: (scale) => ctrl.updateUiPreferences(
                                  commentFontScale: scale,
                                ),
                              ),
                              const SizedBox(width: 6),
                              OutlinedButton.icon(
                                style: OutlinedButton.styleFrom(
                                  visualDensity: VisualDensity.compact,
                                ),
                                onPressed: () => _openNgWordDialog(ctrl),
                                icon: Icon(
                                  Icons.shield_outlined,
                                  size: 15,
                                  color: ctrl.featureFlags.ngWordFilterEnabled
                                      ? p.accent
                                      : p.textMuted,
                                ),
                                label: Text(
                                  'NG防御 (${ctrl.ngWordRules.where((r) => r.enabled).length})',
                                  style: const TextStyle(fontSize: 12),
                                ),
                              ),
                              const SizedBox(width: 6),
                              Tooltip(
                                message: _autoScroll
                                    ? '自動スクロール ON（上にスクロールすると自動停止）'
                                    : '自動スクロール 一時停止中',
                                child: Row(
                                  mainAxisSize: MainAxisSize.min,
                                  children: [
                                    Text('追従',
                                        style: TextStyle(
                                            fontSize: 12,
                                            color: p.textSecondary)),
                                    Switch(
                                      value: _autoScroll,
                                      onChanged: (v) {
                                        if (v) {
                                          _jumpToLatest();
                                        } else {
                                          setState(() => _autoScroll = false);
                                        }
                                      },
                                    ),
                                  ],
                                ),
                              ),
                              TextButton.icon(
                                onPressed: ctrl.comments.isEmpty
                                    ? null
                                    : () => _confirmClearComments(ctrl),
                                icon: const Icon(Icons.delete_sweep, size: 17),
                                label: const Text('クリア'),
                              ),
                              IconButton(
                                key: const Key('right_panel_toggle'),
                                tooltip: _rightPanelCollapsed
                                    ? '右パネルを表示'
                                    : '右パネルを折りたたむ',
                                visualDensity: VisualDensity.compact,
                                onPressed: () => setState(() =>
                                    _rightPanelCollapsed =
                                        !_rightPanelCollapsed),
                                icon: Icon(
                                  _rightPanelCollapsed
                                      ? Icons.chevron_left
                                      : Icons.chevron_right,
                                  size: 19,
                                  color: p.textSecondary,
                                ),
                              ),
                            ],
                          ),
                          const SizedBox(height: 6),
                          Wrap(
                            spacing: 8,
                            runSpacing: 6,
                            children: [
                              FeatureToggleSwitch(
                                label: 'トークモニター',
                                enabled: ctrl.featureFlags.commentDisplayEnabled,
                                onChanged: (v) => ctrl.setFeatureEnabled(
                                  commentDisplay: v,
                                  featureLabel: 'トークモニター',
                                ),
                              ),
                              FeatureToggleSwitch(
                                label: '名前メモ',
                                enabled:
                                    ctrl.featureFlags.userMemoDisplayEnabled,
                                onChanged: (v) => ctrl.setFeatureEnabled(
                                  userMemoDisplay: v,
                                  featureLabel: '名前メモ表示',
                                ),
                              ),
                              FeatureToggleSwitch(
                                label: 'スポットテロップ',
                                enabled: ctrl.featureFlags.pickupEnabled,
                                onChanged: (v) => ctrl.setFeatureEnabled(
                                  pickup: v,
                                  featureLabel: 'スポットテロップ',
                                ),
                              ),
                              FeatureToggleSwitch(
                                label: 'NGワード防御',
                                enabled: ctrl.featureFlags.ngWordFilterEnabled,
                                onChanged: (v) => ctrl.setFeatureEnabled(
                                  ngWordFilter: v,
                                  featureLabel: 'NGワード防御',
                                ),
                              ),
                            ],
                          ),
                          const SizedBox(height: 8),
                          if (ctrl.hasOtherChannelConnection) ...[
                            _OwnChannelLegend(palette: p),
                            const SizedBox(height: 8),
                          ],
                          // 検索 & フィルタバー
                          Row(
                            children: [
                              SizedBox(
                                width: 220,
                                child: TextField(
                                  controller: _searchCtrl,
                                  focusNode: _searchFocusNode,
                                  decoration: InputDecoration(
                                    isDense: true,
                                    prefixIcon: const Icon(Icons.search, size: 16),
                                    hintText: '本文・名前・メモを検索 (Ctrl+F)',
                                    suffixIcon: _searchQuery.isEmpty
                                        ? null
                                        : IconButton(
                                            icon: const Icon(Icons.close, size: 15),
                                            onPressed: () {
                                              _searchCtrl.clear();
                                              setState(() => _searchQuery = '');
                                            },
                                          ),
                                  ),
                                  onChanged: (v) => setState(
                                      () => _searchQuery = v.trim().toLowerCase()),
                                ),
                              ),
                              const SizedBox(width: 8),
                              Expanded(
                                child: SingleChildScrollView(
                                  scrollDirection: Axis.horizontal,
                                  child: Row(
                                    children: [
                                      _buildFilterChip(_CommentFilter.all, 'すべて'),
                                      _buildFilterChip(_CommentFilter.unread, '未読のみ'),
                                      _buildFilterChip(_CommentFilter.firstTime, '初見'),
                                      _buildFilterChip(_CommentFilter.member, 'メンバー'),
                                      _buildFilterChip(_CommentFilter.monetization, 'エール'),
                                      _buildFilterChip(_CommentFilter.highlighted, 'ハイライト'),
                                      _buildFilterChip(_CommentFilter.question, '質問(?)'),
                                      _buildFilterChip(_CommentFilter.ngFlagged, 'NG該当'),
                                      const SizedBox(width: 6),
                                      _buildPlatformFilterChip(null, '全サイト'),
                                      _buildPlatformFilterChip(
                                          PlatformKind.youTube, 'YT'),
                                      _buildPlatformFilterChip(
                                          PlatformKind.twitch, 'TW'),
                                      _buildPlatformFilterChip(
                                          PlatformKind.niconico, 'ニコ生'),
                                      _buildPlatformFilterChip(
                                          PlatformKind.twitCasting, 'キャス'),
                                      const SizedBox(width: 8),
                                      OutlinedButton.icon(
                                        onPressed: filteredComments.isEmpty
                                            ? null
                                            : () => ctrl.markCommentsRead(
                                                  filteredComments
                                                      .map((c) => c.id)
                                                      .toList(),
                                                ),
                                        icon: const Icon(Icons.done_all, size: 14),
                                        label: const Text('表示中を既読'),
                                        style: OutlinedButton.styleFrom(
                                          visualDensity: VisualDensity.compact,
                                          padding: const EdgeInsets.symmetric(
                                            horizontal: 10,
                                            vertical: 6,
                                          ),
                                          textStyle: const TextStyle(fontSize: 12),
                                        ),
                                      ),
                                      if (ctrl.readCommentIds.isNotEmpty) ...[
                                        const SizedBox(width: 6),
                                        TextButton(
                                          onPressed: ctrl.clearReadComments,
                                          style: TextButton.styleFrom(
                                            visualDensity: VisualDensity.compact,
                                            padding: const EdgeInsets.symmetric(
                                              horizontal: 8,
                                              vertical: 6,
                                            ),
                                            textStyle: const TextStyle(fontSize: 12),
                                          ),
                                          child: Text(
                                            '既読クリア (${ctrl.readCommentIds.length})',
                                          ),
                                        ),
                                      ],
                                    ],
                                  ),
                                ),
                              ),
                            ],
                          ),
                        ],
                      ),
                    ),
                    const Divider(height: 1),
                    if (ctrl.pickedComment.comment != null)
                      Container(
                        width: double.infinity,
                        padding: const EdgeInsets.symmetric(
                            horizontal: 14, vertical: 8),
                        decoration: BoxDecoration(
                          color: p.accent.withValues(alpha: 0.12),
                          border: Border(bottom: BorderSide(color: p.border)),
                        ),
                        child: Row(
                          children: [
                            Icon(Icons.push_pin, size: 16, color: p.accent),
                            const SizedBox(width: 8),
                            Expanded(
                              child: Text(
                                'スポットテロップ表示中: ${ctrl.pickedComment.comment!.userName}「${ctrl.pickedComment.comment!.message}」',
                                maxLines: 1,
                                overflow: TextOverflow.ellipsis,
                                style: TextStyle(
                                  fontSize: 12.5,
                                  fontWeight: FontWeight.w600,
                                  color: p.textPrimary,
                                ),
                              ),
                            ),
                            const SizedBox(width: 8),
                            OutlinedButton.icon(
                              style: OutlinedButton.styleFrom(
                                visualDensity: VisualDensity.compact,
                              ),
                              onPressed: ctrl.clearPickedComment,
                              icon: const Icon(Icons.close, size: 14),
                              label: const Text('解除'),
                            ),
                          ],
                        ),
                      ),
                    if (!ctrl.featureFlags.commentDisplayEnabled)
                      Padding(
                        padding: const EdgeInsets.fromLTRB(14, 12, 14, 0),
                        child: FeatureDisabledBanner(
                          featureName: 'トークモニター',
                          description:
                              '新規コメントのアプリ内表示および OBS トークモニター配信を一時停止しています。',
                          onEnable: () => ctrl.setFeatureEnabled(
                            commentDisplay: true,
                            featureLabel: 'トークモニター',
                          ),
                        ),
                      ),
                    Expanded(
                      child: filteredComments.isEmpty
                          ? Center(
                              child: SingleChildScrollView(
                                padding: const EdgeInsets.all(20),
                                child: Column(
                                  mainAxisSize: MainAxisSize.min,
                                  children: [
                                    if (!ctrl.uiPreferences.quickStartDismissed &&
                                        ctrl.comments.isEmpty &&
                                        !connected) ...[
                                      _QuickStartCard(
                                        onTryDemo: ctrl.isConnecting
                                            ? null
                                            : () => ctrl.connectDemo(
                                                  autoGenerate: true,
                                                ),
                                        onOpenOverlay: () =>
                                            ctrl.navigateToTab(10),
                                        onOpenSettings: () =>
                                            ctrl.navigateToTab(14),
                                        onDismiss: () =>
                                            ctrl.updateUiPreferences(
                                          quickStartDismissed: true,
                                        ),
                                      ),
                                      const SizedBox(height: 18),
                                    ],
                                    Icon(Icons.forum_outlined,
                                        size: 40, color: p.textMuted),
                                    const SizedBox(height: 10),
                                    Text(
                                      ctrl.comments.isEmpty
                                          ? 'コメントがまだありません'
                                          : '検索・フィルタ条件に一致するコメントがありません',
                                      style: TextStyle(
                                          fontSize: 15, color: p.textSecondary),
                                    ),
                                    const SizedBox(height: 4),
                                    Text(
                                      ctrl.comments.isEmpty
                                          ? 'YouTube・Twitch・ニコ生・ツイキャスの配信 URL を入力するか、メニューから「デモ配信」を起動するとコメントが表示されます。'
                                          : 'キーワードやフィルタを「すべて」に戻すと全コメントが表示されます。',
                                      style: TextStyle(
                                          fontSize: 12.5, color: p.textMuted),
                                      textAlign: TextAlign.center,
                                    ),
                                  ],
                                ),
                              ),
                            )
                          : Stack(
                              children: [
                                ListView.builder(
                                  controller: _scrollCtrl,
                                  padding: const EdgeInsets.fromLTRB(
                                      12, 12, 12, 48),
                                  itemCount: filteredComments.length,
                                  itemBuilder: (context, idx) {
                                    final c = filteredComments[idx];
                                    final isPicked =
                                        ctrl.pickedComment.comment?.id == c.id;
                                    return RepaintBoundary(
                                      key: ValueKey(c.id),
                                      child: _CommentBubbleCard(
                                        comment: c,
                                        showMemo: ctrl.featureFlags
                                            .userMemoDisplayEnabled,
                                        pickupEnabled:
                                            ctrl.featureFlags.pickupEnabled,
                                        isPicked: isPicked,
                                        isRead: ctrl.isCommentRead(c.id),
                                        fontScale: ctrl
                                            .uiPreferences.commentFontScale,
                                        ownChannelTint:
                                            ctrl.hasOtherChannelConnection,
                                        timeLabel: _formatTime(c.timestampMs),
                                        onReadToggle: () =>
                                            ctrl.toggleCommentRead(c.id),
                                        onPickToggle: () =>
                                            ctrl.togglePickComment(c),
                                        onMemoTap: () => _editUserMemo(c),
                                        onBanTap: () => _confirmBan(c),
                                        onUnbanTap: () => ctrl.setUserBan(
                                            c.userId, c.platform, false, ''),
                                      ),
                                    );
                                  },
                                ),
                                if (!_autoScroll)
                                  Positioned(
                                    left: 0,
                                    right: 0,
                                    bottom: 12,
                                    child: Center(
                                      child: FilledButton.icon(
                                        key: const Key('jump_to_latest_btn'),
                                        onPressed: _jumpToLatest,
                                        icon: const Icon(Icons.arrow_downward,
                                            size: 15),
                                        label: Text(
                                          _unreadWhilePaused > 0
                                              ? '最新へ戻る（新着 $_unreadWhilePaused件）'
                                              : '最新へ戻る',
                                        ),
                                      ),
                                    ),
                                  ),
                              ],
                            ),
                    ),
                  ],
                ),
              ),

              if (!_rightPanelCollapsed) const VerticalDivider(width: 1),

              // 右サイドパネル（1クリック折りたたみ対応）
              if (!_rightPanelCollapsed)
                SizedBox(
                  width: 310,
                child: ListView(
                  padding: const EdgeInsets.all(12),
                  children: [
                    // 初見カウンター速報
                    Card(
                      child: Padding(
                        padding: const EdgeInsets.symmetric(
                            horizontal: 12, vertical: 10),
                        child: Column(
                          crossAxisAlignment: CrossAxisAlignment.start,
                          children: [
                            Row(
                              children: [
                                Expanded(
                                  child: Column(
                                    crossAxisAlignment:
                                        CrossAxisAlignment.start,
                                    children: [
                                      const Text('本日の初見さん',
                                          style: TextStyle(
                                              fontWeight: FontWeight.bold,
                                              fontSize: 13)),
                                      Text(
                                        ctrl.featureFlags
                                                .firstTimeCounterEnabled
                                            ? '累計検知 ${ctrl.firstTimeState.totalDetectedAllTime}人'
                                            : 'ウェルカムカウンター OFF',
                                        style: TextStyle(
                                            fontSize: 11,
                                            color: p.textSecondary),
                                      ),
                                    ],
                                  ),
                                ),
                                Text(
                                  ctrl.firstTimeState.count.toString(),
                                  style: TextStyle(
                                    fontSize: 26,
                                    fontWeight: FontWeight.w800,
                                    color: AppTheme.parseCssHex(
                                      ctrl.firstTimeState.config.accentColor,
                                      fallback: p.success,
                                    ),
                                  ),
                                ),
                              ],
                            ),
                            if (ctrl.firstTimeState.config
                                    .showFirstTimerProfile &&
                                ctrl.firstTimeState.recentUsers.isNotEmpty) ...[
                              const Divider(height: 14),
                              ...ctrl.firstTimeState.recentUsers.take(3).map(
                                    (u) => Padding(
                                      padding: const EdgeInsets.only(bottom: 4),
                                      child: Row(
                                        children: [
                                          UserAvatar(
                                            name: u.userName,
                                            iconUrl: u.userIconUrl,
                                            radius: 10,
                                          ),
                                          const SizedBox(width: 6),
                                          Expanded(
                                            child: Text(
                                              u.userName,
                                              overflow: TextOverflow.ellipsis,
                                              style:
                                                  const TextStyle(fontSize: 12),
                                            ),
                                          ),
                                        ],
                                      ),
                                    ),
                                  ),
                            ],
                          ],
                        ),
                      ),
                    ),
                    const SizedBox(height: 12),
                    Row(
                      children: [
                        const Text(
                          '稼働中コールカウンター',
                          style: TextStyle(
                              fontWeight: FontWeight.bold, fontSize: 13.5),
                        ),
                        if (!ctrl.featureFlags.wordCounterEnabled) ...[
                          const SizedBox(width: 8),
                          Text(
                            '(機能OFF)',
                            style: TextStyle(fontSize: 11.5, color: p.warning),
                          ),
                        ],
                      ],
                    ),
                    const SizedBox(height: 8),
                    if (ctrl.wordCounters.where((e) => e.enabled).isEmpty)
                      Card(
                        child: Padding(
                          padding: const EdgeInsets.all(12),
                          child: Text('有効なカウンターがありません',
                              style: TextStyle(color: p.textSecondary)),
                        ),
                      )
                    else
                      ...ctrl.wordCounters.where((e) => e.enabled).map((wc) {
                        final accent = AppTheme.parseCssHex(wc.accentColor,
                            fallback: p.accent);
                        return Padding(
                          padding: const EdgeInsets.only(bottom: 8),
                          child: Card(
                            child: Padding(
                              padding: const EdgeInsets.symmetric(
                                  horizontal: 12, vertical: 9),
                              child: Row(
                                children: [
                                  Expanded(
                                    child: Column(
                                      crossAxisAlignment:
                                          CrossAxisAlignment.start,
                                      children: [
                                        Text(wc.name,
                                            style: const TextStyle(
                                                fontWeight: FontWeight.w600,
                                                fontSize: 13)),
                                        Text(
                                          wc.maxPerAccount != null
                                              ? '1人${wc.maxPerAccount}回まで'
                                              : '上限なし',
                                          style: TextStyle(
                                              fontSize: 11,
                                              color: p.textSecondary),
                                        ),
                                      ],
                                    ),
                                  ),
                                  Text(
                                    wc.totalCount.toString(),
                                    style: TextStyle(
                                      fontSize: 24,
                                      fontWeight: FontWeight.w800,
                                      color: accent,
                                    ),
                                  ),
                                ],
                              ),
                            ),
                          ),
                        );
                      }),
                    const SizedBox(height: 12),

                    // 配信チャットへ直接投稿
                    Card(
                      child: Padding(
                        padding: const EdgeInsets.all(12),
                        child: Column(
                          crossAxisAlignment: CrossAxisAlignment.start,
                          children: [
                            const Text('配信チャットへ投稿',
                                style: TextStyle(
                                    fontWeight: FontWeight.bold,
                                    fontSize: 13.5)),
                            const SizedBox(height: 8),
                            TextField(
                              controller: _postChatCtrl,
                              maxLines: 2,
                              decoration: const InputDecoration(
                                hintText: '配信チャットに送るメッセージ...',
                              ),
                            ),
                            const SizedBox(height: 8),
                            SizedBox(
                              width: double.infinity,
                              child: FilledButton.icon(
                                onPressed: connected && conn.canPostChat
                                    ? () {
                                        final t = _postChatCtrl.text.trim();
                                        if (t.isNotEmpty) {
                                          ctrl.postChat(t);
                                          _postChatCtrl.clear();
                                        }
                                      }
                                    : null,
                                icon: const Icon(Icons.send, size: 15),
                                label: const Text('チャット送信'),
                              ),
                            ),
                          ],
                        ),
                      ),
                    ),
                    const SizedBox(height: 10),

                    // テストコメント手動送信
                    Card(
                      child: Padding(
                        padding: const EdgeInsets.all(12),
                        child: Column(
                          crossAxisAlignment: CrossAxisAlignment.start,
                          children: [
                            const Text('テストコメント手動送信',
                                style: TextStyle(
                                    fontWeight: FontWeight.bold,
                                    fontSize: 13.5)),
                            const SizedBox(height: 4),
                            Text(
                              '接続中に任意のコメントを流して色変化・カウント・抽選をテストできます。',
                              style: TextStyle(
                                  fontSize: 11.5, color: p.textSecondary),
                            ),
                            const SizedBox(height: 8),
                            TextField(
                              controller: _demoUserCtrl,
                              decoration:
                                  const InputDecoration(labelText: '視聴者名'),
                            ),
                            const SizedBox(height: 8),
                            TextField(
                              controller: _demoMsgCtrl,
                              decoration: const InputDecoration(
                                labelText: 'コメント本文',
                                hintText: '例: 初見です！参加します！草',
                              ),
                              onSubmitted: (_) => _sendTestComment(ctrl),
                            ),
                            const SizedBox(height: 8),
                            SizedBox(
                              width: double.infinity,
                              child: OutlinedButton.icon(
                                onPressed: connected
                                    ? () => _sendTestComment(ctrl)
                                    : null,
                                icon: const Icon(Icons.add_comment, size: 15),
                                label: const Text('テストコメント送信'),
                              ),
                            ),
                          ],
                        ),
                      ),
                    ),
                  ],
                ),
              ),
            ],
          ),
        ),
      ],
    );
  }

  List<CommentItem> _applyFilter(List<CommentItem> source) {
    // デフォルト（フィルタなし・検索語なし）は毎ビルドの 400 件コピーを回避してゼロコピー返却
    if (_filter == _CommentFilter.all &&
        _platformFilter == null &&
        _searchQuery.isEmpty) {
      return source;
    }
    final rev = widget.controller.topicRevision(StosupTopic.comments);
    final lastId = source.isNotEmpty ? source.last.id : null;
    if (identical(_cachedFilterCtrl, widget.controller) &&
        _cachedCommentsRev == rev &&
        _cachedSourceLen == source.length &&
        _cachedSourceLastId == lastId &&
        _cachedFilterMode == _filter &&
        _cachedPlatformFilter == _platformFilter &&
        _cachedFilterQuery == _searchQuery) {
      return _cachedFilteredComments;
    }
    final result = source.where((c) {
      if (_platformFilter != null && c.platform != _platformFilter) {
        return false;
      }
      if (_searchQuery.isNotEmpty) {
        final hit = c.message.toLowerCase().contains(_searchQuery) ||
            c.userName.toLowerCase().contains(_searchQuery) ||
            c.userMemo.toLowerCase().contains(_searchQuery);
        if (!hit) return false;
      }
      switch (_filter) {
        case _CommentFilter.all:
          return true;
        case _CommentFilter.unread:
          return !widget.controller.isCommentRead(c.id);
        case _CommentFilter.firstTime:
          return c.isFirstTime;
        case _CommentFilter.member:
          return c.isMember;
        case _CommentFilter.monetization:
          return c.eventKind != null;
        case _CommentFilter.highlighted:
          return c.bubbleBgColor != null;
        case _CommentFilter.question:
          return c.message.contains('?') ||
              c.message.contains('？') ||
              c.message.contains('質問');
        case _CommentFilter.ngFlagged:
          return c.isNgMasked || c.hiddenFromOverlay;
      }
    }).toList();
    _cachedFilterCtrl = widget.controller;
    _cachedCommentsRev = rev;
    _cachedSourceLen = source.length;
    _cachedSourceLastId = lastId;
    _cachedFilterMode = _filter;
    _cachedPlatformFilter = _platformFilter;
    _cachedFilterQuery = _searchQuery;
    _cachedFilteredComments = result;
    return result;
  }

  Widget _buildPlatformFilterChip(PlatformKind? target, String label) {
    final selected = _platformFilter == target;
    return Padding(
      padding: const EdgeInsets.only(right: 5),
      child: ChoiceChip(
        label: Text(label, style: const TextStyle(fontSize: 11.5)),
        selected: selected,
        visualDensity: VisualDensity.compact,
        onSelected: (_) => setState(() => _platformFilter = target),
      ),
    );
  }

  Widget _buildFilterChip(_CommentFilter target, String label) {
    final selected = _filter == target;
    return Padding(
      padding: const EdgeInsets.only(right: 6),
      child: ChoiceChip(
        visualDensity: VisualDensity.compact,
        label: Text(label, style: const TextStyle(fontSize: 11.5)),
        selected: selected,
        onSelected: (_) => setState(() => _filter = target),
      ),
    );
  }

  Future<void> _openConnectionHistoryDialog(StosupController ctrl) async {
    await showDialog<void>(
      context: context,
      builder: (_) => _ConnectionHistoryDialog(
        controller: ctrl,
        onSelectUrl: (url, mode) {
          _urlCtrl.text = url;
          if (mode == null) {
            ctrl.connectAuto(url);
          } else {
            ctrl.connectYouTube(url, mode);
          }
        },
      ),
    );
  }

  Future<void> _openNgWordDialog(StosupController ctrl) async {
    await showDialog<void>(
      context: context,
      builder: (_) => _NgWordManagerDialog(controller: ctrl),
    );
  }

  void _sendTestComment(StosupController ctrl) {
    final msg = _demoMsgCtrl.text.trim();
    if (msg.isEmpty) return;
    final name = _demoUserCtrl.text.trim();
    ctrl.sendDemoComment('', name, msg);
    _demoMsgCtrl.clear();
  }
}

class _StatusChip extends StatelessWidget {
  const _StatusChip({required this.state, this.activeCount = 0});
  final ConnectionStateDto state;
  final int activeCount;

  @override
  Widget build(BuildContext context) {
    final p = context.palette;
    late Color color;
    late String label;
    if (activeCount >= 2 &&
        (state.status == ConnectionStatus.connected ||
            state.status == ConnectionStatus.reconnecting)) {
      color = p.accent;
      label = 'マルチ接続中 ($activeCount枠)';
    } else {
      switch (state.status) {
        case ConnectionStatus.connected:
          switch (state.platform) {
            case PlatformKind.twitch:
              color = const Color(0xFF9146FF);
              label = 'Twitch 接続中';
            case PlatformKind.niconico:
              color = const Color(0xFF60A5FA);
              label = 'ニコ生 接続中';
            case PlatformKind.twitCasting:
              color = const Color(0xFF0EA5E9);
              label = 'ツイキャス 接続中';
            case PlatformKind.demo:
              color = p.success;
              label = 'デモ配信中';
            case PlatformKind.youTube:
              color = p.success;
              label = 'YouTube 接続中';
          }
        case ConnectionStatus.connecting:
          color = p.warning;
          label = '接続中...';
        case ConnectionStatus.reconnecting:
          color = p.warning;
          label = '自動再接続中 (${state.reconnectAttempt}/10)';
        case ConnectionStatus.error:
          color = p.danger;
          label = '接続エラー';
        case ConnectionStatus.disconnected:
          color = p.textMuted;
          label = '未接続';
      }
    }
    return Container(
      padding: const EdgeInsets.symmetric(horizontal: 9, vertical: 3),
      decoration: BoxDecoration(
        color: color.withValues(alpha: 0.14),
        borderRadius: BorderRadius.circular(5),
        border: Border.all(color: color.withValues(alpha: 0.6)),
      ),
      child: Row(
        mainAxisSize: MainAxisSize.min,
        children: [
          Container(
            width: 7,
            height: 7,
            decoration: BoxDecoration(color: color, shape: BoxShape.circle),
          ),
          const SizedBox(width: 6),
          Text(
            label,
            style: TextStyle(
              color: color,
              fontWeight: FontWeight.w700,
              fontSize: 12,
            ),
          ),
        ],
      ),
    );
  }
}

/// 他チャンネルの配信を同時に表示しているときの色分けの凡例
class _OwnChannelLegend extends StatelessWidget {
  const _OwnChannelLegend({required this.palette});

  final StosupPalette palette;

  @override
  Widget build(BuildContext context) {
    final p = palette;
    final style = TextStyle(fontSize: 11.5, color: p.textSecondary);
    return Wrap(
      spacing: 14,
      runSpacing: 4,
      crossAxisAlignment: WrapCrossAlignment.center,
      children: [
        Row(
          mainAxisSize: MainAxisSize.min,
          children: [
            Container(
              width: 14,
              height: 14,
              decoration: BoxDecoration(
                color: Color.alphaBlend(
                    p.accent.withValues(alpha: 0.12), p.cardBg),
                border: Border.all(color: p.border),
                borderRadius: BorderRadius.circular(3),
              ),
            ),
            const SizedBox(width: 6),
            Text('色付き = 自分のチャンネルのコメント', style: style),
          ],
        ),
        Row(
          mainAxisSize: MainAxisSize.min,
          children: [
            Icon(Icons.visibility_outlined, size: 14, color: p.textMuted),
            const SizedBox(width: 6),
            Text('= 他チャンネルの配信（表示のみ）', style: style),
          ],
        ),
      ],
    );
  }
}

class _CommentBubbleCard extends StatelessWidget {
  const _CommentBubbleCard({
    required this.comment,
    required this.showMemo,
    required this.pickupEnabled,
    required this.isPicked,
    required this.isRead,
    required this.timeLabel,
    required this.onReadToggle,
    required this.onPickToggle,
    required this.onMemoTap,
    required this.onBanTap,
    required this.onUnbanTap,
    this.fontScale = 'md',
    this.ownChannelTint = false,
  });

  final CommentItem comment;
  final bool showMemo;
  final bool pickupEnabled;
  final bool isPicked;
  final bool isRead;
  final String fontScale;
  final String timeLabel;
  final VoidCallback onReadToggle;
  final VoidCallback onPickToggle;
  final VoidCallback onMemoTap;
  final VoidCallback onBanTap;
  final VoidCallback onUnbanTap;

  /// 他チャンネルの配信も同時に表示しているとき、自分のチャンネルのコメントに薄い背景色を付ける
  final bool ownChannelTint;

  @override
  Widget build(BuildContext context) {
    final p = context.palette;
    final double bodyFontSize;
    final double nameFontSize;
    final double emojiSize;
    final double avatarRadius;
    switch (fontScale) {
      case 'sm':
        bodyFontSize = 12.5;
        nameFontSize = 11.5;
        emojiSize = 18;
        avatarRadius = 15;
      case 'lg':
        bodyFontSize = 16.5;
        nameFontSize = 14.0;
        emojiSize = 26;
        avatarRadius = 19;
      default:
        bodyFontSize = 14.0;
        nameFontSize = 12.5;
        emojiSize = 22;
        avatarRadius = 17;
    }
    final isMonetization = comment.eventKind != null;
    final eventAccent = isMonetization
        ? AppTheme.parseCssHex(comment.eventAccentColor, fallback: p.warning)
        : null;
    final isHighlighted = comment.bubbleBgColor != null;
    final isOther = comment.fromOtherChannel;
    final showOwnTint = ownChannelTint && !isOther;
    final bg = isHighlighted
        ? AppTheme.parseCssHex(comment.bubbleBgColor, fallback: p.cardBg)
        : (eventAccent != null
            ? eventAccent.withValues(alpha: 0.14)
            : (showOwnTint
                ? Color.alphaBlend(p.accent.withValues(alpha: 0.12), p.cardBg)
                : p.cardBg));
    final fg = comment.bubbleTextColor != null
        ? AppTheme.parseCssHex(comment.bubbleTextColor, fallback: p.textPrimary)
        : p.textPrimary;
    final border = comment.bubbleBorderColor != null
        ? AppTheme.parseCssHex(comment.bubbleBorderColor, fallback: p.border)
        : (isPicked
            ? p.accent
            : (eventAccent ?? p.border));

    return Padding(
      padding: const EdgeInsets.only(bottom: 8),
      child: Opacity(
        opacity: comment.isBanned ? 0.45 : (isRead ? 0.62 : 1.0),
        child: Row(
          crossAxisAlignment: CrossAxisAlignment.start,
          children: [
            UserAvatar(
              name: comment.userName,
              iconUrl: comment.userIconUrl,
              radius: avatarRadius,
            ),
            const SizedBox(width: 10),
            Expanded(
              child: Container(
                key: showOwnTint ? ValueKey('own_channel_tint_${comment.id}') : null,
                padding:
                    const EdgeInsets.symmetric(horizontal: 12, vertical: 8),
                decoration: BoxDecoration(
                  color: bg,
                  borderRadius: const BorderRadius.only(
                    topLeft: Radius.circular(3),
                    topRight: Radius.circular(8),
                    bottomLeft: Radius.circular(8),
                    bottomRight: Radius.circular(8),
                  ),
                  border: Border.all(
                    color: comment.isBanned ? p.danger : border,
                    width:
                        (isHighlighted || isPicked || isMonetization) ? 1.8 : 1.0,
                  ),
                ),
                child: Column(
                  crossAxisAlignment: CrossAxisAlignment.start,
                  children: [
                    Row(
                      children: [
                        Flexible(
                          child: Wrap(
                            spacing: 6,
                            runSpacing: 4,
                            crossAxisAlignment: WrapCrossAlignment.center,
                            children: [
                              if (comment.platform != PlatformKind.demo)
                                _PlatformFavicon(
                                  key: ValueKey(
                                      'platform_favicon_${comment.id}'),
                                  platform: comment.platform,
                                  size: 14,
                                ),
                              Text(
                                comment.userName,
                                style: TextStyle(
                                  color: fg.withValues(alpha: 0.9),
                                  fontWeight: FontWeight.bold,
                                  fontSize: nameFontSize,
                                ),
                              ),
                              if (comment.platform != PlatformKind.demo)
                                _MiniBadge(
                                  _platformShortLabel(comment.platform),
                                  _platformBadgeColor(comment.platform, p),
                                  Colors.white,
                                ),
                              if (showMemo && comment.userMemo.isNotEmpty)
                                InkWell(
                                  onTap: onMemoTap,
                                  borderRadius: BorderRadius.circular(4),
                                  child: Container(
                                    padding: const EdgeInsets.symmetric(
                                        horizontal: 6, vertical: 1),
                                    decoration: BoxDecoration(
                                      color: p.accent.withValues(alpha: 0.16),
                                      borderRadius: BorderRadius.circular(4),
                                      border: Border.all(
                                        color: p.accent.withValues(alpha: 0.45),
                                      ),
                                    ),
                                    child: Row(
                                      mainAxisSize: MainAxisSize.min,
                                      children: [
                                        Icon(Icons.note_outlined,
                                            size: 11, color: p.accent),
                                        const SizedBox(width: 3),
                                        Text(
                                          comment.userMemo,
                                          style: TextStyle(
                                            color: fg,
                                            fontSize: 11,
                                            fontWeight: FontWeight.w600,
                                          ),
                                        ),
                                      ],
                                    ),
                                  ),
                                ),
                              if (isMonetization &&
                                  (comment.amountDisplay?.isNotEmpty ?? false))
                                _MiniBadge(
                                  comment.amountDisplay!,
                                  eventAccent ?? p.warning,
                                  Colors.black,
                                ),
                              if (comment.isFirstTime)
                                _MiniBadge('初見', p.success, Colors.white),
                              if (comment.isOwner)
                                _MiniBadge('配信者', p.warning, Colors.black),
                              if (comment.isModerator)
                                _MiniBadge('MOD', p.accent, Colors.white),
                              if (comment.isMember)
                                _MiniBadge('メンバー', p.success, Colors.white),
                              if (comment.isBanned)
                                _MiniBadge('BAN', p.danger, Colors.white),
                              if (comment.hiddenFromOverlay)
                                _MiniBadge('OBS非表示', p.warning, Colors.black),
                              if (comment.isNgMasked)
                                _MiniBadge('NG伏せ字', p.textMuted, Colors.white),
                            ],
                          ),
                        ),
                        const SizedBox(width: 8),
                        Text(
                          timeLabel,
                          style: TextStyle(
                            color: fg.withValues(alpha: 0.55),
                            fontSize: 11,
                          ),
                        ),
                        if (isRead) ...[
                          const SizedBox(width: 4),
                          _MiniBadge('読了', p.success, Colors.white),
                        ],
                        const SizedBox(width: 2),
                        IconButton(
                          tooltip: isRead ? '未読に戻す' : '読了（既読）マークを付ける',
                          visualDensity: VisualDensity.compact,
                          padding: EdgeInsets.zero,
                          constraints: const BoxConstraints(
                            minWidth: 26,
                            minHeight: 26,
                          ),
                          onPressed: onReadToggle,
                          icon: Icon(
                            isRead
                                ? Icons.check_circle
                                : Icons.check_circle_outline,
                            size: 15,
                            color: isRead
                                ? p.success
                                : fg.withValues(alpha: 0.58),
                          ),
                        ),
                        if (isOther) ...[
                          const SizedBox(width: 4),
                          Tooltip(
                            message: '自分のチャンネル以外の配信のコメント（表示のみ・各機能には反映しません）',
                            child: Icon(
                              Icons.visibility_outlined,
                              key: ValueKey('other_channel_mark_${comment.id}'),
                              size: 15,
                              color: fg.withValues(alpha: 0.5),
                            ),
                          ),
                        ],
                        if (pickupEnabled && !isOther) ...[
                          const SizedBox(width: 2),
                          IconButton(
                            tooltip: isPicked
                                ? 'スポットテロップを解除'
                                : 'スポットテロップに表示',
                            visualDensity: VisualDensity.compact,
                            padding: EdgeInsets.zero,
                            constraints: const BoxConstraints(
                              minWidth: 26,
                              minHeight: 26,
                            ),
                            onPressed: onPickToggle,
                            icon: Icon(
                              isPicked
                                  ? Icons.push_pin
                                  : Icons.push_pin_outlined,
                              size: 15,
                              color: isPicked
                                  ? p.accent
                                  : fg.withValues(alpha: 0.6),
                            ),
                          ),
                        ],
                        if (!isOther) const SizedBox(width: 2),
                        if (!isOther)
                        PopupMenuButton<String>(
                          icon: Icon(Icons.more_vert,
                              size: 15, color: fg.withValues(alpha: 0.65)),
                          padding: EdgeInsets.zero,
                          constraints: const BoxConstraints(),
                          onSelected: (v) {
                            if (v == 'memo') onMemoTap();
                            if (v == 'ban') onBanTap();
                            if (v == 'unban') onUnbanTap();
                          },
                          itemBuilder: (_) => [
                            const PopupMenuItem(
                              value: 'memo',
                              child: Text('名前メモを編集'),
                            ),
                            if (!comment.isBanned)
                              const PopupMenuItem(
                                value: 'ban',
                                child: Text('このユーザーをBAN（抽選・カウント除外）'),
                              )
                            else
                              const PopupMenuItem(
                                value: 'unban',
                                child: Text('BANを解除'),
                              ),
                          ],
                        ),
                      ],
                    ),
                    const SizedBox(height: 3),
                    RichCommentText(
                      message: comment.message,
                      runs: comment.messageRuns,
                      emojiSize: emojiSize,
                      style: TextStyle(
                        color: fg,
                        fontSize: bodyFontSize,
                        height: 1.4,
                      ),
                    ),
                  ],
                ),
              ),
            ),
          ],
        ),
      ),
    );
  }
}

/// トークモニター用コンパクト文字サイズ切替（小 / 標準 / 大）
class _FontScaleSelector extends StatelessWidget {
  const _FontScaleSelector({
    required this.current,
    required this.onSelected,
  });

  final String current;
  final ValueChanged<String> onSelected;

  @override
  Widget build(BuildContext context) {
    final p = context.palette;
    const options = [
      ('sm', '小'),
      ('md', '標準'),
      ('lg', '大'),
    ];
    return Tooltip(
      message: 'コメント表示の文字サイズ',
      child: Container(
        decoration: BoxDecoration(
          color: p.inputBg,
          borderRadius: BorderRadius.circular(6),
          border: Border.all(color: p.border),
        ),
        child: Row(
          mainAxisSize: MainAxisSize.min,
          children: options.map((opt) {
            final selected = current == opt.$1;
            return InkWell(
              key: Key('font_scale_${opt.$1}'),
              borderRadius: BorderRadius.circular(5),
              onTap: () => onSelected(opt.$1),
              child: Container(
                padding:
                    const EdgeInsets.symmetric(horizontal: 7, vertical: 4),
                decoration: BoxDecoration(
                  color: selected
                      ? p.accent.withValues(alpha: 0.18)
                      : Colors.transparent,
                  borderRadius: BorderRadius.circular(5),
                ),
                child: Text(
                  opt.$2,
                  style: TextStyle(
                    fontSize: 11,
                    fontWeight: selected ? FontWeight.w700 : FontWeight.w500,
                    color: selected ? p.accent : p.textSecondary,
                  ),
                ),
              ),
            );
          }).toList(),
        ),
      ),
    );
  }
}

/// 初回利用時のかんたん 3 ステップ導入カード（絵文字なし・Material Icons のみ）
class _QuickStartCard extends StatelessWidget {
  const _QuickStartCard({
    required this.onTryDemo,
    required this.onOpenOverlay,
    required this.onOpenSettings,
    required this.onDismiss,
  });

  final VoidCallback? onTryDemo;
  final VoidCallback onOpenOverlay;
  final VoidCallback onOpenSettings;
  final VoidCallback onDismiss;

  @override
  Widget build(BuildContext context) {
    final p = context.palette;
    return ConstrainedBox(
      constraints: const BoxConstraints(maxWidth: 640),
      child: Card(
        child: Padding(
          padding: const EdgeInsets.all(16),
          child: Column(
            crossAxisAlignment: CrossAxisAlignment.start,
            children: [
              Row(
                children: [
                  Icon(Icons.rocket_launch_outlined, color: p.accent, size: 20),
                  const SizedBox(width: 8),
                  const Expanded(
                    child: Text(
                      'はじめてのかんたん 3 ステップ',
                      style: TextStyle(
                        fontSize: 14.5,
                        fontWeight: FontWeight.bold,
                      ),
                    ),
                  ),
                  TextButton.icon(
                    key: const Key('dismiss_quick_start_btn'),
                    onPressed: onDismiss,
                    icon: const Icon(Icons.close, size: 15),
                    label: const Text('非表示'),
                  ),
                ],
              ),
              const SizedBox(height: 10),
              Wrap(
                spacing: 10,
                runSpacing: 10,
                children: [
                  _QuickStartStepTile(
                    step: 'STEP 1',
                    icon: Icons.live_tv_outlined,
                    title: '配信に接続 / デモ確認',
                    desc: 'YouTube・Twitch・ニコ生・ツイキャスの配信 URL を入力するか、まずはデモ配信で動作をお試しください。',
                    actionLabel: 'デモ配信で試す',
                    onAction: onTryDemo,
                  ),
                  _QuickStartStepTile(
                    step: 'STEP 2',
                    icon: Icons.brush_outlined,
                    title: 'OBS にオーバーレイ配置',
                    desc: 'オーバーレイスタジオから URL をコピーし OBS ブラウザソースへ貼ります。',
                    actionLabel: 'オーバーレイへ',
                    onAction: onOpenOverlay,
                  ),
                  _QuickStartStepTile(
                    step: 'STEP 3',
                    icon: Icons.tune,
                    title: '使う機能だけ ON に調整',
                    desc: '設定画面や各画面右上のスイッチで企画に合わせて ON/OFF できます。',
                    actionLabel: '設定を開く',
                    onAction: onOpenSettings,
                  ),
                ],
              ),
            ],
          ),
        ),
      ),
    );
  }
}

class _QuickStartStepTile extends StatelessWidget {
  const _QuickStartStepTile({
    required this.step,
    required this.icon,
    required this.title,
    required this.desc,
    required this.actionLabel,
    required this.onAction,
  });

  final String step;
  final IconData icon;
  final String title;
  final String desc;
  final String actionLabel;
  final VoidCallback? onAction;

  @override
  Widget build(BuildContext context) {
    final p = context.palette;
    return Container(
      width: 192,
      padding: const EdgeInsets.all(11),
      decoration: BoxDecoration(
        color: p.subtleBg.withValues(alpha: 0.55),
        borderRadius: BorderRadius.circular(8),
        border: Border.all(color: p.border),
      ),
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.start,
        children: [
          Row(
            children: [
              Icon(icon, size: 16, color: p.accent),
              const SizedBox(width: 6),
              Text(
                step,
                style: TextStyle(
                  fontSize: 10.5,
                  fontWeight: FontWeight.w700,
                  color: p.accent,
                ),
              ),
            ],
          ),
          const SizedBox(height: 6),
          Text(
            title,
            style: const TextStyle(fontSize: 12.5, fontWeight: FontWeight.bold),
          ),
          const SizedBox(height: 4),
          Text(
            desc,
            style: TextStyle(fontSize: 11.5, color: p.textSecondary, height: 1.4),
          ),
          const SizedBox(height: 8),
          OutlinedButton(
            style: OutlinedButton.styleFrom(
              visualDensity: VisualDensity.compact,
            ),
            onPressed: onAction,
            child: Text(actionLabel, style: const TextStyle(fontSize: 11.5)),
          ),
        ],
      ),
    );
  }
}

class _MiniBadge extends StatelessWidget {
  const _MiniBadge(this.text, this.bg, this.fg);
  final String text;
  final Color bg;
  final Color fg;

  @override
  Widget build(BuildContext context) {
    return Container(
      padding: const EdgeInsets.symmetric(horizontal: 5, vertical: 1),
      decoration: BoxDecoration(
        color: bg,
        borderRadius: BorderRadius.circular(4),
      ),
      child: Text(
        text,
        style: TextStyle(color: fg, fontSize: 10, fontWeight: FontWeight.bold),
      ),
    );
  }
}

/// 接続履歴 ＆ お気に入りチャンネル自動検出ダイアログ
class _ConnectionHistoryDialog extends StatefulWidget {
  const _ConnectionHistoryDialog({
    required this.controller,
    required this.onSelectUrl,
  });

  final StosupController controller;
  /// mode が null の場合はリンクから接続先を自動判別する
  final void Function(String url, ConnectionMode? mode) onSelectUrl;

  @override
  State<_ConnectionHistoryDialog> createState() =>
      _ConnectionHistoryDialogState();
}

class _ConnectionHistoryDialogState extends State<_ConnectionHistoryDialog> {
  final _chLabelCtrl = TextEditingController();
  final _chInputCtrl = TextEditingController();
  late List<ConnectionHistoryItem> _lastHistory;
  late List<SavedChannelItem> _lastSavedChannels;

  @override
  void initState() {
    super.initState();
    _lastHistory = widget.controller.connectionHistory;
    _lastSavedChannels = widget.controller.savedChannels;
    widget.controller.addListener(_onControllerChanged);
  }

  void _onControllerChanged() {
    if (!mounted) return;
    // コメント受信ごとの不要なダイアログ再ビルドを防ぎ、履歴・チャンネル更新時のみ再描画する
    if (!identical(_lastHistory, widget.controller.connectionHistory) ||
        !identical(_lastSavedChannels, widget.controller.savedChannels)) {
      _lastHistory = widget.controller.connectionHistory;
      _lastSavedChannels = widget.controller.savedChannels;
      setState(() {});
    }
  }

  @override
  void dispose() {
    widget.controller.removeListener(_onControllerChanged);
    _chLabelCtrl.dispose();
    _chInputCtrl.dispose();
    super.dispose();
  }

  @override
  Widget build(BuildContext context) {
    final p = context.palette;
    final ctrl = widget.controller;
    return AlertDialog(
          title: const Text('接続履歴 ＆ チャンネル自動検出'),
          content: SizedBox(
            width: 640,
            height: 460,
            child: Column(
              crossAxisAlignment: CrossAxisAlignment.start,
              children: [
                const Text(
                  '自動検出用チャンネル（@ハンドル / チャンネルURL）',
                  style: TextStyle(fontWeight: FontWeight.bold, fontSize: 13.5),
                ),
                const SizedBox(height: 6),
                Row(
                  children: [
                    SizedBox(
                      width: 150,
                      child: TextField(
                        controller: _chLabelCtrl,
                        decoration: const InputDecoration(
                          isDense: true,
                          labelText: '表示名',
                          hintText: '自分のチャンネル',
                        ),
                      ),
                    ),
                    const SizedBox(width: 8),
                    Expanded(
                      child: TextField(
                        controller: _chInputCtrl,
                        decoration: const InputDecoration(
                          isDense: true,
                          labelText: '@ハンドル または チャンネルURL',
                          hintText: '例: @mychannel',
                        ),
                      ),
                    ),
                    const SizedBox(width: 8),
                    FilledButton.icon(
                      onPressed: () async {
                        final input = _chInputCtrl.text.trim();
                        if (input.isEmpty) return;
                        await ctrl.saveSavedChannel(
                          SavedChannelItem(
                            id: '',
                            label: _chLabelCtrl.text.trim().isEmpty
                                ? input
                                : _chLabelCtrl.text.trim(),
                            channelInput: input,
                            lastVideoId: '',
                            lastCheckedMs: 0,
                          ),
                        );
                        _chLabelCtrl.clear();
                        _chInputCtrl.clear();
                      },
                      icon: const Icon(Icons.add, size: 16),
                      label: const Text('登録'),
                    ),
                  ],
                ),
                const SizedBox(height: 8),
                if (ctrl.savedChannels.isNotEmpty)
                  Wrap(
                    spacing: 6,
                    runSpacing: 6,
                    children: ctrl.savedChannels
                        .map(
                          (ch) => InputChip(
                            avatar: Icon(Icons.radar, size: 15, color: p.accent),
                            label: Text('${ch.label} (${ch.channelInput})'),
                            onPressed: () {
                              Navigator.pop(context);
                              widget.onSelectUrl(ch.channelInput, null);
                            },
                            onDeleted: () => ctrl.deleteSavedChannel(ch.id),
                          ),
                        )
                        .toList(),
                  ),
                const Divider(height: 22),
                const Text(
                  '過去の接続履歴（クリックで再接続）',
                  style: TextStyle(fontWeight: FontWeight.bold, fontSize: 13.5),
                ),
                const SizedBox(height: 6),
                Expanded(
                  child: ctrl.connectionHistory.isEmpty
                      ? Center(
                          child: Text(
                            'まだ接続履歴がありません',
                            style: TextStyle(color: p.textSecondary),
                          ),
                        )
                      : ListView.separated(
                          itemCount: ctrl.connectionHistory.length,
                          separatorBuilder: (_, _) => const Divider(height: 1),
                          itemBuilder: (_, idx) {
                            final h = ctrl.connectionHistory[idx];
                            return ListTile(
                              dense: true,
                              leading: IconButton(
                                icon: Icon(
                                  h.isFavorite ? Icons.star : Icons.star_border,
                                  color: h.isFavorite ? p.warning : p.textMuted,
                                  size: 19,
                                ),
                                onPressed: () =>
                                    ctrl.toggleConnectionHistoryFavorite(
                                        h.id, !h.isFavorite),
                              ),
                              title: Text(
                                h.streamTitle.isEmpty
                                    ? h.streamId
                                    : h.streamTitle,
                                maxLines: 1,
                                overflow: TextOverflow.ellipsis,
                              ),
                              subtitle: Text(
                                '${h.streamId} • ${switch (h.mode) {
                                  ConnectionMode.youTubeDataApi => "YouTube Data API",
                                  ConnectionMode.twitchIrc => "Twitch IRC",
                                  ConnectionMode.niconicoLive => "ニコニコ生放送",
                                  ConnectionMode.twitCastingPublic => "ツイキャス (公開)",
                                  ConnectionMode.twitCastingApi => "ツイキャス API v2",
                                  ConnectionMode.demo => "Demo",
                                  ConnectionMode.youTubeInnerTube => "YouTube InnerTube",
                                }}',
                                style: TextStyle(
                                    fontSize: 11.5, color: p.textSecondary),
                              ),
                              trailing: Row(
                                mainAxisSize: MainAxisSize.min,
                                children: [
                                  FilledButton.tonal(
                                    onPressed: () {
                                      Navigator.pop(context);
                                      widget.onSelectUrl(h.streamId, h.mode);
                                    },
                                    child: const Text('接続'),
                                  ),
                                  const SizedBox(width: 4),
                                  OutlinedButton(
                                    onPressed: () {
                                      Navigator.pop(context);
                                      ctrl.addStreamConnection(
                                          h.streamId, h.mode);
                                    },
                                    child: const Text('同時追加'),
                                  ),
                                  IconButton(
                                    icon: Icon(Icons.delete_outline,
                                        size: 18, color: p.textMuted),
                                    onPressed: () =>
                                        ctrl.deleteConnectionHistory(h.id),
                                  ),
                                ],
                              ),
                            );
                          },
                        ),
                ),
              ],
            ),
          ),
          actions: [
            TextButton(
              onPressed: () => Navigator.pop(context),
              child: const Text('閉じる'),
            ),
          ],
        );
  }
}

/// NG ワード防御ルール管理ダイアログ
class _NgWordManagerDialog extends StatefulWidget {
  const _NgWordManagerDialog({required this.controller});
  final StosupController controller;

  @override
  State<_NgWordManagerDialog> createState() => _NgWordManagerDialogState();
}

class _NgWordManagerDialogState extends State<_NgWordManagerDialog> {
  final _patternCtrl = TextEditingController();
  final _replCtrl = TextEditingController(text: '***');
  MatchMode _mode = MatchMode.contains;
  NgWordAction _action = NgWordAction.hideOnOverlay;
  late List<NgWordRule> _lastNgRules;

  @override
  void initState() {
    super.initState();
    _lastNgRules = widget.controller.ngWordRules;
    widget.controller.addListener(_onControllerChanged);
  }

  void _onControllerChanged() {
    if (!mounted) return;
    // コメント受信ごとの不要なダイアログ再ビルドを防ぎ、NG ルール更新時のみ再描画する
    if (!identical(_lastNgRules, widget.controller.ngWordRules)) {
      _lastNgRules = widget.controller.ngWordRules;
      setState(() {});
    }
  }

  @override
  void dispose() {
    widget.controller.removeListener(_onControllerChanged);
    _patternCtrl.dispose();
    _replCtrl.dispose();
    super.dispose();
  }

  String _actionLabel(NgWordAction a) {
    switch (a) {
      case NgWordAction.hideEverywhere:
        return '完全非表示（アプリ・OBS・集計から除外）';
      case NgWordAction.hideOnOverlay:
        return 'OBS のみ非表示（アプリ内で確認可）';
      case NgWordAction.maskText:
        return '伏せ字マスク置換';
    }
  }

  @override
  Widget build(BuildContext context) {
    final p = context.palette;
    final ctrl = widget.controller;
    return AlertDialog(
          title: const Text('NG ワード防御ルール管理'),
          content: SizedBox(
            width: 660,
            height: 480,
            child: Column(
              crossAxisAlignment: CrossAxisAlignment.start,
              children: [
                Text(
                  '荒らしコメントやネタバレを自動で遮断・伏せ字化し、OBS 配信画面への映り込みを防止します。',
                  style: TextStyle(fontSize: 12.5, color: p.textSecondary),
                ),
                const SizedBox(height: 10),
                Wrap(
                  spacing: 8,
                  runSpacing: 8,
                  crossAxisAlignment: WrapCrossAlignment.center,
                  children: [
                    SizedBox(
                      width: 190,
                      child: TextField(
                        controller: _patternCtrl,
                        decoration: const InputDecoration(
                          isDense: true,
                          labelText: 'NG ワード / 正規表現',
                          hintText: '例: ネタバレ',
                        ),
                      ),
                    ),
                    DropdownButton<MatchMode>(
                      value: _mode,
                      items: const [
                        DropdownMenuItem(
                            value: MatchMode.contains, child: Text('部分一致')),
                        DropdownMenuItem(
                            value: MatchMode.exact, child: Text('完全一致')),
                        DropdownMenuItem(
                            value: MatchMode.regex, child: Text('正規表現')),
                      ],
                      onChanged: (v) {
                        if (v != null) setState(() => _mode = v);
                      },
                    ),
                    DropdownButton<NgWordAction>(
                      value: _action,
                      items: const [
                        DropdownMenuItem(
                          value: NgWordAction.hideOnOverlay,
                          child: Text('OBS非表示'),
                        ),
                        DropdownMenuItem(
                          value: NgWordAction.maskText,
                          child: Text('伏せ字置換'),
                        ),
                        DropdownMenuItem(
                          value: NgWordAction.hideEverywhere,
                          child: Text('完全非表示'),
                        ),
                      ],
                      onChanged: (v) {
                        if (v != null) setState(() => _action = v);
                      },
                    ),
                    if (_action == NgWordAction.maskText)
                      SizedBox(
                        width: 90,
                        child: TextField(
                          controller: _replCtrl,
                          decoration: const InputDecoration(
                            isDense: true,
                            labelText: '置換文字',
                          ),
                        ),
                      ),
                    FilledButton.icon(
                      onPressed: () async {
                        final pat = _patternCtrl.text.trim();
                        if (pat.isEmpty) return;
                        await ctrl.saveNgWordRule(
                          NgWordRule(
                            id: '',
                            pattern: pat,
                            matchMode: _mode,
                            caseSensitive: false,
                            action: _action,
                            replacement: _replCtrl.text.trim().isEmpty
                                ? '***'
                                : _replCtrl.text.trim(),
                            enabled: true,
                          ),
                        );
                        _patternCtrl.clear();
                      },
                      icon: const Icon(Icons.add, size: 16),
                      label: const Text('追加'),
                    ),
                  ],
                ),
                const Divider(height: 20),
                Expanded(
                  child: ctrl.ngWordRules.isEmpty
                      ? Center(
                          child: Text(
                            'NG ワードルールはまだ登録されていません',
                            style: TextStyle(color: p.textSecondary),
                          ),
                        )
                      : ListView.separated(
                          itemCount: ctrl.ngWordRules.length,
                          separatorBuilder: (_, _) => const Divider(height: 1),
                          itemBuilder: (_, idx) {
                            final r = ctrl.ngWordRules[idx];
                            return ListTile(
                              dense: true,
                              leading: Switch(
                                value: r.enabled,
                                onChanged: (v) => ctrl.saveNgWordRule(
                                  NgWordRule(
                                    id: r.id,
                                    pattern: r.pattern,
                                    matchMode: r.matchMode,
                                    caseSensitive: r.caseSensitive,
                                    action: r.action,
                                    replacement: r.replacement,
                                    enabled: v,
                                  ),
                                ),
                              ),
                              title: Text(
                                r.pattern,
                                style: const TextStyle(fontWeight: FontWeight.bold),
                              ),
                              subtitle: Text(
                                '${_actionLabel(r.action)}${r.action == NgWordAction.maskText ? " (→ ${r.replacement})" : ""}',
                                style: TextStyle(
                                    fontSize: 11.5, color: p.textSecondary),
                              ),
                              trailing: IconButton(
                                icon: Icon(Icons.delete_outline,
                                    color: p.danger, size: 19),
                                onPressed: () => ctrl.deleteNgWordRule(r.id),
                              ),
                            );
                          },
                        ),
                ),
              ],
            ),
          ),
          actions: [
            TextButton(
              onPressed: () => Navigator.pop(context),
              child: const Text('閉じる'),
            ),
          ],
        );
  }
}

String _platformShortLabel(PlatformKind platform) {
  switch (platform) {
    case PlatformKind.youTube:
      return 'YT';
    case PlatformKind.twitch:
      return 'TW';
    case PlatformKind.niconico:
      return 'ニコ生';
    case PlatformKind.twitCasting:
      return 'キャス';
    case PlatformKind.demo:
      return 'DEMO';
  }
}

Color _platformBadgeColor(PlatformKind platform, StosupPalette p) {
  switch (platform) {
    case PlatformKind.youTube:
      return const Color(0xFFDC2626);
    case PlatformKind.twitch:
      return const Color(0xFF9146FF);
    case PlatformKind.niconico:
      return const Color(0xFF2563EB);
    case PlatformKind.twitCasting:
      return const Color(0xFF0284C7);
    case PlatformKind.demo:
      return p.textMuted;
  }
}

String? _platformFaviconUrl(PlatformKind platform) {
  switch (platform) {
    case PlatformKind.youTube:
      return 'https://www.google.com/s2/favicons?domain=youtube.com&sz=32';
    case PlatformKind.twitch:
      return 'https://www.google.com/s2/favicons?domain=twitch.tv&sz=32';
    case PlatformKind.niconico:
      return 'https://www.google.com/s2/favicons?domain=live.nicovideo.jp&sz=32';
    case PlatformKind.twitCasting:
      return 'https://www.google.com/s2/favicons?domain=twitcasting.tv&sz=32';
    case PlatformKind.demo:
      return null;
  }
}

IconData _platformFallbackIcon(PlatformKind platform) {
  switch (platform) {
    case PlatformKind.youTube:
      return Icons.play_arrow;
    case PlatformKind.twitch:
      return Icons.videocam;
    case PlatformKind.niconico:
      return Icons.tv;
    case PlatformKind.twitCasting:
      return Icons.podcasts;
    case PlatformKind.demo:
      return Icons.science;
  }
}

/// 配信サイトの 1:1 ファビコン表示ウィジェット（オフライン時は同サイズ1:1フォールバック描画）
class _PlatformFavicon extends StatelessWidget {
  const _PlatformFavicon({
    super.key,
    required this.platform,
    this.size = 14,
  });

  final PlatformKind platform;
  final double size;

  @override
  Widget build(BuildContext context) {
    final p = context.palette;
    final url = _platformFaviconUrl(platform);
    final bg = _platformBadgeColor(platform, p);

    Widget fallback() => Container(
          width: size,
          height: size,
          decoration: BoxDecoration(
            color: bg,
            borderRadius: BorderRadius.circular(3),
          ),
          alignment: Alignment.center,
          child: Icon(
            _platformFallbackIcon(platform),
            size: size * 0.72,
            color: Colors.white,
          ),
        );

    return SizedBox(
      width: size,
      height: size,
      child: AspectRatio(
        aspectRatio: 1,
        child: ClipRRect(
          borderRadius: BorderRadius.circular(3),
          child: url == null
              ? fallback()
              : Image.network(
                  url,
                  width: size,
                  height: size,
                  fit: BoxFit.contain,
                  filterQuality: FilterQuality.medium,
                  errorBuilder: (_, _, _) => fallback(),
                ),
        ),
      ),
    );
  }
}
