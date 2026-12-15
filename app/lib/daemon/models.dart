/// Data the daemon sends and receives (see rust/src/api/mod.rs).
library;

enum LockLevel {
  off,
  friction,
  locked;

  static LockLevel parse(String? s) =>
      LockLevel.values.firstWhere((l) => l.name == s, orElse: () => off);

  String get label => switch (this) {
    off => 'Off',
    friction => 'Friction',
    locked => 'Locked',
  };
}

class ApiException implements Exception {
  ApiException(this.code, this.message);
  final String code;
  final String message;

  @override
  String toString() => message;
}

class SessionStatus {
  SessionStatus({
    required this.blocklist,
    required this.lockLevel,
    required this.state,
    required this.elapsedS,
    required this.remainingS,
    this.emergencyExitWaitS,
  });

  factory SessionStatus.fromJson(Map<String, dynamic> j) => SessionStatus(
    blocklist: j['blocklist'] as String,
    lockLevel: LockLevel.parse(j['lock_level'] as String?),
    state: j['state'] as String,
    elapsedS: (j['elapsed_s'] as num).toInt(),
    remainingS: (j['remaining_s'] as num).toInt(),
    emergencyExitWaitS: (j['emergency_exit_wait_s'] as num?)?.toInt(),
  );

  final String blocklist;
  final LockLevel lockLevel;
  final String state;
  final int elapsedS;
  final int remainingS;

  /// Set once the emergency exit was requested: seconds until its final step.
  final int? emergencyExitWaitS;

  int get totalS => elapsedS + remainingS;
}

enum RuleType {
  domain,
  urlPattern,
  app,
  category;

  static RuleType parse(String s) => switch (s) {
    'domain' => domain,
    'url_pattern' => urlPattern,
    'app' => app,
    _ => category,
  };

  String get wire => switch (this) {
    domain => 'domain',
    urlPattern => 'url_pattern',
    app => 'app',
    category => 'category',
  };

  String get label => switch (this) {
    domain => 'Website',
    urlPattern => 'Web address pattern',
    app => 'App',
    category => 'Category',
  };
}

class Rule {
  Rule({
    required this.id,
    required this.type,
    required this.value,
    required this.exception,
  });

  factory Rule.fromJson(Map<String, dynamic> j) {
    final target = j['target'] as Map<String, dynamic>;
    final type = RuleType.parse(target['type'] as String);
    final raw = target['value'];
    String value;
    if (raw is Map) {
      value =
          (raw['flatpak_id'] ??
                  raw['snap_name'] ??
                  raw['exe_path'] ??
                  raw['sha256'] ??
                  '')
              .toString();
    } else {
      value = raw.toString();
    }
    return Rule(
      id: (j['id'] as num).toInt(),
      type: type,
      value: value,
      exception: j['exception'] as bool? ?? false,
    );
  }

  final int id;
  final RuleType type;
  final String value;

  /// An exception allows something the list would otherwise block.
  final bool exception;
}

class Blocklist {
  Blocklist({
    required this.id,
    required this.name,
    required this.alwaysOn,
    required this.rules,
    this.sessionLock,
  });

  factory Blocklist.fromJson(Map<String, dynamic> j) => Blocklist(
    id: (j['id'] as num).toInt(),
    name: j['name'] as String,
    alwaysOn: j['kind'] == 'always_on',
    rules: [
      for (final r in j['rules'] as List)
        Rule.fromJson(r as Map<String, dynamic>),
    ],
    sessionLock: j['session_lock'] == null
        ? null
        : LockLevel.parse(j['session_lock'] as String),
  );

  final int id;
  final String name;
  final bool alwaysOn;
  final List<Rule> rules;

  /// Lock level of the running session that uses this list, if any.
  final LockLevel? sessionLock;

  /// While its session is at Friction or Locked, a list can only get
  /// stricter: no removing block rules, no new exceptions (R13).
  bool get protected =>
      sessionLock == LockLevel.friction || sessionLock == LockLevel.locked;

  /// Whether this rule's delete button is allowed right now.
  bool canRemove(Rule r) => r.exception || !protected;
}

class DayStats {
  DayStats({
    required this.date,
    required this.focusS,
    required this.blocked,
    required this.blockedByList,
  });

  factory DayStats.fromJson(Map<String, dynamic> j) => DayStats(
    date: j['date'] as String,
    focusS: (j['focus_s'] as num).toInt(),
    blocked: (j['blocked'] as num).toInt(),
    blockedByList: {
      for (final e in (j['blocked_by_list'] as Map<String, dynamic>).entries)
        e.key: (e.value as num).toInt(),
    },
  );

  final String date;
  final int focusS;
  final int blocked;
  final Map<String, int> blockedByList;
}

/// Answer to `stop_session` and `request_emergency_exit`.
sealed class ChallengeResult {
  static ChallengeResult fromJson(Map<String, dynamic> j) =>
      switch (j['outcome']) {
        'ended' => Ended(),
        'challenge' => Challenge(j['text'] as String),
        _ => Waiting((j['remaining_s'] as num).toInt()),
      };
}

class Ended extends ChallengeResult {}

class Challenge extends ChallengeResult {
  Challenge(this.text);
  final String text;
}

class Waiting extends ChallengeResult {
  Waiting(this.remainingS);
  final int remainingS;
}
