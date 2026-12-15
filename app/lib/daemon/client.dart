import 'dart:async';
import 'dart:convert';
import 'dart:io';

import 'models.dart';

/// Talks to mofaamd. The app never enforces anything itself: it only asks.
abstract class DaemonClient {
  Future<SessionStatus?> status();
  Future<void> startSession({
    required String blocklist,
    required int minutes,
    required LockLevel lock,
  });
  Future<ChallengeResult> stopSession({String? response});
  Future<ChallengeResult> emergencyExit({String? response});
  Future<(List<Blocklist>, List<String>)> listBlocklists();
  Future<Blocklist> addRule({
    required String blocklist,
    required RuleType type,
    required String value,
    bool exception = false,
    bool alwaysOn = false,
  });
  Future<Blocklist> removeRule(int ruleId);
  Future<List<DayStats>> stats(int days);
}

/// Newline-delimited JSON over the daemon's Unix socket (architecture 6.1).
/// One short connection per request keeps it simple and robust to daemon
/// restarts.
class SocketDaemonClient implements DaemonClient {
  SocketDaemonClient([String? path])
    : path =
          path ?? Platform.environment['MOFAAM_SOCKET'] ?? '/run/mofaam.sock';

  final String path;
  int _nextId = 1;

  Future<dynamic> call(String method, [Map<String, dynamic>? params]) async {
    final socket = await Socket.connect(
      InternetAddress(path, type: InternetAddressType.unix),
      0,
      timeout: const Duration(seconds: 3),
    );
    try {
      final id = _nextId++;
      socket.write(
        '${jsonEncode({'id': id, 'method': method, 'params': params})}\n',
      );
      await socket.flush();
      final line = await socket
          .cast<List<int>>()
          .transform(utf8.decoder)
          .transform(const LineSplitter())
          .first
          .timeout(const Duration(seconds: 10));
      final reply = jsonDecode(line) as Map<String, dynamic>;
      final error = reply['error'];
      if (error is Map) {
        throw ApiException(error['code'] as String, error['message'] as String);
      }
      return reply['result'];
    } finally {
      socket.destroy();
    }
  }

  @override
  Future<SessionStatus?> status() async {
    final r = await call('status') as Map<String, dynamic>;
    final s = r['session'];
    return s == null ? null : SessionStatus.fromJson(s as Map<String, dynamic>);
  }

  @override
  Future<void> startSession({
    required String blocklist,
    required int minutes,
    required LockLevel lock,
  }) => call('start_session', {
    'blocklist': blocklist,
    'duration_minutes': minutes,
    'lock_level': lock.name,
  });

  @override
  Future<ChallengeResult> stopSession({String? response}) async =>
      ChallengeResult.fromJson(
        await call('stop_session', {'response': response})
            as Map<String, dynamic>,
      );

  @override
  Future<ChallengeResult> emergencyExit({String? response}) async =>
      ChallengeResult.fromJson(
        await call('request_emergency_exit', {'response': response})
            as Map<String, dynamic>,
      );

  @override
  Future<(List<Blocklist>, List<String>)> listBlocklists() async {
    final r = await call('list_blocklists') as Map<String, dynamic>;
    return (
      [
        for (final b in r['blocklists'] as List)
          Blocklist.fromJson(b as Map<String, dynamic>),
      ],
      [for (final c in r['categories'] as List) c as String],
    );
  }

  @override
  Future<Blocklist> addRule({
    required String blocklist,
    required RuleType type,
    required String value,
    bool exception = false,
    bool alwaysOn = false,
  }) async => Blocklist.fromJson(
    await call('add_rule', {
      'blocklist': blocklist,
      'target': {'type': type.wire, 'value': value},
      'exception': exception,
      if (alwaysOn) 'kind': 'always_on',
    }) as Map<String, dynamic>,
  );

  @override
  Future<Blocklist> removeRule(int ruleId) async => Blocklist.fromJson(
    await call('remove_rule', {'rule_id': ruleId}) as Map<String, dynamic>,
  );

  @override
  Future<List<DayStats>> stats(int days) async {
    final r = await call('stats', {'days': days}) as Map<String, dynamic>;
    return [
      for (final d in r['days'] as List)
        DayStats.fromJson(d as Map<String, dynamic>),
    ];
  }
}
