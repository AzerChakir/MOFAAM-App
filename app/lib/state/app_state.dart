import 'dart:async';

import 'package:material_ui/material_ui.dart';

import '../daemon/client.dart';
import '../daemon/models.dart';

/// What the app knows about the daemon. Polls the session every second so
/// the countdown stays right even if a schedule or the recovery command
/// changes things behind the app's back.
class AppState extends ChangeNotifier {
  AppState(this.client, {Duration poll = const Duration(seconds: 1)}) {
    _timer = Timer.periodic(poll, (_) => refreshStatus());
  }

  final DaemonClient client;
  Timer? _timer;

  /// False when the daemon can't be reached.
  bool connected = true;
  bool loaded = false;
  SessionStatus? session;
  List<Blocklist> blocklists = [];
  List<String> categories = [];

  Future<void> refreshStatus() async {
    try {
      final s = await client.status();
      final changed =
          !connected ||
          (s == null) != (session == null) ||
          s?.blocklist != session?.blocklist;
      session = s;
      connected = true;
      loaded = true;
      if (changed) await refreshBlocklists(notify: false);
    } on ApiException {
      connected = true;
    } catch (_) {
      connected = false;
      loaded = true;
    }
    notifyListeners();
  }

  Future<void> refreshBlocklists({bool notify = true}) async {
    try {
      final (lists, cats) = await client.listBlocklists();
      blocklists = lists;
      categories = cats;
    } catch (_) {
      // Shown through `connected` on the next status poll.
    }
    if (notify) notifyListeners();
  }

  Future<void> refresh() async {
    await refreshStatus();
    await refreshBlocklists();
  }

  /// Runs a request, then refreshes. Returns the daemon's refusal message,
  /// or null when it worked.
  Future<String?> run(Future<void> Function() action) async {
    try {
      await action();
      await refresh();
      return null;
    } on ApiException catch (e) {
      await refresh();
      return e.message;
    } catch (_) {
      connected = false;
      notifyListeners();
      return "MOFAAM's protection service isn't answering.";
    }
  }

  @override
  void dispose() {
    _timer?.cancel();
    super.dispose();
  }
}
