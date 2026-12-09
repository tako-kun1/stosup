import 'dart:async';
import 'dart:convert';
import 'dart:io' show exit;

import 'package:flutter/foundation.dart';

import '../src/rust/api.dart' as api;
import '../src/rust/frb_generated.dart';
import '../src/rust/models.dart';
import 'connection_detector.dart';

/// UI 再ビルドのスコープを画面・役割ごとに分離するための通知トピック
enum StosupTopic {
  shell,
  comments,
  superchat,
  highlight,
  media,
  counters,
  firstTime,
  poll,
  queue,
  lottery,
  users,
  overlay,
  mods,
  onAirDeck,
  stagePlay,
  automation,
  report,
  settings,
}

/// Stosup アプリ全体の状態を管理するコントローラー
class StosupController extends ChangeNotifier {
  final List<int> _topicRevisions =
      List<int>.filled(StosupTopic.values.length, 0);

  /// 指定トピックの変更リビジョンを取得（不変ならその領域の UI 再ビルドを省略できる）
  int topicRevision(StosupTopic topic) => _topicRevisions[topic.index];

  void _notifyTopics(List<StosupTopic> topics) {
    if (_isDisposed) return;
    for (final t in topics) {
      _topicRevisions[t.index]++;
    }
    super.notifyListeners();
  }

  /// 既存の notifyListeners() 呼び出しやテストサブクラスとの完全な後方互換性を維持
  @override
  void notifyListeners() {
    if (_isDisposed) return;
    for (var i = 0; i < _topicRevisions.length; i++) {
      _topicRevisions[i]++;
    }
    super.notifyListeners();
  }
  bool isInitialized = false;
  String? initError;
  String appVersion = '0.1.0';
  LicenseAgreementStatus? licenseStatus;
  bool get needsLicenseAcceptance => licenseStatus?.needsAcceptance ?? false;
  bool _postLicenseStartupDone = false;

  ConnectionStateDto connectionState = const ConnectionStateDto(
    status: ConnectionStatus.disconnected,
    platform: PlatformKind.youTube,
    mode: ConnectionMode.youTubeInnerTube,
    streamTitle: '',
    streamId: '',
    sessionId: '',
    canPostChat: false,
    reconnectAttempt: 0,
  );

  List<ActiveStreamConnection> activeConnections = [];

  List<CommentItem> comments = [];
  List<HighlightRule> highlightRules = [];
  List<WordCounterConfig> wordCounters = [];
  List<UserRecord> users = [];
  List<String> userLotteryWonIds = [];
  LotteryResult? lastUserLotteryResult;
  List<LotteryResult> lotteryHistory = [];
  List<ConnectionHistoryItem> connectionHistory = [];
  List<SavedChannelItem> savedChannels = [];
  List<NgWordRule> ngWordRules = [];
  List<InstalledMod> installedMods = [];
  List<ModScriptLogEntry> modScriptLogs = [];
  String modsFolderPath = '';

  int get enabledModCount =>
      installedMods.where((m) => m.enabled && m.loadError == null).length;

  List<ModReactionEffectDef> get enabledModReactionEffects => installedMods
      .where((m) => m.enabled && m.loadError == null)
      .expand((m) => m.reactionEffects)
      .toList();

  List<ModOverlayThemeDef> enabledModOverlayThemesFor(String overlayKey) =>
      installedMods
          .where((m) => m.enabled && m.loadError == null)
          .expand((m) => m.overlayThemes)
          .where((t) => t.targets.contains(overlayKey))
          .toList();

  List<ModCustomOverlayDef> get enabledModCustomOverlays => installedMods
      .where((m) => m.enabled && m.loadError == null)
      .expand((m) => m.customOverlays)
      .toList();

  List<ModLogicScriptDef> get enabledModLogicScripts => installedMods
      .where((m) => m.enabled && m.loadError == null)
      .expand((m) => m.logicScripts)
      .toList();
  ObsWsConfig obsWsConfig = const ObsWsConfig(
    enabled: false,
    host: '127.0.0.1',
    port: 4455,
    password: '',
    autoConnect: false,
    resetFirstTimeOnStreamStart: false,
    resetCountersOnStreamStart: false,
    rules: [],
  );
  ObsWsStatus obsWsStatus = const ObsWsStatus(
    connected: false,
    connecting: false,
    obsVersion: '',
    currentScene: '',
    scenes: [],
    sceneSources: {},
    isStreaming: false,
  );
  List<HotkeyBinding> hotkeyBindings = [];
  List<StreamProfileSummary> streamProfiles = [];
  List<StreamSessionSummary> streamSessions = [];
  OnAirReportDto? currentReport;

  CommentLotteryState commentLottery = const CommentLotteryState(
    isAccepting: false,
    config: CommentLotteryConfig(
      startMessage: '【抽選開始】「参加」とコメントして応募してください！',
      endMessage: '【抽選終了】応募を締め切りました！',
      targetKeyword: '参加',
      matchMode: MatchMode.contains,
      caseSensitive: false,
      oneEntryPerUser: true,
      repeatMode: LotteryRepeatMode.onceOnly,
      winnerCount: 1,
      postToChat: true,
    ),
    entries: [],
    alreadyWonUserIds: [],
  );

  OverlayConfig overlayConfig = const OverlayConfig(
    port: 18765,
    commentFontSize: 18,
    commentMaxItems: 30,
    showIcons: true,
    showTimestamps: false,
    defaultBubbleBg: '#202124E6',
    defaultTextColor: '#F4F4F5',
    commentsTheme: 'broadcast',
    lotteryTheme: 'broadcast',
    counterTheme: 'broadcast',
    firstTimeTheme: 'broadcast',
    superchatTheme: 'broadcast',
    pollTheme: 'broadcast',
    pickupTheme: 'broadcast',
    queueTheme: 'broadcast',
    mediaTheme: 'broadcast',
    commentsBgColor: 'transparent',
    lotteryBgColor: 'transparent',
    counterBgColor: 'transparent',
    firstTimeBgColor: 'transparent',
    superchatBgColor: 'transparent',
    pollBgColor: 'transparent',
    pickupBgColor: 'transparent',
    queueBgColor: 'transparent',
    mediaBgColor: 'transparent',
    commentsFontFamily: '',
    lotteryFontFamily: '',
    counterFontFamily: '',
    firstTimeFontFamily: '',
    superchatFontFamily: '',
    pollFontFamily: '',
    pickupFontFamily: '',
    queueFontFamily: '',
    mediaFontFamily: '',
    commentsCustomCss: '',
    lotteryCustomCss: '',
    counterCustomCss: '',
    firstTimeCustomCss: '',
    superchatCustomCss: '',
    pollCustomCss: '',
    pickupCustomCss: '',
    queueCustomCss: '',
    mediaCustomCss: '',
    visualStyles: {},
    commentDisplayMode: 'list',
    commentAvatarFrame: 'inherit',
    showPlatformBadges: true,
  );

  Set<String> readCommentIds = {};

  OnAirTickerConfig onAirTicker = const OnAirTickerConfig(
    statusLabel: 'ON AIR',
    statusSublabel: '配信中',
    statusColor: '#EF4444',
    showClock: true,
    showElapsed: true,
    showTickerBar: true,
    tickerItems: [
      '高評価・チャンネル登録よろしくお願いします！',
      '初見さんも気軽にコメントしてください！',
    ],
    tickerSpeedSec: 28,
    accentColor: '#38BDF8',
  );

  StageTimerState stageTimer = StageTimerState(
    mode: StageTimerMode.countdown,
    label: 'ステージタイマー',
    isRunning: false,
    accumulatedMs: 0,
    targetDurationSec: BigInt.from(1800),
    pomodoroWorkMin: 25,
    pomodoroBreakMin: 5,
    pomodoroIsBreak: false,
    pomodoroCycle: 1,
    goalEnabled: true,
    goalLabel: '目標チャレンジ',
    goalCurrent: 0,
    goalTarget: 100,
    goalUnit: 'pt',
    goalAutoLink: 'manual',
    accentColor: '#38BDF8',
  );

  List<SoundPadItem> soundPads = [];

  CreditsRollState creditsRoll = CreditsRollState(
    title: 'SPECIAL THANKS',
    subtitle: '本日のご視聴ありがとうございました！',
    hostName: '',
    endingMessage: 'また次回の配信でお会いしましょう！',
    scrollDurationSec: 35,
    isPlaying: false,
    playbackSeq: BigInt.zero,
    includeSuperchat: true,
    includeMembers: true,
    includeFirstTime: true,
    includeCommenters: true,
    sections: const [],
  );

  SetlistState setlist = const SetlistState(
    boardTitle: 'LIVE SETLIST',
    sungSongs: [],
    requests: [],
    acceptChatRequests: true,
    requestPrefix: '!req',
    maxRequests: 30,
    showRequestsOnOverlay: true,
    accentColor: '#EC4899',
  );

  StageArcadeState stageArcade = const StageArcadeState(
    rouletteTitle: 'トークテーマ抽選',
    rouletteItems: [
      '最近ハマっているもの',
      'リスナーへの逆質問コーナー',
      'おすすめの食べ物・コンビニ新作',
      '今年やりたいチャレンジ',
      '思い出に残っているゲーム・作品',
      'ちょっとした失敗談・笑い話',
    ],
    minigameEnabled: true,
    allowOmikuji: true,
    allowDice: true,
    allowJanken: true,
    cooldownSec: 5,
    recentResults: [],
  );

  List<String> systemFonts = [];

  AppThemeMode themeMode = AppThemeMode.dark;

  UiPreferences uiPreferences = const UiPreferences(
    rememberWindowBounds: true,
    sidebarCollapsed: false,
    commentFontScale: 'md',
    quickStartDismissed: false,
    overlayLiveSync: false,
  );

  OverlayClientStats overlayClientStats = OverlayClientStats(
    serverRunning: false,
    port: 18765,
    productionClients: 0,
    previewClients: 0,
    wsLaggedCount: BigInt.zero,
    wsSendTimeoutCount: BigInt.zero,
    wsIdleTimeoutCount: BigInt.zero,
    configUpdateCount: BigInt.zero,
  );

  bool overlayHasUnsavedChanges = false;
  int _activeTabIndex = 0;
  int _eventReconnectTotalCount = 0;
  int _overlaySaveCoalescedCount = 0;
  int _overlaySaveErrorCount = 0;

  List<MonetizationItem> monetizationItems = [];

  PollState pollState = PollState(
    isActive: false,
    config: PollConfig(
      question: '次の企画はどれがいい？',
      options: [
        PollOption(
          id: 'opt-1',
          label: '雑談トーク',
          keywords: const ['1', '雑談'],
          color: '#3B82F6',
          voteCount: BigInt.zero,
        ),
        PollOption(
          id: 'opt-2',
          label: '参加型ゲーム',
          keywords: const ['2', 'ゲーム'],
          color: '#22C55E',
          voteCount: BigInt.zero,
        ),
      ],
      allowVoteChange: true,
      excludeBanned: true,
      showPercentage: true,
      showVoteCount: true,
    ),
    totalVotes: BigInt.zero,
  );

  PickedCommentState pickedComment = const PickedCommentState();

  QueueState queueState = const QueueState(
    config: QueueConfig(
      isAccepting: false,
      maxActiveSlots: 3,
      joinKeywords: ['参加希望', '!join'],
      leaveKeywords: ['辞退', 'キャンセル', '!leave'],
      sortMode: QueueSortMode.firstCome,
      excludeBanned: true,
      allowRejoinAfterComplete: true,
    ),
    entries: [],
  );

  List<MediaReactionRule> mediaReactionRules = [];

  MediaReactionConfig mediaReactionConfig = const MediaReactionConfig(
    playbackMode: MediaPlaybackMode.overlay,
    masterVolume: 80,
    maxConcurrent: 8,
    allowMultipleMatch: true,
  );

  RemoteAccessStatus remoteAccessStatus = const RemoteAccessStatus(
    config: RemoteAccessConfig(
      allowLanAccess: false,
      remoteControlEnabled: true,
      requirePin: true,
      pinCode: '123456',
      embedPinInQr: true,
    ),
    serverRunning: false,
    port: 18765,
    boundAddress: '127.0.0.1:18765',
    localIps: [],
    localUrl: 'http://127.0.0.1:18765/remote',
    lanUrls: [],
    primaryRemoteUrl: 'http://127.0.0.1:18765/remote',
    qrTargetUrl: 'http://127.0.0.1:18765/remote',
  );

  int get unreadMonetizationCount =>
      monetizationItems.where((e) => !e.isChecked).length;

  FirstTimeCounterState firstTimeState = FirstTimeCounterState(
    count: BigInt.zero,
    totalDetectedAllTime: BigInt.zero,
    recentUsers: const [],
    config: const FirstTimeCounterConfig(
      detectUnregistered: true,
      detectKeyword: true,
      keywords: ['初見', 'しょけん'],
      autoResetOnNewStream: true,
      showFirstTimerProfile: false,
      excludeBanned: true,
      accentColor: '#16A34A',
    ),
  );

  FeatureFlags featureFlags = const FeatureFlags(
    commentDisplayEnabled: true,
    wordHighlightEnabled: true,
    wordCounterEnabled: true,
    userLotteryEnabled: true,
    commentLotteryEnabled: true,
    userTrackingEnabled: true,
    userMemoDisplayEnabled: true,
    firstTimeCounterEnabled: true,
    superchatEnabled: true,
    pollEnabled: true,
    pickupEnabled: true,
    queueEnabled: true,
    mediaReactionEnabled: true,
    ngWordFilterEnabled: true,
    obsOverlayEnabled: true,
    autoUpdateCheckEnabled: true,
    includePrereleaseUpdates: false,
  );

  YouTubeOAuthStatus oauthStatus = const YouTubeOAuthStatus(
    clientId: '',
    hasClientSecret: false,
    isAuthenticated: false,
  );

  TwitCastingAuthStatus twitCastingAuthStatus = const TwitCastingAuthStatus(
    hasAccessToken: false,
  );

  /// 自分のチャンネル設定（起動時に読み込むまでは案内を出さないよう setupPrompted: true）
  OwnChannelConfig ownChannelConfig = const OwnChannelConfig(
    youtubeInput: '',
    youtubeChannelId: '',
    twitchLogin: '',
    niconicoId: '',
    twitcastingUserId: '',
    setupPrompted: true,
  );

  /// 自分のチャンネル以外の配信（コメント取得のみ）に接続しているか
  bool get hasOtherChannelConnection =>
      activeConnections.any((c) => c.isOtherChannel);

  UpdateInfo? availableUpdate;
  ReleaseNotesInfo? pendingStartupReleaseNotes;

  bool isConnecting = false;
  bool isOAuthInProgress = false;
  bool isCheckingUpdate = false;

