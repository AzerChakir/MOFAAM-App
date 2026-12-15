import 'package:material_ui/material_ui.dart';

import '../daemon/models.dart';
import '../state/app_state.dart';
import '../text.dart';

/// R22: focus time and blocked attempts per day. Counts only, kept on this
/// device (N1).
class StatsScreen extends StatefulWidget {
  const StatsScreen({super.key, required this.state});
  final AppState state;

  @override
  State<StatsScreen> createState() => _StatsScreenState();
}

class _StatsScreenState extends State<StatsScreen> {
  int _days = 7;
  bool _table = false;
  Future<List<DayStats>>? _future;

  @override
  void initState() {
    super.initState();
    _load();
  }

  void _load() {
    setState(() {
      _future = widget.state.client.stats(_days);
    });
  }

  @override
  Widget build(BuildContext context) {
    final theme = Theme.of(context);
    return ListView(
      padding: const EdgeInsets.all(24),
      children: [
        Row(
          children: [
            Expanded(
              child: Text('Statistics', style: theme.textTheme.headlineSmall),
            ),
            SegmentedButton<int>(
              segments: const [
                ButtonSegment(value: 7, label: Text('7 days')),
                ButtonSegment(value: 30, label: Text('30 days')),
              ],
              selected: {_days},
              onSelectionChanged: (s) {
                _days = s.first;
                _load();
              },
            ),
            const SizedBox(width: 8),
            IconButton(
              tooltip: _table ? 'Show charts' : 'Show as table',
              icon: Icon(_table ? Icons.bar_chart : Icons.table_rows),
              onPressed: () => setState(() => _table = !_table),
            ),
          ],
        ),
        const SizedBox(height: 16),
        FutureBuilder<List<DayStats>>(
          future: _future,
          builder: (context, snap) {
            if (snap.hasError) {
              return Text(
                "Statistics aren't available right now.",
                style: theme.textTheme.bodyLarge,
              );
            }
            final days = snap.data;
            if (days == null) {
              return const Center(child: CircularProgressIndicator());
            }
            final focus = days.fold<int>(0, (a, d) => a + d.focusS);
            final blocked = days.fold<int>(0, (a, d) => a + d.blocked);
            return Column(
              crossAxisAlignment: CrossAxisAlignment.stretch,
              children: [
                Row(
                  children: [
                    Expanded(
                      child: _Tile(
                        label: 'Focus time',
                        value: formatDuration(focus),
                      ),
                    ),
                    const SizedBox(width: 16),
                    Expanded(
                      child: _Tile(
                        label: 'Blocked attempts',
                        value: '$blocked',
                      ),
                    ),
                  ],
                ),
                const SizedBox(height: 24),
                if (_table)
                  _DayTable(days: days)
                else ...[
                  Text(
                    'Focus time per day',
                    style: theme.textTheme.titleMedium,
                  ),
                  const SizedBox(height: 8),
                  _Bars(
                    days: days,
                    value: (d) => d.focusS / 60,
                    label: (d) => formatDuration(d.focusS),
                    color: theme.colorScheme.primary,
                  ),
                  const SizedBox(height: 24),
                  Text(
                    'Blocked attempts per day',
                    style: theme.textTheme.titleMedium,
                  ),
                  const SizedBox(height: 8),
                  _Bars(
                    days: days,
                    value: (d) => d.blocked.toDouble(),
                    label: (d) => [
                      '${d.blocked} blocked',
                      for (final e in d.blockedByList.entries)
                        '${e.key}: ${e.value}',
                    ].join('\n'),
                    color: theme.colorScheme.tertiary,
                  ),
                ],
              ],
            );
          },
        ),
      ],
    );
  }
}

class _Tile extends StatelessWidget {
  const _Tile({required this.label, required this.value});
  final String label;
  final String value;

  @override
  Widget build(BuildContext context) {
    final theme = Theme.of(context);
    return Card(
      child: Padding(
        padding: const EdgeInsets.all(16),
        child: Column(
          crossAxisAlignment: CrossAxisAlignment.start,
          children: [
            Text(label, style: theme.textTheme.labelLarge),
            const SizedBox(height: 4),
            Text(value, style: theme.textTheme.headlineMedium),
          ],
        ),
      ),
    );
  }
}

/// A small one-series bar chart: one bar per day, value in a tooltip.
class _Bars extends StatelessWidget {
  const _Bars({
    required this.days,
    required this.value,
    required this.label,
    required this.color,
  });

  final List<DayStats> days;
  final double Function(DayStats) value;
  final String Function(DayStats) label;
  final Color color;

  static const _height = 120.0;

  @override
  Widget build(BuildContext context) {
    final theme = Theme.of(context);
    final max = days.map(value).fold<double>(0, (a, b) => b > a ? b : a);
    return SizedBox(
      height: _height + 24,
      child: Row(
        crossAxisAlignment: CrossAxisAlignment.end,
        children: [
          for (final d in days)
            Expanded(
              child: Tooltip(
                message: '${d.date}\n${label(d)}',
                child: Padding(
                  padding: const EdgeInsets.symmetric(horizontal: 1),
                  child: Column(
                    mainAxisAlignment: MainAxisAlignment.end,
                    children: [
                      Container(
                        height: max == 0
                            ? 0
                            : (value(d) / max * _height).clamp(
                                value(d) > 0 ? 2 : 0,
                                _height,
                              ),
                        decoration: BoxDecoration(
                          color: color,
                          borderRadius: const BorderRadius.vertical(
                            top: Radius.circular(4),
                          ),
                        ),
                      ),
                      Divider(
                        height: 1,
                        color: theme.colorScheme.outlineVariant,
                      ),
                      const SizedBox(height: 4),
                      Text(
                        days.length <= 7
                            ? d.date.substring(5)
                            : d.date.substring(8),
                        style: theme.textTheme.labelSmall,
                        maxLines: 1,
                      ),
                    ],
                  ),
                ),
              ),
            ),
        ],
      ),
    );
  }
}

class _DayTable extends StatelessWidget {
  const _DayTable({required this.days});
  final List<DayStats> days;

  @override
  Widget build(BuildContext context) {
    return DataTable(
      columns: const [
        DataColumn(label: Text('Day')),
        DataColumn(label: Text('Focus time'), numeric: true),
        DataColumn(label: Text('Blocked'), numeric: true),
      ],
      rows: [
        for (final d in days.reversed)
          DataRow(
            cells: [
              DataCell(Text(d.date)),
              DataCell(Text(formatDuration(d.focusS))),
              DataCell(Text('${d.blocked}')),
            ],
          ),
      ],
    );
  }
}
