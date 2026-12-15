import 'package:flutter/services.dart';
import 'package:material_ui/material_ui.dart';

/// Refuses any edit that adds more than one character at once, so the
/// challenge has to be typed, not pasted (platform-limitations: "Friction
/// text").
class NoPasteFormatter extends TextInputFormatter {
  @override
  TextEditingValue formatEditUpdate(
    TextEditingValue oldValue,
    TextEditingValue newValue,
  ) {
    return newValue.text.length - oldValue.text.length > 1
        ? oldValue
        : newValue;
  }
}

/// Shows a challenge text and asks the user to type it. Returns what they
/// typed, or null if they chose to keep going.
Future<String?> showChallengeDialog(
  BuildContext context, {
  required String title,
  required String explanation,
  required String text,
}) {
  return showDialog<String>(
    context: context,
    barrierDismissible: false,
    builder: (_) =>
        ChallengeDialog(title: title, explanation: explanation, text: text),
  );
}

class ChallengeDialog extends StatefulWidget {
  const ChallengeDialog({
    super.key,
    required this.title,
    required this.explanation,
    required this.text,
  });

  final String title;
  final String explanation;
  final String text;

  @override
  State<ChallengeDialog> createState() => _ChallengeDialogState();
}

class _ChallengeDialogState extends State<ChallengeDialog> {
  final _controller = TextEditingController();

  @override
  void initState() {
    super.initState();
    _controller.addListener(() => setState(() {}));
  }

  @override
  void dispose() {
    _controller.dispose();
    super.dispose();
  }

  @override
  Widget build(BuildContext context) {
    final theme = Theme.of(context);
    final typed = _controller.text.length;
    final total = widget.text.length;
    return AlertDialog(
      title: Text(widget.title),
      content: SizedBox(
        width: 560,
        child: SingleChildScrollView(
          child: Column(
            mainAxisSize: MainAxisSize.min,
            crossAxisAlignment: CrossAxisAlignment.start,
            children: [
              Text(widget.explanation, style: theme.textTheme.bodyMedium),
              const SizedBox(height: 16),
              // Plain Text is not selectable, so it can't be copied.
              Container(
                key: const Key('challenge-text'),
                padding: const EdgeInsets.all(12),
                decoration: BoxDecoration(
                  color: theme.colorScheme.surfaceContainerHighest,
                  borderRadius: BorderRadius.circular(8),
                ),
                child: Text(
                  widget.text,
                  style: theme.textTheme.bodyLarge?.copyWith(
                    fontFamily: 'monospace',
                  ),
                ),
              ),
              const SizedBox(height: 16),
              TextField(
                key: const Key('challenge-input'),
                controller: _controller,
                autofocus: true,
                autocorrect: false,
                enableSuggestions: false,
                enableInteractiveSelection: false,
                contextMenuBuilder: null,
                inputFormatters: [NoPasteFormatter()],
                maxLines: null,
                style: theme.textTheme.bodyLarge?.copyWith(
                  fontFamily: 'monospace',
                ),
                decoration: InputDecoration(
                  border: const OutlineInputBorder(),
                  labelText: 'Type the text above',
                  helperText: '$typed of $total characters',
                ),
              ),
            ],
          ),
        ),
      ),
      actions: [
        FilledButton.tonal(
          onPressed: () => Navigator.of(context).pop(),
          child: const Text('Keep going'),
        ),
        TextButton(
          onPressed: typed == 0
              ? null
              : () => Navigator.of(context).pop(_controller.text),
          child: const Text('Submit'),
        ),
      ],
    );
  }
}