  /// UI 側でトーストやエラー通知を表示するためのコールバック
  void Function(String level, String message)? onNotice;

  /// シェル側へタブ切替を要求するためのコールバック
  void Function(int tabIndex)? onRequestTabSwitch;

  final Map<int, VoidCallback> _shortcutSaveHandlers = {};
  final Map<int, VoidCallback> _shortcutSearchHandlers = {};
  final Map<int, VoidCallback> _shortcutUndoHandlers = {};
  final Map<int, VoidCallback> _shortcutRedoHandlers = {};

  StreamSubscription<AppEvent>? _eventSub;
  Timer? _eventReconnectTimer;
  int _eventReconnectAttempt = 0;
  Timer? _usersRefreshDebounce;
  Timer? _commentNotifyTimer;
  bool _usersViewActive = false;
  bool _usersDirty = false;
  bool _isDisposed = false;
  // 起動後の遅延非同期ロードがユーザー操作やリアルタイム更新による最新状態を古い値で上書きしないための世代番号
  int _usersEpoch = 0;
  int _lotteryWonEpoch = 0;
  int _lotteryHistoryEpoch = 0;
  int _fontsEpoch = 0;
  int _remoteEpoch = 0;

  // オーバーレイ設定保存の直列化・最新値合流（Coalescing）管理
  bool _isSavingOverlayConfig = false;
  OverlayConfig Function(OverlayConfig current)? _pendingOverlayUpdate;
  String? _pendingOverlayNotice;
  Completer<void>? _overlaySaveDrainCompleter;
  int _overlaySaveEpoch = 0;

  bool get isSavingOverlayConfig => _isSavingOverlayConfig;

  static const List<StosupTopic> _overlayConfigTopics = [
    StosupTopic.shell,
    StosupTopic.overlay,
    StosupTopic.automation,
    StosupTopic.media,
    StosupTopic.counters,
    StosupTopic.firstTime,
    StosupTopic.superchat,
    StosupTopic.poll,
    StosupTopic.queue,
    StosupTopic.lottery,
  ];

  /// ユーザーリスト / ユーザー抽選画面を表示中かどうかを切り替え、非表示時の不要な全件同期を抑止する
  void setUsersViewActive(bool active) {
    if (_usersViewActive == active) return;
    _usersViewActive = active;
    if (active && _usersDirty) {
      _usersDirty = false;
      _usersRefreshDebounce?.cancel();
      unawaited(refreshUsersNow());
    }
  }

  /// ユーザー一覧を全件取得して置き換える
  Future<void> refreshUsersNow() => _syncUsers(forceFull: true);

  // ユーザー同期は 1 本の Future チェーンで直列化し、応答の到着順の逆転で古い値が上書きしないようにする
  Future<void> _usersSyncChain = Future<void>.value();

  Future<void> _syncUsers({required bool forceFull}) {
    final next = _usersSyncChain.then((_) => _syncUsersOnce(forceFull: forceFull));
    _usersSyncChain = next.catchError((_) {});
    return next;
  }

  Future<void> _syncUsersOnce({required bool forceFull}) async {
    if (_isDisposed) return;
    try {
      // 通常は前回以降に変化したユーザーのみを取得（BAN・削除・セッション切替などがあれば Rust 側が全件を返す）
      final delta = await api.takeUsersDelta(forceFull: forceFull);
      if (_isDisposed) return;
      if (delta.full) {
        users = delta.users;
      } else {
        if (delta.users.isEmpty) return;
        users = mergeUsersDelta(users, delta.users);
      }
      _usersEpoch++;
      _usersDirty = false;
      _notifyTopics(const [StosupTopic.lottery, StosupTopic.users]);
    } catch (_) {}
  }

  /// UI が保持する支援イベントの最大件数（Rust 側の MONETIZATION_LIST_LIMIT と一致）
  static const int monetizationListLimit = 150;

  /// 支援イベント 1 件を新しい順の一覧へ追加する（同一 ID は差し替え、上限を超えた古いものは切り捨て）
  @visibleForTesting
  static List<MonetizationItem> insertMonetizationItem(
    List<MonetizationItem> current,
    MonetizationItem item,
  ) {
    final next = current.where((m) => m.id != item.id).toList();
    var pos = next.indexWhere((m) => m.timestampMs < item.timestampMs);
    if (pos < 0) pos = next.length;
    next.insert(pos, item);
    if (next.length > monetizationListLimit) {
      next.removeRange(monetizationListLimit, next.length);
    }
    return next;
  }

  /// Rust の list_users と同じ並び（今回の配信の参加者が先頭、その中で最終コメントが新しい順）
  static int _compareUsersForList(UserRecord a, UserRecord b) {
    if (a.inCurrentSession != b.inCurrentSession) {
      return a.inCurrentSession ? -1 : 1;
    }
    return b.lastSeenMs.compareTo(a.lastSeenMs);
  }

  /// 現在のユーザー一覧へ差分（変化したユーザー）を反映する。
  /// 既存の同一ユーザー（userId + platform）を差し替え、並び順を保ったまま O(n) で合流させる
  @visibleForTesting
  static List<UserRecord> mergeUsersDelta(
    List<UserRecord> current,
    List<UserRecord> changed,
  ) {
    String keyOf(UserRecord u) => '${u.platform.name}\u0001${u.userId}';
    final changedKeys = {for (final u in changed) keyOf(u)};
    final sortedChanged = [...changed]..sort(_compareUsersForList);
    final merged = <UserRecord>[];
    var i = 0;
    for (final u in current) {
      if (changedKeys.contains(keyOf(u))) continue;
      while (i < sortedChanged.length &&
          _compareUsersForList(sortedChanged[i], u) <= 0) {
        merged.add(sortedChanged[i++]);
      }
      merged.add(u);
    }
    while (i < sortedChanged.length) {
      merged.add(sortedChanged[i++]);
    }
    return merged;
  }

  Future<void>? _initFuture;

  Future<void> initialize({required bool afterUpdate}) {
    if (isInitialized) return Future<void>.value();
    _initFuture ??= _initializeInternal(afterUpdate: afterUpdate);
    return _initFuture!;
  }

  Future<void> _initializeInternal({required bool afterUpdate}) async {
    try {
      await RustLib.init();
      await api.initApp(afterUpdate: afterUpdate);
      appVersion = api.getAppVersion();

      // 初回ウィンドウ表示前はローカル高速データとローカル規約判定のみ完了させ、
      // オンライン通信待機や重い一覧取得（フォント列挙・ipconfig・全ユーザー）による起動遅延を撤廃する
      await Future.wait([
        _refreshStartupCore(),
        _loadInitialLicenseStatusLocal(),
      ]);

      _startEventSubscription();

      isInitialized = true;
      notifyListeners();

      // 初回描画後に重い補助データとオンライン規約更新チェックを非同期で完了させる
      unawaited(_loadDeferredStartupData());
      unawaited(_checkOnlineLicenseInBackground());

      // 利用規約に同意済みの場合のみ通常の起動後処理（リリースノート・更新確認）を実行
      if (!needsLicenseAcceptance) {
        _runPostLicenseStartup();
      }
    } catch (e) {
      initError = e.toString();
      notifyListeners();
    }
  }

  void _startEventSubscription() {
    _eventReconnectTimer?.cancel();
    _eventReconnectTimer = null;
    _eventSub?.cancel();
    _eventSub = api.subscribeEvents().listen(
      (ev) {
        _eventReconnectAttempt = 0;
        _handleEvent(ev);
      },
      onError: (Object e, StackTrace st) {
        debugPrint('Stosup event stream error: $e');
        _scheduleEventReconnect();
      },
      onDone: () {
        if (!_isDisposed) {
          debugPrint('Stosup event stream closed unexpectedly; reconnecting');
          _scheduleEventReconnect();
        }
      },
      cancelOnError: true,
    );
  }

  void _scheduleEventReconnect() {
    if (_isDisposed || _eventReconnectTimer != null) return;
    _eventReconnectAttempt++;
    _eventReconnectTotalCount++;
    final delaySec = _eventReconnectAttempt.clamp(1, 5);
    _eventReconnectTimer = Timer(Duration(seconds: delaySec), () {
      _eventReconnectTimer = null;
      if (!_isDisposed) {
        _startEventSubscription();
      }
    });
  }

  Future<void> _loadInitialLicenseStatusLocal() async {
    licenseStatus = await api.checkLicenseStatus(checkOnline: false);
  }

  /// 起動表示をブロックせずに GitHub 上の最新利用規約を確認し、改定があれば再同意画面へ切替える
  Future<void> _checkOnlineLicenseInBackground() async {
    try {
      final prevHash = licenseStatus?.contentHash;
      final prevNeeds = needsLicenseAcceptance;
      final next = await api.checkLicenseStatus(checkOnline: true);
      if (_isDisposed) return;
      licenseStatus = next;
      if (next.contentHash != prevHash || needsLicenseAcceptance != prevNeeds) {
        _notifyTopics(const [StosupTopic.shell, StosupTopic.settings]);
      }
    } catch (_) {}
  }

  /// 初回フレーム描画に必要な軽量ローカル状態のみを起動時に読み込む
  Future<void> _refreshStartupCore() async {
    final results = await Future.wait([
      api.getConnectionState(),
      api.getRecentComments(),
      api.listHighlightRules(),
      api.listWordCounters(),
      api.getCommentLotteryState(),
      api.getOverlayConfig(),
      api.getYoutubeOauthStatus(),
      api.getFeatureFlags(),
      api.getThemeMode(),
      api.getFirstTimeState(),
      api.listMonetizationEvents(limit: 150),
      api.getPollState(),
      api.getPickedComment(),
      api.getQueueState(),
      api.listMediaReactionRules(),
      api.getMediaReactionConfig(),
      api.listConnectionHistory(),
      api.listSavedChannels(),
      api.listNgWordRules(),
      api.getObsWsConfig(),
      api.getObsWsStatus(),
      api.listHotkeyBindings(),
      api.listStreamProfiles(),
      api.listInstalledMods(),
      api.getModsFolderPath(),
      api.getUiPreferences(),
      api.getOverlayClientStats(),
      api.getReadCommentIds(),
      api.getOnAirTicker(),
      api.getStageTimer(),
      api.listSoundPads(),
      api.getCreditsRoll(),
      api.getSetlist(),
      api.getStageArcade(),
      api.getTwitcastingAuthStatus(),
      api.listActiveConnections(),
    ]);

    connectionState = results[0] as ConnectionStateDto;
    comments = List<CommentItem>.from(results[1] as List<CommentItem>);
    highlightRules = results[2] as List<HighlightRule>;
    wordCounters = results[3] as List<WordCounterConfig>;
    commentLottery = results[4] as CommentLotteryState;
    overlayConfig = results[5] as OverlayConfig;
    oauthStatus = results[6] as YouTubeOAuthStatus;
    featureFlags = results[7] as FeatureFlags;
    themeMode = results[8] as AppThemeMode;
    firstTimeState = results[9] as FirstTimeCounterState;
    monetizationItems = results[10] as List<MonetizationItem>;
    pollState = results[11] as PollState;
    pickedComment = results[12] as PickedCommentState;
    queueState = results[13] as QueueState;
    mediaReactionRules = results[14] as List<MediaReactionRule>;
    mediaReactionConfig = results[15] as MediaReactionConfig;
    connectionHistory = results[16] as List<ConnectionHistoryItem>;
    savedChannels = results[17] as List<SavedChannelItem>;
    ngWordRules = results[18] as List<NgWordRule>;
    obsWsConfig = results[19] as ObsWsConfig;
    obsWsStatus = results[20] as ObsWsStatus;
    hotkeyBindings = results[21] as List<HotkeyBinding>;
    streamProfiles = results[22] as List<StreamProfileSummary>;
    installedMods = results[23] as List<InstalledMod>;
    modsFolderPath = results[24] as String;
    uiPreferences = results[25] as UiPreferences;
    overlayClientStats = results[26] as OverlayClientStats;
    readCommentIds = Set<String>.from(results[27] as List<String>);
    onAirTicker = results[28] as OnAirTickerConfig;
    stageTimer = results[29] as StageTimerState;
    soundPads = List<SoundPadItem>.from(results[30] as List<SoundPadItem>);
    creditsRoll = results[31] as CreditsRollState;
    setlist = results[32] as SetlistState;
    stageArcade = results[33] as StageArcadeState;
    twitCastingAuthStatus = results[34] as TwitCastingAuthStatus;
    activeConnections =
        List<ActiveStreamConnection>.from(results[35] as List<ActiveStreamConnection>);
    try {
      ownChannelConfig = await api.getOwnChannelConfig();
    } catch (_) {}
  }

  /// 起動直後のバックグラウンドで重い補助データ（フォント列挙・ipconfig・全ユーザー・抽選履歴）を個別に非同期ロード
  /// 各取得を独立実行して一部失敗の連鎖と遅い処理の道連れを防ぎ、取得中に更新された最新状態は世代番号で保護する
  Future<void> _loadDeferredStartupData() async {
    final usersEpoch = _usersEpoch;
    final wonEpoch = _lotteryWonEpoch;
    final historyEpoch = _lotteryHistoryEpoch;
    final fontsEpoch = _fontsEpoch;
    final remoteEpoch = _remoteEpoch;

    unawaited(() async {
      try {
        final fetched = await api.listUsers();
        if (_isDisposed || _usersEpoch != usersEpoch) return;
        users = fetched;
        _usersEpoch++;
        _notifyTopics(const [StosupTopic.lottery, StosupTopic.users]);
      } catch (_) {}
    }());

    unawaited(() async {
      try {
        final fetched = await api.getUserLotteryWonIds();
        if (_isDisposed || _lotteryWonEpoch != wonEpoch) return;
        userLotteryWonIds = fetched;
        _lotteryWonEpoch++;
        _notifyTopics(const [StosupTopic.lottery]);
      } catch (_) {}
    }());

    unawaited(() async {
      try {
        final fetched = await api.listLotteryHistory(limit: 30);
        if (_isDisposed || _lotteryHistoryEpoch != historyEpoch) return;
        lotteryHistory = fetched;
        _lotteryHistoryEpoch++;
        _notifyTopics(const [StosupTopic.lottery]);
      } catch (_) {}
    }());

    unawaited(() async {
      try {
        final fetched = await api.listSystemFonts();
        if (_isDisposed || _fontsEpoch != fontsEpoch) return;
        systemFonts = fetched;
        _fontsEpoch++;
        _notifyTopics(const [StosupTopic.overlay]);
      } catch (_) {}
    }());

    unawaited(() async {
      try {
        final fetched = await api.getRemoteAccessStatus();
        if (_isDisposed || _remoteEpoch != remoteEpoch) return;
        remoteAccessStatus = fetched;
        _remoteEpoch++;
        _notifyTopics(const [StosupTopic.shell, StosupTopic.settings]);
      } catch (_) {}
    }());
  }

