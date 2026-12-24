import 'dart:js_interop';

import 'package:flutter_web_plugins/url_strategy.dart';
import 'package:web/web.dart' as web;

void usePathAddresses() => usePathUrlStrategy();

/// The engine wraps the app's state: `{serialCount: 3, state: …}`. It
/// delivers the inner one with Back and Forward, but not at launch.
Object? initialHistoryState() {
  final state = web.window.history.state.dartify();
  return state is Map ? state['state'] : null;
}

void historyGo(int delta) => web.window.history.go(delta);
