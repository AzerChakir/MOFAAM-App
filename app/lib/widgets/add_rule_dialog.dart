import 'package:material_ui/material_ui.dart';

import '../daemon/models.dart';

class NewRule {
  NewRule({
    required this.blocklist,
    required this.type,
    required this.value,
    required this.exception,
    required this.alwaysOn,
  });
  final String blocklist;
  final RuleType type;
  final String value;
  final bool exception;
  final bool alwaysOn;
}

/// Adds a rule to [list], or creates a new list with its first rule when
/// [list] is null.
Future<NewRule?> showAddRuleDialog(
  BuildContext context, {
  Blocklist? list,
  required List<String> categories,
}) {
  return showDialog<NewRule>(
    context: context,
    builder: (_) => AddRuleDialog(list: list, categories: categories),
  );
}

class AddRuleDialog extends StatefulWidget {
  const AddRuleDialog({super.key, this.list, required this.categories});
  final Blocklist? list;
  final List<String> categories;

  @override
  State<AddRuleDialog> createState() => _AddRuleDialogState();
}

class _AddRuleDialogState extends State<AddRuleDialog> {
  final _name = TextEditingController();
  final _value = TextEditingController();
  RuleType _type = RuleType.domain;
  String? _category;
  bool _exception = false;
  bool _alwaysOn = false;

  bool get _creating => widget.list == null;

  @override
  void initState() {
    super.initState();
    _name.addListener(() => setState(() {}));
    _value.addListener(() => setState(() {}));
    if (widget.categories.isNotEmpty) _category = widget.categories.first;
  }

  @override
  void dispose() {
    _name.dispose();
    _value.dispose();
    super.dispose();
  }

  String get _ruleValue =>
      _type == RuleType.category ? (_category ?? '') : _value.text.trim();

  bool get _ready =>
      (!_creating || _name.text.trim().isNotEmpty) && _ruleValue.isNotEmpty;

  @override
  Widget build(BuildContext context) {
    final theme = Theme.of(context);
    final protected = widget.list?.protected ?? false;
    return AlertDialog(
      title: Text(_creating ? 'New blocklist' : 'Add to ${widget.list!.name}'),
      content: SizedBox(
        width: 480,
        child: SingleChildScrollView(
          child: Column(
            mainAxisSize: MainAxisSize.min,
            crossAxisAlignment: CrossAxisAlignment.start,
            children: [
              if (_creating) ...[
                TextField(
                  key: const Key('rule-list-name'),
                  controller: _name,
                  autofocus: true,
                  decoration: const InputDecoration(
                    border: OutlineInputBorder(),
                    labelText: 'Name, for example Deep Work',
                  ),
                ),
                const SizedBox(height: 8),
                SwitchListTile(
                  contentPadding: EdgeInsets.zero,
                  title: const Text('Always on'),
                  subtitle: const Text(
                    'Blocks all the time, not only during sessions',
                  ),
                  value: _alwaysOn,
                  onChanged: (v) => setState(() => _alwaysOn = v),
                ),
                const SizedBox(height: 8),
              ],
              SegmentedButton<RuleType>(
                key: const Key('rule-type'),
                segments: const [
                  ButtonSegment(value: RuleType.domain, label: Text('Website')),
                  ButtonSegment(
                    value: RuleType.category,
                    label: Text('Category'),
                  ),
                  ButtonSegment(
                    value: RuleType.urlPattern,
                    label: Text('Page pattern'),
                  ),
                ],
                selected: {_type},
                onSelectionChanged: (s) => setState(() => _type = s.first),
              ),
              const SizedBox(height: 16),
              if (_type == RuleType.category)
                Wrap(
                  spacing: 8,
                  children: [
                    for (final c in widget.categories)
                      ChoiceChip(
                        label: Text(c),
                        selected: _category == c,
                        onSelected: (_) => setState(() => _category = c),
                      ),
                  ],
                )
              else
                TextField(
                  key: const Key('rule-value'),
                  controller: _value,
                  autofocus: !_creating,
                  decoration: InputDecoration(
                    border: const OutlineInputBorder(),
                    labelText: _type == RuleType.domain
                        ? 'Website, for example reddit.com'
                        : 'For example youtube.com/shorts/*',
                    helperText: _type == RuleType.domain
                        ? 'Also blocks its subdomains, such as old.reddit.com'
                        : 'Takes effect once the browser extension arrives (M4)',
                  ),
                ),
              if (_type == RuleType.category && _category == 'adult')
                Padding(
                  padding: const EdgeInsets.only(top: 8),
                  child: Text(
                    'Also keeps Google, Bing and YouTube in SafeSearch, and blocks search engines that '
                    "can't enforce it.",
                    style: theme.textTheme.bodySmall,
                  ),
                ),
              if (_type != RuleType.category) ...[
                const SizedBox(height: 8),
                SwitchListTile(
                  contentPadding: EdgeInsets.zero,
                  title: const Text('Allow instead of block'),
                  subtitle: Text(
                    protected ? 'Available after this session' : 'An exception inside this list, such as one lecture video',
                  ),
                  value: _exception,
                  onChanged: protected
                      ? null
                      : (v) => setState(() => _exception = v),
                ),
              ],
              const SizedBox(height: 8),
              Text(
                'App rules arrive with app blocking (M5).',
                style: theme.textTheme.bodySmall,
              ),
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
          key: const Key('rule-confirm'),
          onPressed: !_ready
              ? null
              : () => Navigator.of(context).pop(
                  NewRule(
                    blocklist: _creating
                        ? _name.text.trim()
                        : widget.list!.name,
                    type: _type,
                    value: _ruleValue,
                    exception: _type != RuleType.category && _exception,
                    alwaysOn: _alwaysOn,
                  ),
                ),
          child: Text(_creating ? 'Create' : 'Add'),
        ),
      ],
    );
  }
}