  void _runPostLicenseStartup() {
    if (_postLicenseStartupDone) return;
    _postLicenseStartupDone = true;
    // アップデート後初回起動時のリリースノート判定
    unawaited(_checkStartupReleaseNotes());
    // 自動アップデート確認機能が ON の場合のみバックグラウンドで最新版チェック
    if (featureFlags.autoUpdateCheckEnabled) {
      unawaited(checkUpdates(silent: true));
    }
  }

  /// 利用規約の最新状態を確認する（GitHub 上の最新 License.md のオンライン取得に対応）
  Future<void> refreshLicenseStatus({
    bool checkOnline = true,
    bool notifyResult = false,
  }) async {
    try {
      final prevHash = licenseStatus?.contentHash;
      licenseStatus = await api.checkLicenseStatus(checkOnline: checkOnline);
      notifyListeners();
      if (notifyResult) {
        if (needsLicenseAcceptance) {
          onNotice?.call(
            'warning',
            '利用規約が更新されています。内容をご確認のうえ再度同意してください。',
          );
        } else if (prevHash != null &&
            prevHash == licenseStatus?.contentHash) {
          onNotice?.call(
            'info',
            '利用規約は最新版（${licenseStatus?.revisionLabel ?? ""}）に同意済みです',
          );
        }
      }
    } catch (e) {
      onNotice?.call('error', '利用規約の確認に失敗しました: $e');
    }
  }

  /// 現在の利用規約への同意を記録して通常起動へ進む
  Future<void> acceptLicenseAgreement() async {
    final status = licenseStatus;
    if (status == null) return;
    try {
      licenseStatus = await api.acceptLicenseAgreement(
        contentHash: status.contentHash,
        revisionLabel: status.revisionLabel,
      );
      notifyListeners();
      _runPostLicenseStartup();
      onNotice?.call('success', '利用規約（${status.revisionLabel}）に同意しました');
    } catch (e) {
      onNotice?.call('error', '利用規約の同意保存に失敗しました: $e');
    }
  }

  /// 利用規約に不同意の場合、同意を保存せず即座にプロセスを終了（タスクキル）する
  void declineLicenseAndExit() {
    try {
      api.terminateAppProcess();
    } catch (_) {}
    exit(0);
  }

  Future<void> refreshAll({bool notify = true}) async {
    final shouldFetchFonts = systemFonts.isEmpty;
    final results = await Future.wait([
      api.getConnectionState(),
      api.getRecentComments(),
      api.listHighlightRules(),
      api.listWordCounters(),
      api.listUsers(),
      api.getCommentLotteryState(),
      api.getUserLotteryWonIds(),
      api.listLotteryHistory(limit: 30),
      api.getOverlayConfig(),
      api.getYoutubeOauthStatus(),
      api.getFeatureFlags(),
      api.getThemeMode(),
      api.getFirstTimeState(),
      shouldFetchFonts ? api.listSystemFonts() : Future<List<String>>.value(systemFonts),
      api.listMonetizationEvents(limit: 150),
      api.getPollState(),
      api.getPickedComment(),
      api.getQueueState(),
      api.listMediaReactionRules(),
      api.getMediaReactionConfig(),
      api.getRemoteAccessStatus(),
      api.listConnectionHistory(),
      api.listSavedChannels(),
      api.listNgWordRules(),
      api.getObsWsConfig(),
      api.getObsWsStatus(),
      api.listHotkeyBindings(),
      api.listStreamProfiles(),
      api.listStreamSessions(limit: 40),
      api.listInstalledMods(),
      api.getModsFolderPath(),
      api.getUiPreferences(),
      api.getOverlayClientStats(),
    ]);

    connectionState = results[0] as ConnectionStateDto;
    comments = List<CommentItem>.from(results[1] as List<CommentItem>);
    highlightRules = results[2] as List<HighlightRule>;
    wordCounters = results[3] as List<WordCounterConfig>;
    users = results[4] as List<UserRecord>;
    _usersEpoch++;
    commentLottery = results[5] as CommentLotteryState;
    userLotteryWonIds = results[6] as List<String>;
    _lotteryWonEpoch++;
    lotteryHistory = results[7] as List<LotteryResult>;
    _lotteryHistoryEpoch++;
    overlayConfig = results[8] as OverlayConfig;
    oauthStatus = results[9] as YouTubeOAuthStatus;
    featureFlags = results[10] as FeatureFlags;
    themeMode = results[11] as AppThemeMode;
    firstTimeState = results[12] as FirstTimeCounterState;
    systemFonts = results[13] as List<String>;
    if (shouldFetchFonts) _fontsEpoch++;
    monetizationItems = results[14] as List<MonetizationItem>;
    pollState = results[15] as PollState;
    pickedComment = results[16] as PickedCommentState;
    queueState = results[17] as QueueState;
    mediaReactionRules = results[18] as List<MediaReactionRule>;
    mediaReactionConfig = results[19] as MediaReactionConfig;
    remoteAccessStatus = results[20] as RemoteAccessStatus;
    _remoteEpoch++;
    connectionHistory = results[21] as List<ConnectionHistoryItem>;
    savedChannels = results[22] as List<SavedChannelItem>;
    ngWordRules = results[23] as List<NgWordRule>;
    obsWsConfig = results[24] as ObsWsConfig;
    obsWsStatus = results[25] as ObsWsStatus;
    hotkeyBindings = results[26] as List<HotkeyBinding>;
    streamProfiles = results[27] as List<StreamProfileSummary>;
    streamSessions = results[28] as List<StreamSessionSummary>;
    installedMods = results[29] as List<InstalledMod>;
    modsFolderPath = results[30] as String;
    uiPreferences = results[31] as UiPreferences;
    overlayClientStats = results[32] as OverlayClientStats;
    if (notify) {
      notifyListeners();
    }
  }

  void _scheduleCommentNotify() {
    // バースト受信したコメント通知を最大 16ms（約 60fps）間隔に統合し、1 フレーム内の多重再ビルドを防ぐ
    if (_commentNotifyTimer != null) return;
    _commentNotifyTimer = Timer(const Duration(milliseconds: 16), () {
      _commentNotifyTimer = null;
      if (!_isDisposed) {
        _notifyTopics(const [StosupTopic.comments]);
      }
    });
  }

  /// テスト用エントリーポイント：イベント受信時のトピック通知挙動を検証する
  @visibleForTesting
  void handleEventForTest(AppEvent ev) => _handleEvent(ev);

  void _handleEvent(AppEvent ev) {
    switch (ev.kind) {
      case AppEventKind.commentReceived:
        if (ev.comment != null) {
          comments.add(ev.comment!);
          if (comments.length > 400) {
            comments.removeRange(0, comments.length - 400);
          }
          _scheduleCommentNotify();
        }
      case AppEventKind.commentsReplaced:
        if (ev.comments != null) {
          _commentNotifyTimer?.cancel();
          _commentNotifyTimer = null;
          comments = List<CommentItem>.from(ev.comments!);
          _notifyTopics(const [StosupTopic.comments]);
        }
      case AppEventKind.connectionChanged:
        if (ev.connection != null) {
          connectionState = ev.connection!;
          isConnecting = connectionState.status == ConnectionStatus.connecting;
          _notifyTopics(const [StosupTopic.shell, StosupTopic.comments]);
        }
      case AppEventKind.countersUpdated:
        if (ev.counters != null) {
          wordCounters = ev.counters!;
          _notifyTopics(const [StosupTopic.comments, StosupTopic.counters]);
        }
      case AppEventKind.firstTimeUpdated:
        if (ev.firstTimeState != null) {
          firstTimeState = ev.firstTimeState!;
          _notifyTopics(const [
            StosupTopic.shell,
            StosupTopic.comments,
            StosupTopic.firstTime,
          ]);
        }
      case AppEventKind.usersUpdated:
        _scheduleUsersRefresh();
      case AppEventKind.commentLotteryUpdated:
        if (ev.commentLottery != null) {
          commentLottery = ev.commentLottery!;
          _notifyTopics(const [StosupTopic.shell, StosupTopic.lottery]);
        }
      case AppEventKind.lotteryDrawn:
        if (ev.lotteryResult != null) {
          final res = ev.lotteryResult!;
          if (res.kind == 'user') {
            lastUserLotteryResult = res;
          }
          lotteryHistory = [res, ...lotteryHistory.take(29)];
          _lotteryHistoryEpoch++;
          _notifyTopics(const [StosupTopic.lottery]);
        }
      case AppEventKind.monetizationUpdated:
        if (ev.monetizationItems != null) {
          monetizationItems = ev.monetizationItems!;
          _notifyTopics(const [StosupTopic.shell, StosupTopic.superchat]);
        }
      case AppEventKind.monetizationAdded:
        final added = ev.monetizationItems;
        if (added != null && added.isNotEmpty) {
          monetizationItems = insertMonetizationItem(monetizationItems, added.first);
          _notifyTopics(const [StosupTopic.shell, StosupTopic.superchat]);
        }
      case AppEventKind.pollUpdated:
        if (ev.pollState != null) {
          pollState = ev.pollState!;
          _notifyTopics(const [StosupTopic.shell, StosupTopic.poll]);
        }
      case AppEventKind.pickedCommentUpdated:
        if (ev.pickedComment != null) {
          pickedComment = ev.pickedComment!;
          _notifyTopics(const [StosupTopic.comments, StosupTopic.superchat]);
        }
      case AppEventKind.queueUpdated:
        if (ev.queueState != null) {
          queueState = ev.queueState!;
          _notifyTopics(const [StosupTopic.shell, StosupTopic.queue]);
        }
      case AppEventKind.mediaTriggered:
        // OBS オーバーレイ側で再生されるため、アプリ UI 側の不要な再ビルドは発生させない
        break;
      case AppEventKind.mediaRulesUpdated:
        if (ev.mediaRules != null) {
          mediaReactionRules = List<MediaReactionRule>.from(ev.mediaRules!);
          _notifyTopics(const [StosupTopic.media, StosupTopic.automation]);
        }
      case AppEventKind.mediaConfigUpdated:
        if (ev.mediaConfig != null) {
          mediaReactionConfig = ev.mediaConfig!;
          _notifyTopics(const [StosupTopic.media]);
        }
      case AppEventKind.highlightRulesUpdated:
        if (ev.highlightRules != null) {
          highlightRules = List<HighlightRule>.from(ev.highlightRules!);
          _notifyTopics(const [StosupTopic.highlight]);
        }
      case AppEventKind.ngWordRulesUpdated:
        if (ev.ngWordRules != null) {
          ngWordRules = List<NgWordRule>.from(ev.ngWordRules!);
          // CommentsScreen 上の「NG防御 (件数)」バッジとダイアログへ即時反映する
          _notifyTopics(const [StosupTopic.comments, StosupTopic.highlight]);
        }
      case AppEventKind.overlayConfigUpdated:
        if (ev.overlayConfig != null) {
          overlayConfig = ev.overlayConfig!;
          _notifyTopics(_overlayConfigTopics);
        }
      case AppEventKind.userLotteryWinnersUpdated:
        if (ev.userLotteryWonIds != null) {
          userLotteryWonIds = List<String>.from(ev.userLotteryWonIds!);
          _lotteryWonEpoch++;
          _notifyTopics(const [StosupTopic.lottery]);
        }
      case AppEventKind.featureFlagsUpdated:
        if (ev.featureFlags != null) {
          featureFlags = ev.featureFlags!;
          if (!featureFlags.includePrereleaseUpdates &&
              availableUpdate?.isPrerelease == true) {
            availableUpdate = null;
          }
          notifyListeners();
        }
      case AppEventKind.obsWsStatusChanged:
        if (ev.obsWsStatus != null) {
          obsWsStatus = ev.obsWsStatus!;
          _notifyTopics(const [StosupTopic.shell, StosupTopic.automation]);
        }
      case AppEventKind.profilesUpdated:
        if (ev.profiles != null) {
          streamProfiles = List<StreamProfileSummary>.from(ev.profiles!);
          _notifyTopics(const [
            StosupTopic.shell,
            StosupTopic.automation,
            StosupTopic.settings,
          ]);
        }
      case AppEventKind.connectionHistoryUpdated:
        unawaited(refreshConnectionHistory());
      case AppEventKind.modsUpdated:
        if (ev.mods != null) {
          installedMods = List<InstalledMod>.from(ev.mods!);
          _notifyTopics(const [
            StosupTopic.shell,
            StosupTopic.mods,
            StosupTopic.media,
            StosupTopic.overlay,
          ]);
        }
      case AppEventKind.onAirTickerUpdated:
        if (ev.onAirTicker != null) {
          onAirTicker = ev.onAirTicker!;
          _notifyTopics(const [StosupTopic.onAirDeck]);
        }
      case AppEventKind.stageTimerUpdated:
        if (ev.stageTimer != null) {
          stageTimer = ev.stageTimer!;
          _notifyTopics(const [StosupTopic.onAirDeck, StosupTopic.shell]);
        }
      case AppEventKind.soundPadsUpdated:
        if (ev.soundPads != null) {
          soundPads = List<SoundPadItem>.from(ev.soundPads!);
          _notifyTopics(const [StosupTopic.onAirDeck]);
        }
      case AppEventKind.creditsRollUpdated:
        if (ev.creditsRoll != null) {
          creditsRoll = ev.creditsRoll!;
          _notifyTopics(const [StosupTopic.stagePlay]);
        }
      case AppEventKind.setlistUpdated:
        if (ev.setlist != null) {
          setlist = ev.setlist!;
          _notifyTopics(const [StosupTopic.stagePlay, StosupTopic.shell]);
        }
      case AppEventKind.stageArcadeUpdated:
        if (ev.stageArcade != null) {
          stageArcade = ev.stageArcade!;
          _notifyTopics(const [StosupTopic.stagePlay]);
        }
      case AppEventKind.readCommentsUpdated:
        if (ev.readCommentIds != null) {
          readCommentIds = Set<String>.from(ev.readCommentIds!);
          _notifyTopics(const [StosupTopic.comments]);
        }
      case AppEventKind.activeConnectionsUpdated:
        if (ev.activeConnections != null) {
          activeConnections =
              List<ActiveStreamConnection>.from(ev.activeConnections!);
          _notifyTopics(const [StosupTopic.shell, StosupTopic.comments]);
        }
      case AppEventKind.systemNotice:
        if (ev.noticeMessage != null) {
          onNotice?.call(ev.noticeLevel ?? 'info', ev.noticeMessage!);
        }
    }
  }

