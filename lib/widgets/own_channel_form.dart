import 'package:material_ui/material_ui.dart';

import '../state/stosup_controller.dart';
import '../theme/app_theme.dart';

/// 自分のチャンネル（各配信サイトごとに任意）の入力フォーム。
/// 初回起動時の案内ダイアログと設定画面の両方で使う。
class OwnChannelForm extends StatefulWidget {
  const OwnChannelForm({
    super.key,
    required this.controller,
    this.onSaved,
    this.secondaryAction,
  });

  final StosupController controller;

  /// 保存に成功したときに呼ばれる
  final VoidCallback? onSaved;

  /// 保存ボタンの左に並べる補助ボタン（初回案内の「あとで設定する」など）
  final Widget? secondaryAction;

  @override
  State<OwnChannelForm> createState() => _OwnChannelFormState();
}

class _OwnChannelFormState extends State<OwnChannelForm> {
  late final TextEditingController _youtube;
  late final TextEditingController _twitch;
  late final TextEditingController _niconico;
  late final TextEditingController _twitcasting;
  bool _saving = false;

  @override
  void initState() {
    super.initState();
    final cfg = widget.controller.ownChannelConfig;
    _youtube = TextEditingController(text: cfg.youtubeInput);
    _twitch = TextEditingController(text: cfg.twitchLogin);
    _niconico = TextEditingController(text: cfg.niconicoId);
    _twitcasting = TextEditingController(text: cfg.twitcastingUserId);
  }

  @override
  void dispose() {
    _youtube.dispose();
    _twitch.dispose();
    _niconico.dispose();
    _twitcasting.dispose();
    super.dispose();
  }

  Future<void> _save() async {
    setState(() => _saving = true);
    final ok = await widget.controller.saveOwnChannelConfig(
      youtube: _youtube.text,
      twitch: _twitch.text,
      niconico: _niconico.text,
      twitcasting: _twitcasting.text,
    );
    if (!mounted) return;
    setState(() => _saving = false);
    if (ok) widget.onSaved?.call();
  }

  @override
  Widget build(BuildContext context) {
    final p = context.palette;
    final cfg = widget.controller.ownChannelConfig;

    Widget field({
      required Key key,
      required TextEditingController ctrl,
      required String label,
      required String hint,
      required IconData icon,
      required Color color,
      String? helper,
    }) {
      return Padding(
        padding: const EdgeInsets.only(bottom: 10),
        child: TextField(
          key: key,
          controller: ctrl,
          enabled: !_saving,
          decoration: InputDecoration(
            isDense: true,
            prefixIcon: Icon(icon, size: 18, color: color),
            labelText: label,
            hintText: hint,
            helperText: helper,
            helperStyle: TextStyle(fontSize: 11, color: p.textSecondary),
          ),
        ),
      );
    }

    return Column(
      crossAxisAlignment: CrossAxisAlignment.start,
      mainAxisSize: MainAxisSize.min,
      children: [
        Text(
          '配信しているチャンネルを登録すると、それ以外のチャンネルの配信に接続したときはコメントの取得・表示だけを行い、'
          'エールボックス・リスナー名簿・カウンター・抽選・OBS 表示などには反映しなくなります。'
          '同時に表示しているときに見分けられるよう、自分のチャンネルのコメントには薄い背景色が付きます。',
          style: TextStyle(fontSize: 12.5, color: p.textSecondary, height: 1.5),
        ),
        const SizedBox(height: 6),
        Text(
          'すべて任意です。1 つも登録しなければ今までどおり、接続したすべての配信を自分の配信として扱います。'
          '1 つでも登録すると、空欄のサイトの配信はすべて「他チャンネル（取得のみ）」になります。',
          style: TextStyle(fontSize: 12, color: p.textMuted),
        ),
        const SizedBox(height: 14),
        field(
          key: const Key('own_channel_youtube'),
          ctrl: _youtube,
          label: 'YouTube',
          hint: '例: https://www.youtube.com/@yourname または @yourname',
          icon: Icons.smart_display_outlined,
          color: const Color(0xFFFF0033),
          helper: cfg.youtubeChannelId.isEmpty
              ? null
              : 'チャンネル ID: ${cfg.youtubeChannelId}',
        ),
        field(
          key: const Key('own_channel_twitch'),
          ctrl: _twitch,
          label: 'Twitch',
          hint: '例: https://www.twitch.tv/yourname または yourname',
          icon: Icons.videogame_asset_outlined,
          color: const Color(0xFF9146FF),
        ),
        field(
          key: const Key('own_channel_niconico'),
          ctrl: _niconico,
          label: 'ニコニコ生放送',
          hint: '例: https://www.nicovideo.jp/user/12345678 または チャンネル ID (ch…)',
          icon: Icons.tv_outlined,
          color: p.textPrimary,
        ),
        field(
          key: const Key('own_channel_twitcasting'),
          ctrl: _twitcasting,
          label: 'ツイキャス',
          hint: '例: https://twitcasting.tv/c:yourname または c:yourname',
          icon: Icons.podcasts_outlined,
          color: const Color(0xFF0EA5E9),
        ),
        const SizedBox(height: 4),
        Row(
          mainAxisAlignment: MainAxisAlignment.end,
          children: [
            if (widget.secondaryAction != null) ...[
              widget.secondaryAction!,
              const SizedBox(width: 8),
            ],
            FilledButton.icon(
              onPressed: _saving ? null : _save,
              icon: _saving
                  ? const SizedBox(
                      width: 15,
                      height: 15,
                      child: CircularProgressIndicator(strokeWidth: 2),
                    )
                  : const Icon(Icons.save_outlined, size: 17),
              label: const Text('保存'),
            ),
          ],
        ),
      ],
    );
  }
}

/// 初回起動時に表示する「自分のチャンネル」登録案内（任意・スキップ可）
class OwnChannelSetupDialog extends StatelessWidget {
  const OwnChannelSetupDialog({super.key, required this.controller});

  final StosupController controller;

  @override
  Widget build(BuildContext context) {
    final p = context.palette;
    return AlertDialog(
      title: Row(
        children: [
          Icon(Icons.badge_outlined, color: p.accent),
          const SizedBox(width: 8),
          const Text('自分のチャンネルを登録（任意）'),
        ],
      ),
      content: SizedBox(
        width: 560,
        child: SingleChildScrollView(
          child: OwnChannelForm(
            controller: controller,
            onSaved: () => Navigator.of(context).pop(),
            secondaryAction: TextButton(
              onPressed: () {
                controller.skipOwnChannelSetup();
                Navigator.of(context).pop();
              },
              child: const Text('あとで設定する'),
            ),
          ),
        ),
      ),
    );
  }
}
