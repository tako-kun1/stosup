import 'package:flutter/services.dart';
import 'package:material_ui/material_ui.dart';

import '../src/rust/models.dart';
import '../state/stosup_controller.dart';
import '../theme/app_theme.dart';

/// パック3: ステージ企画画面
/// - クレジットロール（エンドロール自動生成） (/overlay/credits)
/// - 歌枠セットリストボード (/overlay/setlist)
/// - トピックルーレット＆チャットミニゲーム (/overlay/arcade)
class StagePlayScreen extends StatefulWidget {
  const StagePlayScreen({super.key, required this.controller});

  final StosupController controller;

  @override
  State<StagePlayScreen> createState() => _StagePlayScreenState();
}

class _StagePlayScreenState extends State<StagePlayScreen>
    with SingleTickerProviderStateMixin {
  late final TabController _tabCtrl;

  // --- タブ1: クレジットロール ---
  final _creditsTitleCtrl = TextEditingController();
  final _creditsSubCtrl = TextEditingController();
  final _creditsHostCtrl = TextEditingController();
  final _creditsEndingCtrl = TextEditingController();
  int _creditsDurationSec = 35;
  bool _incSuperchat = true;
  bool _incMembers = true;
  bool _incFirstTime = true;
  bool _incCommenters = true;
  bool _creditsSynced = false;

  // --- タブ2: 歌枠セットリスト ---
  final _setlistTitleCtrl = TextEditingController();
  final _reqPrefixCtrl = TextEditingController();
  final _songTitleCtrl = TextEditingController();
  final _songArtistCtrl = TextEditingController();
  final _songReqCtrl = TextEditingController();
  bool _acceptChatRequests = true;
  bool _showRequestsOnOverlay = true;
  bool _setlistSynced = false;

  // --- タブ3: ルーレット＆チャットミニゲーム ---
  final _rouletteTitleCtrl = TextEditingController();
  final _rouletteItemsCtrl = TextEditingController();
  bool _minigameEnabled = true;
  bool _allowOmikuji = true;
  bool _allowDice = true;
  bool _allowJanken = true;
  int _cooldownSec = 5;
  bool _arcadeSynced = false;

  @override
  void initState() {
    super.initState();
    _tabCtrl = TabController(length: 3, vsync: this);
    _syncFromController();
  }

  @override
  void dispose() {
    _tabCtrl.dispose();
    _creditsTitleCtrl.dispose();
    _creditsSubCtrl.dispose();
    _creditsHostCtrl.dispose();
    _creditsEndingCtrl.dispose();
    _setlistTitleCtrl.dispose();
    _reqPrefixCtrl.dispose();
    _songTitleCtrl.dispose();
    _songArtistCtrl.dispose();
    _songReqCtrl.dispose();
    _rouletteTitleCtrl.dispose();
    _rouletteItemsCtrl.dispose();
    super.dispose();
  }

  void _syncFromController() {
    final c = widget.controller.creditsRoll;
    if (!_creditsSynced) {
      _creditsTitleCtrl.text = c.title;
      _creditsSubCtrl.text = c.subtitle;
      _creditsHostCtrl.text = c.hostName;
      _creditsEndingCtrl.text = c.endingMessage;
      _creditsDurationSec = c.scrollDurationSec;
      _incSuperchat = c.includeSuperchat;
      _incMembers = c.includeMembers;
      _incFirstTime = c.includeFirstTime;
      _incCommenters = c.includeCommenters;
      _creditsSynced = true;
    }

    final sl = widget.controller.setlist;
    if (!_setlistSynced) {
      _setlistTitleCtrl.text = sl.boardTitle;
      _reqPrefixCtrl.text = sl.requestPrefix;
      _acceptChatRequests = sl.acceptChatRequests;
      _showRequestsOnOverlay = sl.showRequestsOnOverlay;
      _setlistSynced = true;
    }

    final ar = widget.controller.stageArcade;
    if (!_arcadeSynced) {
      _rouletteTitleCtrl.text = ar.rouletteTitle;
      _rouletteItemsCtrl.text = ar.rouletteItems.join('\n');
      _minigameEnabled = ar.minigameEnabled;
      _allowOmikuji = ar.allowOmikuji;
      _allowDice = ar.allowDice;
      _allowJanken = ar.allowJanken;
      _cooldownSec = ar.cooldownSec;
      _arcadeSynced = true;
    }
  }

  String _overlayUrl(String path) =>
      'http://127.0.0.1:${widget.controller.overlayConfig.port}$path';

  void _copyUrl(String url, String label) {
    Clipboard.setData(ClipboardData(text: url));
    widget.controller.onNotice?.call('success', '$label の OBS URL をコピーしました');
  }

  Future<void> _saveCreditsSettings() async {
    final cur = widget.controller.creditsRoll;
    await widget.controller.saveCreditsRoll(
      CreditsRollState(
        title: _creditsTitleCtrl.text.trim().isEmpty
            ? 'SPECIAL THANKS'
            : _creditsTitleCtrl.text.trim(),
        subtitle: _creditsSubCtrl.text.trim(),
        hostName: _creditsHostCtrl.text.trim(),
        endingMessage: _creditsEndingCtrl.text.trim(),
        scrollDurationSec: _creditsDurationSec,
        isPlaying: cur.isPlaying,
        playbackSeq: cur.playbackSeq,
        includeSuperchat: _incSuperchat,
        includeMembers: _incMembers,
        includeFirstTime: _incFirstTime,
        includeCommenters: _incCommenters,
        sections: cur.sections,
      ),
    );
  }

  Future<void> _saveSetlistSettings() async {
    final cur = widget.controller.setlist;
    await widget.controller.saveSetlist(
      SetlistState(
        boardTitle: _setlistTitleCtrl.text.trim().isEmpty
            ? 'LIVE SETLIST'
            : _setlistTitleCtrl.text.trim(),
        currentSong: cur.currentSong,
        sungSongs: cur.sungSongs,
        requests: cur.requests,
        acceptChatRequests: _acceptChatRequests,
        requestPrefix: _reqPrefixCtrl.text.trim().isEmpty
            ? '!req'
            : _reqPrefixCtrl.text.trim(),
        maxRequests: cur.maxRequests,
        showRequestsOnOverlay: _showRequestsOnOverlay,
        accentColor: cur.accentColor,
      ),
    );
  }

  Future<void> _saveArcadeSettings() async {
    final cur = widget.controller.stageArcade;
    final items = _rouletteItemsCtrl.text
        .split('\n')
        .map((e) => e.trim())
        .where((e) => e.isNotEmpty)
        .toList();
    await widget.controller.saveStageArcade(
      StageArcadeState(
        rouletteTitle: _rouletteTitleCtrl.text.trim().isEmpty
            ? 'トークテーマ抽選'
            : _rouletteTitleCtrl.text.trim(),
        rouletteItems: items,
        lastRoulette: cur.lastRoulette,
        minigameEnabled: _minigameEnabled,
        allowOmikuji: _allowOmikuji,
        allowDice: _allowDice,
        allowJanken: _allowJanken,
        cooldownSec: _cooldownSec,
        recentResults: cur.recentResults,
      ),
    );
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
                  Icon(Icons.celebration_outlined, size: 20, color: p.accent),
                  const SizedBox(width: 8),
                  Text(
                    'ステージ企画',
                    style: TextStyle(
                      fontSize: 17,
                      fontWeight: FontWeight.w800,
                      color: p.textPrimary,
                    ),
                  ),
                  const SizedBox(width: 10),
                  Text(
                    'エンドロール自動生成・歌枠セットリスト・ルーレット＆コメントミニゲーム',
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
                    icon: Icon(Icons.movie_filter_outlined, size: 16),
                    text: 'クレジットロール',
                  ),
                  Tab(
                    icon: Icon(Icons.queue_music_outlined, size: 16),
                    text: '歌枠セットリスト',
                  ),
                  Tab(
                    icon: Icon(Icons.sports_esports_outlined, size: 16),
                    text: 'ルーレット＆ミニゲーム',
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
              _buildCreditsTab(p),
              _buildSetlistTab(p),
              _buildArcadeTab(p),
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

  Widget _buildCreditsTab(StosupPalette p) {
    final cr = widget.controller.creditsRoll;
    return SingleChildScrollView(
      padding: const EdgeInsets.all(20),
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.start,
        children: [
          _buildUrlBar(p, 'クレジットロール', '/overlay/credits'),
          const SizedBox(height: 16),
          Card(
            child: Padding(
              padding: const EdgeInsets.all(16),
              child: Column(
                crossAxisAlignment: CrossAxisAlignment.start,
                children: [
                  Wrap(
                    spacing: 10,
                    runSpacing: 10,
                    children: [
                      FilledButton.icon(
                        onPressed: () async {
                          await _saveCreditsSettings();
                          await widget.controller.buildCreditsFromSession();
                        },
                        icon: const Icon(Icons.auto_awesome, size: 16),
                        label: const Text('配信履歴からクレジット自動生成'),
                      ),
                      if (!cr.isPlaying)
                        FilledButton.tonalIcon(
                          onPressed: widget.controller.playCreditsRoll,
                          icon: const Icon(Icons.play_arrow, size: 18),
                          label: const Text('エンドロールを再生'),
                        )
                      else
                        OutlinedButton.icon(
                          onPressed: widget.controller.stopCreditsRoll,
                          icon: const Icon(Icons.stop, size: 18),
                          label: const Text('再生を停止'),
                        ),
                    ],
                  ),
                  const Divider(height: 24),
                  Row(
                    children: [
                      Expanded(
                        child: TextField(
                          controller: _creditsTitleCtrl,
                          decoration: const InputDecoration(
                            labelText: 'メインタイトル',
                            isDense: true,
                          ),
                        ),
                      ),
                      const SizedBox(width: 12),
                      Expanded(
                        child: TextField(
                          controller: _creditsHostCtrl,
                          decoration: const InputDecoration(
                            labelText: '配信者名（任意）',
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
                        child: TextField(
                          controller: _creditsSubCtrl,
                          decoration: const InputDecoration(
                            labelText: 'サブタイトル',
                            isDense: true,
                          ),
                        ),
                      ),
                      const SizedBox(width: 12),
                      Expanded(
                        child: TextField(
                          controller: _creditsEndingCtrl,
                          decoration: const InputDecoration(
                            labelText: '結びのメッセージ',
                            isDense: true,
                          ),
                        ),
                      ),
                    ],
                  ),
                  const SizedBox(height: 12),
                  Text('スクロール完了までの時間: $_creditsDurationSec 秒'),
                  Slider(
                    value: _creditsDurationSec.toDouble(),
                    min: 10,
                    max: 120,
                    divisions: 22,
                    onChanged: (v) =>
                        setState(() => _creditsDurationSec = v.round()),
                  ),
                  Wrap(
                    spacing: 12,
                    children: [
                      FilterChip(
                        label: const Text('スパチャ・ギフト'),
                        selected: _incSuperchat,
                        onSelected: (v) => setState(() => _incSuperchat = v),
                      ),
                      FilterChip(
                        label: const Text('メンバー'),
                        selected: _incMembers,
                        onSelected: (v) => setState(() => _incMembers = v),
                      ),
                      FilterChip(
                        label: const Text('初見リスナー'),
                        selected: _incFirstTime,
                        onSelected: (v) => setState(() => _incFirstTime = v),
                      ),
                      FilterChip(
                        label: const Text('コメント参加者全員'),
                        selected: _incCommenters,
                        onSelected: (v) => setState(() => _incCommenters = v),
                      ),
                    ],
                  ),
                  const SizedBox(height: 12),
                  Align(
                    alignment: Alignment.centerRight,
                    child: OutlinedButton.icon(
                      onPressed: _saveCreditsSettings,
                      icon: const Icon(Icons.save_outlined, size: 16),
                      label: const Text('設定のみ保存'),
                    ),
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
                  Text(
                    '生成済みクレジットプレビュー（${cr.sections.length}セクション）',
                    style: TextStyle(
                      fontSize: 14,
                      fontWeight: FontWeight.w800,
                      color: p.textPrimary,
                    ),
                  ),
                  const SizedBox(height: 10),
                  if (cr.sections.isEmpty)
                    Text(
                      'まだ生成されていません。「配信履歴からクレジット自動生成」を押すと、今回の配信でコメントしたリスナーを自動集計します。',
                      style: TextStyle(fontSize: 12, color: p.textMuted),
                    )
                  else
                    for (final sec in cr.sections) ...[
                      Text(
                        '${sec.heading} (${sec.entries.length}名)',
                        style: TextStyle(
                          fontSize: 12,
                          fontWeight: FontWeight.w800,
                          color: p.accent,
                        ),
                      ),
                      const SizedBox(height: 4),
                      Text(
                        sec.entries.join(' / '),
                        style: TextStyle(fontSize: 13, color: p.textPrimary),
                      ),
                      const SizedBox(height: 10),
                    ],
                ],
              ),
            ),
          ),
        ],
      ),
    );
  }

  Widget _buildSetlistTab(StosupPalette p) {
    final sl = widget.controller.setlist;
    return SingleChildScrollView(
      padding: const EdgeInsets.all(20),
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.start,
        children: [
          _buildUrlBar(p, '歌枠セットリスト', '/overlay/setlist'),
          const SizedBox(height: 16),
          Card(
            child: Padding(
              padding: const EdgeInsets.all(16),
              child: Column(
                crossAxisAlignment: CrossAxisAlignment.start,
                children: [
                  Row(
                    children: [
                      Icon(Icons.music_note, color: p.accent),
                      const SizedBox(width: 8),
                      Expanded(
                        child: Column(
                          crossAxisAlignment: CrossAxisAlignment.start,
                          children: [
                            Text(
                              'NOW SINGING（現在歌唱中）',
                              style: TextStyle(
                                fontSize: 11,
                                fontWeight: FontWeight.w800,
                                color: p.accent,
                              ),
                            ),
                            Text(
                              sl.currentSong == null
                                  ? '未設定（下から曲を選択または入力してください）'
                                  : '${sl.currentSong!.title}${sl.currentSong!.artist.isNotEmpty ? ' / ${sl.currentSong!.artist}' : ''}',
                              style: TextStyle(
                                fontSize: 18,
                                fontWeight: FontWeight.w800,
                                color: p.textPrimary,
                              ),
                            ),
                          ],
                        ),
                      ),
                      if (sl.currentSong != null)
                        FilledButton.tonalIcon(
                          onPressed: widget.controller.setlistFinishCurrent,
                          icon: const Icon(Icons.check, size: 16),
                          label: const Text('歌唱完了へ移動'),
                        ),
                    ],
                  ),
                  const Divider(height: 22),
                  Row(
                    children: [
                      Expanded(
                        flex: 2,
                        child: TextField(
                          controller: _songTitleCtrl,
                          decoration: const InputDecoration(
                            labelText: '曲名',
                            isDense: true,
                          ),
                        ),
                      ),
                      const SizedBox(width: 8),
                      Expanded(
                        child: TextField(
                          controller: _songArtistCtrl,
                          decoration: const InputDecoration(
                            labelText: 'アーティスト（任意）',
                            isDense: true,
                          ),
                        ),
                      ),
                      const SizedBox(width: 8),
                      Expanded(
                        child: TextField(
                          controller: _songReqCtrl,
                          decoration: const InputDecoration(
                            labelText: 'リクエスト者（任意）',
                            isDense: true,
                          ),
                        ),
                      ),
                    ],
                  ),
                  const SizedBox(height: 10),
                  Wrap(
                    spacing: 8,
                    children: [
                      FilledButton.icon(
                        onPressed: () async {
                          final title = _songTitleCtrl.text.trim();
                          if (title.isEmpty) return;
                          await widget.controller.setlistSetCurrentSong(
                            title,
                            artist: _songArtistCtrl.text.trim(),
                            requester: _songReqCtrl.text.trim(),
                          );
                          _songTitleCtrl.clear();
                          _songArtistCtrl.clear();
                          _songReqCtrl.clear();
                        },
                        icon: const Icon(Icons.play_arrow, size: 16),
                        label: const Text('今すぐ歌う曲に設定'),
                      ),
                      OutlinedButton.icon(
                        onPressed: () async {
                          final title = _songTitleCtrl.text.trim();
                          if (title.isEmpty) return;
                          await widget.controller.setlistAddRequest(
                            title,
                            artist: _songArtistCtrl.text.trim(),
                            requester: _songReqCtrl.text.trim(),
                          );
                          _songTitleCtrl.clear();
                          _songArtistCtrl.clear();
                          _songReqCtrl.clear();
                        },
                        icon: const Icon(Icons.playlist_add, size: 16),
                        label: const Text('リクエスト待機に追加'),
                      ),
                    ],
                  ),
                ],
              ),
            ),
          ),
          const SizedBox(height: 14),
          Row(
            crossAxisAlignment: CrossAxisAlignment.start,
            children: [
              Expanded(
                child: Card(
                  child: Padding(
                    padding: const EdgeInsets.all(14),
                    child: Column(
                      crossAxisAlignment: CrossAxisAlignment.start,
                      children: [
                        Text(
                          'リクエスト待機（${sl.requests.length}曲）',
                          style: TextStyle(
                            fontWeight: FontWeight.w800,
                            color: p.textPrimary,
                          ),
                        ),
                        const SizedBox(height: 8),
                        if (sl.requests.isEmpty)
                          Text(
                            '視聴者が「${sl.requestPrefix} 曲名 / アーティスト」とコメントすると自動でここに入ります。',
                            style: TextStyle(fontSize: 12, color: p.textMuted),
                          )
                        else
                          for (final req in sl.requests)
                            ListTile(
                              dense: true,
                              contentPadding: EdgeInsets.zero,
                              title: Text(req.title),
                              subtitle: Text(
                                [
                                  if (req.artist.isNotEmpty) req.artist,
                                  if (req.requester.isNotEmpty)
                                    'Req: ${req.requester}',
                                ].join(' / '),
                              ),
                              trailing: Wrap(
                                spacing: 4,
                                children: [
                                  IconButton(
                                    tooltip: 'この曲を今すぐ歌う',
                                    icon: Icon(Icons.play_arrow,
                                        size: 18, color: p.accent),
                                    onPressed: () => widget.controller
                                        .setlistPromoteRequest(req.id),
                                  ),
                                  IconButton(
                                    tooltip: '削除',
                                    icon: Icon(Icons.delete_outline,
                                        size: 18, color: p.textMuted),
                                    onPressed: () => widget.controller
                                        .setlistRemoveRequest(req.id),
                                  ),
                                ],
                              ),
                            ),
                      ],
                    ),
                  ),
                ),
              ),
              const SizedBox(width: 14),
              Expanded(
                child: Card(
                  child: Padding(
                    padding: const EdgeInsets.all(14),
                    child: Column(
                      crossAxisAlignment: CrossAxisAlignment.start,
                      children: [
                        Row(
                          children: [
                            Text(
                              '歌唱済みセットリスト（${sl.sungSongs.length}曲）',
                              style: TextStyle(
                                fontWeight: FontWeight.w800,
                                color: p.textPrimary,
                              ),
                            ),
                            const Spacer(),
                            if (sl.sungSongs.isNotEmpty ||
                                sl.requests.isNotEmpty ||
                                sl.currentSong != null)
                              TextButton(
                                onPressed: widget.controller.setlistClearAll,
                                child: const Text('全クリア'),
                              ),
                          ],
                        ),
                        const SizedBox(height: 8),
                        if (sl.sungSongs.isEmpty)
                          Text(
                            'まだ歌唱済みの曲はありません。',
                            style: TextStyle(fontSize: 12, color: p.textMuted),
                          )
                        else
                          for (var i = 0; i < sl.sungSongs.length; i++)
                            ListTile(
                              dense: true,
                              contentPadding: EdgeInsets.zero,
                              leading: Text(
                                '#${i + 1}',
                                style: TextStyle(
                                  fontWeight: FontWeight.w800,
                                  color: p.accent,
                                ),
                              ),
                              title: Text(sl.sungSongs[i].title),
                              subtitle: sl.sungSongs[i].artist.isNotEmpty
                                  ? Text(sl.sungSongs[i].artist)
                                  : null,
                              trailing: IconButton(
                                icon: Icon(Icons.close,
                                    size: 16, color: p.textMuted),
                                onPressed: () => widget.controller
                                    .setlistRemoveSung(sl.sungSongs[i].id),
                              ),
                            ),
                      ],
                    ),
                  ),
                ),
              ),
            ],
          ),
          const SizedBox(height: 14),
          Card(
            child: Padding(
              padding: const EdgeInsets.all(14),
              child: Column(
                children: [
                  Row(
                    children: [
                      Expanded(
                        child: TextField(
                          controller: _setlistTitleCtrl,
                          decoration: const InputDecoration(
                            labelText: 'ボード見出し（例: LIVE SETLIST）',
                            isDense: true,
                          ),
                        ),
                      ),
                      const SizedBox(width: 12),
                      Expanded(
                        child: TextField(
                          controller: _reqPrefixCtrl,
                          decoration: const InputDecoration(
                            labelText: 'チャット取り込みコマンド（例: !req）',
                            isDense: true,
                          ),
                        ),
                      ),
                    ],
                  ),
                  Row(
                    children: [
                      Expanded(
                        child: SwitchListTile(
                          dense: true,
                          contentPadding: EdgeInsets.zero,
                          value: _acceptChatRequests,
                          onChanged: (v) =>
                              setState(() => _acceptChatRequests = v),
                          title: const Text('コメントからリクエストを自動取り込み'),
                        ),
                      ),
                      Expanded(
                        child: SwitchListTile(
                          dense: true,
                          contentPadding: EdgeInsets.zero,
                          value: _showRequestsOnOverlay,
                          onChanged: (v) =>
                              setState(() => _showRequestsOnOverlay = v),
                          title: const Text('OBS オーバーレイに待機リクエストも表示'),
                        ),
                      ),
                      FilledButton.tonalIcon(
                        onPressed: _saveSetlistSettings,
                        icon: const Icon(Icons.save_outlined, size: 16),
                        label: const Text('設定を保存'),
                      ),
                    ],
                  ),
                ],
              ),
            ),
          ),
        ],
      ),
    );
  }

  Widget _buildArcadeTab(StosupPalette p) {
    final ar = widget.controller.stageArcade;
    return SingleChildScrollView(
      padding: const EdgeInsets.all(20),
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.start,
        children: [
          _buildUrlBar(p, 'ルーレット＆ミニゲーム', '/overlay/arcade'),
          const SizedBox(height: 16),
          Card(
            child: Padding(
              padding: const EdgeInsets.all(16),
              child: Column(
                crossAxisAlignment: CrossAxisAlignment.start,
                children: [
                  Row(
                    children: [
                      Text(
                        'トピックルーレット',
                        style: TextStyle(
                          fontSize: 15,
                          fontWeight: FontWeight.w800,
                          color: p.textPrimary,
                        ),
                      ),
                      const Spacer(),
                      FilledButton.icon(
                        onPressed: () async {
                          await _saveArcadeSettings();
                          await widget.controller.spinTopicRoulette();
                        },
                        icon: const Icon(Icons.casino_outlined, size: 18),
                        label: const Text('ルーレットを回す'),
                      ),
                      const SizedBox(width: 8),
                      OutlinedButton(
                        onPressed: widget.controller.clearStageArcadeDisplay,
                        child: const Text('画面クリア'),
                      ),
                    ],
                  ),
                  if (ar.lastRoulette != null) ...[
                    const SizedBox(height: 12),
                    Container(
                      width: double.infinity,
                      padding: const EdgeInsets.all(14),
                      decoration: BoxDecoration(
                        color: p.accent.withValues(alpha: 0.14),
                        borderRadius: BorderRadius.circular(10),
                        border: Border.all(color: p.accent),
                      ),
                      child: Row(
                        children: [
                          Icon(Icons.star, color: p.accent),
                          const SizedBox(width: 10),
                          Expanded(
                            child: Text(
                              '当選トピック: ${ar.lastRoulette!.winner}',
                              style: TextStyle(
                                fontSize: 16,
                                fontWeight: FontWeight.w800,
                                color: p.textPrimary,
                              ),
                            ),
                          ),
                        ],
                      ),
                    ),
                  ],
                  const SizedBox(height: 12),
                  TextField(
                    controller: _rouletteTitleCtrl,
                    decoration: const InputDecoration(
                      labelText: 'ルーレットタイトル',
                      isDense: true,
                    ),
                  ),
                  const SizedBox(height: 10),
                  TextField(
                    controller: _rouletteItemsCtrl,
                    maxLines: 5,
                    decoration: const InputDecoration(
                      labelText: '候補トピック一覧（1行につき1項目）',
                      alignLabelWithHint: true,
                    ),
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
                    value: _minigameEnabled,
                    onChanged: (v) => setState(() => _minigameEnabled = v),
                    title: const Text('視聴者コメント連動ミニゲームを有効にする'),
                    subtitle: const Text(
                      'コマンド例: !おみくじ / !dice / !2d6 / !1d100 / !じゃんけん グー',
                    ),
                  ),
                  const SizedBox(height: 8),
                  Wrap(
                    spacing: 10,
                    children: [
                      FilterChip(
                        label: const Text('!おみくじ'),
                        selected: _allowOmikuji,
                        onSelected: (v) => setState(() => _allowOmikuji = v),
                      ),
                      FilterChip(
                        label: const Text('!ダイス / !NdM'),
                        selected: _allowDice,
                        onSelected: (v) => setState(() => _allowDice = v),
                      ),
                      FilterChip(
                        label: const Text('!じゃんけん'),
                        selected: _allowJanken,
                        onSelected: (v) => setState(() => _allowJanken = v),
                      ),
                    ],
                  ),
                  const SizedBox(height: 10),
                  Text('同一ユーザー連打クールダウン: $_cooldownSec 秒'),
                  Slider(
                    value: _cooldownSec.toDouble(),
                    min: 0,
                    max: 60,
                    divisions: 12,
                    onChanged: (v) => setState(() => _cooldownSec = v.round()),
                  ),
                  Align(
                    alignment: Alignment.centerRight,
                    child: FilledButton.icon(
                      onPressed: _saveArcadeSettings,
                      icon: const Icon(Icons.save_outlined, size: 16),
                      label: const Text('ルーレット・ミニゲーム設定を保存'),
                    ),
                  ),
                  if (ar.recentResults.isNotEmpty) ...[
                    const Divider(height: 24),
                    Text(
                      '直近のミニゲーム結果（最新${ar.recentResults.length}件）',
                      style: TextStyle(
                        fontWeight: FontWeight.w800,
                        color: p.textPrimary,
                      ),
                    ),
                    const SizedBox(height: 8),
                    for (final r in ar.recentResults.take(6))
                      ListTile(
                        dense: true,
                        contentPadding: EdgeInsets.zero,
                        leading: Icon(
                          r.gameKind == 'dice'
                              ? Icons.casino
                              : (r.gameKind == 'janken'
                                  ? Icons.front_hand_outlined
                                  : Icons.auto_awesome),
                          size: 18,
                          color: AppTheme.parseCssHex(
                            r.accentColor,
                            fallback: p.accent,
                          ),
                        ),
                        title: Text('${r.userName} — ${r.headline}'),
                        subtitle: Text(r.detail),
                      ),
                  ],
                ],
              ),
            ),
          ),
        ],
      ),
    );
  }
}