  void _scheduleUsersRefresh() {
    // ユーザーリスト／抽選画面を非表示中は FFI 全件取得を保留し、画面を開いた瞬間に同期する
    if (!_usersViewActive) {
      _usersDirty = true;
      return;
    }
    // スロットル: 待機中のタイマーがあれば追加予約しない。
    // （以前の「再予約で延長するデバウンス」では、400ms 未満の間隔でコメントが続く間は一度も更新されなかった）
    if (_usersRefreshDebounce?.isActive ?? false) return;
    _usersRefreshDebounce = Timer(const Duration(milliseconds: 400), () {
      unawaited(_syncUsers(forceFull: false));
    });
  }

  Future<void> _checkStartupReleaseNotes() async {
    try {
      final notes = await api.getStartupReleaseNotes();
      if (notes.shouldShowOnStartup) {
        pendingStartupReleaseNotes = notes;
        notifyListeners();
      }
    } catch (_) {}
  }

  Future<void> dismissStartupReleaseNotes() async {
    pendingStartupReleaseNotes = null;
    notifyListeners();
    try {
      await api.markReleaseNotesSeen();
    } catch (_) {}
  }

  Future<ReleaseNotesInfo> fetchCurrentReleaseNotes() async {
    return api.getCurrentReleaseNotes();
  }

  // ==================== 配信接続・コメント ====================

  /// 入力されたリンク・IDから接続先を自動判別する（判別不能なら null）
  ConnectionMode? detectModeFor(String input) => detectConnectionMode(
        input,
        hasTwitCastingToken: twitCastingAuthStatus.hasAccessToken,
      );

  static const _undetectableNotice =
      '接続先を判別できませんでした。YouTube・Twitch・ニコニコ生放送・ツイキャスの配信ページのリンクを貼り付けてください';

  /// リンクを見て接続先を自動選択して接続する
  Future<void> connectAuto(String input) async {
    final trimmed = input.trim();
    if (trimmed.isEmpty) {
      onNotice?.call('warning', '配信ページのリンクを入力してください');
      return;
    }
    final mode = detectModeFor(trimmed);
    if (mode == null) {
      onNotice?.call('warning', _undetectableNotice);
      return;
    }
    return connectYouTube(normalizeConnectionInput(trimmed), mode);
  }

  /// リンクを見て接続先を自動選択して同時接続に追加する
  Future<void> addStreamConnectionAuto(String input) async {
    final trimmed = input.trim();
    if (trimmed.isEmpty) {
      onNotice?.call('warning', '追加接続する配信ページのリンクを入力してください');
      return;
    }
    final mode = detectModeFor(trimmed);
    if (mode == null) {
      onNotice?.call('warning', _undetectableNotice);
      return;
    }
    return addStreamConnection(normalizeConnectionInput(trimmed), mode);
  }

  Future<void> connectYouTube(String urlOrId, ConnectionMode mode) async {
    final trimmed = urlOrId.trim();
    final lower = trimmed.toLowerCase();
    if (mode == ConnectionMode.twitchIrc || lower.contains('twitch.tv/')) {
      return connectTwitch(trimmed);
    }
    if (mode == ConnectionMode.niconicoLive ||
        lower.contains('live.nicovideo.jp/') ||
        lower.contains('live2.nicovideo.jp/') ||
        lower.contains('nico.ms/lv') ||
        RegExp(r'^lv[0-9]{1,18}$').hasMatch(lower)) {
      return connectNiconico(trimmed);
    }
    if (mode == ConnectionMode.twitCastingPublic ||
        mode == ConnectionMode.twitCastingApi ||
        lower.contains('twitcasting.tv/')) {
      final tcMode = mode == ConnectionMode.twitCastingApi
          ? ConnectionMode.twitCastingApi
          : (mode == ConnectionMode.twitCastingPublic
              ? ConnectionMode.twitCastingPublic
              : (twitCastingAuthStatus.hasAccessToken
                  ? ConnectionMode.twitCastingApi
                  : ConnectionMode.twitCastingPublic));
      return connectTwitCasting(trimmed, tcMode);
    }
    isConnecting = true;
    notifyListeners();
    try {
      connectionState = await api.connectYoutube(
        urlOrVideoId: trimmed,
        mode: mode,
      );
      users = await api.listUsers();
      _usersEpoch++;
      onNotice?.call('success', 'YouTube Live に接続しました: ${connectionState.streamTitle}');
    } catch (e) {
      onNotice?.call('error', e.toString());
    } finally {
      isConnecting = false;
      notifyListeners();
    }
  }

  Future<void> connectTwitch(String channelOrUrl) async {
    isConnecting = true;
    notifyListeners();
    try {
      connectionState = await api.connectTwitch(channelOrUrl: channelOrUrl);
      users = await api.listUsers();
      _usersEpoch++;
      onNotice?.call('success', 'Twitch チャットに接続しました: ${connectionState.streamTitle}');
    } catch (e) {
      onNotice?.call('error', e.toString());
    } finally {
      isConnecting = false;
      notifyListeners();
    }
  }

  Future<void> connectNiconico(String urlOrLiveId) async {
    isConnecting = true;
    notifyListeners();
    try {
      connectionState = await api.connectNiconico(urlOrLiveId: urlOrLiveId);
      users = await api.listUsers();
      _usersEpoch++;
      onNotice?.call('success', 'ニコニコ生放送に接続しました: ${connectionState.streamTitle}');
    } catch (e) {
      onNotice?.call('error', e.toString());
    } finally {
      isConnecting = false;
      notifyListeners();
    }
  }

  Future<void> connectTwitCasting(
    String urlOrUserId,
    ConnectionMode mode,
  ) async {
    isConnecting = true;
    notifyListeners();
    try {
      connectionState = await api.connectTwitcasting(
        urlOrUserId: urlOrUserId,
        mode: mode,
      );
      users = await api.listUsers();
      _usersEpoch++;
      onNotice?.call('success', 'ツイキャスに接続しました: ${connectionState.streamTitle}');
    } catch (e) {
      onNotice?.call('error', e.toString());
    } finally {
      isConnecting = false;
      notifyListeners();
    }
  }

  /// 自分のチャンネルを保存する（空欄のサイトは未登録）。成功したら true
  Future<bool> saveOwnChannelConfig({
    required String youtube,
    required String twitch,
    required String niconico,
    required String twitcasting,
  }) async {
    try {
      ownChannelConfig = await api.saveOwnChannelConfig(
        youtube: youtube,
        twitch: twitch,
        niconico: niconico,
        twitcasting: twitcasting,
      );
      _notifyTopics(const [StosupTopic.settings, StosupTopic.shell]);
      onNotice?.call(
        'success',
        '自分のチャンネルを保存しました（次に接続する配信から反映されます）',
      );
      return true;
    } catch (e) {
      onNotice?.call('error', e.toString());
      return false;
    }
  }

  /// 初回起動時の「自分のチャンネル」案内をスキップする
  Future<void> skipOwnChannelSetup() async {
    ownChannelConfig = OwnChannelConfig(
      youtubeInput: ownChannelConfig.youtubeInput,
      youtubeChannelId: ownChannelConfig.youtubeChannelId,
      twitchLogin: ownChannelConfig.twitchLogin,
      niconicoId: ownChannelConfig.niconicoId,
      twitcastingUserId: ownChannelConfig.twitcastingUserId,
      setupPrompted: true,
    );
    _notifyTopics(const [StosupTopic.shell]);
    try {
      ownChannelConfig = await api.skipOwnChannelSetup();
    } catch (_) {}
  }

  Future<void> saveTwitCastingAccessToken(String? token) async {
    try {
      twitCastingAuthStatus =
          await api.saveTwitcastingAccessToken(accessToken: token);
      _notifyTopics(const [StosupTopic.settings]);
      onNotice?.call(
        'success',
        twitCastingAuthStatus.hasAccessToken
            ? 'ツイキャス公式 API v2 アクセストークンを暗号化保存しました'
            : 'ツイキャス公式 API v2 アクセストークンを削除しました',
      );
    } catch (e) {
      onNotice?.call('error', e.toString());
    }
  }

  Future<void> addStreamConnection(String urlOrId, ConnectionMode mode) async {
    final trimmed = urlOrId.trim();
    if (trimmed.isEmpty) {
      onNotice?.call('warning', '追加接続する配信URL・ID・チャンネル名を入力してください');
      return;
    }
    isConnecting = true;
    notifyListeners();
    try {
      activeConnections = await api.addStreamConnection(
        urlOrId: trimmed,
        mode: mode,
      );
      connectionState = await api.getConnectionState();
      users = await api.listUsers();
      _usersEpoch++;
      onNotice?.call(
        'success',
        '同時接続を追加しました（現在 ${activeConnections.length} 配信を統合中）',
      );
    } catch (e) {
      onNotice?.call('error', e.toString());
    } finally {
      isConnecting = false;
      notifyListeners();
    }
  }

  Future<void> disconnectStreamById(String connectionId) async {
    try {
      activeConnections =
          await api.disconnectStreamById(connectionId: connectionId);
      connectionState = await api.getConnectionState();
      _notifyTopics(const [StosupTopic.shell, StosupTopic.comments]);
      onNotice?.call(
        'info',
        activeConnections.isEmpty
            ? 'すべての配信から切断しました'
            : '選択した配信を切断しました（残り ${activeConnections.length} 配信）',
      );
    } catch (e) {
      onNotice?.call('error', e.toString());
    }
  }

  Future<void> connectDemo({
    String sessionName = '',
    bool autoGenerate = true,
  }) async {
    isConnecting = true;
    notifyListeners();
    try {
      connectionState = await api.connectDemo(
        sessionName: sessionName,
        autoGenerate: autoGenerate,
      );
      users = await api.listUsers();
      _usersEpoch++;
      onNotice?.call('success', 'デモ配信モードを開始しました');
    } catch (e) {
      onNotice?.call('error', e.toString());
    } finally {
      isConnecting = false;
      notifyListeners();
    }
  }

  Future<void> disconnect() async {
    try {
      await api.disconnectStream();
      onNotice?.call('info', '配信から切断しました');
    } catch (e) {
      onNotice?.call('error', e.toString());
    }
  }

  Future<void> clearComments() async {
    try {
      await api.clearRecentComments();
      if (_isDisposed) return;
      _commentNotifyTimer?.cancel();
      _commentNotifyTimer = null;
      comments = [];
      _notifyTopics(const [StosupTopic.comments]);
    } catch (e) {
      onNotice?.call('error', e.toString());
    }
  }

  Future<void> sendDemoComment(
      String userId, String userName, String message) async {
    try {
      await api.sendDemoComment(
        userId: userId,
        userName: userName,
        message: message,
      );
    } catch (e) {
      onNotice?.call('error', e.toString());
    }
  }

  Future<void> postChat(String text) async {
    try {
      final res = await api.postChatMessage(text: text);
      onNotice?.call('success', res);
    } catch (e) {
      onNotice?.call('error', e.toString());
    }
  }

  // ==================== ワード反応ルール ====================

  Future<void> saveHighlightRule(HighlightRule rule) async {
    try {
      highlightRules = await api.saveHighlightRule(rule: rule);
      notifyListeners();
      onNotice?.call('success', 'ハイライトサインのルールを保存しました');
    } catch (e) {
      onNotice?.call('error', e.toString());
    }
  }

  Future<void> deleteHighlightRule(String id) async {
    try {
      highlightRules = await api.deleteHighlightRule(id: id);
      notifyListeners();
    } catch (e) {
      onNotice?.call('error', e.toString());
    }
  }

  // ==================== ワードカウンター ====================

  Future<void> saveWordCounter(WordCounterConfig counter) async {
    try {
      wordCounters = await api.saveWordCounter(counter: counter);
      notifyListeners();
      onNotice?.call('success', 'コールカウンターを保存しました');
    } catch (e) {
      onNotice?.call('error', e.toString());
    }
  }

  Future<void> deleteWordCounter(String id) async {
    try {
      wordCounters = await api.deleteWordCounter(id: id);
      notifyListeners();
    } catch (e) {
      onNotice?.call('error', e.toString());
    }
  }

  Future<void> resetWordCounter(String id) async {
    try {
      wordCounters = await api.resetWordCounter(id: id);
      notifyListeners();
      onNotice?.call('info', 'カウンターをリセットしました');
    } catch (e) {
      onNotice?.call('error', e.toString());
    }
  }

  Future<void> adjustWordCounter(String id, int delta) async {
    try {
      wordCounters = await api.adjustWordCounter(id: id, delta: delta);
      notifyListeners();
    } catch (e) {
      onNotice?.call('error', e.toString());
    }
  }

  // ==================== ユーザー & BAN ====================

  Future<void> setUserBan(
    String userId,
    PlatformKind platform,
    bool banned,
    String reason,
  ) async {
    try {
      users = await api.setUserBan(
        userId: userId,
        platform: platform,
        banned: banned,
        reason: reason,
      );
      _usersEpoch++;
      notifyListeners();
      onNotice?.call(
        banned ? 'warning' : 'info',
        banned ? 'ユーザーをアプリ内BANしました（抽選・カウント対象外）' : 'ユーザーのBANを解除しました',
      );
    } catch (e) {
      onNotice?.call('error', e.toString());
    }
  }

  Future<void> setUserMemo(
      String userId, PlatformKind platform, String memo) async {
    try {
      users = await api.setUserMemo(
        userId: userId,
        platform: platform,
        memo: memo,
      );
      _usersEpoch++;
      notifyListeners();
    } catch (e) {
      onNotice?.call('error', e.toString());
    }
  }

  Future<void> deleteUser(
    String userId,
    PlatformKind platform, {
    String? displayName,
  }) async {
    try {
      users = await api.deleteUser(userId: userId, platform: platform);
      _usersEpoch++;
      userLotteryWonIds = await api.getUserLotteryWonIds();
      _lotteryWonEpoch++;
      firstTimeState = await api.getFirstTimeState();
      notifyListeners();
      onNotice?.call(
        'info',
        displayName != null
            ? '「$displayName」をリスナー名簿から削除しました'
            : 'リスナー名簿から削除しました',
      );
    } catch (e) {
      onNotice?.call('error', e.toString());
    }
  }

  Future<void> resetUsers({required bool keepBanned}) async {
    try {
      users = await api.resetUsers(keepBanned: keepBanned);
      _usersEpoch++;
      userLotteryWonIds = await api.getUserLotteryWonIds();
      _lotteryWonEpoch++;
      firstTimeState = await api.getFirstTimeState();
      notifyListeners();
      onNotice?.call(
        'warning',
        keepBanned
            ? 'リスナー名簿を一括リセットしました（BAN済みユーザーは維持）'
            : 'BAN済みユーザーを含め、リスナー名簿をすべてリセットしました',
      );
    } catch (e) {
      onNotice?.call('error', e.toString());
    }
  }

  // ==================== ユーザー抽選 ====================

