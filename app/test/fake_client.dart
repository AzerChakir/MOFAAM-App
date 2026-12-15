import 'package:mofaam/daemon/client.dart';
import 'package:mofaam/daemon/models.dart';

/// An in-memory daemon with the same rules as the real one, for widget tests.
class FakeClient implements DaemonClient {
  SessionStatus? session;
  final lists = <Blocklist>[];
  int _nextRule = 1;
  String challenge = 'abc';
  int exitWait = 0;
  bool exitRequested = false;

  LockLevel? _lockOf(String name) =>
      session?.blocklist == name ? session!.lockLevel : null;

  Blocklist _view(Blocklist l) => Blocklist(
    id: l.id,
    name: l.name,
    alwaysOn: l.alwaysOn,
    rules: l.rules,
    sessionLock: _lockOf(l.name),
  );

  void _replace(Blocklist l) {
    lists.removeWhere((x) => x.id == l.id);
    lists.add(l);
  }

  @override
  Future<SessionStatus?> status() async => session;

  @override
  Future<void> startSession({
    required String blocklist,
    required int minutes,
    required LockLevel lock,
  }) async {
    if (session != null) {
      throw ApiException('already_running', 'A session is already running.');
    }
    session = SessionStatus(
      blocklist: blocklist,
      lockLevel: lock,
      state: lock == LockLevel.locked ? 'locked' : 'active',
      elapsedS: 0,
      remainingS: minutes * 60,
    );
  }

  @override
  Future<ChallengeResult> stopSession({String? response}) async {
    final s = session;
    if (s == null) throw ApiException('no_session', 'No session is running.');
    if (s.lockLevel == LockLevel.locked) {
      throw ApiException('locked', 'You chose to protect this time.');
    }
    if (s.lockLevel == LockLevel.friction && response != challenge) {
      return Challenge(challenge);
    }
    session = null;
    return Ended();
  }

  @override
  Future<ChallengeResult> emergencyExit({String? response}) async {
    if (!exitRequested) {
      exitRequested = true;
      if (exitWait > 0) return Waiting(exitWait);
    }
    if (response != challenge) return Challenge(challenge);
    session = null;
    return Ended();
  }

  @override
  Future<(List<Blocklist>, List<String>)> listBlocklists() async =>
      ([for (final l in lists) _view(l)], ['adult', 'gambling', 'social']);

  @override
  Future<Blocklist> addRule({
    required String blocklist,
    required RuleType type,
    required String value,
    bool exception = false,
    bool alwaysOn = false,
  }) async {
    final existing = lists.where((l) => l.name == blocklist).firstOrNull;
    final list =
        existing ??
        Blocklist(
          id: lists.length + 1,
          name: blocklist,
          alwaysOn: alwaysOn,
          rules: [],
        );
    if (exception && _view(list).protected) {
      throw ApiException('locked', 'You chose to protect this time.');
    }
    final updated = Blocklist(
      id: list.id,
      name: list.name,
      alwaysOn: list.alwaysOn,
      rules: [
        ...list.rules,
        Rule(id: _nextRule++, type: type, value: value, exception: exception),
      ],
    );
    _replace(updated);
    return _view(updated);
  }

  @override
  Future<Blocklist> removeRule(int ruleId) async {
    final list = lists.firstWhere((l) => l.rules.any((r) => r.id == ruleId));
    final rule = list.rules.firstWhere((r) => r.id == ruleId);
    if (!_view(list).canRemove(rule)) {
      throw ApiException('locked', 'You chose to protect this time.');
    }
    final updated = Blocklist(
      id: list.id,
      name: list.name,
      alwaysOn: list.alwaysOn,
      rules: list.rules.where((r) => r.id != ruleId).toList(),
    );
    _replace(updated);
    return _view(updated);
  }

  @override
  Future<List<DayStats>> stats(int days) async => [
    for (var i = 0; i < days; i++)
      DayStats(
        date: '2026-12-${(i + 1).toString().padLeft(2, '0')}',
        focusS: i * 600,
        blocked: i,
        blockedByList: {'Social': i},
      ),
  ];
}
