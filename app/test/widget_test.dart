import 'package:flutter_test/flutter_test.dart';
import 'package:material_ui/material_ui.dart';
import 'package:mofaam/daemon/models.dart';
import 'package:mofaam/main.dart';
import 'package:mofaam/state/app_state.dart';
import 'package:mofaam/widgets/challenge_dialog.dart';

import 'fake_client.dart';

Future<(FakeClient, AppState)> pumpApp(
  WidgetTester tester, {
  FakeClient? fake,
}) async {
  final client = fake ?? FakeClient();
  final state = AppState(client, poll: const Duration(days: 1));
  await state.refresh();
  tester.view.physicalSize = const Size(1200, 900);
  tester.view.devicePixelRatio = 1;
  addTearDown(tester.view.reset);
  addTearDown(state.dispose);
  await tester.pumpWidget(MofaamApp(state: state));
  await tester.pumpAndSettle();
  return (client, state);
}

void main() {
  test('NoPasteFormatter lets typing through and refuses pasting', () {
    final f = NoPasteFormatter();
    const empty = TextEditingValue.empty;
    const one = TextEditingValue(text: 'a');
    expect(f.formatEditUpdate(empty, one).text, 'a');
    const pasted = TextEditingValue(text: 'abcdef');
    expect(f.formatEditUpdate(one, pasted).text, 'a');
    expect(f.formatEditUpdate(pasted, one).text, 'a'); // deleting is fine
  });

  test('a list is protected only under friction or locked', () {
    Blocklist list(LockLevel? l) =>
        Blocklist(id: 1, name: 'S', alwaysOn: false, rules: [], sessionLock: l);
    final block = Rule(
      id: 1,
      type: RuleType.domain,
      value: 'a.com',
      exception: false,
    );
    final allow = Rule(
      id: 2,
      type: RuleType.domain,
      value: 'b.a.com',
      exception: true,
    );
    expect(list(null).canRemove(block), isTrue);
    expect(list(LockLevel.off).canRemove(block), isTrue);
    expect(list(LockLevel.friction).canRemove(block), isFalse);
    expect(list(LockLevel.locked).canRemove(block), isFalse);
    expect(list(LockLevel.locked).canRemove(allow), isTrue);
  });

  testWidgets('shows a calm message when the daemon is not running', (
    tester,
  ) async {
    final state = AppState(_DeadClient(), poll: const Duration(days: 1));
    await state.refresh();
    addTearDown(state.dispose);
    await tester.pumpWidget(MofaamApp(state: state));
    await tester.pumpAndSettle();
    expect(
      find.text("MOFAAM's protection service isn't running"),
      findsOneWidget,
    );
  });

  testWidgets(
    'create a blocklist, start a friction session, end it by typing',
    (tester) async {
      final (fake, _) = await pumpApp(tester);

      // Blocklists: create "Social" with reddit.com.
      await tester.tap(find.text('Blocklists'));
      await tester.pumpAndSettle();
      await tester.tap(find.byKey(const Key('new-blocklist')));
      await tester.pumpAndSettle();
      await tester.enterText(find.byKey(const Key('rule-list-name')), 'Social');
      await tester.enterText(find.byKey(const Key('rule-value')), 'reddit.com');
      await tester.pump();
      final confirm = tester.widget<FilledButton>(
        find.byKey(const Key('rule-confirm')),
      );
      expect(confirm.onPressed, isNotNull);
      await tester.tap(find.byKey(const Key('rule-confirm')));
      await tester.pumpAndSettle();
      expect(find.byType(AlertDialog), findsNothing);
      expect(find.text('reddit.com'), findsOneWidget);
      expect(fake.lists.single.rules.single.value, 'reddit.com');

      // Focus: start a friction session on it.
      await tester.tap(find.text('Focus'));
      await tester.pumpAndSettle();
      await tester.tap(find.byKey(const Key('start-session')));
      await tester.pumpAndSettle();
      await tester.tap(find.text('Friction'));
      await tester.pumpAndSettle();
      await tester.tap(find.byKey(const Key('start-confirm')));
      await tester.pumpAndSettle();
      expect(find.text('00:50:00'), findsOneWidget);
      expect(find.text('Lock: Friction'), findsOneWidget);

      // The rule can't be removed while the session runs.
      await tester.tap(find.text('Blocklists'));
      await tester.pumpAndSettle();
      final remove = tester.widget<IconButton>(
        find.byKey(const Key('remove-1')),
      );
      expect(remove.onPressed, isNull);
      expect(find.text('You chose to protect this time'), findsOneWidget);

      // End it: the challenge must be typed.
      await tester.tap(find.text('Focus'));
      await tester.pumpAndSettle();
      await tester.tap(find.byKey(const Key('end-session')));
      await tester.pumpAndSettle();
      expect(find.byKey(const Key('challenge-text')), findsOneWidget);
      await tester.enterText(find.byKey(const Key('challenge-input')), 'a');
      await tester.enterText(find.byKey(const Key('challenge-input')), 'ab');
      await tester.enterText(find.byKey(const Key('challenge-input')), 'abc');
      await tester.tap(find.text('Submit'));
      await tester.pumpAndSettle();
      expect(fake.session, isNull);
      expect(find.text('Ready when you are'), findsOneWidget);
    },
  );

  testWidgets('a locked session offers only the emergency exit', (
    tester,
  ) async {
    final fake = FakeClient()..exitWait = 1800;
    await fake.addRule(
      blocklist: 'Deep Work',
      type: RuleType.category,
      value: 'social',
    );
    await fake.startSession(
      blocklist: 'Deep Work',
      minutes: 60,
      lock: LockLevel.locked,
    );
    await pumpApp(tester, fake: fake);
    expect(find.byKey(const Key('end-session')), findsNothing);
    expect(find.text('You chose to protect this time.'), findsOneWidget);
    await tester.tap(find.byKey(const Key('emergency-exit')));
    await tester.pumpAndSettle();
    expect(find.textContaining('Take a breath'), findsOneWidget);
    expect(fake.session, isNotNull);
  });

  testWidgets('statistics show totals, bars and a table', (tester) async {
    await pumpApp(tester);
    await tester.tap(find.text('Statistics'));
    await tester.pumpAndSettle();
    expect(find.text('3 h 30 min'), findsOneWidget); // 0+10+...+60 min
    expect(find.text('21'), findsOneWidget); // 0+1+...+6 blocked
    await tester.tap(find.byTooltip('Show as table'));
    await tester.pumpAndSettle();
    expect(find.byType(DataTable), findsOneWidget);
  });

  testWidgets('dark theme builds', (tester) async {
    tester.platformDispatcher.platformBrightnessTestValue = Brightness.dark;
    addTearDown(tester.platformDispatcher.clearPlatformBrightnessTestValue);
    await pumpApp(tester);
    final ctx = tester.element(find.text('Ready when you are'));
    expect(Theme.of(ctx).brightness, Brightness.dark);
  });
}

class _DeadClient extends FakeClient {
  @override
  Future<SessionStatus?> status() async => throw const SocketExceptionLike();
}

class SocketExceptionLike implements Exception {
  const SocketExceptionLike();
}