  Future<LotteryResult?> drawUserLottery(UserLotteryRequest req) async {
    try {
      final res = await api.drawUserLottery(req: req);
      lastUserLotteryResult = res;
      userLotteryWonIds = await api.getUserLotteryWonIds();
      _lotteryWonEpoch++;
      notifyListeners();
      return res;
    } catch (e) {
      onNotice?.call('error', e.toString());
      return null;
    }
  }

  Future<void> resetUserLotteryWinners() async {
    await api.resetUserLotteryWinners();
    userLotteryWonIds = [];
    _lotteryWonEpoch++;
    notifyListeners();
    onNotice?.call('info', 'ユーザー抽選の既当選リストをリセットしました');
  }

  Future<void> clearOverlayLottery() async {
    await api.clearOverlayLottery();
    onNotice?.call('info', 'OBS ドローボックスの表示をクリアしました');
  }

  // ==================== コメント抽選 ====================

  Future<void> startCommentLottery(CommentLotteryConfig config) async {
    try {
      commentLottery = await api.startCommentLottery(config: config);
      notifyListeners();
      onNotice?.call(
        'success',
        commentLottery.lastPostStatus ?? 'コメント抽選の受付を開始しました',
      );
    } catch (e) {
      onNotice?.call('error', e.toString());
    }
  }

  Future<void> stopCommentLottery() async {
    try {
      commentLottery = await api.stopCommentLottery();
      notifyListeners();
      onNotice?.call(
        'info',
        commentLottery.lastPostStatus ?? 'コメント抽選の受付を終了しました',
      );
    } catch (e) {
      onNotice?.call('error', e.toString());
    }
  }

  Future<LotteryResult?> drawCommentLottery() async {
    try {
      final res = await api.drawCommentLottery();
      commentLottery = await api.getCommentLotteryState();
      notifyListeners();
      return res;
    } catch (e) {
      onNotice?.call('error', e.toString());
      return null;
    }
  }

  Future<void> resetCommentLottery({required bool clearWinnersOnly}) async {
    try {
      commentLottery =
          await api.resetCommentLottery(clearWinnersOnly: clearWinnersOnly);
      notifyListeners();
      onNotice?.call(
        'info',
        clearWinnersOnly ? '既当選リストをリセットしました' : 'コメント抽選をリセットしました',
      );
    } catch (e) {
      onNotice?.call('error', e.toString());
    }
  }

  // ==================== 各機能の有効/無効（ON/OFF） ====================

  Future<void> updateFeatureFlags(
    FeatureFlags next, {
    String? noticeMessage,
  }) async {
    try {
      final prevObsEnabled = featureFlags.obsOverlayEnabled;
      final prevIncludePre = featureFlags.includePrereleaseUpdates;
      final prevPort = overlayConfig.port;
      featureFlags = await api.saveFeatureFlags(flags: next);
      // OBS サーバー起動/停止が絡む場合のみポート・LAN 状態を再同期（通常トグル時の ipconfig 起動を回避）
      if (featureFlags.obsOverlayEnabled != prevObsEnabled) {
        overlayConfig = await api.getOverlayConfig();
        remoteAccessStatus = await api.getRemoteAccessStatus();
        _remoteEpoch++;
      } else if (overlayConfig.port != prevPort) {
        remoteAccessStatus = await api.getRemoteAccessStatus();
        _remoteEpoch++;
      }
      // 先行版（pre）の更新アナウンス設定を OFF にしたら表示中の pre アナウンスを即座に消去
      if (!featureFlags.includePrereleaseUpdates &&
          availableUpdate?.isPrerelease == true) {
        availableUpdate = null;
      }
      notifyListeners();
      if (noticeMessage != null) {
        onNotice?.call('info', noticeMessage);
      }
      // OFF → ON に切り替えた際はバックグラウンドで最新状態を再確認
      if (!prevIncludePre && featureFlags.includePrereleaseUpdates) {
        unawaited(checkUpdates(silent: true));
      }
    } catch (e) {
      onNotice?.call('error', e.toString());
    }
  }

  Future<void> setFeatureEnabled({
    bool? commentDisplay,
    bool? wordHighlight,
    bool? wordCounter,
    bool? userLottery,
    bool? commentLottery,
    bool? userTracking,
    bool? userMemoDisplay,
    bool? firstTimeCounter,
    bool? superchat,
    bool? poll,
    bool? pickup,
    bool? queue,
    bool? mediaReaction,
    bool? ngWordFilter,
    bool? obsOverlay,
    bool? autoUpdateCheck,
    bool? includePrereleaseUpdates,
    String? featureLabel,
  }) async {
    final next = FeatureFlags(
      commentDisplayEnabled:
          commentDisplay ?? featureFlags.commentDisplayEnabled,
      wordHighlightEnabled: wordHighlight ?? featureFlags.wordHighlightEnabled,
      wordCounterEnabled: wordCounter ?? featureFlags.wordCounterEnabled,
      userLotteryEnabled: userLottery ?? featureFlags.userLotteryEnabled,
      commentLotteryEnabled:
          commentLottery ?? featureFlags.commentLotteryEnabled,
      userTrackingEnabled: userTracking ?? featureFlags.userTrackingEnabled,
      userMemoDisplayEnabled:
          userMemoDisplay ?? featureFlags.userMemoDisplayEnabled,
      firstTimeCounterEnabled:
          firstTimeCounter ?? featureFlags.firstTimeCounterEnabled,
      superchatEnabled: superchat ?? featureFlags.superchatEnabled,
      pollEnabled: poll ?? featureFlags.pollEnabled,
      pickupEnabled: pickup ?? featureFlags.pickupEnabled,
      queueEnabled: queue ?? featureFlags.queueEnabled,
      mediaReactionEnabled:
          mediaReaction ?? featureFlags.mediaReactionEnabled,
      ngWordFilterEnabled: ngWordFilter ?? featureFlags.ngWordFilterEnabled,
      obsOverlayEnabled: obsOverlay ?? featureFlags.obsOverlayEnabled,
      autoUpdateCheckEnabled:
          autoUpdateCheck ?? featureFlags.autoUpdateCheckEnabled,
      includePrereleaseUpdates:
          includePrereleaseUpdates ?? featureFlags.includePrereleaseUpdates,
    );
    final switchedValue = commentDisplay ??
        wordHighlight ??
        wordCounter ??
        userLottery ??
        commentLottery ??
        userTracking ??
        userMemoDisplay ??
        firstTimeCounter ??
        superchat ??
        poll ??
        pickup ??
        queue ??
        mediaReaction ??
        ngWordFilter ??
        obsOverlay ??
        autoUpdateCheck ??
        includePrereleaseUpdates;
    final msg = (featureLabel != null && switchedValue != null)
        ? '「$featureLabel」を ${switchedValue ? "オン" : "オフ"} にしました'
        : null;
    await updateFeatureFlags(next, noticeMessage: msg);
  }

  Future<void> setAllFeaturesEnabled(bool enabled) async {
    final next = FeatureFlags(
      commentDisplayEnabled: enabled,
      wordHighlightEnabled: enabled,
      wordCounterEnabled: enabled,
      userLotteryEnabled: enabled,
      commentLotteryEnabled: enabled,
      userTrackingEnabled: enabled,
      userMemoDisplayEnabled: enabled,
      firstTimeCounterEnabled: enabled,
      superchatEnabled: enabled,
      pollEnabled: enabled,
      pickupEnabled: enabled,
      queueEnabled: enabled,
      mediaReactionEnabled: enabled,
      ngWordFilterEnabled: enabled,
      obsOverlayEnabled: enabled,
      autoUpdateCheckEnabled: enabled,
      // 先行版（pre）の更新アナウンスは既定 OFF のオプトイン設定のため一括 ON/OFF で変更しない
      includePrereleaseUpdates: featureFlags.includePrereleaseUpdates,
    );
    await updateFeatureFlags(
      next,
      noticeMessage: enabled ? 'すべての機能をオンにしました' : 'すべての機能をオフにしました',
    );
  }

  // ==================== スーパーチャット / メンバーシップ ====================

  Future<void> setMonetizationChecked(String id, bool checked) async {
    try {
      monetizationItems =
          await api.setMonetizationChecked(id: id, checked: checked);
      notifyListeners();
    } catch (e) {
      onNotice?.call('error', e.toString());
    }
  }

  Future<void> markAllMonetizationChecked() async {
    try {
      monetizationItems = await api.markAllMonetizationChecked();
      notifyListeners();
      onNotice?.call('success', 'すべての未読スパチャ・メンバーをお礼済みにしました');
    } catch (e) {
      onNotice?.call('error', e.toString());
    }
  }

  Future<void> deleteMonetizationEvent(String id) async {
    try {
      monetizationItems = await api.deleteMonetizationEvent(id: id);
      notifyListeners();
    } catch (e) {
      onNotice?.call('error', e.toString());
    }
  }

  Future<void> clearMonetizationEvents({required bool checkedOnly}) async {
    try {
      monetizationItems =
          await api.clearMonetizationEvents(checkedOnly: checkedOnly);
      notifyListeners();
      onNotice?.call(
        'info',
        checkedOnly ? 'お礼済みの履歴をクリアしました' : 'スパチャ・メンバー履歴をすべてクリアしました',
      );
    } catch (e) {
      onNotice?.call('error', e.toString());
    }
  }

  Future<void> sendDemoMonetization(
    MonetizationEventKind kind,
    String userName,
    String amountDisplay,
    String message,
  ) async {
    try {
      monetizationItems = await api.sendDemoMonetization(
        kind: kind,
        userName: userName,
        amountDisplay: amountDisplay,
        message: message,
      );
      notifyListeners();
      onNotice?.call('success', 'テスト支援イベントを送信しました');
    } catch (e) {
      onNotice?.call('error', e.toString());
    }
  }

  // ==================== リアルタイム投票 / アンケート ====================

  Future<void> savePollConfig(PollConfig config) async {
    try {
      pollState = await api.savePollConfig(config: config);
      notifyListeners();
      onNotice?.call('success', '投票設定を保存しました');
    } catch (e) {
      onNotice?.call('error', e.toString());
    }
  }

  Future<void> startPoll(PollConfig config) async {
    try {
      pollState = await api.startPoll(config: config);
      notifyListeners();
      onNotice?.call('success', 'ライブアンケートの受付を開始しました');
    } catch (e) {
      onNotice?.call('error', e.toString());
    }
  }

  Future<void> stopPoll() async {
    try {
      pollState = await api.stopPoll();
      notifyListeners();
      onNotice?.call('info', '投票の受付を締め切りました');
    } catch (e) {
      onNotice?.call('error', e.toString());
    }
  }

  Future<void> resetPoll() async {
    try {
      pollState = await api.resetPoll();
      notifyListeners();
      onNotice?.call('info', '投票の集計をリセットしました');
    } catch (e) {
      onNotice?.call('error', e.toString());
    }
  }

  Future<void> clearOverlayPoll() async {
    try {
      await api.clearOverlayPoll();
      onNotice?.call('info', 'OBS ライブアンケートの表示をクリアしました');
    } catch (e) {
      onNotice?.call('error', e.toString());
    }
  }

  // ==================== コメントピックアップ（ピン留め表示） ====================

  Future<void> togglePickComment(CommentItem comment) async {
    if (pickedComment.comment?.id == comment.id) {
      await clearPickedComment();
      return;
    }
    try {
      pickedComment = await api.pickComment(comment: comment);
      notifyListeners();
      onNotice?.call('success', '${comment.userName} さんのコメントをスポットテロップに表示しました');
    } catch (e) {
      onNotice?.call('error', e.toString());
    }
  }

  Future<void> clearPickedComment() async {
    try {
      pickedComment = await api.clearPickedComment();
      notifyListeners();
      onNotice?.call('info', 'スポットテロップ表示を解除しました');
    } catch (e) {
      onNotice?.call('error', e.toString());
    }
  }

  // ==================== 参加型キュー（順番待ちリスト） ====================

  Future<void> saveQueueConfig(QueueConfig config) async {
    try {
      queueState = await api.saveQueueConfig(config: config);
      notifyListeners();
    } catch (e) {
      onNotice?.call('error', e.toString());
    }
  }

  Future<void> queueAddManual(String userName, String note) async {
    try {
      queueState = await api.queueAddManual(userName: userName, note: note);
      notifyListeners();
      onNotice?.call('success', '待機列へ手動追加しました');
    } catch (e) {
      onNotice?.call('error', e.toString());
    }
  }

  Future<void> queueSetStatus(String userId, QueueEntryStatus status) async {
    try {
      queueState = await api.queueSetStatus(userId: userId, status: status);
      notifyListeners();
    } catch (e) {
      onNotice?.call('error', e.toString());
    }
  }

  Future<void> queuePromoteNext() async {
    try {
      queueState = await api.queuePromoteNext();
      notifyListeners();
      onNotice?.call('info', '空き枠へ待機ユーザーを繰り上げました');
    } catch (e) {
      onNotice?.call('error', e.toString());
    }
  }

  Future<void> queueRotateActive() async {
    try {
      queueState = await api.queueRotateActive();
      notifyListeners();
      onNotice?.call('success', '現在の参加者を交代し、次の待機者を繰り上げました');
    } catch (e) {
      onNotice?.call('error', e.toString());
    }
  }

  Future<void> queueMoveEntry(String userId, int delta) async {
    try {
      queueState = await api.queueMoveEntry(userId: userId, delta: delta);
      notifyListeners();
    } catch (e) {
      onNotice?.call('error', e.toString());
    }
  }

  Future<void> queueRemoveEntry(String userId) async {
    try {
      queueState = await api.queueRemoveEntry(userId: userId);
      notifyListeners();
    } catch (e) {
      onNotice?.call('error', e.toString());
    }
  }

  Future<void> queueReset({required bool resetPlayCounts}) async {
    try {
      queueState = await api.queueReset(resetPlayCounts: resetPlayCounts);
      notifyListeners();
      onNotice?.call('warning', 'エントリーレーンをリセットしました');
    } catch (e) {
      onNotice?.call('error', e.toString());
    }
  }

  // ==================== 特定ワード反応メディアアニメーション ====================

  Future<String?> pickMediaFileDialog() async {
    try {
      return await api.pickMediaFileDialog();
    } catch (e) {
      onNotice?.call('error', e.toString());
      return null;
    }
  }

  Future<String?> pickSoundFileDialog() async {
    try {
      return await api.pickSoundFileDialog();
    } catch (e) {
      onNotice?.call('error', e.toString());
      return null;
    }
  }

  Future<ImportedMediaFile?> importMediaFile(String sourcePath) async {
    try {
      final res = await api.importMediaFile(sourcePath: sourcePath);
      onNotice?.call('success', 'メディアをアプリ内へ保存しました: ${res.originalFileName}');
      return res;
    } catch (e) {
      onNotice?.call('error', e.toString());
      return null;
    }
  }

