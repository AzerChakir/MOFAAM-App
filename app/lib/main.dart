import 'package:material_ui/material_ui.dart';

import 'daemon/client.dart';
import 'screens/home.dart';
import 'state/app_state.dart';
import 'theme/theme.dart';

void main() {
  runApp(MofaamApp(state: AppState(SocketDaemonClient())..refresh()));
}

class MofaamApp extends StatelessWidget {
  const MofaamApp({super.key, required this.state});
  final AppState state;

  @override
  Widget build(BuildContext context) {
    return MaterialApp(
      title: 'MOFAAM',
      debugShowCheckedModeBanner: false,
      theme: mofaamTheme(Brightness.light),
      darkTheme: mofaamTheme(Brightness.dark),
      themeMode: ThemeMode.system,
      home: HomeScreen(state: state),
    );
  }
}
