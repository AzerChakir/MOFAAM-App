import 'package:material_ui/material_ui.dart';

import '../daemon/models.dart';
import '../state/app_state.dart';
import '../text.dart';
import '../widgets/challenge_dialog.dart';
import '../widgets/start_session_dialog.dart';

/// R20: the current session, time left, lock level, and the way in and out.
class DashboardScreen extends StatelessWidget {
  const DashboardScreen({super.key, required this.state});
  final AppState state;

  @override
  Widget build(BuildContext context) {
    final s = state.session;
    return Center(
      child: ConstrainedBox(
        constraints: const BoxConstraints(maxWidth: 640),
        child: Padding(
          padding: const EdgeInsets.all(32),
          child: s == null
              ? _Idle(state: state)
              : _Running(state: state, session: s),
        ),
      ),
    );
  }
}

void _say(BuildContext context, String? message) {
  if (message == null || !context.mounted) return;
  ScaffoldMessenger.of(context).showSnackBar(SnackBar(content: Text(message)));
}

class _Idle extends StatelessWidget {
  const _Idle({required this.state});
  final AppState state;

  @override
  Widget build(BuildContext context) {
    final theme = Theme.of(context);
    return Column(
      mainAxisSize: MainAxisSize.min,
      children: [
        Icon(
          Icons.self_improvement,
          size: 64,
          color: theme.colorScheme.primary,
        ),
        const SizedBox(height: 24),
        Text('Ready when you are', style: theme.textTheme.headlineMedium),
        const SizedBox(height: 8),
        Text(
          'Pick a blocklist and give yourself some protected time.',
          style: theme.textTheme.bodyLarge,
          textAlign: TextAlign.center,
        ),
        const SizedBox(height: 32),
        FilledButton.icon(
          key: const Key('start-session'),
          icon: const Icon(Icons.play_arrow),
          label: const Text('Start a focus session'),
          onPressed: () async {
            final req = await showStartSessionDialog(context, state.blocklists);
            if (req == null) return;
            final err = await state.run(
              () => state.client.startSession(
                blocklist: req.blocklist,
                minutes: req.minutes,
                lock: req.lock,
              ),
            );
            if (context.mounted) _say(context, err);
          },
        ),
      ],
    );
  }
}

class _Running extends StatelessWidget {
  const _Running({required this.state, required this.session});
  final AppState state;
  final SessionStatus session;

  @override
  Widget build(BuildContext context) {
    final theme = Theme.of(context);
    final s = session;
    final progress = s.totalS == 0 ? 0.0 : s.elapsedS / s.totalS;
    return Column(
      mainAxisSize: MainAxisSize.min,
      children: [
        Text(s.blocklist, style: theme.textTheme.titleLarge),
        const SizedBox(height: 8),
        Chip(
          avatar: Icon(switch (s.lockLevel) {
            LockLevel.off => Icons.lock_open,
            LockLevel.friction => Icons.keyboard,
            LockLevel.locked => Icons.lock,
          }),
          label: Text('Lock: ${s.lockLevel.label}'),
        ),
        const SizedBox(height: 32),
        Text(
          formatClock(s.remainingS),
          key: const Key('time-left'),
          style: theme.textTheme.displayLarge?.copyWith(
            fontFeatures: const [FontFeature.tabularFigures()],
          ),
        ),
        Text('left', style: theme.textTheme.bodyLarge),
        const SizedBox(height: 24),
        LinearProgressIndicator(value: progress.clamp(0, 1)),
        const SizedBox(height: 32),
        if (s.lockLevel == LockLevel.locked)
          _LockedActions(state: state, session: s)
        else
          OutlinedButton(
            key: const Key('end-session'),
            onPressed: () => _stop(context),
            child: const Text('End session'),
          ),
      ],
    );
  }

  Future<void> _stop(BuildContext context) async {
    String? response;
    while (true) {
      final ChallengeResult r;
      try {
        r = await state.client.stopSession(response: response);
      } on ApiException catch (e) {
        if (context.mounted) _say(context, e.message);
        break;
      } catch (_) {
        if (context.mounted) {
          _say(context, "MOFAAM's protection service isn't answering.");
        }
        break;
      }
      if (r is! Challenge || !context.mounted) break;
      response = await showChallengeDialog(
        context,
        title: 'Take a moment',
        explanation:
            'To end this session early, type this text exactly. '
            'If you change your mind, keep going: the session continues.',
        text: r.text,
      );
      if (response == null) break;
    }
    await state.refresh();
  }
}

class _LockedActions extends StatelessWidget {
  const _LockedActions({required this.state, required this.session});
  final AppState state;
  final SessionStatus session;

  @override
  Widget build(BuildContext context) {
    final theme = Theme.of(context);
    final wait = session.emergencyExitWaitS;
    return Column(
      children: [
        Text(
          'You chose to protect this time.',
          style: theme.textTheme.titleMedium,
        ),
        const SizedBox(height: 16),
        if (wait != null && wait > 0)
          Text(
            'Emergency exit requested. The last step opens in ${formatDuration(wait)}.',
            key: const Key('exit-waiting'),
            style: theme.textTheme.bodyMedium,
          ),
        TextButton(
          key: const Key('emergency-exit'),
          onPressed: (wait != null && wait > 0) ? null : () => _exit(context),
          child: Text(
            wait == null ? 'Emergency exit' : 'Finish emergency exit',
          ),
        ),
      ],
    );
  }

  Future<void> _exit(BuildContext context) async {
    String? response;
    while (true) {
      final ChallengeResult r;
      try {
        r = await state.client.emergencyExit(response: response);
      } on ApiException catch (e) {
        if (context.mounted) _say(context, e.message);
        break;
      }
      if (!context.mounted) break;
      if (r is Waiting) {
        _say(
          context,
          'Take a breath. The last step opens in ${formatDuration(r.remainingS)}.',
        );
        break;
      }
      if (r is! Challenge) break;
      response = await showChallengeDialog(
        context,
        title: 'Emergency exit',
        explanation: 'This ends a locked session. It is recorded. Type this text exactly.',
        text: r.text,
      );
      if (response == null) break;
    }
    await state.refresh();
  }
}