  Future<void> saveMediaReactionRule(MediaReactionRule rule) async {
    try {
      mediaReactionRules = await api.saveMediaReactionRule(rule: rule);
      notifyListeners();
      onNotice?.call('success', 'リアクションステージの演出ルールを保存しました');
    } catch (e) {
      onNotice?.call('error', e.toString());
    }
  }

  Future<void> deleteMediaReactionRule(String id) async {
    try {
      mediaReactionRules = await api.deleteMediaReactionRule(id: id);
      notifyListeners();
      onNotice?.call('info', 'アニメーションルールを削除しました');
    } catch (e) {
      onNotice?.call('error', e.toString());
    }
  }

  Future<void> saveMediaReactionConfig(MediaReactionConfig config) async {
    try {
      mediaReactionConfig = await api.saveMediaReactionConfig(config: config);
      notifyListeners();
      onNotice?.call('success', 'アニメーション再生方式・音量設定を保存しました');
    } catch (e) {
      onNotice?.call('error', e.toString());
    }
  }

  Future<void> testMediaReactionRule(String id) async {
    try {
      await api.testMediaReactionRule(id: id);
      onNotice?.call('info', 'OBS オーバーレイへテスト再生を送信しました');
    } catch (e) {
      onNotice?.call('error', e.toString());
    }
  }

  Future<void> clearOverlayMedia() async {
    try {
      await api.clearOverlayMedia();
      onNotice?.call('info', 'リアクションステージの演出をすべて停止しました');
    } catch (e) {
      onNotice?.call('error', e.toString());
    }
  }

  /// リアクションステージオーバーレイ (/overlay/media) の背景色のみを即時更新・全端末へ同期する
  Future<void> setMediaOverlayBgColor(String bgColor) async {
    await _enqueueOverlayConfigUpdate(
      (c) => OverlayConfig(
        port: c.port,
        commentFontSize: c.commentFontSize,
        commentMaxItems: c.commentMaxItems,
        showIcons: c.showIcons,
        showTimestamps: c.showTimestamps,
        defaultBubbleBg: c.defaultBubbleBg,
        defaultTextColor: c.defaultTextColor,
        commentsTheme: c.commentsTheme,
        lotteryTheme: c.lotteryTheme,
        counterTheme: c.counterTheme,
        firstTimeTheme: c.firstTimeTheme,
        superchatTheme: c.superchatTheme,
        pollTheme: c.pollTheme,
        pickupTheme: c.pickupTheme,
        queueTheme: c.queueTheme,
        mediaTheme: c.mediaTheme,
        commentsBgColor: c.commentsBgColor,
        lotteryBgColor: c.lotteryBgColor,
        counterBgColor: c.counterBgColor,
        firstTimeBgColor: c.firstTimeBgColor,
        superchatBgColor: c.superchatBgColor,
        pollBgColor: c.pollBgColor,
        pickupBgColor: c.pickupBgColor,
        queueBgColor: c.queueBgColor,
        mediaBgColor: bgColor,
        commentsFontFamily: c.commentsFontFamily,
        lotteryFontFamily: c.lotteryFontFamily,
        counterFontFamily: c.counterFontFamily,
        firstTimeFontFamily: c.firstTimeFontFamily,
        superchatFontFamily: c.superchatFontFamily,
        pollFontFamily: c.pollFontFamily,
        pickupFontFamily: c.pickupFontFamily,
        queueFontFamily: c.queueFontFamily,
        mediaFontFamily: c.mediaFontFamily,
        commentsCustomCss: c.commentsCustomCss,
        lotteryCustomCss: c.lotteryCustomCss,
        counterCustomCss: c.counterCustomCss,
        firstTimeCustomCss: c.firstTimeCustomCss,
        superchatCustomCss: c.superchatCustomCss,
        pollCustomCss: c.pollCustomCss,
        pickupCustomCss: c.pickupCustomCss,
        queueCustomCss: c.queueCustomCss,
        mediaCustomCss: c.mediaCustomCss,
        visualStyles: c.visualStyles,
        commentDisplayMode: c.commentDisplayMode,
        commentAvatarFrame: c.commentAvatarFrame,
        showPlatformBadges: c.showPlatformBadges,
      ),
      notice: bgColor == 'transparent'
          ? 'リアクションステージの背景色を透過に戻しました'
          : 'リアクションステージの背景色を $bgColor に変更しました',
    );
  }

  // ==================== 初見カウンター ====================

  Future<void> saveFirstTimeConfig(FirstTimeCounterConfig config) async {
    try {
      firstTimeState = await api.saveFirstTimeConfig(config: config);
      notifyListeners();
      onNotice?.call('success', 'ウェルカムカウンター設定を保存しました');
    } catch (e) {
      onNotice?.call('error', e.toString());
    }
  }

  Future<void> resetFirstTimeSessionCount() async {
    try {
      firstTimeState = await api.resetFirstTimeSessionCount();
      notifyListeners();
      onNotice?.call('info', '配信の初見カウントを 0 にリセットしました（過去検知履歴は維持）');
    } catch (e) {
      onNotice?.call('error', e.toString());
    }
  }

  Future<void> resetFirstTimeAllHistory() async {
    try {
      firstTimeState = await api.resetFirstTimeAllHistory();
      notifyListeners();
      onNotice?.call('warning', '全ユーザーの初見検知履歴をリセットしました');
    } catch (e) {
      onNotice?.call('error', e.toString());
    }
  }

  Future<void> adjustFirstTimeCount(int delta) async {
    try {
      firstTimeState = await api.adjustFirstTimeCount(delta: delta);
      notifyListeners();
    } catch (e) {
      onNotice?.call('error', e.toString());
    }
  }

  // ==================== 外観テーマ（ライト / ダーク / システム） ====================

  Future<void> setThemeMode(AppThemeMode mode) async {
    try {
      themeMode = await api.saveThemeMode(mode: mode);
      notifyListeners();
    } catch (e) {
      onNotice?.call('error', e.toString());
    }
  }

  // ==================== OBS オーバーレイ ====================

  String get overlayBaseUrl => 'http://127.0.0.1:${overlayConfig.port}';

  /// テスト差し替え用の保存実行フック（本番は Rust FFI を呼び出す）
  @visibleForTesting
  Future<OverlayConfig> performSaveOverlayConfig(OverlayConfig config) =>
      api.saveOverlayConfig(config: config);

  /// オーバーレイ設定の保存要求を直列化し、実行中に届いた連続更新は最新の 1 件へ安全に合流する
  Future<void> _enqueueOverlayConfigUpdate(
    OverlayConfig Function(OverlayConfig current) updater, {
    String? notice,
  }) async {
    _pendingOverlayUpdate = updater;
    _pendingOverlayNotice = notice;

    if (_isSavingOverlayConfig) {
      _overlaySaveCoalescedCount++;
      await _overlaySaveDrainCompleter?.future;
      return;
    }

    _isSavingOverlayConfig = true;
    final drainCompleter = Completer<void>();
    _overlaySaveDrainCompleter = drainCompleter;
    var portChangedAny = false;
    String? lastSuccessNotice;

    try {
      while (_pendingOverlayUpdate != null && !_isDisposed) {
        final nextUpdater = _pendingOverlayUpdate!;
        final nextNotice = _pendingOverlayNotice;
        _pendingOverlayUpdate = null;
        _pendingOverlayNotice = null;

        final target = nextUpdater(overlayConfig);
        final prevPort = overlayConfig.port;
        final myEpoch = ++_overlaySaveEpoch;

        try {
          final saved = await performSaveOverlayConfig(target);
          if (_isDisposed) return;
          if (myEpoch == _overlaySaveEpoch) {
            overlayConfig = saved;
          }
          if (saved.port != prevPort) {
            portChangedAny = true;
          }
          lastSuccessNotice = nextNotice;
          _notifyTopics(_overlayConfigTopics);
        } catch (e) {
          if (_isDisposed) return;
          _overlaySaveErrorCount++;
          lastSuccessNotice = null;
          onNotice?.call('error', e.toString());
        }
      }

      if (_isDisposed) return;

      // ポート番号が変わった時だけ LAN/QR 情報を再生成（デザイン・CSS 保存時の ipconfig 起動を回避）
      if (portChangedAny) {
        try {
          remoteAccessStatus = await api.getRemoteAccessStatus();
          if (_isDisposed) return;
          _remoteEpoch++;
          _notifyTopics(const [StosupTopic.shell, StosupTopic.settings]);
        } catch (_) {}
      }

      if (lastSuccessNotice != null) {
        onNotice?.call('success', lastSuccessNotice);
      }
    } finally {
      _isSavingOverlayConfig = false;
      _overlaySaveDrainCompleter = null;
      if (!drainCompleter.isCompleted) {
        drainCompleter.complete();
      }
    }
  }

  Future<void> saveOverlayConfig(OverlayConfig config) async {
    await _enqueueOverlayConfigUpdate(
      (_) => config,
      notice: 'オーバーレイスタジオ設定を保存しました',
    );
  }

  /// ライブ自動反映用のサイレント保存（成功スナックバーを出さず直列化・合流キュー経由で安全保存）
  Future<void> saveOverlayConfigSilent(OverlayConfig config) async {
    await _enqueueOverlayConfigUpdate(
      (_) => config,
      notice: null,
    );
  }

  // ==================== v0.6.2 UI 使い勝手・OBS接続数・診断レポート・スタイル共有 ====================

  void setActiveTabIndex(int index) {
    _activeTabIndex = index;
  }

  void navigateToTab(int tabIndex) {
    onRequestTabSwitch?.call(tabIndex);
  }

  void registerScreenShortcuts(
    int tabIndex, {
    VoidCallback? onSave,
    VoidCallback? onSearch,
    VoidCallback? onUndo,
    VoidCallback? onRedo,
  }) {
    if (onSave != null) _shortcutSaveHandlers[tabIndex] = onSave;
    if (onSearch != null) _shortcutSearchHandlers[tabIndex] = onSearch;
    if (onUndo != null) _shortcutUndoHandlers[tabIndex] = onUndo;
    if (onRedo != null) _shortcutRedoHandlers[tabIndex] = onRedo;
  }

  void unregisterScreenShortcuts(int tabIndex) {
    _shortcutSaveHandlers.remove(tabIndex);
    _shortcutSearchHandlers.remove(tabIndex);
    _shortcutUndoHandlers.remove(tabIndex);
    _shortcutRedoHandlers.remove(tabIndex);
  }

  void dispatchShortcutSave() => _shortcutSaveHandlers[_activeTabIndex]?.call();
  void dispatchShortcutSearch() =>
      _shortcutSearchHandlers[_activeTabIndex]?.call();
  void dispatchShortcutUndo() => _shortcutUndoHandlers[_activeTabIndex]?.call();
  void dispatchShortcutRedo() => _shortcutRedoHandlers[_activeTabIndex]?.call();

  void setOverlayHasUnsavedChanges(bool dirty) {
    if (overlayHasUnsavedChanges == dirty) return;
    overlayHasUnsavedChanges = dirty;
    _notifyTopics(const [StosupTopic.shell, StosupTopic.overlay]);
  }

  @visibleForTesting
  Future<UiPreferences> performSaveUiPreferences(UiPreferences prefs) =>
      api.saveUiPreferences(prefs: prefs);

  Future<void> updateUiPreferences({
    bool? rememberWindowBounds,
    bool? sidebarCollapsed,
    String? commentFontScale,
    bool? quickStartDismissed,
    bool? overlayLiveSync,
    String? notice,
  }) async {
    final next = UiPreferences(
      rememberWindowBounds:
          rememberWindowBounds ?? uiPreferences.rememberWindowBounds,
      sidebarCollapsed: sidebarCollapsed ?? uiPreferences.sidebarCollapsed,
      commentFontScale: commentFontScale ?? uiPreferences.commentFontScale,
      quickStartDismissed:
          quickStartDismissed ?? uiPreferences.quickStartDismissed,
      overlayLiveSync: overlayLiveSync ?? uiPreferences.overlayLiveSync,
    );
    uiPreferences = next;
    _notifyTopics(const [
      StosupTopic.shell,
      StosupTopic.comments,
      StosupTopic.overlay,
      StosupTopic.settings,
    ]);
    try {
      final saved = await performSaveUiPreferences(next);
      if (_isDisposed) return;
      uiPreferences = saved;
      _notifyTopics(const [
        StosupTopic.shell,
        StosupTopic.comments,
        StosupTopic.overlay,
        StosupTopic.settings,
      ]);
      if (notice != null) {
        onNotice?.call('info', notice);
      }
    } catch (_) {
      // テスト用非 FFI 環境などでも UI 操作が止まらないよう楽観更新を維持
      if (notice != null) {
        onNotice?.call('info', notice);
      }
    }
  }

  @visibleForTesting
  Future<OverlayClientStats> performGetOverlayClientStats() =>
      api.getOverlayClientStats();

  Future<OverlayClientStats> refreshOverlayClientStats() async {
    try {
      final next = await performGetOverlayClientStats();
      if (_isDisposed) return overlayClientStats;
      if (next != overlayClientStats) {
        overlayClientStats = next;
        _notifyTopics(const [StosupTopic.overlay, StosupTopic.shell]);
      }
      return overlayClientStats;
    } catch (_) {
      return overlayClientStats;
    }
  }

  /// 開発者専用診断レポートへ添付する Flutter 側クライアントメタ JSON（個人情報ゼロ）
  String buildClientDiagnosticMetaJson() {
    return jsonEncode({
      'active_tab_index': _activeTabIndex,
      'theme_mode': themeMode.name,
      'event_reconnect_total_count': _eventReconnectTotalCount,
      'overlay_save_coalesced_count': _overlaySaveCoalescedCount,
      'overlay_save_error_count': _overlaySaveErrorCount,
      'overlay_has_unsaved_changes': overlayHasUnsavedChanges,
      'comments_cached_count': comments.length,
      'users_cached_count': users.length,
      'system_fonts_count': systemFonts.length,
      'ui_preferences': {
        'remember_window_bounds': uiPreferences.rememberWindowBounds,
        'sidebar_collapsed': uiPreferences.sidebarCollapsed,
        'comment_font_scale': uiPreferences.commentFontScale,
        'quick_start_dismissed': uiPreferences.quickStartDismissed,
        'overlay_live_sync': uiPreferences.overlayLiveSync,
      },
    });
  }

  @visibleForTesting
  Future<String> performGenerateEncryptedDiagnosticReport(
    String clientMetaJson,
  ) =>
      api.generateEncryptedDiagnosticReport(clientMetaJson: clientMetaJson);

  Future<String?> generateEncryptedDiagnosticReport() async {
    try {
      return await performGenerateEncryptedDiagnosticReport(
        buildClientDiagnosticMetaJson(),
      );
    } catch (e) {
      onNotice?.call('error', '診断レポートの生成に失敗しました: $e');
      return null;
    }
  }

