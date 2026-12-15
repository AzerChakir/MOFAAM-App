import 'package:material_ui/material_ui.dart';

import '../daemon/models.dart';
import '../text.dart';

class StartRequest {
  StartRequest(this.blocklist, this.minutes, this.lock);
  final String blocklist;
  final int minutes;
  final LockLevel lock;
}

const _presets = [25, 50, 90, 180];

Future<StartRequest?> showStartSessionDialog(
  BuildContext context,
  List<Blocklist> lists,
) {
  return showDialog<StartRequest>(
    context: context,
    builder: (_) => StartSessionDialog(lists: lists),
  );
}

class StartSessionDialog extends StatefulWidget {
  const StartSessionDialog({super.key, required this.lists});
  final List<Blocklist> lists;

  @override
  State<StartSessionDialog> createState() => _StartSessionDialogState();
}

class _StartSessionDialogState extends State<StartSessionDialog> {
  String? _list;
  int _minutes = 50;
  LockLevel _lock = LockLevel.off;

  List<Blocklist> get _sessionLists =>
      widget.lists.where((l) => !l.alwaysOn).toList();

  @override
  void initState() {
    super.initState();
    if (_sessionLists.isNotEmpty) _list = _sessionLists.first.name;
  }

  String get _lockHelp => switch (_lock) {
    LockLevel.off => 'You can end the session at any time.',
    LockLevel.friction => 'To end early, you type a 100-character text first.',
    LockLevel.locked =>
      "It can't be ended early, even after a restart. Only the emergency exit "
          '(a wait, then a long text) gets you out.',
  };

  @override
  Widget build(BuildContext context) {
    final theme = Theme.of(context);
    final lists = _sessionLists;
    return AlertDialog(
      title: const Text('Start a focus session'),
      content: SizedBox(
        width: 480,
        child: lists.isEmpty
            ? const Text(
                'Create a blocklist first, in Blocklists, so the session knows what to block.',
              )
            : SingleChildScrollView(
                child: Column(
                  mainAxisSize: MainAxisSize.min,
                  crossAxisAlignment: CrossAxisAlignment.start,
                  children: [
                    DropdownMenu<String>(
                      key: const Key('start-list'),
                      initialSelection: _list,
                      label: const Text('Blocklist'),
                      expandedInsets: EdgeInsets.zero,
                      onSelected: (v) => setState(() => _list = v),
                      dropdownMenuEntries: [
                        for (final l in lists)
                          DropdownMenuEntry(value: l.name, label: l.name),
                      ],
                    ),
                    const SizedBox(height: 24),
                    Text(
                      'Length: ${formatDuration(_minutes * 60)}',
                      style: theme.textTheme.titleSmall,
                    ),
                    const SizedBox(height: 8),
                    Wrap(
                      spacing: 8,
                      children: [
                        for (final m in _presets)
                          ChoiceChip(
                            label: Text(formatDuration(m * 60)),
                            selected: _minutes == m,
                            onSelected: (_) => setState(() => _minutes = m),
                          ),
                      ],
                    ),
                    Slider(
                      value: _minutes.toDouble(),
                      min: 15,
                      max: 24 * 60,
                      divisions: (24 * 60 - 15) ~/ 15,
                      label: formatDuration(_minutes * 60),
                      onChanged: (v) =>
                          setState(() => _minutes = (v / 15).round() * 15),
                    ),
                    const SizedBox(height: 16),
                    Text('Lock level', style: theme.textTheme.titleSmall),
                    const SizedBox(height: 8),
                    SegmentedButton<LockLevel>(
                      key: const Key('start-lock'),
                      segments: [
                        for (final l in LockLevel.values)
                          ButtonSegment(value: l, label: Text(l.label)),
                      ],
                      selected: {_lock},
                      onSelectionChanged: (s) =>
                          setState(() => _lock = s.first),
                    ),
                    const SizedBox(height: 8),
                    Text(_lockHelp, style: theme.textTheme.bodySmall),
                  ],
                ),
              ),
      ),
      actions: [
        TextButton(
          onPressed: () => Navigator.of(context).pop(),
          child: const Text('Cancel'),
        ),
        FilledButton(
          key: const Key('start-confirm'),
          onPressed: _list == null
              ? null
              : () =>
                    Navigator.of(context)
                        .pop(StartRequest(_list!, _minutes, _lock)),
          child: const Text('Start'),
        ),
      ],
    );
  }
}
