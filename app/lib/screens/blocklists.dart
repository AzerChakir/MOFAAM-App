import 'package:material_ui/material_ui.dart';

import '../daemon/models.dart';
import '../state/app_state.dart';
import '../widgets/add_rule_dialog.dart';

/// R21: lists and their rules. While a list's session is at Friction or
/// Locked it can only get stricter (R13); the daemon enforces this too.
class BlocklistsScreen extends StatefulWidget {
  const BlocklistsScreen({super.key, required this.state});
  final AppState state;

  @override
  State<BlocklistsScreen> createState() => _BlocklistsScreenState();
}

class _BlocklistsScreenState extends State<BlocklistsScreen> {
  int? _selectedId;

  AppState get state => widget.state;

  Blocklist? get _selected {
    final lists = state.blocklists;
    if (lists.isEmpty) return null;
    return lists.firstWhere(
      (l) => l.id == _selectedId,
      orElse: () => lists.first,
    );
  }

  Future<void> _add(Blocklist? list) async {
    final rule = await showAddRuleDialog(
      context,
      list: list,
      categories: state.categories,
    );
    if (rule == null) return;
    final err = await state.run(
      () => state.client
          .addRule(
            blocklist: rule.blocklist,
            type: rule.type,
            value: rule.value,
            exception: rule.exception,
            alwaysOn: rule.alwaysOn,
          )
          .then((l) => _selectedId = l.id),
    );
    if (err != null && mounted) {
      ScaffoldMessenger.of(context).showSnackBar(SnackBar(content: Text(err)));
    }
  }

  Future<void> _remove(Rule r) async {
    final err = await state.run(() => state.client.removeRule(r.id));
    if (err != null && mounted) {
      ScaffoldMessenger.of(context).showSnackBar(SnackBar(content: Text(err)));
    }
  }

  @override
  Widget build(BuildContext context) {
    final theme = Theme.of(context);
    final selected = _selected;
    return Row(
      crossAxisAlignment: CrossAxisAlignment.stretch,
      children: [
        SizedBox(
          width: 280,
          child: Column(
            crossAxisAlignment: CrossAxisAlignment.stretch,
            children: [
              Padding(
                padding: const EdgeInsets.all(16),
                child: FilledButton.tonalIcon(
                  key: const Key('new-blocklist'),
                  icon: const Icon(Icons.add),
                  label: const Text('New blocklist'),
                  onPressed: () => _add(null),
                ),
              ),
              Expanded(
                child: ListView(
                  children: [
                    for (final l in state.blocklists)
                      ListTile(
                        selected: l.id == selected?.id,
                        leading: Icon(
                          l.alwaysOn ? Icons.shield : Icons.list_alt,
                        ),
                        title: Text(l.name),
                        subtitle: Text(
                          l.alwaysOn ? 'Always on' : 'For sessions',
                        ),
                        trailing: l.protected
                            ? const Icon(Icons.lock, size: 18)
                            : null,
                        onTap: () => setState(() => _selectedId = l.id),
                      ),
                  ],
                ),
              ),
            ],
          ),
        ),
        const VerticalDivider(width: 1),
        Expanded(
          child: selected == null
              ? Center(
                  child: Text(
                    'No blocklists yet. Create one to start.',
                    style: theme.textTheme.bodyLarge,
                  ),
                )
              : _Detail(
                  list: selected,
                  onAdd: () => _add(selected),
                  onRemove: _remove,
                ),
        ),
      ],
    );
  }
}

class _Detail extends StatelessWidget {
  const _Detail({
    required this.list,
    required this.onAdd,
    required this.onRemove,
  });
  final Blocklist list;
  final VoidCallback onAdd;
  final void Function(Rule) onRemove;

  @override
  Widget build(BuildContext context) {
    final theme = Theme.of(context);
    return ListView(
      padding: const EdgeInsets.all(24),
      children: [
        Row(
          children: [
            Expanded(
              child: Text(list.name, style: theme.textTheme.headlineSmall),
            ),
            FilledButton.icon(
              key: const Key('add-rule'),
              icon: const Icon(Icons.add),
              label: const Text('Add'),
              onPressed: onAdd,
            ),
          ],
        ),
        if (list.protected)
          Padding(
            padding: const EdgeInsets.only(top: 12),
            child: Card(
              child: ListTile(
                leading: const Icon(Icons.lock),
                title: const Text('You chose to protect this time'),
                subtitle: Text(
                  'A ${list.sessionLock!.label.toLowerCase()} session is using this list. '
                  'You can add rules now and loosen it after the session.',
                ),
              ),
            ),
          ),
        const SizedBox(height: 16),
        if (list.rules.isEmpty)
          Text('No rules yet.', style: theme.textTheme.bodyLarge),
        for (final r in list.rules)
          ListTile(
            key: Key('rule-${r.id}'),
            leading: Icon(switch (r.type) {
              RuleType.domain => Icons.language,
              RuleType.category => Icons.category,
              RuleType.urlPattern => Icons.link,
              RuleType.app => Icons.apps,
            }),
            title: Text(r.value),
            subtitle: Text(
              [
                r.type.label,
                if (r.exception) 'allowed',
                if (r.type == RuleType.urlPattern)
                  'needs the browser extension (M4)',
                if (r.type == RuleType.app) 'app blocking arrives in M5',
              ].join(' · '),
            ),
            trailing: IconButton(
              key: Key('remove-${r.id}'),
              tooltip: list.canRemove(r)
                  ? 'Remove'
                  : 'Locked until the session ends',
              icon: const Icon(Icons.delete_outline),
              onPressed: list.canRemove(r) ? () => onRemove(r) : null,
            ),
          ),
      ],
    );
  }
}
