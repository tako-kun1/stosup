import 'dart:async';

import 'package:flutter/services.dart';
import 'package:material_ui/material_ui.dart';

import '../src/rust/models.dart';
import '../state/stosup_controller.dart';
import '../theme/app_theme.dart';

/// パック2: オンエアデッキ画面
/// - オンエアティッカー＆ステータス札 (/overlay/ticker)
/// - ステージタイマー＆達成ゲージ (/overlay/timer)
/// - ワンタップ SE パッド (/overlay/media 連動)
class OnAirDeckScreen extends StatefulWidget {
  const OnAirDeckScreen({super.key, required this.controller});

  final StosupController controller;

  @override
  State<OnAirDeckScreen> createState() => _OnAirDeckScreenState();
}

class _OnAirDeckScreenState extends State<OnAirDeckScreen>
    with SingleTickerProviderStateMixin {
  late final TabController _tabCtrl;
  Timer? _uiTickTimer;

  // --- タブ1: ティッカー ---
  final _statusLabelCtrl = TextEditingController();
  final _statusSubCtrl = TextEditingController();
  final _tickerItemsCtrl = TextEditingController();
  String _statusColor = '#EF4444';
  String _tickerAccent = '#38BDF8';
  bool _showClock = true;
  bool _showElapsed = true;
  bool _showTickerBar = true;
  int _tickerSpeedSec = 28;
  bool _tickerSynced = false;

  // --- タブ2: タイマー＆達成ゲージ ---
  final _timerLabelCtrl = TextEditingController();
  final _timerMinCtrl = TextEditingController();
  final _pomoWorkCtrl = TextEditingController();
  final _pomoBreakCtrl = TextEditingController();
  final _goalLabelCtrl = TextEditingController();
  final _goalTargetCtrl = TextEditingController();
  final _goalUnitCtrl = TextEditingController();
  StageTimerMode _timerMode = StageTimerMode.countdown;
  bool _goalEnabled = true;
  String _goalAutoLink = 'manual';
  String _timerAccent = '#38BDF8';
  bool _timerSynced = false;

  @override
  void initState() {
    super.initState();
    _tabCtrl = TabController(length: 3, vsync: this);
    _syncFromController();
    _uiTickTimer = Timer.periodic(const Duration(milliseconds: 250), (_) {
      if (mounted && widget.controller.stageTimer.isRunning) {
        setState(() {});
      }
    });
  }

  @override
  void dispose() {
    _uiTickTimer?.cancel();
    _tabCtrl.dispose();
    _statusLabelCtrl.dispose();
    _statusSubCtrl.dispose();
    _tickerItemsCtrl.dispose();
    _timerLabelCtrl.dispose();
    _timerMinCtrl.dispose();
    _pomoWorkCtrl.dispose();
    _pomoBreakCtrl.dispose();
    _goalLabelCtrl.dispose();
    _goalTargetCtrl.dispose();
    _goalUnitCtrl.dispose();
    super.dispose();
  }

  void _syncFromController() {
    final t = widget.controller.onAirTicker;
    if (!_tickerSynced) {
      _statusLabelCtrl.text = t.statusLabel;
      _statusSubCtrl.text = t.statusSublabel;
      _statusColor = t.statusColor;
      _tickerAccent = t.accentColor;
      _showClock = t.showClock;
      _showElapsed = t.showElapsed;
      _showTickerBar = t.showTickerBar;
      _tickerSpeedSec = t.tickerSpeedSec;
      _tickerItemsCtrl.text = t.tickerItems.join('\n');
      _tickerSynced = true;
    }

    final st = widget.controller.stageTimer;
    if (!_timerSynced) {
      _timerMode = st.mode;
      _timerLabelCtrl.text = st.label;
      _timerMinCtrl.text = (st.targetDurationSec.toInt() ~/ 60).toString();
      _pomoWorkCtrl.text = st.pomodoroWorkMin.toString();
      _pomoBreakCtrl.text = st.pomodoroBreakMin.toString();
      _goalEnabled = st.goalEnabled;
      _goalLabelCtrl.text = st.goalLabel;
      _goalTargetCtrl.text = st.goalTarget.toString();
      _goalUnitCtrl.text = st.goalUnit;
      _goalAutoLink = st.goalAutoLink;
      _timerAccent = st.accentColor;
      _timerSynced = true;
    }
  }

  String _overlayUrl(String path) =>
      'http://127.0.0.1:${widget.controller.overlayConfig.port}$path';

  void _copyUrl(String url, String label) {
    Clipboard.setData(ClipboardData(text: url));
    widget.controller.onNotice?.call('success', '$label の OBS URL をコピーしました');
  }

  Future<void> _saveTicker() async {
    final items = _tickerItemsCtrl.text
        .split('\n')
        .map((e) => e.trim())
        .where((e) => e.isNotEmpty)
        .toList();
    final cur = widget.controller.onAirTicker;
    await widget.controller.saveOnAirTicker(
      OnAirTickerConfig(
        statusLabel: _statusLabelCtrl.text.trim().isEmpty
            ? 'ON AIR'
            : _statusLabelCtrl.text.trim(),
        statusSublabel: _statusSubCtrl.text.trim(),
        statusColor: _statusColor,
        showClock: _showClock,
        showElapsed: _showElapsed,
        elapsedStartedAtMs: cur.elapsedStartedAtMs,
        showTickerBar: _showTickerBar,
        tickerItems: items,
        tickerSpeedSec: _tickerSpeedSec,
        accentColor: _tickerAccent,
      ),
    );
  }

  Future<void> _applyStatusPreset(
    String main,
    String sub,
    String color,
  ) async {
    setState(() {
      _statusLabelCtrl.text = main;
      _statusSubCtrl.text = sub;
      _statusColor = color;
    });
    await _saveTicker();
  }

  Future<void> _saveTimerSettings() async {
    final cur = widget.controller.stageTimer;
    final mins = int.tryParse(_timerMinCtrl.text.trim()) ?? 30;
    final pomoWork = int.tryParse(_pomoWorkCtrl.text.trim()) ?? 25;
    final pomoBreak = int.tryParse(_pomoBreakCtrl.text.trim()) ?? 5;
    final goalTarget = int.tryParse(_goalTargetCtrl.text.trim()) ?? 100;
    await widget.controller.saveStageTimer(
      StageTimerState(
        mode: _timerMode,
        label: _timerLabelCtrl.text.trim().isEmpty
            ? 'ステージタイマー'
            : _timerLabelCtrl.text.trim(),
        isRunning: cur.isRunning,
        startedAtMs: cur.startedAtMs,
        accumulatedMs: cur.accumulatedMs,
        targetDurationSec: BigInt.from((mins.clamp(0, 9999)) * 60),
        pomodoroWorkMin: pomoWork.clamp(1, 180),
        pomodoroBreakMin: pomoBreak.clamp(1, 60),
        pomodoroIsBreak: cur.pomodoroIsBreak,
        pomodoroCycle: cur.pomodoroCycle,
        goalEnabled: _goalEnabled,
        goalLabel: _goalLabelCtrl.text.trim().isEmpty
            ? '目標チャレンジ'
            : _goalLabelCtrl.text.trim(),
        goalCurrent: cur.goalCurrent,
        goalTarget: goalTarget.clamp(1, 100000000),
        goalUnit: _goalUnitCtrl.text.trim(),
        goalAutoLink: _goalAutoLink,
        accentColor: _timerAccent,
      ),
    );
  }

  String _formatCurrentTimerDisplay(StageTimerState st) {
    var elapsedMs = st.accumulatedMs;
    if (st.isRunning && st.startedAtMs != null) {
      final nowMs = DateTime.now().millisecondsSinceEpoch;
      final diff = nowMs - st.startedAtMs!;
      if (diff > 0) elapsedMs += diff;
    }
    String fmt(int ms, {bool tenths = false}) {
      final safe = ms < 0 ? 0 : ms;
      final totalSec = safe ~/ 1000;
      final h = totalSec ~/ 3600;
      final m = (totalSec % 3600) ~/ 60;
      final s = totalSec % 60;
      final t = (safe % 1000) ~/ 100;
      String p2(int n) => n.toString().padLeft(2, '0');
      final base = h > 0 ? '${p2(h)}:${p2(m)}:${p2(s)}' : '${p2(m)}:${p2(s)}';
      return tenths ? '$base.$t' : base;
    }

    if (st.mode == StageTimerMode.stopwatch) {
      return fmt(elapsedMs, tenths: true);
    }
    final targetMs = st.mode == StageTimerMode.pomodoro
        ? (st.pomodoroIsBreak ? st.pomodoroBreakMin : st.pomodoroWorkMin) *
            60 *
            1000
        : st.targetDurationSec.toInt() * 1000;
    return fmt(targetMs - elapsedMs);
  }

  Future<void> _openSoundPadDialog({SoundPadItem? editing}) async {
    final nameCtrl = TextEditingController(text: editing?.name ?? '');
    final catCtrl = TextEditingController(text: editing?.category ?? '効果音');
    var storedFile = editing?.storedFileName ?? '';
    var originalFile = editing?.originalFileName ?? '';
    var volume = editing?.volume ?? 85;
    var color = editing?.color ?? '#38BDF8';

    const colorPresets = [
      '#38BDF8',
      '#EF4444',
      '#10B981',
      '#F59E0B',
      '#EC4899',
      '#8B5CF6',
    ];

    final saved = await showDialog<bool>(
      context: context,
      builder: (ctx) => StatefulBuilder(
        builder: (ctx, setDlgState) => AlertDialog(
          title: Text(editing == null ? 'SE パッドを追加' : 'SE パッドを編集'),
          content: SizedBox(
            width: 440,
            child: SingleChildScrollView(
              child: Column(
                mainAxisSize: MainAxisSize.min,
                crossAxisAlignment: CrossAxisAlignment.start,
                children: [
                  TextField(
                    controller: nameCtrl,
                    decoration: const InputDecoration(
                      labelText: 'ボタン表示名',
                      hintText: '例: ドラムロール / 拍手 / ファンファーレ',
                      isDense: true,
                    ),
                  ),
                  const SizedBox(height: 12),
                  TextField(
                    controller: catCtrl,
                    decoration: const InputDecoration(
                      labelText: 'カテゴリ',
                      hintText: '例: 効果音 / ジングル / ツッコミ',
                      isDense: true,
                    ),
                  ),
                  const SizedBox(height: 14),
                  Row(
                    children: [
                      Expanded(
                        child: Text(
                          originalFile.isEmpty
                              ? '音声ファイル未選択（MP3 / WAV / OGG）'
                              : '選択中: $originalFile',
                          overflow: TextOverflow.ellipsis,
                        ),
                      ),
                      const SizedBox(width: 8),
                      OutlinedButton.icon(
                        onPressed: () async {
                          final picked =
                              await widget.controller.pickMediaFileDialog();
                          if (picked == null || picked.isEmpty) return;
                          final imported =
                              await widget.controller.importMediaFile(picked);
                          if (imported == null) return;
                          setDlgState(() {
                            storedFile = imported.storedFileName;
                            originalFile = imported.originalFileName;
                            if (nameCtrl.text.trim().isEmpty) {
                              nameCtrl.text = imported.originalFileName
                                  .replaceAll(RegExp(r'\.[^.]+$'), '');
                            }
                          });
                        },
                        icon: const Icon(Icons.audio_file_outlined, size: 16),
                        label: const Text('音声を選択'),
                      ),
                    ],
                  ),
                  const SizedBox(height: 14),
                  Text('音量: $volume%'),
                  Slider(
                    value: volume.toDouble(),
                    min: 0,
                    max: 100,
                    divisions: 20,
                    onChanged: (v) => setDlgState(() => volume = v.round()),
                  ),
                  const SizedBox(height: 8),
                  const Text('ボタンカラー'),
                  const SizedBox(height: 6),
                  Wrap(
                    spacing: 8,
                    children: [
                      for (final hex in colorPresets)
                        ChoiceChip(
                          label: Text(hex),
                          selected: color == hex,
                          onSelected: (_) => setDlgState(() => color = hex),
                        ),
                    ],
                  ),
                ],
              ),
            ),
          ),
          actions: [
            TextButton(
              onPressed: () => Navigator.of(ctx).pop(false),
              child: const Text('キャンセル'),
            ),
            FilledButton(
              onPressed: () async {
                if (nameCtrl.text.trim().isEmpty || storedFile.isEmpty) {
                  widget.controller.onNotice?.call(
                    'warning',
                    'ボタン表示名と音声ファイルを選択してください',
                  );
                  return;
                }
                await widget.controller.upsertSoundPad(
                  SoundPadItem(
                    id: editing?.id ?? '',
                    name: nameCtrl.text.trim(),
                    storedFileName: storedFile,
                    originalFileName: originalFile,
                    volume: volume,
                    color: color,
                    category: catCtrl.text.trim().isEmpty
                        ? '効果音'
                        : catCtrl.text.trim(),
                  ),
                );
                if (ctx.mounted) Navigator.of(ctx).pop(true);
              },
              child: const Text('保存'),
            ),
          ],
        ),
      ),
    );

    nameCtrl.dispose();
    catCtrl.dispose();
    if (saved == true && mounted) setState(() {});
  }

  @override
  Widget build(BuildContext context) {
    final p = context.palette;
    return Column(
      children: [
        Container(
          padding: const EdgeInsets.fromLTRB(20, 14, 20, 0),
          decoration: BoxDecoration(
            color: p.sidebarBg,
            border: Border(bottom: BorderSide(color: p.border)),
          ),
          child: Column(
            crossAxisAlignment: CrossAxisAlignment.start,
            children: [
              Row(
                children: [
                  Icon(Icons.dashboard_customize_outlined,
                      size: 20, color: p.accent),
                  const SizedBox(width: 8),
                  Text(
                    'オンエアデッキ',
                    style: TextStyle(
                      fontSize: 17,
                      fontWeight: FontWeight.w800,
                      color: p.textPrimary,
                    ),
                  ),
                  const SizedBox(width: 10),
                  Text(
                    '配信ステータス札・お知らせ帯・タイマー・達成ゲージ・ワンタップSE',
                    style: TextStyle(fontSize: 12, color: p.textMuted),
                  ),
                ],
              ),
              const SizedBox(height: 10),
              TabBar(
                controller: _tabCtrl,
                isScrollable: true,
                tabs: const [
                  Tab(
                    icon: Icon(Icons.live_tv_outlined, size: 16),
                    text: 'オンエアティッカー＆札',
                  ),
                  Tab(
                    icon: Icon(Icons.timer_outlined, size: 16),
                    text: 'ステージタイマー＆達成ゲージ',
                  ),
                  Tab(
                    icon: Icon(Icons.graphic_eq, size: 16),
                    text: 'ワンタップ SE パッド',
                  ),
                ],
              ),
            ],
          ),
        ),
        Expanded(
          child: TabBarView(
            controller: _tabCtrl,
            children: [
              _buildTickerTab(p),
              _buildTimerTab(p),
              _buildSoundPadTab(p),
            ],
          ),
        ),
      ],
    );
  }

  Widget _buildUrlBar(StosupPalette p, String title, String path) {
    final url = _overlayUrl(path);
    return Container(
      padding: const EdgeInsets.symmetric(horizontal: 14, vertical: 10),
      decoration: BoxDecoration(
        color: p.cardBg,
        borderRadius: BorderRadius.circular(10),
        border: Border.all(color: p.border),
      ),
      child: Row(
        children: [
          Icon(Icons.link, size: 16, color: p.accent),
          const SizedBox(width: 8),
          Text(
            '$title OBS URL:',
            style: TextStyle(
              fontSize: 12,
              fontWeight: FontWeight.w700,
              color: p.textSecondary,
            ),
          ),
          const SizedBox(width: 8),
          Expanded(
            child: SelectableText(
              url,
              style: TextStyle(
                fontSize: 12,
                fontFamily: 'Consolas',
                color: p.textPrimary,
              ),
            ),
          ),
          const SizedBox(width: 8),
          OutlinedButton.icon(
            onPressed: () => _copyUrl(url, title),
            icon: const Icon(Icons.copy, size: 14),
            label: const Text('コピー'),
          ),
        ],
      ),
    );
  }

  Widget _buildTickerTab(StosupPalette p) {
    return SingleChildScrollView(
      padding: const EdgeInsets.all(20),
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.start,
        children: [
          _buildUrlBar(p, 'オンエアティッカー', '/overlay/ticker'),
          const SizedBox(height: 16),
          Card(
            child: Padding(
              padding: const EdgeInsets.all(16),
              child: Column(
                crossAxisAlignment: CrossAxisAlignment.start,
                children: [
                  Text(
                    '配信ステータス札（クイック切替）',
                    style: TextStyle(
                      fontSize: 14,
                      fontWeight: FontWeight.w800,
                      color: p.textPrimary,
                    ),
                  ),
                  const SizedBox(height: 10),
                  Wrap(
                    spacing: 8,
                    runSpacing: 8,
                    children: [
                      FilledButton.tonalIcon(
                        onPressed: () =>
                            _applyStatusPreset('ON AIR', '配信中', '#EF4444'),
                        icon: const Icon(Icons.podcasts, size: 16),
                        label: const Text('配信中 (ON AIR)'),
                      ),
                      FilledButton.tonalIcon(
                        onPressed: () =>
                            _applyStatusPreset('STANDBY', 'まもなく開始', '#F59E0B'),
                        icon: const Icon(Icons.hourglass_top, size: 16),
                        label: const Text('準備中 (STANDBY)'),
                      ),
                      FilledButton.tonalIcon(
                        onPressed: () =>
                            _applyStatusPreset('BREAK', '離席・休憩中', '#38BDF8'),
                        icon: const Icon(Icons.coffee_outlined, size: 16),
                        label: const Text('休憩中 (BREAK)'),
                      ),
                      FilledButton.tonalIcon(
                        onPressed: () =>
                            _applyStatusPreset('ENDING', 'エンディング雑談', '#8B5CF6'),
                        icon: const Icon(Icons.nightlight_outlined, size: 16),
                        label: const Text('終了間近 (ENDING)'),
                      ),
                    ],
                  ),
                  const SizedBox(height: 14),
                  Row(
                    children: [
                      Expanded(
                        child: TextField(
                          controller: _statusLabelCtrl,
                          decoration: const InputDecoration(
                            labelText: 'メイン表示（例: ON AIR）',
                            isDense: true,
                          ),
                        ),
                      ),
                      const SizedBox(width: 12),
                      Expanded(
                        child: TextField(
                          controller: _statusSubCtrl,
                          decoration: const InputDecoration(
                            labelText: 'サブ表示（例: 雑談枠・初見歓迎）',
                            isDense: true,
                          ),
                        ),
                      ),
                    ],
                  ),
                  const SizedBox(height: 10),
                  Row(
                    children: [
                      Expanded(
                        child: SwitchListTile(
                          dense: true,
                          contentPadding: EdgeInsets.zero,
                          value: _showClock,
                          onChanged: (v) => setState(() => _showClock = v),
                          title: const Text('現在時刻を表示'),
                        ),
                      ),
                      Expanded(
                        child: SwitchListTile(
                          dense: true,
                          contentPadding: EdgeInsets.zero,
                          value: _showElapsed,
                          onChanged: (v) => setState(() => _showElapsed = v),
                          title: const Text('配信経過時間を表示'),
                        ),
                      ),
                      OutlinedButton.icon(
                        onPressed: widget.controller.resetOnAirTickerElapsed,
                        icon: const Icon(Icons.restart_alt, size: 16),
                        label: const Text('経過時間を0から開始'),
                      ),
                    ],
                  ),
                ],
              ),
            ),
          ),
          const SizedBox(height: 14),
          Card(
            child: Padding(
              padding: const EdgeInsets.all(16),
              child: Column(
                crossAxisAlignment: CrossAxisAlignment.start,
                children: [
                  SwitchListTile(
                    dense: true,
                    contentPadding: EdgeInsets.zero,
                    value: _showTickerBar,
                    onChanged: (v) => setState(() => _showTickerBar = v),
                    title: const Text('下部お知らせスクロール帯を表示する'),
                  ),
                  const SizedBox(height: 8),
                  TextField(
                    controller: _tickerItemsCtrl,
                    maxLines: 4,
                    decoration: const InputDecoration(
                      labelText: 'お知らせテロップ文言（1行につき1項目）',
                      hintText: '高評価・チャンネル登録よろしくお願いします！\n次回配信は金曜21時から！',
                      alignLabelWithHint: true,
                    ),
                  ),
                  const SizedBox(height: 10),
                  Text('スクロール1周の秒数: $_tickerSpeedSec 秒'),
                  Slider(
                    value: _tickerSpeedSec.toDouble(),
                    min: 10,
                    max: 90,
                    divisions: 16,
                    onChanged: (v) =>
                        setState(() => _tickerSpeedSec = v.round()),
                  ),
                  const SizedBox(height: 8),
                  Align(
                    alignment: Alignment.centerRight,
                    child: FilledButton.icon(
                      onPressed: _saveTicker,
                      icon: const Icon(Icons.save_outlined, size: 16),
                      label: const Text('ティッカー設定を保存・OBSへ反映'),
                    ),
                  ),
                ],
              ),
            ),
          ),
        ],
      ),
    );
  }

  Widget _buildTimerTab(StosupPalette p) {
    final st = widget.controller.stageTimer;
    final pct = st.goalTarget > 0
        ? (st.goalCurrent / st.goalTarget).clamp(0.0, 1.0)
        : 0.0;

    return SingleChildScrollView(
      padding: const EdgeInsets.all(20),
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.start,
        children: [
          _buildUrlBar(p, 'ステージタイマー＆達成ゲージ', '/overlay/timer'),
          const SizedBox(height: 16),
          Card(
            child: Padding(
              padding: const EdgeInsets.all(16),
              child: Column(
                crossAxisAlignment: CrossAxisAlignment.start,
                children: [
                  Row(
                    children: [
                      Expanded(
                        child: Column(
                          crossAxisAlignment: CrossAxisAlignment.start,
                          children: [
                            Text(
                              st.label,
                              style: TextStyle(
                                fontSize: 13,
                                fontWeight: FontWeight.w700,
                                color: p.textSecondary,
                              ),
                            ),
                            Text(
                              _formatCurrentTimerDisplay(st),
                              style: TextStyle(
                                fontSize: 38,
                                fontWeight: FontWeight.w900,
                                fontFeatures: const [
                                  FontFeature.tabularFigures()
                                ],
                                color: p.textPrimary,
                              ),
                            ),
                          ],
                        ),
                      ),
                      Wrap(
                        spacing: 8,
                        runSpacing: 8,
                        children: [
                          if (!st.isRunning)
                            FilledButton.icon(
                              onPressed: widget.controller.startStageTimer,
                              icon: const Icon(Icons.play_arrow, size: 18),
                              label: const Text('開始'),
                            )
                          else
                            FilledButton.tonalIcon(
                              onPressed: widget.controller.pauseStageTimer,
                              icon: const Icon(Icons.pause, size: 18),
                              label: const Text('一時停止'),
                            ),
                          OutlinedButton.icon(
                            onPressed: widget.controller.resetStageTimer,
                            icon: const Icon(Icons.replay, size: 16),
                            label: const Text('リセット'),
                          ),
                          if (st.mode == StageTimerMode.countdown) ...[
                            OutlinedButton(
                              onPressed: () =>
                                  widget.controller.adjustStageTimerSeconds(60),
                              child: const Text('+1分'),
                            ),
                            OutlinedButton(
                              onPressed: () => widget.controller
                                  .adjustStageTimerSeconds(300),
                              child: const Text('+5分'),
                            ),
                            OutlinedButton(
                              onPressed: () => widget.controller
                                  .adjustStageTimerSeconds(-60),
                              child: const Text('-1分'),
                            ),
                          ],
                          if (st.mode == StageTimerMode.pomodoro)
                            OutlinedButton.icon(
                              onPressed:
                                  widget.controller.nextStagePomodoroPhase,
                              icon: const Icon(Icons.skip_next, size: 16),
                              label: Text(
                                st.pomodoroIsBreak
                                    ? '作業フェーズへ切替'
                                    : '休憩フェーズへ切替',
                              ),
                            ),
                        ],
                      ),
                    ],
                  ),
                  const Divider(height: 24),
                  Wrap(
                    spacing: 8,
                    children: [
                      ChoiceChip(
                        label: const Text('カウントダウン'),
                        selected: _timerMode == StageTimerMode.countdown,
                        onSelected: (_) => setState(
                            () => _timerMode = StageTimerMode.countdown),
                      ),
                      ChoiceChip(
                        label: const Text('RTA / ストップウォッチ'),
                        selected: _timerMode == StageTimerMode.stopwatch,
                        onSelected: (_) => setState(
                            () => _timerMode = StageTimerMode.stopwatch),
                      ),
                      ChoiceChip(
                        label: const Text('ポモドーロ'),
                        selected: _timerMode == StageTimerMode.pomodoro,
                        onSelected: (_) => setState(
                            () => _timerMode = StageTimerMode.pomodoro),
                      ),
                    ],
                  ),
                  const SizedBox(height: 12),
                  Row(
                    children: [
                      Expanded(
                        flex: 2,
                        child: TextField(
                          controller: _timerLabelCtrl,
                          decoration: const InputDecoration(
                            labelText: 'タイマータイトル',
                            isDense: true,
                          ),
                        ),
                      ),
                      const SizedBox(width: 12),
                      if (_timerMode == StageTimerMode.countdown)
                        Expanded(
                          child: TextField(
                            controller: _timerMinCtrl,
                            keyboardType: TextInputType.number,
                            decoration: const InputDecoration(
                              labelText: '目標時間（分）',
                              isDense: true,
                            ),
                          ),
                        ),
                      if (_timerMode == StageTimerMode.pomodoro) ...[
                        Expanded(
                          child: TextField(
                            controller: _pomoWorkCtrl,
                            keyboardType: TextInputType.number,
                            decoration: const InputDecoration(
                              labelText: '作業（分）',
                              isDense: true,
                            ),
                          ),
                        ),
                        const SizedBox(width: 8),
                        Expanded(
                          child: TextField(
                            controller: _pomoBreakCtrl,
                            keyboardType: TextInputType.number,
                            decoration: const InputDecoration(
                              labelText: '休憩（分）',
                              isDense: true,
                            ),
                          ),
                        ),
                      ],
                    ],
                  ),
                ],
              ),
            ),
          ),
          const SizedBox(height: 14),
          Card(
            child: Padding(
              padding: const EdgeInsets.all(16),
              child: Column(
                crossAxisAlignment: CrossAxisAlignment.start,
                children: [
                  SwitchListTile(
                    dense: true,
                    contentPadding: EdgeInsets.zero,
                    value: _goalEnabled,
                    onChanged: (v) => setState(() => _goalEnabled = v),
                    title: const Text('目標達成プログレスゲージを表示する'),
                  ),
                  const SizedBox(height: 8),
                  Row(
                    children: [
                      Expanded(
                        flex: 2,
                        child: TextField(
                          controller: _goalLabelCtrl,
                          decoration: const InputDecoration(
                            labelText: '目標名（例: 高評価チャレンジ / 耐久目標）',
                            isDense: true,
                          ),
                        ),
                      ),
                      const SizedBox(width: 10),
                      Expanded(
                        child: TextField(
                          controller: _goalTargetCtrl,
                          keyboardType: TextInputType.number,
                          decoration: const InputDecoration(
                            labelText: '目標値',
                            isDense: true,
                          ),
                        ),
                      ),
                      const SizedBox(width: 10),
                      Expanded(
                        child: TextField(
                          controller: _goalUnitCtrl,
                          decoration: const InputDecoration(
                            labelText: '単位（件/人/pt）',
                            isDense: true,
                          ),
                        ),
                      ),
                    ],
                  ),
                  const SizedBox(height: 12),
                  Wrap(
                    spacing: 8,
                    runSpacing: 8,
                    crossAxisAlignment: WrapCrossAlignment.center,
                    children: [
                      Text(
                        '自動加算連動:',
                        style: TextStyle(
                          fontSize: 12,
                          fontWeight: FontWeight.w700,
                          color: p.textSecondary,
                        ),
                      ),
                      ChoiceChip(
                        label: const Text('手動操作'),
                        selected: _goalAutoLink == 'manual',
                        onSelected: (_) =>
                            setState(() => _goalAutoLink = 'manual'),
                      ),
                      ChoiceChip(
                        label: const Text('コメント数に連動'),
                        selected: _goalAutoLink == 'comments',
                        onSelected: (_) =>
                            setState(() => _goalAutoLink = 'comments'),
                      ),
                      ChoiceChip(
                        label: const Text('初見人数に連動'),
                        selected: _goalAutoLink == 'first_time',
                        onSelected: (_) =>
                            setState(() => _goalAutoLink = 'first_time'),
                      ),
                    ],
                  ),
                  const SizedBox(height: 14),
                  LinearProgressIndicator(value: pct, minHeight: 10),
                  const SizedBox(height: 8),
                  Row(
                    children: [
                      Text(
                        '現在: ${st.goalCurrent} / ${st.goalTarget} ${st.goalUnit} (${(pct * 100).round()}%)',
                        style: TextStyle(
                          fontWeight: FontWeight.w800,
                          color: p.textPrimary,
                        ),
                      ),
                      const Spacer(),
                      OutlinedButton(
                        onPressed: () => widget.controller.adjustStageGoal(-1),
                        child: const Text('-1'),
                      ),
                      const SizedBox(width: 6),
                      FilledButton.tonal(
                        onPressed: () => widget.controller.adjustStageGoal(1),
                        child: const Text('+1'),
                      ),
                      const SizedBox(width: 6),
                      FilledButton.tonal(
                        onPressed: () => widget.controller.adjustStageGoal(10),
                        child: const Text('+10'),
                      ),
                      const SizedBox(width: 6),
                      TextButton(
                        onPressed: () => widget.controller
                            .adjustStageGoal(-st.goalCurrent),
                        child: const Text('0へ戻す'),
                      ),
                    ],
                  ),
                  const SizedBox(height: 12),
                  Align(
                    alignment: Alignment.centerRight,
                    child: FilledButton.icon(
                      onPressed: _saveTimerSettings,
                      icon: const Icon(Icons.save_outlined, size: 16),
                      label: const Text('タイマー・ゲージ設定を保存'),
                    ),
                  ),
                ],
              ),
            ),
          ),
        ],
      ),
    );
  }

  Widget _buildSoundPadTab(StosupPalette p) {
    final pads = widget.controller.soundPads;
    return SingleChildScrollView(
      padding: const EdgeInsets.all(20),
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.start,
        children: [
          _buildUrlBar(p, '音声出力先（リアクションステージ）', '/overlay/media'),
          const SizedBox(height: 14),
          Row(
            children: [
              Text(
                '登録済み SE パッド（${pads.length}件）',
                style: TextStyle(
                  fontSize: 15,
                  fontWeight: FontWeight.w800,
                  color: p.textPrimary,
                ),
              ),
              const Spacer(),
              FilledButton.icon(
                onPressed: () => _openSoundPadDialog(),
                icon: const Icon(Icons.add, size: 16),
                label: const Text('SE パッドを追加'),
              ),
            ],
          ),
          const SizedBox(height: 12),
          if (pads.isEmpty)
            Container(
              width: double.infinity,
              padding: const EdgeInsets.all(28),
              decoration: BoxDecoration(
                color: p.cardBg,
                borderRadius: BorderRadius.circular(12),
                border: Border.all(color: p.border),
              ),
              child: Column(
                children: [
                  Icon(Icons.volume_up_outlined, size: 36, color: p.textMuted),
                  const SizedBox(height: 8),
                  Text(
                    'SE パッドがまだ登録されていません',
                    style: TextStyle(
                      fontWeight: FontWeight.w700,
                      color: p.textPrimary,
                    ),
                  ),
                  const SizedBox(height: 4),
                  Text(
                    '効果音ファイル（MP3 / WAV / OGG）を追加すると、ワンクリックで OBS オーバーレイから即再生できます。',
                    style: TextStyle(fontSize: 12, color: p.textMuted),
                  ),
                ],
              ),
            )
          else
            Wrap(
              spacing: 12,
              runSpacing: 12,
              children: [
                for (final pad in pads)
                  SizedBox(
                    width: 210,
                    child: Card(
                      clipBehavior: Clip.antiAlias,
                      child: InkWell(
                        onTap: () => widget.controller.triggerSoundPad(pad.id),
                        child: Container(
                          decoration: BoxDecoration(
                            border: Border(
                              top: BorderSide(
                                color: AppTheme.parseCssHex(
                                  pad.color,
                                  fallback: p.accent,
                                ),
                                width: 4,
                              ),
                            ),
                          ),
                          padding: const EdgeInsets.all(14),
                          child: Column(
                            crossAxisAlignment: CrossAxisAlignment.start,
                            children: [
                              Row(
                                children: [
                                  Icon(
                                    Icons.play_circle_fill,
                                    size: 22,
                                    color: AppTheme.parseCssHex(
                                      pad.color,
                                      fallback: p.accent,
                                    ),
                                  ),
                                  const SizedBox(width: 8),
                                  Expanded(
                                    child: Text(
                                      pad.name,
                                      overflow: TextOverflow.ellipsis,
                                      style: TextStyle(
                                        fontWeight: FontWeight.w800,
                                        color: p.textPrimary,
                                      ),
                                    ),
                                  ),
                                  PopupMenuButton<String>(
                                    padding: EdgeInsets.zero,
                                    icon: Icon(Icons.more_vert,
                                        size: 16, color: p.textMuted),
                                    onSelected: (v) {
                                      if (v == 'edit') {
                                        _openSoundPadDialog(editing: pad);
                                      } else if (v == 'delete') {
                                        widget.controller
                                            .deleteSoundPad(pad.id);
                                      }
                                    },
                                    itemBuilder: (_) => const [
                                      PopupMenuItem(
                                        value: 'edit',
                                        child: Text('編集'),
                                      ),
                                      PopupMenuItem(
                                        value: 'delete',
                                        child: Text('削除'),
                                      ),
                                    ],
                                  ),
                                ],
                              ),
                              const SizedBox(height: 8),
                              Text(
                                '${pad.category} / 音量 ${pad.volume}%',
                                style:
                                    TextStyle(fontSize: 11, color: p.textMuted),
                              ),
                              const SizedBox(height: 2),
                              Text(
                                pad.originalFileName,
                                overflow: TextOverflow.ellipsis,
                                style: TextStyle(
                                  fontSize: 11,
                                  color: p.textSecondary,
                                ),
                              ),
                            ],
                          ),
                        ),
                      ),
                    ),
                  ),
              ],
            ),
        ],
      ),
    );
  }
}