  @visibleForTesting
  Future<String?> performSaveDiagnosticReportWithDialog(String reportText) =>
      api.saveDiagnosticReportWithDialog(reportText: reportText);

  Future<bool> saveEncryptedDiagnosticReportToFile() async {
    final report = await generateEncryptedDiagnosticReport();
    if (report == null) return false;
    try {
      final saved = await performSaveDiagnosticReportWithDialog(report);
      if (saved != null) {
        onNotice?.call('success', '暗号化診断レポートを保存しました: $saved');
        return true;
      }
      return false;
    } catch (e) {
      onNotice?.call('error', '診断レポートの保存に失敗しました: $e');
      return false;
    }
  }

  @visibleForTesting
  Future<String?> performExportOverlayStyleJson(
    String defaultName,
    String jsonContent,
  ) =>
      api.exportOverlayStyleJsonWithDialog(
        defaultName: defaultName,
        jsonContent: jsonContent,
      );

  Future<String?> exportOverlayStyleJson({
    required String defaultName,
    required String jsonContent,
  }) async {
    try {
      final saved =
          await performExportOverlayStyleJson(defaultName, jsonContent);
      if (saved != null) {
        onNotice?.call('success', 'スタイル JSON を書き出しました: $saved');
      }
      return saved;
    } catch (e) {
      onNotice?.call('error', e.toString());
      return null;
    }
  }

  @visibleForTesting
  Future<String?> performImportOverlayStyleJson() =>
      api.importOverlayStyleJsonWithDialog();

  Future<String?> importOverlayStyleJson() async {
    try {
      return await performImportOverlayStyleJson();
    } catch (e) {
      onNotice?.call('error', e.toString());
      return null;
    }
  }

  // ==================== ローカルネットワーク接続・Web リモコン ====================

  Future<void> refreshRemoteAccessStatus() async {
    try {
      remoteAccessStatus = await api.getRemoteAccessStatus();
      _remoteEpoch++;
      notifyListeners();
    } catch (e) {
      onNotice?.call('error', e.toString());
    }
  }

  Future<void> saveRemoteAccessConfig(
    RemoteAccessConfig config, {
    String? notice,
  }) async {
    try {
      remoteAccessStatus = await api.saveRemoteAccessConfig(config: config);
      _remoteEpoch++;
      overlayConfig = await api.getOverlayConfig();
      notifyListeners();
      onNotice?.call(
        'success',
        notice ??
            (config.allowLanAccess
                ? 'ローカルネットワークからの接続を許可しました（${remoteAccessStatus.boundAddress}）'
                : 'ローカルネットワークからの接続を無効にしました（同一 PC のみ許可）'),
      );
    } catch (e) {
      onNotice?.call('error', e.toString());
    }
  }

  Future<void> regenerateRemotePin() async {
    try {
      remoteAccessStatus = await api.regenerateRemotePin();
      _remoteEpoch++;
      notifyListeners();
      onNotice?.call(
        'info',
        'アクセス PIN を再生成しました（新しい PIN: ${remoteAccessStatus.config.pinCode}）',
      );
    } catch (e) {
      onNotice?.call('error', e.toString());
    }
  }

  Future<void> refreshSystemFonts() async {
    try {
      systemFonts = await api.listSystemFonts();
      _fontsEpoch++;
      notifyListeners();
      onNotice?.call('info', 'システムフォント一覧を再読み込みしました（${systemFonts.length}種類）');
    } catch (e) {
      onNotice?.call('error', e.toString());
    }
  }

  Future<void> openUrl(String url) async {
    try {
      await api.openExternalUrl(url: url);
    } catch (e) {
      onNotice?.call('error', e.toString());
    }
  }

  // ==================== YouTube OAuth ====================

  Future<void> saveOAuthClient(String clientId, String clientSecret) async {
    try {
      oauthStatus = await api.saveYoutubeOauthClient(
        clientId: clientId,
        clientSecret: clientSecret,
      );
      notifyListeners();
      onNotice?.call('success', 'OAuth クライアント設定を保存しました');
    } catch (e) {
      onNotice?.call('error', e.toString());
    }
  }

  Future<void> startOAuthLogin() async {
    isOAuthInProgress = true;
    notifyListeners();
    try {
      oauthStatus = await api.startYoutubeOauthLogin();
      onNotice?.call(
        'success',
        'YouTube アカウント（${oauthStatus.accountName ?? "連携済み"}）と連携しました！',
      );
    } catch (e) {
      onNotice?.call('error', e.toString());
    } finally {
      isOAuthInProgress = false;
      notifyListeners();
    }
  }

  Future<void> disconnectOAuth() async {
    try {
      oauthStatus = await api.disconnectYoutubeOauth();
      notifyListeners();
      onNotice?.call('info', 'YouTube アカウント連携を解除しました');
    } catch (e) {
      onNotice?.call('error', e.toString());
    }
  }

  // ==================== 自動アップデート ====================

  Future<UpdateInfo?> checkUpdates({bool silent = false}) async {
    isCheckingUpdate = true;
    notifyListeners();
    try {
      final info = await api.checkForUpdates();
      if (info.hasUpdate) {
        availableUpdate = info;
      } else if (!silent) {
        availableUpdate = null;
        onNotice?.call(
            'success', '現在のバージョン (v${info.currentVersion}) は最新です');
      }
      return info;
    } catch (e) {
      if (!silent) {
        onNotice?.call('error', e.toString());
      }
      return null;
    } finally {
      isCheckingUpdate = false;
      notifyListeners();
    }
  }

  Stream<UpdateDownloadProgress> downloadUpdate(UpdateInfo info) {
    if (info.installerUrl == null || info.installerUrl!.trim().isEmpty) {
      return Stream.error(
        StateError('このリリースにはダウンロード可能なインストーラーが見つかりませんでした'),
      );
    }
    return api.downloadUpdateInstaller(
      installerUrl: info.installerUrl!,
      installerName: info.installerName ?? 'Stosup-x64.msi',
      checksumUrl: info.checksumUrl,
    );
  }

  Future<void> launchUpdateInstaller(String path, {bool silent = true}) async {
    await api.launchUpdateInstaller(installerPath: path, silent: silent);
  }

  // ==================== 接続履歴・チャンネル自動検出 ====================

  Future<void> refreshConnectionHistory() async {
    try {
      connectionHistory = await api.listConnectionHistory();
      if (!_isDisposed) {
        _notifyTopics(const [StosupTopic.comments]);
      }
    } catch (_) {}
  }

  Future<void> toggleConnectionHistoryFavorite(String id, bool favorite) async {
    try {
      connectionHistory = await api.toggleConnectionHistoryFavorite(
        id: id,
        favorite: favorite,
      );
      notifyListeners();
    } catch (e) {
      onNotice?.call('error', e.toString());
    }
  }

  Future<void> deleteConnectionHistory(String id) async {
    try {
      connectionHistory = await api.deleteConnectionHistory(id: id);
      notifyListeners();
    } catch (e) {
      onNotice?.call('error', e.toString());
    }
  }

  Future<void> saveSavedChannel(SavedChannelItem item) async {
    try {
      savedChannels = await api.saveSavedChannel(item: item);
      notifyListeners();
      onNotice?.call('success', '自動検出用チャンネル「${item.label}」を保存しました');
    } catch (e) {
      onNotice?.call('error', e.toString());
    }
  }

  Future<void> deleteSavedChannel(String id) async {
    try {
      savedChannels = await api.deleteSavedChannel(id: id);
      notifyListeners();
    } catch (e) {
      onNotice?.call('error', e.toString());
    }
  }

  // ==================== NG ワード防御 ====================

  Future<void> saveNgWordRule(NgWordRule rule) async {
    try {
      ngWordRules = await api.saveNgWordRule(rule: rule);
      notifyListeners();
      onNotice?.call('success', 'NG ワードルールを保存しました');
    } catch (e) {
      onNotice?.call('error', e.toString());
    }
  }

  Future<void> deleteNgWordRule(String id) async {
    try {
      ngWordRules = await api.deleteNgWordRule(id: id);
      notifyListeners();
      onNotice?.call('info', 'NG ワードルールを削除しました');
    } catch (e) {
      onNotice?.call('error', e.toString());
    }
  }

  // ==================== OBS WebSocket 連携 ====================

  Future<void> saveObsWsConfig(ObsWsConfig config) async {
    try {
      obsWsConfig = await api.saveObsWsConfig(config: config);
      notifyListeners();
      onNotice?.call('success', 'OBS WebSocket 連携設定を保存しました');
    } catch (e) {
      onNotice?.call('error', e.toString());
    }
  }

  Future<void> connectObsWs() async {
    try {
      obsWsStatus = await api.connectObsWs();
      notifyListeners();
      onNotice?.call('success', 'OBS WebSocket に接続しました (${obsWsStatus.obsVersion})');
    } catch (e) {
      onNotice?.call('error', e.toString());
    }
  }

  Future<void> disconnectObsWs() async {
    try {
      obsWsStatus = await api.disconnectObsWs();
      notifyListeners();
      onNotice?.call('info', 'OBS WebSocket から切断しました');
    } catch (e) {
      onNotice?.call('error', e.toString());
    }
  }

  Future<void> refreshObsScenes() async {
    try {
      await api.refreshObsScenes();
      onNotice?.call('info', 'OBS シーン・ソース一覧を更新しました');
    } catch (e) {
      onNotice?.call('error', e.toString());
    }
  }

  Future<void> testObsRule(String ruleId) async {
    try {
      await api.testObsRule(ruleId: ruleId);
      onNotice?.call('success', 'OBS 自動連動ルールをテスト実行しました');
    } catch (e) {
      onNotice?.call('error', e.toString());
    }
  }

  // ==================== グローバルホットキー / Stream Deck ====================

  Future<void> saveHotkeyBindings(List<HotkeyBinding> bindings) async {
    try {
      hotkeyBindings = await api.saveHotkeyBindings(bindings: bindings);
      notifyListeners();
      onNotice?.call('success', 'ホットキー・オートメーション設定を保存しました');
    } catch (e) {
      onNotice?.call('error', e.toString());
    }
  }

  Future<void> executeAutomationAction(
    AutomationActionKind action, {
    String targetId = '',
    String secondaryTarget = '',
  }) async {
    try {
      final msg = await api.executeAutomationAction(
        action: action,
        targetId: targetId,
        secondaryTarget: secondaryTarget,
      );
      onNotice?.call('success', msg);
    } catch (e) {
      onNotice?.call('error', e.toString());
    }
  }

  // ==================== 配信プロファイル切替 ====================

  Future<void> saveCurrentAsProfile({
    String? id,
    required String name,
    String description = '',
  }) async {
    try {
      streamProfiles = await api.saveCurrentAsProfile(
        id: id,
        name: name,
        description: description,
      );
      notifyListeners();
      onNotice?.call('success', '配信プロファイル「$name」を保存しました');
    } catch (e) {
      onNotice?.call('error', e.toString());
    }
  }

  Future<void> createTemplateProfile(String templateId, String name) async {
    try {
      streamProfiles = await api.createTemplateProfile(
        templateId: templateId,
        name: name,
      );
      notifyListeners();
      onNotice?.call('success', 'テンプレートプロファイル「$name」を作成しました');
    } catch (e) {
      onNotice?.call('error', e.toString());
    }
  }

  Future<void> applyStreamProfile(String id) async {
    try {
      streamProfiles = await api.applyStreamProfile(id: id);
      await refreshAll();
    } catch (e) {
      onNotice?.call('error', e.toString());
    }
  }

  Future<void> deleteStreamProfile(String id) async {
    try {
      streamProfiles = await api.deleteStreamProfile(id: id);
      notifyListeners();
      onNotice?.call('info', '配信プロファイルを削除しました');
    } catch (e) {
      onNotice?.call('error', e.toString());
    }
  }

  // ==================== バックアップ / 引っ越し (ZIP) ====================

  Future<BackupExportResult?> exportBackupWithDialog() async {
    try {
      final path = await api.pickBackupSavePath();
      if (path == null || path.isEmpty) return null;
      final res = await api.exportBackupZip(destPath: path);
      onNotice?.call(
        'success',
        'バックアップを書き出しました（素材 ${res.mediaFileCount} 件）: ${res.filePath}',
      );
      return res;
    } catch (e) {
      onNotice?.call('error', e.toString());
      return null;
    }
  }

  Future<BackupImportResult?> importBackupWithDialog() async {
    try {
      final path = await api.pickBackupOpenPath();
      if (path == null || path.isEmpty) return null;
      final res = await api.importBackupZip(zipPath: path);
      await refreshAll();
      onNotice?.call(
        'success',
        'バックアップから復元しました（素材 ${res.mediaFileCount} 件 / 退避ファイル保存済み）',
      );
      return res;
    } catch (e) {
      onNotice?.call('error', e.toString());
      return null;
    }
  }

  // ==================== オンエアレポート ====================

  Future<void> refreshStreamSessions() async {
    try {
      streamSessions = await api.listStreamSessions(limit: 50);
      notifyListeners();
    } catch (e) {
      onNotice?.call('error', e.toString());
    }
  }

  Future<OnAirReportDto?> loadOnAirReport(String sessionId) async {
    try {
      currentReport = await api.getOnAirReport(sessionId: sessionId);
      notifyListeners();
      return currentReport;
    } catch (e) {
      onNotice?.call('error', e.toString());
      return null;
    }
  }

  Future<void> deleteStreamSession(String sessionId) async {
    try {
      streamSessions = await api.deleteStreamSession(sessionId: sessionId);
      if (currentReport?.session.sessionId == sessionId) {
        currentReport = null;
      }
      notifyListeners();
      onNotice?.call('info', '配信セッション履歴を削除しました');
    } catch (e) {
      onNotice?.call('error', e.toString());
    }
  }

  Future<void> exportReportCsv(String sessionId) async {
    try {
      final saved = await api.exportReportCsvWithDialog(sessionId: sessionId);
      if (saved != null) {
        onNotice?.call('success', 'CSV レポートを書き出しました: $saved');
      }
    } catch (e) {
      onNotice?.call('error', e.toString());
    }
  }

  Future<void> exportReportJson(String sessionId) async {
    try {
      final saved = await api.exportReportJsonWithDialog(sessionId: sessionId);
      if (saved != null) {
        onNotice?.call('success', 'JSON レポートを書き出しました: $saved');
      }
    } catch (e) {
      onNotice?.call('error', e.toString());
    }
  }

  // ==================== オーバーレイテスト発火 ====================

  Future<void> sendOverlayTestEvent(String target) async {
    try {
      final msg = await api.sendOverlayTestEvent(target: target);
      onNotice?.call('info', msg);
    } catch (e) {
      onNotice?.call('error', e.toString());
    }
  }

  // ==================== 演出 MOD 管理 ====================

