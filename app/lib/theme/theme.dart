import 'package:material_ui/material_ui.dart';

/// "Focus teal", the MOFAAM seed colour. The only colour defined in code:
/// every widget reads its colours from `Theme.of(context)`.
const focusTeal = Color(0xFF2F7A73);

ThemeData mofaamTheme(Brightness brightness) {
  return ThemeData(
    useMaterial3: true,
    colorScheme: ColorScheme.fromSeed(
      seedColor: focusTeal,
      brightness: brightness,
    ),
  );
}
