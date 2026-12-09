import 'dart:async';
import 'dart:convert';

import 'package:flutter/gestures.dart';
import 'package:flutter/services.dart';
import 'package:material_ui/material_ui.dart';

import '../src/rust/models.dart';
import '../state/stosup_controller.dart';
import '../theme/app_theme.dart';
import '../widgets/color_picker_row.dart';
import '../widgets/feature_toggle_banner.dart';
import '../widgets/overlay_bg_picker.dart';
import '../widgets/overlay_visual_style_editor.dart';
import '../widgets/system_font_picker.dart';

class _PresetMeta {
  const _PresetMeta({
    required this.id,
    required this.name,
    required this.desc,
    required this.bg,
    required this.fg,
    required this.border,
    this.modBadge,
  });

  final String id;
  final String name;
  final String desc;
  final Color bg;
  final Color fg;
  final Color border;
  final String? modBadge;
}

/// OBS オーバーレイ ＆ 各機能デザイン（プリセット・背景色切替・カスタム CSS 編集）画面
class OverlayScreen extends StatefulWidget {
  const OverlayScreen({super.key, required this.controller});

  final StosupController controller;

  @override
  State<OverlayScreen> createState() => _OverlayScreenState();
}

class _OverlayScreenState extends State<OverlayScreen>
    with SingleTickerProviderStateMixin {
  static const List<String> _overlayTabLabels = [
    'OBS URL・基本設定',
    'トークモニター / CSS',
    'エールボックス / CSS',
    'スポットテロップ / CSS',
    'ライブアンケート / CSS',
    'エントリーレーン / CSS',
    'リアクションステージ / CSS',
    'ドローボックス / CSS',
    'コールカウンター / CSS',
    'ウェルカムカウンター / CSS',
  ];

  late TabController _tabCtrl;
  final ScrollController _tabScrollCtrl = ScrollController();
  late TextEditingController _portCtrl;
  late TextEditingController _commentsCssCtrl;
  late TextEditingController _lotteryCssCtrl;
  late TextEditingController _counterCssCtrl;
  late TextEditingController _firstTimeCssCtrl;
  late TextEditingController _superchatCssCtrl;
  late TextEditingController _pollCssCtrl;
  late TextEditingController _pickupCssCtrl;
  late TextEditingController _queueCssCtrl;
  late TextEditingController _mediaCssCtrl;

  late int _fontSize;
  late int _maxItems;
  late bool _showIcons;
  late bool _showTimestamps;
  late bool _showPlatformBadges;
  late String _commentDisplayMode;
  late String _commentAvatarFrame;
  late String _defaultBg;
  late String _defaultText;
  late String _commentsTheme;
  late String _lotteryTheme;
  late String _counterTheme;
  late String _firstTimeTheme;
  late String _superchatTheme;
  late String _pollTheme;
  late String _pickupTheme;
  late String _queueTheme;
  late String _mediaTheme;
  late String _commentsBgColor;
  late String _lotteryBgColor;
  late String _counterBgColor;
  late String _firstTimeBgColor;
  late String _superchatBgColor;
  late String _pollBgColor;
  late String _pickupBgColor;
  late String _queueBgColor;
  late String _mediaBgColor;
  late String _commentsFont;
  late String _lotteryFont;
  late String _counterFont;
  late String _firstTimeFont;
  late String _superchatFont;
  late String _pollFont;
  late String _pickupFont;
  late String _queueFont;
  late String _mediaFont;
  late Map<String, OverlayVisualStyle> _visualStyles;
  late OverlayConfig _lastSyncedOverlayConfig;
  OverlayConfig? _lastSubmittedOverlayConfig;
  int _inFlightSaveCount = 0;

  // Undo / Redo 履歴（最大 40 ステップ）＆ ライブ自動反映デバウンス ＆ 接続数ポーリング
  static const int _maxHistory = 40;
  final List<OverlayConfig> _undoStack = [];
  final List<OverlayConfig> _redoStack = [];
  bool _suppressTextListeners = false;
  Timer? _liveSyncTimer;
  Timer? _clientStatsTimer;
  OverlayConfig? _pendingTextUndoBase;
  Timer? _textUndoCommitTimer;

  static const List<String> _allOverlayKeys = [
    'comments',
    'superchat',
    'pickup',
    'poll',
    'queue',
    'media',
    'lottery',
    'counter',
    'first_time',
  ];

  static String _normalizeThemeId(String raw) {
    final trimmed = raw.trim();
    if (trimmed.toLowerCase().startsWith('mod:')) {
      return trimmed;
    }
    switch (trimmed.toLowerCase()) {
      case 'editorial':
      case 'pastel':
      case 'cute':
        return 'editorial';
      case 'tactical':
      case 'neon':
      case 'scoreboard':
        return 'tactical';
      case 'variety':
      case 'pop':
      case 'festive':
        return 'variety';
      case 'cinema':
      case 'minimal':
      case 'compact':
      case 'japanese':
        return 'cinema';
      case 'edge_glow':
      case 'luminous':
      case 'glow':
        return 'edge_glow';
      default:
        return 'broadcast';
    }
  }

  static const List<_PresetMeta> _studioPresets = [
    _PresetMeta(
      id: 'broadcast',
      name: 'オンエア・テロップ',
      desc: 'TV 情報番組・公式放送のローワーサード風。墨色面＋シャープなアクセント。',
      bg: Color(0xFF111317),
      fg: Color(0xFFF7F8FA),
      border: Color(0xFFD93829),
    ),
    _PresetMeta(
      id: 'editorial',
      name: 'クリーン・マガジン',
      desc: '生成り紙色＋濃墨＋極細罫線。雑談・お絵描き・ラジオ配信に映える上質組版。',
      bg: Color(0xFFF8F5EF),
      fg: Color(0xFF1C1B18),
      border: Color(0xFFC2593F),
    ),
    _PresetMeta(
      id: 'tactical',
      name: 'タクティカル・HUD',
      desc: '斜めカット＋等幅数値＋計器アンバー。競技 e-sports・ゲーム配信向け計器 UI。',
      bg: Color(0xFF121417),
      fg: Color(0xFFEDEBE4),
      border: Color(0xFFE5A93B),
    ),
    _PresetMeta(
      id: 'variety',
      name: 'バラエティ・テロップ',
      desc: '日本のバラエティ番組・実況向け。高コントラスト濃紺枠＋ハードシャドウ。',
      bg: Color(0xFFFFFDF7),
      fg: Color(0xFF182033),
      border: Color(0xFFF5C518),
    ),
    _PresetMeta(
      id: 'cinema',
      name: 'シネマ・クリア字幕',
      desc: '背景箱を排し、美しい袋文字＋自然な落ち影だけで映像を邪魔しない字幕設計。',
      bg: Color(0x55101216),
      fg: Color(0xFFFFFFFF),
      border: Color(0xFFF5C518),
    ),
    _PresetMeta(
      id: 'edge_glow',
      name: 'エッジ・グロウ',
      desc: '深淵スモーク面＋高輝度テキストエッジ発光。暗いゲーム・歌枠で文字輪郭がくっきり輝く設計。',
      bg: Color(0xC8090D16),
      fg: Color(0xFFF8FAFC),
      border: Color(0xFF38BDF8),
    ),
  ];

  @override
  void initState() {
    super.initState();
    _tabCtrl = TabController(length: _overlayTabLabels.length, vsync: this);
    _tabCtrl.addListener(_onTabChanged);
    final cfg = widget.controller.overlayConfig;
    _lastSyncedOverlayConfig = cfg;
    _portCtrl = TextEditingController(text: cfg.port.toString());
    _commentsCssCtrl = TextEditingController(text: cfg.commentsCustomCss);
    _lotteryCssCtrl = TextEditingController(text: cfg.lotteryCustomCss);
    _counterCssCtrl = TextEditingController(text: cfg.counterCustomCss);
    _firstTimeCssCtrl = TextEditingController(text: cfg.firstTimeCustomCss);
    _superchatCssCtrl = TextEditingController(text: cfg.superchatCustomCss);
    _pollCssCtrl = TextEditingController(text: cfg.pollCustomCss);
    _pickupCssCtrl = TextEditingController(text: cfg.pickupCustomCss);
    _queueCssCtrl = TextEditingController(text: cfg.queueCustomCss);
    _mediaCssCtrl = TextEditingController(text: cfg.mediaCustomCss);
    _fontSize = cfg.commentFontSize;
    _maxItems = cfg.commentMaxItems;
    _showIcons = cfg.showIcons;
    _showTimestamps = cfg.showTimestamps;
    _showPlatformBadges = cfg.showPlatformBadges;
    _commentDisplayMode = cfg.commentDisplayMode;
    _commentAvatarFrame = cfg.commentAvatarFrame;
    _defaultBg = cfg.defaultBubbleBg;
    _defaultText = cfg.defaultTextColor;
    _commentsTheme = _normalizeThemeId(cfg.commentsTheme);
    _lotteryTheme = _normalizeThemeId(cfg.lotteryTheme);
    _counterTheme = _normalizeThemeId(cfg.counterTheme);
    _firstTimeTheme = _normalizeThemeId(cfg.firstTimeTheme);
    _superchatTheme = _normalizeThemeId(cfg.superchatTheme);
    _pollTheme = _normalizeThemeId(cfg.pollTheme);
    _pickupTheme = _normalizeThemeId(cfg.pickupTheme);
    _queueTheme = _normalizeThemeId(cfg.queueTheme);
    _mediaTheme = _normalizeThemeId(cfg.mediaTheme);
    _commentsBgColor = cfg.commentsBgColor;
    _lotteryBgColor = cfg.lotteryBgColor;
    _counterBgColor = cfg.counterBgColor;
    _firstTimeBgColor = cfg.firstTimeBgColor;
    _superchatBgColor = cfg.superchatBgColor;
    _pollBgColor = cfg.pollBgColor;
    _pickupBgColor = cfg.pickupBgColor;
    _queueBgColor = cfg.queueBgColor;
    _mediaBgColor = cfg.mediaBgColor;
    _commentsFont = cfg.commentsFontFamily;
    _lotteryFont = cfg.lotteryFontFamily;
    _counterFont = cfg.counterFontFamily;
    _firstTimeFont = cfg.firstTimeFontFamily;
    _superchatFont = cfg.superchatFontFamily;
    _pollFont = cfg.pollFontFamily;
    _pickupFont = cfg.pickupFontFamily;
    _queueFont = cfg.queueFontFamily;
    _mediaFont = cfg.mediaFontFamily;
    _visualStyles = Map<String, OverlayVisualStyle>.from(cfg.visualStyles);
    _attachTextListeners();
    widget.controller.addListener(_onControllerChanged);
    widget.controller.registerScreenShortcuts(
      10,
      onSave: _save,
      onUndo: _undo,
      onRedo: _redo,
    );
    if (widget.controller.isInitialized) {
      unawaited(widget.controller.refreshOverlayClientStats());
      _clientStatsTimer = Timer.periodic(
        const Duration(seconds: 3),
        (_) {
          if (mounted) {
            unawaited(widget.controller.refreshOverlayClientStats());
          }
        },
      );
    }
  }

  List<TextEditingController> get _cssControllers => [
        _commentsCssCtrl,
        _lotteryCssCtrl,
        _counterCssCtrl,
        _firstTimeCssCtrl,
        _superchatCssCtrl,
        _pollCssCtrl,
        _pickupCssCtrl,
        _queueCssCtrl,
        _mediaCssCtrl,
      ];

  void _attachTextListeners() {
    _portCtrl.addListener(_onPortTextChanged);
    for (final c in _cssControllers) {
      c.addListener(_onCssTextChanged);
    }
  }

  void _detachTextListeners() {
    _portCtrl.removeListener(_onPortTextChanged);
    for (final c in _cssControllers) {
      c.removeListener(_onCssTextChanged);
    }
  }

  void _onPortTextChanged() {
    if (_suppressTextListeners || !mounted) return;
    setState(() {});
    _syncUnsavedIndicator();
  }

  void _onCssTextChanged() {
    if (_suppressTextListeners || !mounted) return;
    // 文字入力中の連続編集をまとめて 1 件の Undo 履歴として扱う
    _pendingTextUndoBase ??= _lastHistoryBaseline();
    _textUndoCommitTimer?.cancel();
    _textUndoCommitTimer = Timer(const Duration(milliseconds: 650), () {
      final base = _pendingTextUndoBase;
      _pendingTextUndoBase = null;
      if (base != null && !_overlayConfigEquals(base, _buildDraftConfig())) {
        _pushUndoEntry(base);
      }
    });
    setState(() {});
    _syncUnsavedIndicator();
    _scheduleLiveSyncIfEnabled();
  }

  OverlayConfig _lastHistoryBaseline() {
    if (_undoStack.isNotEmpty) return _undoStack.last;
    return _lastSyncedOverlayConfig;
  }

  @override
  void didUpdateWidget(covariant OverlayScreen oldWidget) {
    super.didUpdateWidget(oldWidget);
    if (oldWidget.controller != widget.controller) {
      oldWidget.controller.removeListener(_onControllerChanged);
      oldWidget.controller.unregisterScreenShortcuts(10);
      widget.controller.addListener(_onControllerChanged);
      widget.controller.registerScreenShortcuts(
        10,
        onSave: _save,
        onUndo: _undo,
        onRedo: _redo,
      );
      _onControllerChanged();
    }
  }

  static bool _visualStylesEquals(
    Map<String, OverlayVisualStyle> a,
    Map<String, OverlayVisualStyle> b,
  ) {
    if (identical(a, b)) return true;
    if (a.length != b.length) return false;
    for (final entry in a.entries) {
      if (!b.containsKey(entry.key) || b[entry.key] != entry.value) {
        return false;
      }
    }
    return true;
  }

  static bool _overlayConfigEquals(OverlayConfig a, OverlayConfig b) {
    if (identical(a, b)) return true;
    return a.port == b.port &&
        a.commentFontSize == b.commentFontSize &&
        a.commentMaxItems == b.commentMaxItems &&
        a.showIcons == b.showIcons &&
        a.showTimestamps == b.showTimestamps &&
        a.defaultBubbleBg == b.defaultBubbleBg &&
        a.defaultTextColor == b.defaultTextColor &&
        a.commentsTheme == b.commentsTheme &&
        a.lotteryTheme == b.lotteryTheme &&
        a.counterTheme == b.counterTheme &&
        a.firstTimeTheme == b.firstTimeTheme &&
        a.superchatTheme == b.superchatTheme &&
        a.pollTheme == b.pollTheme &&
        a.pickupTheme == b.pickupTheme &&
        a.queueTheme == b.queueTheme &&
        a.mediaTheme == b.mediaTheme &&
        a.commentsBgColor == b.commentsBgColor &&
        a.lotteryBgColor == b.lotteryBgColor &&
        a.counterBgColor == b.counterBgColor &&
        a.firstTimeBgColor == b.firstTimeBgColor &&
        a.superchatBgColor == b.superchatBgColor &&
        a.pollBgColor == b.pollBgColor &&
        a.pickupBgColor == b.pickupBgColor &&
        a.queueBgColor == b.queueBgColor &&
        a.mediaBgColor == b.mediaBgColor &&
        a.commentsFontFamily == b.commentsFontFamily &&
        a.lotteryFontFamily == b.lotteryFontFamily &&
        a.counterFontFamily == b.counterFontFamily &&
        a.firstTimeFontFamily == b.firstTimeFontFamily &&
        a.superchatFontFamily == b.superchatFontFamily &&
        a.pollFontFamily == b.pollFontFamily &&
        a.pickupFontFamily == b.pickupFontFamily &&
        a.queueFontFamily == b.queueFontFamily &&
        a.mediaFontFamily == b.mediaFontFamily &&
        a.commentsCustomCss == b.commentsCustomCss &&
        a.lotteryCustomCss == b.lotteryCustomCss &&
        a.counterCustomCss == b.counterCustomCss &&
        a.firstTimeCustomCss == b.firstTimeCustomCss &&
        a.superchatCustomCss == b.superchatCustomCss &&
        a.pollCustomCss == b.pollCustomCss &&
        a.pickupCustomCss == b.pickupCustomCss &&
        a.queueCustomCss == b.queueCustomCss &&
        a.mediaCustomCss == b.mediaCustomCss &&
        a.commentDisplayMode == b.commentDisplayMode &&
        a.commentAvatarFrame == b.commentAvatarFrame &&
        a.showPlatformBadges == b.showPlatformBadges &&
        _visualStylesEquals(a.visualStyles, b.visualStyles);
  }

  static void _setTextIfDifferent(TextEditingController ctrl, String next) {
    if (ctrl.text != next) {
      ctrl.text = next;
    }
  }

  void _applyDraftConfig(OverlayConfig latestCfg) {
    _suppressTextListeners = true;
    try {
      _setTextIfDifferent(_portCtrl, latestCfg.port.toString());
      _fontSize = latestCfg.commentFontSize;
      _maxItems = latestCfg.commentMaxItems;
      _showIcons = latestCfg.showIcons;
      _showTimestamps = latestCfg.showTimestamps;
      _showPlatformBadges = latestCfg.showPlatformBadges;
      _commentDisplayMode = latestCfg.commentDisplayMode;
      _commentAvatarFrame = latestCfg.commentAvatarFrame;
      _defaultBg = latestCfg.defaultBubbleBg;
      _defaultText = latestCfg.defaultTextColor;
      _mediaBgColor = latestCfg.mediaBgColor;
      _commentsBgColor = latestCfg.commentsBgColor;
      _lotteryBgColor = latestCfg.lotteryBgColor;
      _counterBgColor = latestCfg.counterBgColor;
      _firstTimeBgColor = latestCfg.firstTimeBgColor;
      _superchatBgColor = latestCfg.superchatBgColor;
      _pollBgColor = latestCfg.pollBgColor;
      _pickupBgColor = latestCfg.pickupBgColor;
      _queueBgColor = latestCfg.queueBgColor;
      _commentsTheme = _normalizeThemeId(latestCfg.commentsTheme);
      _lotteryTheme = _normalizeThemeId(latestCfg.lotteryTheme);
      _counterTheme = _normalizeThemeId(latestCfg.counterTheme);
      _firstTimeTheme = _normalizeThemeId(latestCfg.firstTimeTheme);
      _superchatTheme = _normalizeThemeId(latestCfg.superchatTheme);
      _pollTheme = _normalizeThemeId(latestCfg.pollTheme);
      _pickupTheme = _normalizeThemeId(latestCfg.pickupTheme);
      _queueTheme = _normalizeThemeId(latestCfg.queueTheme);
      _mediaTheme = _normalizeThemeId(latestCfg.mediaTheme);
      _commentsFont = latestCfg.commentsFontFamily;
      _lotteryFont = latestCfg.lotteryFontFamily;
      _counterFont = latestCfg.counterFontFamily;
      _firstTimeFont = latestCfg.firstTimeFontFamily;
      _superchatFont = latestCfg.superchatFontFamily;
      _pollFont = latestCfg.pollFontFamily;
      _pickupFont = latestCfg.pickupFontFamily;
      _queueFont = latestCfg.queueFontFamily;
      _mediaFont = latestCfg.mediaFontFamily;
      _setTextIfDifferent(_commentsCssCtrl, latestCfg.commentsCustomCss);
      _setTextIfDifferent(_lotteryCssCtrl, latestCfg.lotteryCustomCss);
      _setTextIfDifferent(_counterCssCtrl, latestCfg.counterCustomCss);
      _setTextIfDifferent(_firstTimeCssCtrl, latestCfg.firstTimeCustomCss);
      _setTextIfDifferent(_superchatCssCtrl, latestCfg.superchatCustomCss);
      _setTextIfDifferent(_pollCssCtrl, latestCfg.pollCustomCss);
      _setTextIfDifferent(_pickupCssCtrl, latestCfg.pickupCustomCss);
      _setTextIfDifferent(_queueCssCtrl, latestCfg.queueCustomCss);
      _setTextIfDifferent(_mediaCssCtrl, latestCfg.mediaCustomCss);
      _visualStyles =
          Map<String, OverlayVisualStyle>.from(latestCfg.visualStyles);
    } finally {
      _suppressTextListeners = false;
    }
  }

  void _syncFromConfig(OverlayConfig latestCfg) {
    _lastSyncedOverlayConfig = latestCfg;
    _applyDraftConfig(latestCfg);
    _syncUnsavedIndicator();
  }

  OverlayConfig _buildDraftConfig() {
    final port = int.tryParse(_portCtrl.text.trim()) ??
        widget.controller.overlayConfig.port;
    return OverlayConfig(
      port: port.clamp(1024, 65535),
      commentFontSize: _fontSize,
      commentMaxItems: _maxItems,
      showIcons: _showIcons,
      showTimestamps: _showTimestamps,
      defaultBubbleBg: _defaultBg,
      defaultTextColor: _defaultText,
      commentsTheme: _commentsTheme,
      lotteryTheme: _lotteryTheme,
      counterTheme: _counterTheme,
      firstTimeTheme: _firstTimeTheme,
      superchatTheme: _superchatTheme,
      pollTheme: _pollTheme,
      pickupTheme: _pickupTheme,
      queueTheme: _queueTheme,
      mediaTheme: _mediaTheme,
      commentsBgColor: _commentsBgColor,
      lotteryBgColor: _lotteryBgColor,
      counterBgColor: _counterBgColor,
      firstTimeBgColor: _firstTimeBgColor,
      superchatBgColor: _superchatBgColor,
      pollBgColor: _pollBgColor,
      pickupBgColor: _pickupBgColor,
      queueBgColor: _queueBgColor,
      mediaBgColor: _mediaBgColor,
      commentsFontFamily: _commentsFont,
      lotteryFontFamily: _lotteryFont,
      counterFontFamily: _counterFont,
      firstTimeFontFamily: _firstTimeFont,
      superchatFontFamily: _superchatFont,
      pollFontFamily: _pollFont,
      pickupFontFamily: _pickupFont,
      queueFontFamily: _queueFont,
      mediaFontFamily: _mediaFont,
      commentsCustomCss: _commentsCssCtrl.text,
      lotteryCustomCss: _lotteryCssCtrl.text,
      counterCustomCss: _counterCssCtrl.text,
      firstTimeCustomCss: _firstTimeCssCtrl.text,
      superchatCustomCss: _superchatCssCtrl.text,
      pollCustomCss: _pollCssCtrl.text,
      pickupCustomCss: _pickupCssCtrl.text,
      queueCustomCss: _queueCssCtrl.text,
      mediaCustomCss: _mediaCssCtrl.text,
      visualStyles: Map<String, OverlayVisualStyle>.from(_visualStyles),
      commentDisplayMode: _commentDisplayMode,
      commentAvatarFrame: _commentAvatarFrame,
      showPlatformBadges: _showPlatformBadges,
    );
  }

  bool get _hasUnsavedChanges =>
      !_overlayConfigEquals(_buildDraftConfig(), _lastSyncedOverlayConfig);

  void _syncUnsavedIndicator() {
    final dirty = _hasUnsavedChanges;
    if (widget.controller.overlayHasUnsavedChanges != dirty) {
      WidgetsBinding.instance.addPostFrameCallback((_) {
        if (mounted) {
          widget.controller.setOverlayHasUnsavedChanges(_hasUnsavedChanges);
        }
      });
    }
  }

  void _pushUndoEntry(OverlayConfig snapshot) {
    if (_undoStack.isNotEmpty &&
        _overlayConfigEquals(_undoStack.last, snapshot)) {
      return;
    }
    _undoStack.add(snapshot);
    if (_undoStack.length > _maxHistory) {
      _undoStack.removeAt(0);
    }
    _redoStack.clear();
  }

  void _applyEdit(
    VoidCallback mutate, {
    bool triggerLiveSync = true,
  }) {
    final before = _buildDraftConfig();
    setState(mutate);
    final after = _buildDraftConfig();
    if (!_overlayConfigEquals(before, after)) {
      _pushUndoEntry(before);
      _syncUnsavedIndicator();
      if (triggerLiveSync) {
        _scheduleLiveSyncIfEnabled();
      }
    }
  }

  void _undo() {
    if (_undoStack.isEmpty || !mounted) return;
    _textUndoCommitTimer?.cancel();
    _pendingTextUndoBase = null;
    final current = _buildDraftConfig();
    final previous = _undoStack.removeLast();
    _redoStack.add(current);
    if (_redoStack.length > _maxHistory) {
      _redoStack.removeAt(0);
    }
    setState(() {
      _applyDraftConfig(previous);
    });
    _syncUnsavedIndicator();
    _scheduleLiveSyncIfEnabled();
  }

  void _redo() {
    if (_redoStack.isEmpty || !mounted) return;
    _textUndoCommitTimer?.cancel();
    _pendingTextUndoBase = null;
    final current = _buildDraftConfig();
    final next = _redoStack.removeLast();
    _undoStack.add(current);
    if (_undoStack.length > _maxHistory) {
      _undoStack.removeAt(0);
    }
    setState(() {
      _applyDraftConfig(next);
    });
    _syncUnsavedIndicator();
    _scheduleLiveSyncIfEnabled();
  }

  void _discardUnsavedChanges() {
    if (!_hasUnsavedChanges || !mounted) return;
    final before = _buildDraftConfig();
    _pushUndoEntry(before);
    setState(() {
      _applyDraftConfig(_lastSyncedOverlayConfig);
    });
    _syncUnsavedIndicator();
    ScaffoldMessenger.of(context)
      ..hideCurrentSnackBar()
      ..showSnackBar(
        const SnackBar(
          content: Text('未保存の変更を破棄しました（「元に戻す」で再び復元できます）'),
        ),
      );
  }

  void _scheduleLiveSyncIfEnabled() {
    if (!widget.controller.uiPreferences.overlayLiveSync) return;
    final draft = _buildDraftConfig();
    // ポート変更を伴う編集はサーバー再バインドが必要なため自動保存せず手動保存確認へ委ねる
    if (draft.port != _lastSyncedOverlayConfig.port) return;
    _liveSyncTimer?.cancel();
    _liveSyncTimer = Timer(const Duration(milliseconds: 300), () {
      if (mounted && _hasUnsavedChanges) {
        unawaited(_save(silent: true, skipPortConfirm: true));
      }
    });
  }

  void _onControllerChanged() {
    if (!mounted) return;
    final latestCfg = widget.controller.overlayConfig;
    // 自己保存の完了待ち（in-flight）中に到着した通知では編集中ステートを巻き戻さない
    if (_inFlightSaveCount > 0) {
      if (_lastSubmittedOverlayConfig != null &&
          latestCfg.port != _lastSubmittedOverlayConfig!.port) {
        _setTextIfDifferent(_portCtrl, latestCfg.port.toString());
      }
      _lastSyncedOverlayConfig = latestCfg;
      return;
    }
    if (_lastSubmittedOverlayConfig != null &&
        _overlayConfigEquals(latestCfg, _lastSubmittedOverlayConfig!)) {
      _lastSyncedOverlayConfig = latestCfg;
      return;
    }
    // Map の値比較で真に外部から設定が変化したときだけ同期し、保存直後の同一内容イベント再到着による編集中ステート上書きを防ぐ
    if (!_overlayConfigEquals(latestCfg, _lastSyncedOverlayConfig)) {
      setState(() {
        _syncFromConfig(latestCfg);
      });
    }
  }

  void _onTabChanged() {
    if (mounted) setState(() {});
  }

  void _scrollTabsBy(double delta) {
    if (!_tabScrollCtrl.hasClients) return;
    final pos = _tabScrollCtrl.position;
    final target =
        (_tabScrollCtrl.offset + delta).clamp(pos.minScrollExtent, pos.maxScrollExtent);
    _tabScrollCtrl.jumpTo(target);
  }

  void _animateScrollTabsBy(double delta) {
    if (!_tabScrollCtrl.hasClients) return;
    final pos = _tabScrollCtrl.position;
    final target =
        (_tabScrollCtrl.offset + delta).clamp(pos.minScrollExtent, pos.maxScrollExtent);
    _tabScrollCtrl.animateTo(
      target,
      duration: const Duration(milliseconds: 180),
      curve: Curves.easeOut,
    );
  }

  @override
  void dispose() {
    _liveSyncTimer?.cancel();
    _clientStatsTimer?.cancel();
    _textUndoCommitTimer?.cancel();
    _detachTextListeners();
    widget.controller.unregisterScreenShortcuts(10);
    widget.controller.removeListener(_onControllerChanged);
    _tabCtrl.removeListener(_onTabChanged);
    _tabCtrl.dispose();
    _tabScrollCtrl.dispose();
    _portCtrl.dispose();
    _commentsCssCtrl.dispose();
    _lotteryCssCtrl.dispose();
    _counterCssCtrl.dispose();
    _firstTimeCssCtrl.dispose();
    _superchatCssCtrl.dispose();
    _pollCssCtrl.dispose();
    _pickupCssCtrl.dispose();
    _queueCssCtrl.dispose();
    _mediaCssCtrl.dispose();
    super.dispose();
  }

  void _copy(String url, String label) {
    Clipboard.setData(ClipboardData(text: url));
    ScaffoldMessenger.of(context)
      ..hideCurrentSnackBar()
      ..showSnackBar(
        SnackBar(content: Text('$label の OBS 用 URL をコピーしました')),
      );
  }

  Future<void> _save({
    bool silent = false,
    bool skipPortConfirm = false,
  }) async {
    _liveSyncTimer?.cancel();
    final target = _buildDraftConfig();
    final currentServerPort = widget.controller.overlayConfig.port;

    if (!skipPortConfirm && target.port != currentServerPort) {
      final confirmed = await showDialog<bool>(
        context: context,
        builder: (ctx) => AlertDialog(
          title: const Row(
            children: [
              Icon(Icons.warning_amber_outlined, size: 22),
              SizedBox(width: 8),
              Text('オーバーレイのポート番号を変更しますか？'),
            ],
          ),
          content: SizedBox(
            width: 440,
            child: Text(
              'ポート番号を $currentServerPort から ${target.port} に変更してローカルサーバーを再起動します。\n\n'
              'OBS Studio に登録済みのブラウザソース URL（http://127.0.0.1:$currentServerPort/...）は自動で切り替わらないため、変更後に新しいポートの URL へ更新してください。',
              style: const TextStyle(fontSize: 13, height: 1.5),
            ),
          ),
          actions: [
            TextButton(
              onPressed: () => Navigator.pop(ctx, false),
              child: const Text('キャンセル'),
            ),
            FilledButton(
              onPressed: () => Navigator.pop(ctx, true),
              child: const Text('変更して保存'),
            ),
          ],
        ),
      );
      if (confirmed != true || !mounted) return;
    }

    _lastSubmittedOverlayConfig = target;
    _inFlightSaveCount++;
    try {
      if (silent) {
        await widget.controller.saveOverlayConfigSilent(target);
      } else {
        await widget.controller.saveOverlayConfig(target);
      }
    } finally {
      _inFlightSaveCount = (_inFlightSaveCount - 1).clamp(0, 1000000);
    }
    if (!mounted || _inFlightSaveCount > 0) return;
    final serverCfg = widget.controller.overlayConfig;
    setState(() {
      _lastSyncedOverlayConfig = serverCfg;
      if (_lastSubmittedOverlayConfig != null &&
          serverCfg.port != _lastSubmittedOverlayConfig!.port) {
        _suppressTextListeners = true;
        _setTextIfDifferent(_portCtrl, serverCfg.port.toString());
        _suppressTextListeners = false;
      }
    });
    _syncUnsavedIndicator();
  }

  OverlayVisualStyle _styleFor(String key) =>
      _visualStyles[key] ?? defaultVisualStyle();

  void _copyStyleToAll(OverlayVisualStyle source) {
    _applyEdit(() {
      for (final k in _allOverlayKeys) {
        _visualStyles[k] = source;
      }
    });
    ScaffoldMessenger.of(context)
      ..hideCurrentSnackBar()
      ..showSnackBar(
        const SnackBar(
          content: Text('現在のビジュアルスタイルを全 9 オーバーレイにコピーしました（「保存して即時反映」で適用されます）'),
        ),
      );
  }

  static Map<String, dynamic> _visualStyleToJson(OverlayVisualStyle s) => {
        'enabled': s.enabled,
        'font_size': s.fontSize,
        'font_weight': s.fontWeight,
        'letter_spacing_tenths': s.letterSpacingTenths,
        'line_height_percent': s.lineHeightPercent,
        'text_color': s.textColor,
        'use_text_gradient': s.useTextGradient,
        'text_gradient_start': s.textGradientStart,
        'text_gradient_end': s.textGradientEnd,
        'text_gradient_angle': s.textGradientAngle,
        'author_color': s.authorColor,
        'accent_color': s.accentColor,
        'stroke_width': s.strokeWidth,
        'stroke_color': s.strokeColor,
        'outer_stroke_width': s.outerStrokeWidth,
        'outer_stroke_color': s.outerStrokeColor,
        'text_shadow_enabled': s.textShadowEnabled,
        'text_shadow_color': s.textShadowColor,
        'text_shadow_blur': s.textShadowBlur,
        'text_shadow_offset_x': s.textShadowOffsetX,
        'text_shadow_offset_y': s.textShadowOffsetY,
        'text_glow_enabled': s.textGlowEnabled,
        'text_glow_color': s.textGlowColor,
        'text_glow_radius': s.textGlowRadius,
        'text_glow_intensity': s.textGlowIntensity,
        'text_glow_spread': s.textGlowSpread,
        'card_bg_color': s.cardBgColor,
        'card_bg_opacity': s.cardBgOpacity,
        'border_radius': s.borderRadius,
        'border_width': s.borderWidth,
        'border_color': s.borderColor,
        'card_shadow': s.cardShadow,
        'padding_scale': s.paddingScale,
        'entrance_animation': s.entranceAnimation,
      };

  static OverlayVisualStyle _visualStyleFromJson(Map<String, dynamic> m) {
    final d = defaultVisualStyle();
    int asInt(String k, int fallback, int min, int max) {
      final v = m[k];
      if (v is num) return v.round().clamp(min, max);
      return fallback;
    }

    bool asBool(String k, bool fallback) => m[k] is bool ? m[k] as bool : fallback;
    String asStr(String k, String fallback) =>
        m[k] is String ? (m[k] as String) : fallback;

    return OverlayVisualStyle(
      enabled: asBool('enabled', d.enabled),
      fontSize: asInt('font_size', d.fontSize, 0, 72),
      fontWeight: asInt('font_weight', d.fontWeight, 0, 900),
      letterSpacingTenths:
          asInt('letter_spacing_tenths', d.letterSpacingTenths, -40, 120),
      lineHeightPercent:
          asInt('line_height_percent', d.lineHeightPercent, 0, 260),
      textColor: asStr('text_color', d.textColor),
      useTextGradient: asBool('use_text_gradient', d.useTextGradient),
      textGradientStart: asStr('text_gradient_start', d.textGradientStart),
      textGradientEnd: asStr('text_gradient_end', d.textGradientEnd),
      textGradientAngle:
          asInt('text_gradient_angle', d.textGradientAngle, 0, 360),
      authorColor: asStr('author_color', d.authorColor),
      accentColor: asStr('accent_color', d.accentColor),
      strokeWidth: asInt('stroke_width', d.strokeWidth, 0, 16),
      strokeColor: asStr('stroke_color', d.strokeColor),
      outerStrokeWidth: asInt('outer_stroke_width', d.outerStrokeWidth, 0, 16),
      outerStrokeColor: asStr('outer_stroke_color', d.outerStrokeColor),
      textShadowEnabled: asBool('text_shadow_enabled', d.textShadowEnabled),
      textShadowColor: asStr('text_shadow_color', d.textShadowColor),
      textShadowBlur: asInt('text_shadow_blur', d.textShadowBlur, 0, 48),
      textShadowOffsetX:
          asInt('text_shadow_offset_x', d.textShadowOffsetX, -24, 24),
      textShadowOffsetY:
          asInt('text_shadow_offset_y', d.textShadowOffsetY, -24, 24),
      textGlowEnabled: asBool('text_glow_enabled', d.textGlowEnabled),
      textGlowColor: asStr('text_glow_color', d.textGlowColor),
      textGlowRadius: asInt('text_glow_radius', d.textGlowRadius, 0, 64),
      textGlowIntensity:
          asInt('text_glow_intensity', d.textGlowIntensity, 0, 200),
      textGlowSpread: asInt('text_glow_spread', d.textGlowSpread, 0, 16),
      cardBgColor: asStr('card_bg_color', d.cardBgColor),
      cardBgOpacity: asInt('card_bg_opacity', d.cardBgOpacity, 0, 100),
      borderRadius: asInt('border_radius', d.borderRadius, -1, 64),
      borderWidth: asInt('border_width', d.borderWidth, -1, 16),
      borderColor: asStr('border_color', d.borderColor),
      cardShadow: asStr('card_shadow', d.cardShadow),
      paddingScale: asStr('padding_scale', d.paddingScale),
      entranceAnimation: asStr('entrance_animation', d.entranceAnimation),
    );
  }

  Future<void> _exportTabStyleJson({
    required String overlayKey,
    required String themeId,
    required String bgColor,
    required String fontFamily,
    required String customCss,
  }) async {
    final payload = {
      'format': 'stosup-overlay-style-v1',
      'overlay_key': overlayKey,
      'theme': themeId,
      'bg_color': bgColor,
      'font_family': fontFamily,
      'custom_css': customCss,
      'visual_style': _visualStyleToJson(_styleFor(overlayKey)),
    };
    final pretty = const JsonEncoder.withIndent('  ').convert(payload);
    await widget.controller.exportOverlayStyleJson(
      defaultName: 'stosup-style-$overlayKey.json',
      jsonContent: pretty,
    );
  }

  void _setTabFields(
    String overlayKey, {
    String? theme,
    String? bgColor,
    String? fontFamily,
  }) {
    switch (overlayKey) {
      case 'comments':
        if (theme != null) _commentsTheme = theme;
        if (bgColor != null) _commentsBgColor = bgColor;
        if (fontFamily != null) _commentsFont = fontFamily;
      case 'superchat':
        if (theme != null) _superchatTheme = theme;
        if (bgColor != null) _superchatBgColor = bgColor;
        if (fontFamily != null) _superchatFont = fontFamily;
      case 'pickup':
        if (theme != null) _pickupTheme = theme;
        if (bgColor != null) _pickupBgColor = bgColor;
        if (fontFamily != null) _pickupFont = fontFamily;
      case 'poll':
        if (theme != null) _pollTheme = theme;
        if (bgColor != null) _pollBgColor = bgColor;
        if (fontFamily != null) _pollFont = fontFamily;
      case 'queue':
        if (theme != null) _queueTheme = theme;
        if (bgColor != null) _queueBgColor = bgColor;
        if (fontFamily != null) _queueFont = fontFamily;
      case 'media':
        if (theme != null) _mediaTheme = theme;
        if (bgColor != null) _mediaBgColor = bgColor;
        if (fontFamily != null) _mediaFont = fontFamily;
      case 'lottery':
        if (theme != null) _lotteryTheme = theme;
        if (bgColor != null) _lotteryBgColor = bgColor;
        if (fontFamily != null) _lotteryFont = fontFamily;
      case 'counter':
        if (theme != null) _counterTheme = theme;
        if (bgColor != null) _counterBgColor = bgColor;
        if (fontFamily != null) _counterFont = fontFamily;
      case 'first_time':
        if (theme != null) _firstTimeTheme = theme;
        if (bgColor != null) _firstTimeBgColor = bgColor;
        if (fontFamily != null) _firstTimeFont = fontFamily;
    }
  }

  Future<void> _importTabStyleJson({
    required String overlayKey,
    required TextEditingController cssController,
  }) async {
    final raw = await widget.controller.importOverlayStyleJson();
    if (raw == null || !mounted) return;
    try {
      final decoded = jsonDecode(raw);
      if (decoded is! Map<String, dynamic>) {
        throw const FormatException('JSON ルートがオブジェクトではありません');
      }
      final format = decoded['format'];
      if (format != null && format != 'stosup-overlay-style-v1') {
        throw FormatException('未対応のスタイル形式です: $format');
      }
      final theme = decoded['theme'];
      final bg = decoded['bg_color'];
      final font = decoded['font_family'];
      final css = decoded['custom_css'];
      final vsRaw = decoded['visual_style'];

      String? sanitizedBg;
      if (bg is String && bg.trim().isNotEmpty) {
        final b = bg.trim();
        if (b.toLowerCase() == 'transparent' ||
            RegExp(r'^#?[0-9a-fA-F]{6}([0-9a-fA-F]{2})?$').hasMatch(b)) {
          sanitizedBg = b.toLowerCase() == 'transparent'
              ? 'transparent'
              : (b.startsWith('#') ? b : '#$b');
        }
      }

      String? sanitizedFont;
      if (font is String) {
        final f = font
            .trim()
            .replaceAll(RegExp(r'[\x00-\x1F\x7F"\\;{}<>]'), '');
        sanitizedFont = f.length > 120 ? f.substring(0, 120) : f;
      }

      String? sanitizedCss;
      if (css is String) {
        if (css.length > 65536) {
          throw const FormatException('custom_css が上限サイズ（64 KB）を超えています');
        }
        sanitizedCss = css;
      }

      _applyEdit(() {
        _setTabFields(
          overlayKey,
          theme: (theme is String && theme.trim().isNotEmpty)
              ? _normalizeThemeId(theme)
              : null,
          bgColor: sanitizedBg,
          fontFamily: sanitizedFont,
        );
        if (sanitizedCss != null) {
          _suppressTextListeners = true;
          cssController.text = sanitizedCss;
          _suppressTextListeners = false;
        }
        if (vsRaw is Map<String, dynamic>) {
          _visualStyles[overlayKey] = _visualStyleFromJson(vsRaw);
        }
      });

      if (mounted) {
        ScaffoldMessenger.of(context)
          ..hideCurrentSnackBar()
          ..showSnackBar(
            const SnackBar(
              content: Text('スタイル JSON を読み込みました（「保存して即時反映」で OBS に適用されます）'),
            ),
          );
      }
    } catch (e) {
      if (mounted) {
        ScaffoldMessenger.of(context)
          ..hideCurrentSnackBar()
          ..showSnackBar(
            SnackBar(content: Text('スタイル JSON の読み込みに失敗しました: $e')),
          );
      }
    }
  }

  @override
  Widget build(BuildContext context) {
    final p = context.palette;
    final ctrl = widget.controller;
    final obsEnabled = ctrl.featureFlags.obsOverlayEnabled;
    final stats = ctrl.overlayClientStats;
    final hasUnsaved = _hasUnsavedChanges;
    final liveSync = ctrl.uiPreferences.overlayLiveSync;

    return Column(
      children: [
        Container(
          color: p.sidebarBg,
          padding: const EdgeInsets.fromLTRB(20, 14, 20, 0),
          child: Column(
            crossAxisAlignment: CrossAxisAlignment.start,
            children: [
              Row(
                children: [
                  const Expanded(
                    child: Text(
                      'オーバーレイスタジオ（OBS ＆ デザインカスタマイズ）',
                      overflow: TextOverflow.ellipsis,
                      style:
                          TextStyle(fontSize: 19, fontWeight: FontWeight.bold),
                    ),
                  ),
                  if (hasUnsaved) ...[
                    Container(
                      key: const Key('overlay_unsaved_badge'),
                      padding: const EdgeInsets.symmetric(
                          horizontal: 8, vertical: 3),
                      decoration: BoxDecoration(
                        color: p.warning.withValues(alpha: 0.16),
                        borderRadius: BorderRadius.circular(5),
                        border:
                            Border.all(color: p.warning.withValues(alpha: 0.5)),
                      ),
                      child: Row(
                        mainAxisSize: MainAxisSize.min,
                        children: [
                          Icon(Icons.edit_note, size: 15, color: p.warning),
                          const SizedBox(width: 4),
                          Text(
                            '未保存の変更あり',
                            style: TextStyle(
                              fontSize: 11.5,
                              fontWeight: FontWeight.w700,
                              color: p.warning,
                            ),
                          ),
                        ],
                      ),
                    ),
                    const SizedBox(width: 8),
                  ],
                  // OBS / プレビューリアルタイム接続数インジケータ
                  Tooltip(
                    message: stats.serverRunning
                        ? 'ローカルサーバー稼働中 (:${stats.port}) — クリックで接続数を今すぐ更新'
                        : 'OBS サーバーは現在停止中です',
                    child: InkWell(
                      onTap: ctrl.refreshOverlayClientStats,
                      borderRadius: BorderRadius.circular(5),
                      child: Container(
                        key: const Key('overlay_client_stats_badge'),
                        padding: const EdgeInsets.symmetric(
                            horizontal: 8, vertical: 4),
                        decoration: BoxDecoration(
                          color: (stats.serverRunning &&
                                      (stats.productionClients > 0 ||
                                          stats.previewClients > 0)
                                  ? p.success
                                  : p.textMuted)
                              .withValues(alpha: 0.14),
                          borderRadius: BorderRadius.circular(5),
                          border: Border.all(
                            color: (stats.serverRunning &&
                                        stats.productionClients > 0
                                    ? p.success
                                    : p.border)
                                .withValues(alpha: 0.7),
                          ),
                        ),
                        child: Row(
                          mainAxisSize: MainAxisSize.min,
                          children: [
                            Icon(
                              stats.serverRunning
                                  ? Icons.sensors
                                  : Icons.sensors_off,
                              size: 14,
                              color: stats.serverRunning &&
                                      stats.productionClients > 0
                                  ? p.success
                                  : p.textSecondary,
                            ),
                            const SizedBox(width: 5),
                            Text(
                              stats.serverRunning
                                  ? 'OBS ${stats.productionClients}画面 / プレビュー ${stats.previewClients}画面'
                                  : 'OBS 停止中',
                              style: TextStyle(
                                fontSize: 11.5,
                                fontWeight: FontWeight.w600,
                                color: stats.serverRunning &&
                                        stats.productionClients > 0
                                    ? p.success
                                    : p.textSecondary,
                              ),
                            ),
                          ],
                        ),
                      ),
                    ),
                  ),
                  const SizedBox(width: 8),
                  FeatureToggleSwitch(
                    label: 'オーバーレイスタジオ',
                    enabled: obsEnabled,
                    onChanged: (v) => ctrl.setFeatureEnabled(
                      obsOverlay: v,
                      featureLabel: 'オーバーレイスタジオ（OBS サーバー）',
                    ),
                  ),
                ],
              ),
              const SizedBox(height: 8),
              // 編集ツールバー（Undo / Redo / 破棄 / ライブ自動反映 / 保存）
              Wrap(
                spacing: 8,
                runSpacing: 6,
                crossAxisAlignment: WrapCrossAlignment.center,
                children: [
                  OutlinedButton.icon(
                    key: const Key('overlay_undo_btn'),
                    style: OutlinedButton.styleFrom(
                      visualDensity: VisualDensity.compact,
                    ),
                    onPressed: _undoStack.isEmpty ? null : _undo,
                    icon: const Icon(Icons.undo, size: 15),
                    label: const Text('元に戻す'),
                  ),
                  OutlinedButton.icon(
                    key: const Key('overlay_redo_btn'),
                    style: OutlinedButton.styleFrom(
                      visualDensity: VisualDensity.compact,
                    ),
                    onPressed: _redoStack.isEmpty ? null : _redo,
                    icon: const Icon(Icons.redo, size: 15),
                    label: const Text('やり直し'),
                  ),
                  TextButton.icon(
                    key: const Key('overlay_discard_btn'),
                    style: TextButton.styleFrom(
                      visualDensity: VisualDensity.compact,
                    ),
                    onPressed: hasUnsaved ? _discardUnsavedChanges : null,
                    icon: const Icon(Icons.restore, size: 15),
                    label: const Text('変更を破棄'),
                  ),
                  Container(
                    padding: const EdgeInsets.symmetric(horizontal: 8),
                    decoration: BoxDecoration(
                      color: liveSync
                          ? p.accent.withValues(alpha: 0.1)
                          : p.cardBg,
                      borderRadius: BorderRadius.circular(6),
                      border: Border.all(
                        color: liveSync
                            ? p.accent.withValues(alpha: 0.5)
                            : p.border,
                      ),
                    ),
                    child: Tooltip(
                      message:
                          'ON にするとスタイル編集を 300ms 後に自動で OBS・プレビューへ反映します（ポート変更は手動保存時のみ適用）',
                      child: Row(
                        mainAxisSize: MainAxisSize.min,
                        children: [
                          Icon(
                            Icons.bolt,
                            size: 15,
                            color: liveSync ? p.accent : p.textSecondary,
                          ),
                          const SizedBox(width: 4),
                          Text(
                            'ライブ自動反映',
                            style: TextStyle(
                              fontSize: 12,
                              fontWeight: FontWeight.w600,
                              color: liveSync ? p.accent : p.textSecondary,
                            ),
                          ),
                          Switch(
                            key: const Key('overlay_live_sync_switch'),
                            value: liveSync,
                            onChanged: (v) async {
                              await ctrl.updateUiPreferences(
                                overlayLiveSync: v,
                                notice: v
                                    ? 'ライブ自動反映をオンにしました（スタイル編集が自動で OBS へ反映されます）'
                                    : 'ライブ自動反映をオフにしました（「保存して即時反映」で適用されます）',
                              );
                              if (v && mounted && _hasUnsavedChanges) {
                                _scheduleLiveSyncIfEnabled();
                              }
                            },
                          ),
                        ],
                      ),
                    ),
                  ),
                  FilledButton.icon(
                    key: const Key('overlay_save_btn'),
                    onPressed: _save,
                    icon: const Icon(Icons.save_outlined, size: 17),
                    label: const Text('保存して即時反映'),
                  ),
                ],
              ),
              const SizedBox(height: 8),
              // タブ下の水平スライドバー ＆ マウススクロールホイール対応タブバー
              Listener(
                onPointerSignal: (event) {
                  if (event is PointerScrollEvent) {
                    final delta = event.scrollDelta.dy != 0
                        ? event.scrollDelta.dy
                        : event.scrollDelta.dx;
                    _scrollTabsBy(delta);
                  }
                },
                child: Row(
                  crossAxisAlignment: CrossAxisAlignment.start,
                  children: [
                    IconButton(
                      tooltip: '左へスクロール',
                      visualDensity: VisualDensity.compact,
                      padding: EdgeInsets.zero,
                      constraints: const BoxConstraints(
                        minWidth: 28,
                        minHeight: 36,
                      ),
                      onPressed: () => _animateScrollTabsBy(-220),
                      icon: Icon(Icons.chevron_left,
                          size: 20, color: p.textSecondary),
                    ),
                    Expanded(
                      child: Scrollbar(
                        controller: _tabScrollCtrl,
                        thumbVisibility: true,
                        trackVisibility: true,
                        interactive: true,
                        thickness: 7,
                        radius: const Radius.circular(4),
                        child: SingleChildScrollView(
                          controller: _tabScrollCtrl,
                          scrollDirection: Axis.horizontal,
                          padding: const EdgeInsets.only(bottom: 12),
                          child: Row(
                            children: List.generate(
                              _overlayTabLabels.length,
                              (idx) {
                                final selected = _tabCtrl.index == idx;
                                return Padding(
                                  padding: const EdgeInsets.only(right: 4),
                                  child: InkWell(
                                    onTap: () => _tabCtrl.animateTo(idx),
                                    borderRadius: const BorderRadius.vertical(
                                      top: Radius.circular(6),
                                    ),
                                    child: Container(
                                      padding: const EdgeInsets.symmetric(
                                        horizontal: 13,
                                        vertical: 9,
                                      ),
                                      decoration: BoxDecoration(
                                        color: selected
                                            ? p.accent.withValues(alpha: 0.12)
                                            : Colors.transparent,
                                        borderRadius:
                                            const BorderRadius.vertical(
                                          top: Radius.circular(6),
                                        ),
                                        border: Border(
                                          bottom: BorderSide(
                                            color: selected
                                                ? p.accent
                                                : Colors.transparent,
                                            width: 2.5,
                                          ),
                                        ),
                                      ),
                                      child: Text(
                                        _overlayTabLabels[idx],
                                        style: TextStyle(
                                          fontSize: 13,
                                          fontWeight: selected
                                              ? FontWeight.bold
                                              : FontWeight.w500,
                                          color: selected
                                              ? p.accent
                                              : p.textSecondary,
                                        ),
                                      ),
                                    ),
                                  ),
                                );
                              },
                            ),
                          ),
                        ),
                      ),
                    ),
                    IconButton(
                      tooltip: '右へスクロール',
                      visualDensity: VisualDensity.compact,
                      padding: EdgeInsets.zero,
                      constraints: const BoxConstraints(
                        minWidth: 28,
                        minHeight: 36,
                      ),
                      onPressed: () => _animateScrollTabsBy(220),
                      icon: Icon(Icons.chevron_right,
                          size: 20, color: p.textSecondary),
                    ),
                  ],
                ),
              ),
              const Divider(height: 1),
            ],
          ),
        ),
        Expanded(
          child: TabBarView(
            controller: _tabCtrl,
            physics: const NeverScrollableScrollPhysics(),
            children: [
              _buildGeneralTab(obsEnabled),
              _buildDesignTab(
                overlayKey: 'comments',
                title: 'トークモニターオーバーレイのデザイン',
                presets: _studioPresets,
                selectedId: _commentsTheme,
                onSelect: (id) => _applyEdit(() => _commentsTheme = id),
                bgColor: _commentsBgColor,
                onBgChanged: (bg) => _applyEdit(() => _commentsBgColor = bg),
                fontFamily: _commentsFont,
                onFontChanged: (f) => _applyEdit(() => _commentsFont = f),
                cssController: _commentsCssCtrl,
                previewUrl:
                    '${widget.controller.overlayBaseUrl}/overlay/preview/comments',
                obsEnabled: obsEnabled,
                sampleAuthor: 'スタジオ視聴者',
                sampleText: '縁取りやフォント、背景の透過具合をここで調整できます！',
                selectorsHelp:
                    '.comment-row / .avatar / .bubble / .bubble.monetization / .author / .message',
                sampleCss:
                    '/* 例: 左アクセントラインの色と幅を細かく調整 */\n.bubble {\n  border-left-width: 6px;\n}\n.message {\n  font-weight: 700;\n}',
              ),
              _buildDesignTab(
                overlayKey: 'superchat',
                title: 'エールボックスオーバーレイのデザイン',
                presets: _studioPresets,
                selectedId: _superchatTheme,
                onSelect: (id) => _applyEdit(() => _superchatTheme = id),
                bgColor: _superchatBgColor,
                onBgChanged: (bg) => _applyEdit(() => _superchatBgColor = bg),
                fontFamily: _superchatFont,
                onFontChanged: (f) => _applyEdit(() => _superchatFont = f),
                cssController: _superchatCssCtrl,
                previewUrl:
                    '${widget.controller.overlayBaseUrl}/overlay/preview/superchat',
                obsEnabled: obsEnabled,
                sampleAuthor: '応援リスナー  ¥1,000',
                sampleText: 'いつも配信ありがとう！今日も楽しみにしてます！',
                selectorsHelp:
                    '.sc-card / .sc-header / .sc-avatar / .sc-name / .sc-amount / .sc-body',
                sampleCss:
                    '/* 例: 金額表示をさらに大きく強調 */\n.sc-amount {\n  font-size: 24px;\n}',
              ),
              _buildDesignTab(
                overlayKey: 'pickup',
                title: 'スポットテロップオーバーレイのデザイン',
                presets: _studioPresets,
                selectedId: _pickupTheme,
                onSelect: (id) => _applyEdit(() => _pickupTheme = id),
                bgColor: _pickupBgColor,
                onBgChanged: (bg) => _applyEdit(() => _pickupBgColor = bg),
                fontFamily: _pickupFont,
                onFontChanged: (f) => _applyEdit(() => _pickupFont = f),
                cssController: _pickupCssCtrl,
                previewUrl:
                    '${widget.controller.overlayBaseUrl}/overlay/preview/pickup',
                obsEnabled: obsEnabled,
                sampleAuthor: 'たこやき太郎（スポット表示中）',
                sampleText: '次のコラボ企画はいつ頃を予定していますか？',
                selectorsHelp:
                    '.pickup-shell / .pickup-plate / .pickup-card / .pickup-avatar / .pickup-author / .pickup-message',
                sampleCss:
                    '/* 例: テロップ本文を大きく強調 */\n.pickup-message {\n  font-size: 32px;\n}',
              ),
              _buildDesignTab(
                overlayKey: 'poll',
                title: 'ライブアンケートオーバーレイのデザイン',
                presets: _studioPresets,
                selectedId: _pollTheme,
                onSelect: (id) => _applyEdit(() => _pollTheme = id),
                bgColor: _pollBgColor,
                onBgChanged: (bg) => _applyEdit(() => _pollBgColor = bg),
                fontFamily: _pollFont,
                onFontChanged: (f) => _applyEdit(() => _pollFont = f),
                cssController: _pollCssCtrl,
                previewUrl:
                    '${widget.controller.overlayBaseUrl}/overlay/preview/poll',
                obsEnabled: obsEnabled,
                sampleAuthor: 'LIVE 受付中: 次の企画はどれがいい？',
                sampleText: '1. 雑談トーク (48%)  /  2. 参加型ゲーム (52%)',
                selectorsHelp:
                    '.poll-card / .poll-question / .poll-opt / .poll-opt.leader / .poll-bar / .poll-stats / .poll-footer',
                sampleCss:
                    '/* 例: 1位の選択肢を目立たせる */\n.poll-opt.leader {\n  border-width: 2.5px;\n}',
              ),
              _buildDesignTab(
                overlayKey: 'queue',
                title: 'エントリーレーンオーバーレイのデザイン',
                presets: _studioPresets,
                selectedId: _queueTheme,
                onSelect: (id) => _applyEdit(() => _queueTheme = id),
                bgColor: _queueBgColor,
                onBgChanged: (bg) => _applyEdit(() => _queueBgColor = bg),
                fontFamily: _queueFont,
                onFontChanged: (f) => _applyEdit(() => _queueFont = f),
                cssController: _queueCssCtrl,
                previewUrl:
                    '${widget.controller.overlayBaseUrl}/overlay/preview/queue',
                obsEnabled: obsEnabled,
                sampleAuthor: 'PLAYING 2/3  •  NEXT 4人待機中',
                sampleText: '1. たこやき太郎 [初見]   2. さくらもち [1回]',
                selectorsHelp:
                    '.q-card / .q-section-title / .q-item / .q-item.active / .q-rank / .q-name / .q-tag',
                sampleCss:
                    '/* 例: 順番待ちボードの幅を広げる */\n.q-card {\n  max-width: 500px;\n}',
              ),
              _buildDesignTab(
                overlayKey: 'media',
                title: 'リアクションステージオーバーレイのデザイン',
                presets: _studioPresets,
                selectedId: _mediaTheme,
                onSelect: (id) => _applyEdit(() => _mediaTheme = id),
                bgColor: _mediaBgColor,
                onBgChanged: (bg) => _applyEdit(() => _mediaBgColor = bg),
                fontFamily: _mediaFont,
                onFontChanged: (f) => _applyEdit(() => _mediaFont = f),
                cssController: _mediaCssCtrl,
                previewUrl:
                    '${widget.controller.overlayBaseUrl}/overlay/preview/media',
                obsEnabled: obsEnabled,
                sampleAuthor: 'リアクションステージ テロップ',
                sampleText: 'たこやき太郎 さんありがとう！！',
                selectorsHelp:
                    '.media-slot / .media-frame / .media-el / .media-caption',
                sampleCss:
                    '/* 例: テロップの文字サイズを大きくする */\n.media-caption {\n  font-size: 28px;\n}',
              ),
              _buildDesignTab(
                overlayKey: 'lottery',
                title: 'ドローボックスオーバーレイのデザイン',
                presets: _studioPresets,
                selectedId: _lotteryTheme,
                onSelect: (id) => _applyEdit(() => _lotteryTheme = id),
                bgColor: _lotteryBgColor,
                onBgChanged: (bg) => _applyEdit(() => _lotteryBgColor = bg),
                fontFamily: _lotteryFont,
                onFontChanged: (f) => _applyEdit(() => _lotteryFont = f),
                cssController: _lotteryCssCtrl,
                previewUrl:
                    '${widget.controller.overlayBaseUrl}/overlay/preview/lottery',
                obsEnabled: obsEnabled,
                sampleAuthor: 'DRAW WINNER（候補 24 名）',
                sampleText: 'ラッキー視聴者「参加します！当たりますように！」',
                selectorsHelp:
                    '.banner / .winner-card / .winner-avatar / .winner-name / .winner-comment / .rolling',
                sampleCss:
                    '/* 例: 当選者名をさらに大きく強調 */\n.winner-name {\n  font-size: 34px;\n}',
              ),
              _buildDesignTab(
                overlayKey: 'counter',
                title: 'コールカウンターオーバーレイのデザイン',
                presets: _studioPresets,
                selectedId: _counterTheme,
                onSelect: (id) => _applyEdit(() => _counterTheme = id),
                bgColor: _counterBgColor,
                onBgChanged: (bg) => _applyEdit(() => _counterBgColor = bg),
                fontFamily: _counterFont,
                onFontChanged: (f) => _applyEdit(() => _counterFont = f),
                cssController: _counterCssCtrl,
                previewUrl:
                    '${widget.controller.overlayBaseUrl}/overlay/preview/counter',
                obsEnabled: obsEnabled,
                sampleAuthor: '草カウンター（上限なし）',
                sampleText: '128',
                selectorsHelp:
                    '#counters / .card / .label / .mode-tag / .value / .sub',
                sampleCss:
                    '/* 例: カウンターを縦並びにする */\n#counters {\n  flex-direction: column;\n}',
              ),
              _buildDesignTab(
                overlayKey: 'first_time',
                title: 'ウェルカムカウンターオーバーレイのデザイン',
                presets: _studioPresets,
                selectedId: _firstTimeTheme,
                onSelect: (id) => _applyEdit(() => _firstTimeTheme = id),
                bgColor: _firstTimeBgColor,
                onBgChanged: (bg) => _applyEdit(() => _firstTimeBgColor = bg),
                fontFamily: _firstTimeFont,
                onFontChanged: (f) => _applyEdit(() => _firstTimeFont = f),
                cssController: _firstTimeCssCtrl,
                previewUrl:
                    '${widget.controller.overlayBaseUrl}/overlay/preview/first_time',
                obsEnabled: obsEnabled,
                sampleAuthor: 'WELCOME — 本日の初見さん',
                sampleText: '12',
                selectorsHelp:
                    '.ft-card / .ft-title / .ft-count / .ft-profiles / .ft-user / .ft-avatar / .ft-user-name',
                sampleCss:
                    '/* 例: 初見カウント数字をさらに大きく表示 */\n.ft-count {\n  font-size: 56px;\n}',
              ),
            ],
          ),
        ),
      ],
    );
  }

  Widget _buildGeneralTab(bool obsEnabled) {
    final p = context.palette;
    final base = widget.controller.overlayBaseUrl;
    final commentsUrl = '$base/overlay/comments';
    final superchatUrl = '$base/overlay/superchat';
    final pickupUrl = '$base/overlay/pickup';
    final pollUrl = '$base/overlay/poll';
    final queueUrl = '$base/overlay/queue';
    final mediaUrl = '$base/overlay/media';
    final lotteryUrl = '$base/overlay/lottery';
    final counterUrl = '$base/overlay/counter';
    final firstTimeUrl = '$base/overlay/first_time';

    return SingleChildScrollView(
      padding: const EdgeInsets.all(20),
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.start,
        children: [
          if (!obsEnabled)
            FeatureDisabledBanner(
              featureName: 'オーバーレイスタジオ（OBS サーバー）',
              description:
                  'OBS オーバーレイ配信を一時停止しています。OBS で表示する際はオンにしてください。',
              onEnable: () => widget.controller.setFeatureEnabled(
                obsOverlay: true,
                featureLabel: 'オーバーレイスタジオ（OBS サーバー）',
              ),
            ),
          _OverlayUrlCard(
            icon: Icons.chat_bubble_outline,
            title: 'トークモニター オーバーレイ（コメント表示）',
            description:
                '推奨サイズ: 幅 480 × 高さ 720。背景色・プリセット・カスタムCSSは「トークモニター / CSS」タブで調整できます。',
            url: commentsUrl,
            onCopy: () => _copy(commentsUrl, 'トークモニター'),
            onOpen:
                obsEnabled ? () => widget.controller.openUrl(commentsUrl) : null,
          ),
          const SizedBox(height: 10),
          _OverlayUrlCard(
            icon: Icons.volunteer_activism_outlined,
            title: 'エールボックス オーバーレイ（スパチャ・メンバー表示）',
            description:
                '推奨サイズ: 幅 480 × 高さ 640。未読のみ表示する場合は末尾に ?unread_only=1 を付けられます。',
            url: superchatUrl,
            onCopy: () => _copy(superchatUrl, 'エールボックス'),
            onOpen: obsEnabled
                ? () => widget.controller.openUrl(superchatUrl)
                : null,
          ),
          const SizedBox(height: 10),
          _OverlayUrlCard(
            icon: Icons.push_pin_outlined,
            title: 'スポットテロップ オーバーレイ（ピン留め表示）',
            description:
                '推奨サイズ: 幅 900 × 高さ 260。トークモニター・エールボックスでピン留めしたコメントを大きく表示します。',
            url: pickupUrl,
            onCopy: () => _copy(pickupUrl, 'スポットテロップ'),
            onOpen:
                obsEnabled ? () => widget.controller.openUrl(pickupUrl) : null,
          ),
          const SizedBox(height: 10),
          _OverlayUrlCard(
            icon: Icons.poll_outlined,
            title: 'ライブアンケート オーバーレイ（リアルタイム投票）',
            description:
                '推奨サイズ: 幅 680 × 高さ 420。視聴者コメントから集計したリアルタイム棒グラフを表示します。',
            url: pollUrl,
            onCopy: () => _copy(pollUrl, 'ライブアンケート'),
            onOpen:
                obsEnabled ? () => widget.controller.openUrl(pollUrl) : null,
          ),
          const SizedBox(height: 10),
          _OverlayUrlCard(
            icon: Icons.queue_play_next,
            title: 'エントリーレーン オーバーレイ（参加型順番待ち）',
            description:
                '推奨サイズ: 幅 440 × 高さ 600。現在の参加中メンバーと順番待ちリストを表示します。',
            url: queueUrl,
            onCopy: () => _copy(queueUrl, 'エントリーレーン'),
            onOpen:
                obsEnabled ? () => widget.controller.openUrl(queueUrl) : null,
          ),
          const SizedBox(height: 10),
          _OverlayUrlCard(
            icon: Icons.movie_filter_outlined,
            title: 'リアクションステージ オーバーレイ（演出・動画）',
            description:
                '推奨サイズ: 幅 1920 × 高さ 1080（配信キャンバスと同サイズ推奨）。パーティクル・画像・GIF・動画を再生します。',
            url: mediaUrl,
            onCopy: () => _copy(mediaUrl, 'リアクションステージ'),
            onOpen:
                obsEnabled ? () => widget.controller.openUrl(mediaUrl) : null,
          ),
          const SizedBox(height: 10),
          _OverlayUrlCard(
            icon: Icons.emoji_events_outlined,
            title: 'ドローボックス オーバーレイ（抽選演出・当選者）',
            description:
                '推奨サイズ: 幅 960 × 高さ 540。当選者のアイコン・名前・応募コメントを表示します。',
            url: lotteryUrl,
            onCopy: () => _copy(lotteryUrl, 'ドローボックス'),
            onOpen:
                obsEnabled ? () => widget.controller.openUrl(lotteryUrl) : null,
          ),
          const SizedBox(height: 10),
          _OverlayUrlCard(
            icon: Icons.pin_outlined,
            title: 'コールカウンター オーバーレイ（特定ワード集計）',
            description:
                '推奨サイズ: 幅 600 × 高さ 240。単体 URL はコールカウンター画面からコピーできます。',
            url: counterUrl,
            onCopy: () => _copy(counterUrl, 'コールカウンター'),
            onOpen:
                obsEnabled ? () => widget.controller.openUrl(counterUrl) : null,
          ),
          const SizedBox(height: 10),
          _OverlayUrlCard(
            icon: Icons.waving_hand_outlined,
            title: 'ウェルカムカウンター オーバーレイ（初見さん検知）',
            description:
                '推奨サイズ: 幅 380 × 高さ 320。オプションON時は初見さんのアイコンと名前も表示されます。',
            url: firstTimeUrl,
            onCopy: () => _copy(firstTimeUrl, 'ウェルカムカウンター'),
            onOpen: obsEnabled
                ? () => widget.controller.openUrl(firstTimeUrl)
                : null,
          ),
          if (widget.controller.enabledModCustomOverlays.isNotEmpty) ...[
            const SizedBox(height: 18),
            const Text(
              'MOD 独自オーバーレイ',
              style: TextStyle(fontSize: 15.5, fontWeight: FontWeight.bold),
            ),
            const SizedBox(height: 8),
            ...widget.controller.enabledModCustomOverlays.map((ov) {
              final url = '${widget.controller.overlayBaseUrl}${ov.overlayPath}';
              final previewUrl =
                  '${widget.controller.overlayBaseUrl}${ov.previewPath}';
              return Padding(
                padding: const EdgeInsets.only(bottom: 10),
                child: _OverlayUrlCard(
                  icon: Icons.extension_outlined,
                  title: '${ov.name}（MOD: ${ov.modName}）',
                  description:
                      '推奨サイズ: 幅 ${ov.recommendedWidth} × 高さ ${ov.recommendedHeight}。${ov.description}',
                  url: url,
                  onCopy: () => _copy(url, ov.name),
                  onOpen: obsEnabled
                      ? () => widget.controller.openUrl(previewUrl)
                      : null,
                ),
              );
            }),
          ],
          const SizedBox(height: 18),
          Card(
            child: Padding(
              padding: const EdgeInsets.all(16),
              child: Column(
                crossAxisAlignment: CrossAxisAlignment.start,
                children: [
                  const Text(
                    '共通サーバー ＆ コメント基本設定',
                    style:
                        TextStyle(fontSize: 15.5, fontWeight: FontWeight.bold),
                  ),
                  const SizedBox(height: 14),
                  Row(
                    children: [
                      SizedBox(
                        width: 170,
                        child: TextField(
                          controller: _portCtrl,
                          keyboardType: TextInputType.number,
                          decoration: const InputDecoration(
                            labelText: 'サーバーポート',
                            hintText: '18765',
                          ),
                        ),
                      ),
                      const SizedBox(width: 24),
                      Expanded(
                        child: Column(
                          crossAxisAlignment: CrossAxisAlignment.start,
                          children: [
                            Text('コメント文字サイズ: ${_fontSize}px',
                                style: TextStyle(color: p.textSecondary)),
                            Slider(
                              value: _fontSize.toDouble().clamp(12, 36),
                              min: 12,
                              max: 36,
                              divisions: 24,
                              onChanged: (v) =>
                                  _applyEdit(() => _fontSize = v.round()),
                            ),
                          ],
                        ),
                      ),
                      const SizedBox(width: 20),
                      Expanded(
                        child: Column(
                          crossAxisAlignment: CrossAxisAlignment.start,
                          children: [
                            Text('最大保持コメント数: $_maxItems件',
                                style: TextStyle(color: p.textSecondary)),
                            Slider(
                              value: _maxItems.toDouble().clamp(5, 100),
                              min: 5,
                              max: 100,
                              divisions: 19,
                              onChanged: (v) =>
                                  _applyEdit(() => _maxItems = v.round()),
                            ),
                          ],
                        ),
                      ),
                    ],
                  ),
                  const SizedBox(height: 6),
                  Row(
                    children: [
                      Expanded(
                        child: SwitchListTile(
                          dense: true,
                          contentPadding: EdgeInsets.zero,
                          value: _showIcons,
                          onChanged: (v) => _applyEdit(() => _showIcons = v),
                          title: const Text('ユーザーアイコンを表示する'),
                        ),
                      ),
                      Expanded(
                        child: SwitchListTile(
                          dense: true,
                          contentPadding: EdgeInsets.zero,
                          value: _showTimestamps,
                          onChanged: (v) =>
                              _applyEdit(() => _showTimestamps = v),
                          title: const Text('時刻を表示する'),
                        ),
                      ),
                    ],
                  ),
                  SwitchListTile(
                    dense: true,
                    contentPadding: EdgeInsets.zero,
                    value: _showPlatformBadges,
                    onChanged: (v) =>
                        _applyEdit(() => _showPlatformBadges = v),
                    title: const Text('プラットフォームバッジを表示する（YT / TW / ニコ生 / キャス）'),
                  ),
                  const Divider(height: 22),
                  Text(
                    'フローモーション（コメント表示モード）',
                    style: TextStyle(
                      fontSize: 13,
                      fontWeight: FontWeight.w700,
                      color: p.textPrimary,
                    ),
                  ),
                  const SizedBox(height: 8),
                  Wrap(
                    spacing: 8,
                    runSpacing: 8,
                    children: [
                      for (final opt in const [
                        ('list', 'リスト（縦積み）', Icons.view_agenda_outlined),
                        ('flow', '弾幕フロー（横流し）', Icons.double_arrow),
                        ('drop', 'ドロップ落下', Icons.south),
                        ('rise', 'ライズ打ち上げ', Icons.north),
                      ])
                        ChoiceChip(
                          avatar: Icon(opt.$3, size: 15),
                          label: Text(opt.$2),
                          selected: _commentDisplayMode == opt.$1,
                          onSelected: (_) =>
                              _applyEdit(() => _commentDisplayMode = opt.$1),
                        ),
                    ],
                  ),
                  const SizedBox(height: 14),
                  Text(
                    'アイコンフレーム（アバター装飾）',
                    style: TextStyle(
                      fontSize: 13,
                      fontWeight: FontWeight.w700,
                      color: p.textPrimary,
                    ),
                  ),
                  const SizedBox(height: 8),
                  Wrap(
                    spacing: 8,
                    runSpacing: 8,
                    children: [
                      for (final opt in const [
                        ('inherit', 'テーマ標準'),
                        ('circle', '丸型'),
                        ('rounded', '角丸スクエア'),
                        ('star', 'スター'),
                        ('hexagon', '六角形'),
                        ('snowflake', '雪の結晶'),
                        ('diamond', 'ダイヤ'),
                        ('ring', 'グロウリング'),
                      ])
                        ChoiceChip(
                          label: Text(opt.$2),
                          selected: _commentAvatarFrame == opt.$1,
                          onSelected: (_) =>
                              _applyEdit(() => _commentAvatarFrame = opt.$1),
                        ),
                    ],
                  ),
                  const Divider(height: 22),
                  ColorPickerRow(
                    label: 'スタンダード時の吹き出し背景色',
                    hexValue: _defaultBg,
                    onChanged: (v) => _applyEdit(() => _defaultBg = v),
                  ),
                  const SizedBox(height: 12),
                  ColorPickerRow(
                    label: 'スタンダード時の文字色',
                    hexValue: _defaultText,
                    presets: const [
                      '#F4F4F5',
                      '#E4E4E7',
                      '#FEF9C3',
                      '#ECFDF5',
                      '#18181B',
                    ],
                    onChanged: (v) => _applyEdit(() => _defaultText = v),
                  ),
                ],
              ),
            ),
          ),
        ],
      ),
    );
  }

  Widget _buildDesignTab({
    required String overlayKey,
    required String title,
    required List<_PresetMeta> presets,
    required String selectedId,
    required ValueChanged<String> onSelect,
    required String bgColor,
    required ValueChanged<String> onBgChanged,
    required String fontFamily,
    required ValueChanged<String> onFontChanged,
    required TextEditingController cssController,
    required String previewUrl,
    required bool obsEnabled,
    required String sampleAuthor,
    required String sampleText,
    required String selectorsHelp,
    required String sampleCss,
  }) {
    final p = context.palette;
    final modThemes = widget.controller.enabledModOverlayThemesFor(overlayKey);
    final allPresets = <_PresetMeta>[
      ...presets,
      ...modThemes.map(
        (t) => _PresetMeta(
          id: t.fullThemeId,
          name: t.name,
          desc: t.description.isEmpty ? 'MOD「${t.modName}」の追加テーマ' : t.description,
          bg: AppTheme.parseCssHex(t.previewBg),
          fg: AppTheme.parseCssHex(t.previewFg),
          border: AppTheme.parseCssHex(t.previewBorder),
          modBadge: 'MOD: ${t.modName}',
        ),
      ),
    ];
    final current = allPresets.firstWhere(
      (e) => e.id == selectedId,
      orElse: () => allPresets.first,
    );
    final effectiveFont = fontFamily.trim().isEmpty ? null : fontFamily.trim();
    final visualStyle = _styleFor(overlayKey);

    return SingleChildScrollView(
      padding: const EdgeInsets.all(20),
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.start,
        children: [
          Wrap(
            spacing: 10,
            runSpacing: 8,
            crossAxisAlignment: WrapCrossAlignment.center,
            children: [
              Text(
                title,
                style: const TextStyle(
                    fontSize: 16.5, fontWeight: FontWeight.bold),
              ),
              Tooltip(
                message:
                    '本番の /overlay/$overlayKey には影響せず、/overlay/preview/$overlayKey 専用環境のみへテストデータを送信します',
                child: OutlinedButton.icon(
                  onPressed: obsEnabled
                      ? () => widget.controller.sendOverlayTestEvent(overlayKey)
                      : null,
                  icon: const Icon(Icons.play_circle_outline, size: 16),
                  label: const Text('プレビューへテスト送信'),
                ),
              ),
              Tooltip(
                message: '本番データに影響しないテスト専用 URL ($previewUrl) をブラウザで開きます',
                child: OutlinedButton.icon(
                  onPressed: obsEnabled
                      ? () => widget.controller.openUrl(previewUrl)
                      : null,
                  icon: const Icon(Icons.open_in_new, size: 16),
                  label: const Text('ブラウザで実寸プレビュー'),
                ),
              ),
              Tooltip(
                message: 'OBS のテスト用シーンなどに貼れるプレビュー専用 URL をコピーします',
                child: TextButton.icon(
                  onPressed: () => _copy(previewUrl, '$title（プレビュー専用）'),
                  icon: const Icon(Icons.copy, size: 15),
                  label: const Text('プレビュー URL をコピー'),
                ),
              ),
              Tooltip(
                message: 'このタブのプリセット・ビジュアル装飾・フォント・CSS を JSON ファイルへ書き出します',
                child: OutlinedButton.icon(
                  key: Key('overlay_export_style_$overlayKey'),
                  onPressed: () => _exportTabStyleJson(
                    overlayKey: overlayKey,
                    themeId: selectedId,
                    bgColor: bgColor,
                    fontFamily: fontFamily,
                    customCss: cssController.text,
                  ),
                  icon: const Icon(Icons.file_upload_outlined, size: 16),
                  label: const Text('スタイル書き出し'),
                ),
              ),
              Tooltip(
                message: '他の配信者から共有されたスタイル JSON ファイルをこのタブへ読み込みます',
                child: OutlinedButton.icon(
                  key: Key('overlay_import_style_$overlayKey'),
                  onPressed: () => _importTabStyleJson(
                    overlayKey: overlayKey,
                    cssController: cssController,
                  ),
                  icon: const Icon(Icons.file_download_outlined, size: 16),
                  label: const Text('スタイル読み込み'),
                ),
              ),
            ],
          ),
          const SizedBox(height: 6),
          Container(
            width: double.infinity,
            padding: const EdgeInsets.symmetric(horizontal: 10, vertical: 6),
            decoration: BoxDecoration(
              color: p.subtleBg.withValues(alpha: 0.65),
              borderRadius: BorderRadius.circular(6),
              border: Border.all(color: p.border),
            ),
            child: Wrap(
              spacing: 8,
              runSpacing: 4,
              crossAxisAlignment: WrapCrossAlignment.center,
              children: [
                Icon(Icons.shield_outlined, size: 15, color: p.accent),
                Text(
                  '本番非干渉プレビュー環境:',
                  style: TextStyle(
                    fontSize: 11.5,
                    fontWeight: FontWeight.bold,
                    color: p.textSecondary,
                  ),
                ),
                SelectableText(
                  previewUrl,
                  style: TextStyle(
                    fontFamily: 'Consolas',
                    fontSize: 11.5,
                    color: p.accent,
                  ),
                ),
                Text(
                  '（テスト送信はこの環境のみに反映され、本番配信・データには一切影響しません）',
                  style: TextStyle(fontSize: 11.5, color: p.textMuted),
                ),
              ],
            ),
          ),
          const SizedBox(height: 14),

          // 1. プリセット選択（標準 6 系統 ＋ 導入済み MOD テーマ）
          Text(
            modThemes.isEmpty
                ? '1. ベースデザイン（6 系統）を選択'
                : '1. ベースデザイン（標準 6 系統 ＋ MOD テーマ ${modThemes.length} 種）を選択',
            style: const TextStyle(fontWeight: FontWeight.w600, fontSize: 13.5),
          ),
          const SizedBox(height: 8),
          Wrap(
            spacing: 10,
            runSpacing: 10,
            children: allPresets.map((meta) {
              final selected = meta.id == selectedId;
              return InkWell(
                onTap: () => onSelect(meta.id),
                borderRadius: BorderRadius.circular(6),
                child: Container(
                  width: 215,
                  padding: const EdgeInsets.all(12),
                  decoration: BoxDecoration(
                    color: p.cardBg,
                    borderRadius: BorderRadius.circular(6),
                    border: Border.all(
                      color: selected ? p.accent : p.border,
                      width: selected ? 2 : 1,
                    ),
                  ),
                  child: Column(
                    crossAxisAlignment: CrossAxisAlignment.start,
                    children: [
                      Row(
                        children: [
                          Container(
                            width: 18,
                            height: 18,
                            decoration: BoxDecoration(
                              color: meta.bg,
                              borderRadius: BorderRadius.circular(3),
                              border: Border.all(color: meta.border, width: 2.5),
                            ),
                          ),
                          const SizedBox(width: 8),
                          Expanded(
                            child: Text(
                              meta.name,
                              style: const TextStyle(
                                  fontWeight: FontWeight.bold, fontSize: 13),
                            ),
                          ),
                          if (selected)
                            Icon(Icons.check_circle,
                                size: 16, color: p.accent),
                        ],
                      ),
                      if (meta.modBadge != null) ...[
                        const SizedBox(height: 4),
                        Container(
                          padding: const EdgeInsets.symmetric(
                              horizontal: 6, vertical: 1),
                          decoration: BoxDecoration(
                            color: p.accent.withValues(alpha: 0.14),
                            borderRadius: BorderRadius.circular(4),
                          ),
                          child: Text(
                            meta.modBadge!,
                            style: TextStyle(
                              fontSize: 10.5,
                              fontWeight: FontWeight.w600,
                              color: p.accent,
                            ),
                          ),
                        ),
                      ],
                      const SizedBox(height: 6),
                      Text(
                        meta.desc,
                        style: TextStyle(fontSize: 11.5, color: p.textSecondary),
                      ),
                    ],
                  ),
                ),
              );
            }).toList(),
          ),
          const SizedBox(height: 16),

          // 2. GUI ビジュアルスタイル＆テキスト装飾エディタ（リアルタイムプレビュー付き）
          OverlayVisualStyleEditor(
            style: visualStyle,
            presetId: current.id,
            presetName: current.name,
            presetBg: current.bg,
            presetFg: current.fg,
            presetAccent: current.border,
            fontFamily: effectiveFont,
            sampleAuthor: sampleAuthor,
            sampleText: sampleText,
            onChanged: (next) =>
                _applyEdit(() => _visualStyles[overlayKey] = next),
            onCopyToAll: () => _copyStyleToAll(visualStyle),
          ),
          const SizedBox(height: 14),

          // 3. 背景色の切り替え
          Card(
            child: Padding(
              padding: const EdgeInsets.all(14),
              child: OverlayBgPicker(
                value: bgColor,
                onChanged: onBgChanged,
              ),
            ),
          ),
          const SizedBox(height: 12),

          // 4. システムフォントの選択
          Card(
            child: Padding(
              padding: const EdgeInsets.all(14),
              child: SystemFontPicker(
                value: fontFamily,
                availableFonts: widget.controller.systemFonts,
                onChanged: onFontChanged,
                onRefreshFonts: widget.controller.refreshSystemFonts,
              ),
            ),
          ),
          const SizedBox(height: 16),

          // 5. ユーザーカスタム CSS（上級者向け）
          Card(
            child: ExpansionTile(
              initiallyExpanded: cssController.text.trim().isNotEmpty,
              leading: Icon(Icons.code, size: 19, color: p.accent),
              title: const Text(
                '5. 上級者向けカスタム CSS（GUI スタイルの上からさらに上書き）',
                style: TextStyle(fontWeight: FontWeight.w600, fontSize: 13.5),
              ),
              childrenPadding: const EdgeInsets.fromLTRB(16, 0, 16, 16),
              children: [
                Row(
                  children: [
                    const Spacer(),
                    TextButton.icon(
                      onPressed: () {
                        _applyEdit(() {
                          _suppressTextListeners = true;
                          if (cssController.text.trim().isEmpty) {
                            cssController.text = sampleCss;
                          } else {
                            cssController.text =
                                '${cssController.text}\n\n$sampleCss';
                          }
                          _suppressTextListeners = false;
                        });
                      },
                      icon: const Icon(Icons.code, size: 15),
                      label: const Text('サンプル CSS を挿入'),
                    ),
                    const SizedBox(width: 6),
                    TextButton.icon(
                      onPressed: () => _applyEdit(() {
                        _suppressTextListeners = true;
                        cssController.clear();
                        _suppressTextListeners = false;
                      }),
                      icon: const Icon(Icons.clear, size: 15),
                      label: const Text('CSS をクリア'),
                    ),
                  ],
                ),
                Container(
                  width: double.infinity,
                  padding:
                      const EdgeInsets.symmetric(horizontal: 12, vertical: 8),
                  decoration: BoxDecoration(
                    color: p.subtleBg.withValues(alpha: 0.6),
                    borderRadius: BorderRadius.circular(6),
                    border: Border.all(color: p.border),
                  ),
                  child: SelectableText(
                    '主な CSS セレクタ: $selectorsHelp',
                    style: TextStyle(
                      fontFamily: 'Consolas',
                      fontSize: 11.5,
                      color: p.textSecondary,
                    ),
                  ),
                ),
                const SizedBox(height: 8),
                TextField(
                  controller: cssController,
                  maxLines: 7,
                  style: const TextStyle(
                    fontFamily: 'Consolas',
                    fontSize: 13,
                    height: 1.45,
                  ),
                  decoration: const InputDecoration(
                    hintText:
                        'ここにカスタム CSS を記述し、「保存して即時反映」を押すと OBS にリアルタイム適用されます...',
                  ),
                ),
              ],
            ),
          ),
          const SizedBox(height: 14),
          Align(
            alignment: Alignment.centerRight,
            child: FilledButton.icon(
              onPressed: _save,
              icon: const Icon(Icons.save_outlined, size: 17),
              label: const Text('デザイン・テキスト装飾・CSS を保存して OBS へ即時反映'),
            ),
          ),
        ],
      ),
    );
  }
}