  Future<void> reloadMods({bool notifyUser = true}) async {
    try {
      installedMods = await api.reloadMods();
      _notifyTopics(const [
        StosupTopic.shell,
        StosupTopic.mods,
        StosupTopic.media,
        StosupTopic.overlay,
      ]);
      if (notifyUser) {
        onNotice?.call('info', 'MOD 一覧を再読み込みしました（${installedMods.length} 件）');
      }
    } catch (e) {
      onNotice?.call('error', e.toString());
    }
  }

  Future<InstalledMod?> pickAndImportMod() async {
    try {
      final path = await api.pickModArchiveDialog();
      if (path == null || path.trim().isEmpty) return null;
      return await importModArchive(path);
    } catch (e) {
      onNotice?.call('error', e.toString());
      return null;
    }
  }

  Future<InstalledMod?> importModArchive(String archivePath) async {
    try {
      final mod = await api.importModArchive(archivePath: archivePath);
      installedMods = await api.listInstalledMods();
      _notifyTopics(const [
        StosupTopic.shell,
        StosupTopic.mods,
        StosupTopic.media,
        StosupTopic.overlay,
      ]);
      onNotice?.call('success', 'MOD「${mod.name}」(v${mod.version}) を導入しました');
      return mod;
    } catch (e) {
      onNotice?.call('error', e.toString());
      return null;
    }
  }

  Future<void> setModEnabled(String modId, bool enabled) async {
    try {
      installedMods = await api.setModEnabled(modId: modId, enabled: enabled);
      _notifyTopics(const [
        StosupTopic.shell,
        StosupTopic.mods,
        StosupTopic.media,
        StosupTopic.overlay,
      ]);
      onNotice?.call(
        'info',
        'MOD「$modId」を ${enabled ? "オン" : "オフ"} にしました',
      );
    } catch (e) {
      onNotice?.call('error', e.toString());
    }
  }

  Future<void> uninstallMod(String modId, {String? modName}) async {
    try {
      installedMods = await api.uninstallMod(modId: modId);
      _notifyTopics(const [
        StosupTopic.shell,
        StosupTopic.mods,
        StosupTopic.media,
        StosupTopic.overlay,
      ]);
      onNotice?.call('info', 'MOD「${modName ?? modId}」を削除しました');
    } catch (e) {
      onNotice?.call('error', e.toString());
    }
  }

  Future<void> openModsFolder() async {
    try {
      await api.openModsFolder();
    } catch (e) {
      onNotice?.call('error', e.toString());
    }
  }

  Future<void> testModReactionEffect({
    required String modId,
    required String effectId,
    String paramsJson = '{}',
    bool previewOnly = true,
  }) async {
    try {
      await api.testModReactionEffect(
        modId: modId,
        effectId: effectId,
        paramsJson: paramsJson,
        previewOnly: previewOnly,
      );
      onNotice?.call(
        'info',
        previewOnly
            ? 'MOD 演出をプレビュー画面 (/overlay/preview/media) へテスト送信しました'
            : 'MOD 演出をリアクションステージへテスト送信しました',
      );
    } catch (e) {
      onNotice?.call('error', e.toString());
    }
  }

  Future<void> refreshModScriptLogs({int limit = 100}) async {
    try {
      modScriptLogs = await api.listModScriptLogs(limit: limit);
      _notifyTopics(const [StosupTopic.mods]);
    } catch (_) {}
  }

  Future<void> clearModScriptLogs() async {
    try {
      await api.clearModScriptLogs();
      modScriptLogs = [];
      _notifyTopics(const [StosupTopic.mods]);
      onNotice?.call('info', 'スクリプト実行ログをクリアしました');
    } catch (e) {
      onNotice?.call('error', e.toString());
    }
  }

  Future<void> testModLogicScript({
    required String modId,
    required String scriptId,
    String sampleMessage = '',
    bool previewOnly = true,
  }) async {
    try {
      final actions = await api.testModLogicScript(
        modId: modId,
        scriptId: scriptId,
        sampleMessage: sampleMessage,
        previewOnly: previewOnly,
      );
      await refreshModScriptLogs();
      if (actions.isEmpty) {
        onNotice?.call(
          'info',
          'スクリプト「$scriptId」をテスト実行しました（発火アクションなし・実行ログをご確認ください）',
        );
      } else {
        onNotice?.call(
          'success',
          'スクリプト「$scriptId」テスト実行完了: ${actions.join(" / ")}',
        );
      }
    } catch (e) {
      await refreshModScriptLogs();
      onNotice?.call('error', e.toString());
    }
  }

  // ==================== パック1: 読了チェック（既読スタンプ） ====================

  bool isCommentRead(String commentId) => readCommentIds.contains(commentId);

  Future<void> toggleCommentRead(String commentId) async {
    try {
      final ids = await api.toggleCommentRead(commentId: commentId);
      readCommentIds = Set<String>.from(ids);
      _notifyTopics(const [StosupTopic.comments]);
    } catch (e) {
      onNotice?.call('error', e.toString());
    }
  }

  Future<void> markCommentsRead(List<String> commentIds) async {
    if (commentIds.isEmpty) return;
    try {
      final ids = await api.markCommentsRead(commentIds: commentIds);
      readCommentIds = Set<String>.from(ids);
      _notifyTopics(const [StosupTopic.comments]);
      onNotice?.call('success', '${commentIds.length}件のコメントを既読にしました');
    } catch (e) {
      onNotice?.call('error', e.toString());
    }
  }

  Future<void> clearReadComments() async {
    try {
      final ids = await api.clearReadComments();
      readCommentIds = Set<String>.from(ids);
      _notifyTopics(const [StosupTopic.comments]);
      onNotice?.call('info', '既読マークをすべてリセットしました');
    } catch (e) {
      onNotice?.call('error', e.toString());
    }
  }

  // ==================== パック2: オンエアデッキ ====================

  Future<void> saveOnAirTicker(OnAirTickerConfig config) async {
    try {
      onAirTicker = await api.saveOnAirTicker(config: config);
      _notifyTopics(const [StosupTopic.onAirDeck]);
      onNotice?.call('success', 'オンエアティッカー設定を保存しました');
    } catch (e) {
      onNotice?.call('error', e.toString());
    }
  }

  Future<void> resetOnAirTickerElapsed() async {
    try {
      onAirTicker = await api.resetOnAirTickerElapsed();
      _notifyTopics(const [StosupTopic.onAirDeck]);
      onNotice?.call('info', '配信経過時間を 00:00:00 からリスタートしました');
    } catch (e) {
      onNotice?.call('error', e.toString());
    }
  }

  Future<void> saveStageTimer(StageTimerState state) async {
    try {
      stageTimer = await api.saveStageTimer(state: state);
      _notifyTopics(const [StosupTopic.onAirDeck, StosupTopic.shell]);
      onNotice?.call('success', 'ステージタイマー・達成ゲージ設定を保存しました');
    } catch (e) {
      onNotice?.call('error', e.toString());
    }
  }

  Future<void> startStageTimer() async {
    try {
      stageTimer = await api.stageTimerStart();
      _notifyTopics(const [StosupTopic.onAirDeck, StosupTopic.shell]);
    } catch (e) {
      onNotice?.call('error', e.toString());
    }
  }

  Future<void> pauseStageTimer() async {
    try {
      stageTimer = await api.stageTimerPause();
      _notifyTopics(const [StosupTopic.onAirDeck, StosupTopic.shell]);
    } catch (e) {
      onNotice?.call('error', e.toString());
    }
  }

  Future<void> resetStageTimer() async {
    try {
      stageTimer = await api.stageTimerReset();
      _notifyTopics(const [StosupTopic.onAirDeck, StosupTopic.shell]);
    } catch (e) {
      onNotice?.call('error', e.toString());
    }
  }

  Future<void> adjustStageTimerSeconds(int deltaSec) async {
    try {
      stageTimer = await api.stageTimerAdjustSeconds(deltaSec: deltaSec);
      _notifyTopics(const [StosupTopic.onAirDeck]);
    } catch (e) {
      onNotice?.call('error', e.toString());
    }
  }

  Future<void> nextStagePomodoroPhase() async {
    try {
      stageTimer = await api.stageTimerNextPomodoro();
      _notifyTopics(const [StosupTopic.onAirDeck]);
    } catch (e) {
      onNotice?.call('error', e.toString());
    }
  }

  Future<void> adjustStageGoal(int delta) async {
    try {
      stageTimer = await api.stageTimerAdjustGoal(delta: delta);
      _notifyTopics(const [StosupTopic.onAirDeck]);
    } catch (e) {
      onNotice?.call('error', e.toString());
    }
  }

  Future<void> upsertSoundPad(SoundPadItem item) async {
    try {
      soundPads = await api.upsertSoundPad(item: item);
      _notifyTopics(const [StosupTopic.onAirDeck]);
      onNotice?.call('success', 'SE パッド「${item.name}」を保存しました');
    } catch (e) {
      onNotice?.call('error', e.toString());
    }
  }

  Future<void> deleteSoundPad(String id) async {
    try {
      soundPads = await api.deleteSoundPad(id: id);
      _notifyTopics(const [StosupTopic.onAirDeck]);
      onNotice?.call('info', 'SE パッドを削除しました');
    } catch (e) {
      onNotice?.call('error', e.toString());
    }
  }

  Future<void> triggerSoundPad(String id) async {
    try {
      await api.triggerSoundPad(id: id);
    } catch (e) {
      onNotice?.call('error', e.toString());
    }
  }

  // ==================== パック3: ステージ企画 ====================

  Future<void> saveCreditsRoll(CreditsRollState state) async {
    try {
      creditsRoll = await api.saveCreditsRoll(state: state);
      _notifyTopics(const [StosupTopic.stagePlay]);
      onNotice?.call('success', 'クレジットロール設定を保存しました');
    } catch (e) {
      onNotice?.call('error', e.toString());
    }
  }

  Future<void> buildCreditsFromSession() async {
    try {
      creditsRoll = await api.buildCreditsFromSession();
      _notifyTopics(const [StosupTopic.stagePlay]);
      final totalNames = creditsRoll.sections.fold<int>(
        0,
        (acc, s) => acc + s.entries.length,
      );
      onNotice?.call(
        'success',
        '配信履歴からクレジットを生成しました（${creditsRoll.sections.length}セクション / 延べ$totalNames名）',
      );
    } catch (e) {
      onNotice?.call('error', e.toString());
    }
  }

  Future<void> playCreditsRoll() async {
    try {
      creditsRoll = await api.playCreditsRoll();
      _notifyTopics(const [StosupTopic.stagePlay]);
      onNotice?.call('success', 'クレジットロールの再生を開始しました');
    } catch (e) {
      onNotice?.call('error', e.toString());
    }
  }

  Future<void> stopCreditsRoll() async {
    try {
      creditsRoll = await api.stopCreditsRoll();
      _notifyTopics(const [StosupTopic.stagePlay]);
      onNotice?.call('info', 'クレジットロールを停止しました');
    } catch (e) {
      onNotice?.call('error', e.toString());
    }
  }

  Future<void> saveSetlist(SetlistState state) async {
    try {
      setlist = await api.saveSetlist(state: state);
      _notifyTopics(const [StosupTopic.stagePlay, StosupTopic.shell]);
      onNotice?.call('success', '歌枠セットリスト設定を保存しました');
    } catch (e) {
      onNotice?.call('error', e.toString());
    }
  }

  Future<void> setlistSetCurrentSong(
    String title, {
    String artist = '',
    String requester = '',
  }) async {
    try {
      setlist = await api.setlistSetCurrentSong(
        title: title,
        artist: artist,
        requester: requester,
      );
      _notifyTopics(const [StosupTopic.stagePlay, StosupTopic.shell]);
    } catch (e) {
      onNotice?.call('error', e.toString());
    }
  }

  Future<void> setlistAddRequest(
    String title, {
    String artist = '',
    String requester = '',
  }) async {
    try {
      setlist = await api.setlistAddRequest(
        title: title,
        artist: artist,
        requester: requester,
      );
      _notifyTopics(const [StosupTopic.stagePlay]);
    } catch (e) {
      onNotice?.call('error', e.toString());
    }
  }

  Future<void> setlistPromoteRequest(String songId) async {
    try {
      setlist = await api.setlistPromoteRequest(songId: songId);
      _notifyTopics(const [StosupTopic.stagePlay, StosupTopic.shell]);
    } catch (e) {
      onNotice?.call('error', e.toString());
    }
  }

  Future<void> setlistFinishCurrent() async {
    try {
      setlist = await api.setlistFinishCurrent();
      _notifyTopics(const [StosupTopic.stagePlay, StosupTopic.shell]);
    } catch (e) {
      onNotice?.call('error', e.toString());
    }
  }

  Future<void> setlistRemoveRequest(String songId) async {
    try {
      setlist = await api.setlistRemoveRequest(songId: songId);
      _notifyTopics(const [StosupTopic.stagePlay]);
    } catch (e) {
      onNotice?.call('error', e.toString());
    }
  }

  Future<void> setlistRemoveSung(String songId) async {
    try {
      setlist = await api.setlistRemoveSung(songId: songId);
      _notifyTopics(const [StosupTopic.stagePlay]);
    } catch (e) {
      onNotice?.call('error', e.toString());
    }
  }

  Future<void> setlistClearAll() async {
    try {
      setlist = await api.setlistClearAll();
      _notifyTopics(const [StosupTopic.stagePlay, StosupTopic.shell]);
      onNotice?.call('info', 'セットリストをクリアしました');
    } catch (e) {
      onNotice?.call('error', e.toString());
    }
  }

  Future<void> saveStageArcade(StageArcadeState state) async {
    try {
      stageArcade = await api.saveStageArcade(state: state);
      _notifyTopics(const [StosupTopic.stagePlay]);
      onNotice?.call('success', 'ルーレット・ミニゲーム設定を保存しました');
    } catch (e) {
      onNotice?.call('error', e.toString());
    }
  }

  Future<void> spinTopicRoulette() async {
    try {
      stageArcade = await api.spinTopicRoulette();
      _notifyTopics(const [StosupTopic.stagePlay]);
    } catch (e) {
      onNotice?.call('error', e.toString());
    }
  }

  Future<void> clearStageArcadeDisplay() async {
    try {
      stageArcade = await api.clearStageArcadeDisplay();
      _notifyTopics(const [StosupTopic.stagePlay]);
      onNotice?.call('info', 'ルーレット・ミニゲーム表示をクリアしました');
    } catch (e) {
      onNotice?.call('error', e.toString());
    }
  }

  @override
  void dispose() {
    _isDisposed = true;
    _eventReconnectTimer?.cancel();
    _eventReconnectTimer = null;
    _eventSub?.cancel();
    _usersRefreshDebounce?.cancel();
    _commentNotifyTimer?.cancel();
    super.dispose();
  }
}