class _OverlayUrlCard extends StatelessWidget {
  const _OverlayUrlCard({
    required this.icon,
    required this.title,
    required this.description,
    required this.url,
    required this.onCopy,
    required this.onOpen,
  });

  final IconData icon;
  final String title;
  final String description;
  final String url;
  final VoidCallback onCopy;
  final VoidCallback? onOpen;

  @override
  Widget build(BuildContext context) {
    final p = context.palette;
    return Card(
      child: Padding(
        padding: const EdgeInsets.all(14),
        child: Row(
          children: [
            Container(
              padding: const EdgeInsets.all(10),
              decoration: BoxDecoration(
                color: p.subtleBg,
                borderRadius: BorderRadius.circular(8),
              ),
              child: Icon(icon, color: p.accent, size: 22),
            ),
            const SizedBox(width: 12),
            Expanded(
              child: Column(
                crossAxisAlignment: CrossAxisAlignment.start,
                children: [
                  Text(title,
                      style: const TextStyle(
                          fontWeight: FontWeight.bold, fontSize: 14.5)),
                  const SizedBox(height: 2),
                  Text(description,
                      style: TextStyle(fontSize: 12, color: p.textSecondary)),
                  const SizedBox(height: 4),
                  SelectableText(
                    url,
                    style: TextStyle(
                      fontFamily: 'Consolas',
                      color: p.accent,
                      fontSize: 12.5,
                    ),
                  ),
                ],
              ),
            ),
            const SizedBox(width: 10),
            FilledButton.icon(
              onPressed: onCopy,
              icon: const Icon(Icons.copy, size: 15),
              label: const Text('コピー'),
            ),
            const SizedBox(width: 8),
            OutlinedButton.icon(
              onPressed: onOpen,
              icon: const Icon(Icons.open_in_new, size: 15),
              label: const Text('確認'),
            ),
          ],
        ),
      ),
    );
  }
}
