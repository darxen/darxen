import 'dart:io';

/// `DARXEN_PROFILE` and friends from the process environment.
String? perfEnv(String name) => Platform.environment[name];

/// Resident memory, bytes.
int? perfRssBytes() => ProcessInfo.currentRss;

/// Peak resident memory, bytes.
int? perfMaxRssBytes() => ProcessInfo.maxRss;

/// User + system CPU time of the whole process (every thread, Rust's too),
/// microseconds; Linux and Android only (`/proc/self/stat`).
int? perfCpuMicros() {
  if (!Platform.isLinux && !Platform.isAndroid) return null;
  try {
    final stat = File('/proc/self/stat').readAsStringSync();
    // Fields after the command name, which is in parentheses and may hold
    // spaces: state is field 3, utime 14 and stime 15.
    final fields = stat.substring(stat.lastIndexOf(')') + 2).split(' ');
    final ticks = int.parse(fields[11]) + int.parse(fields[12]);
    // USER_HZ is 100 on every Linux the app runs on.
    return ticks * 10000;
  } on Object {
    return null;
  }
}

/// Threads in the process (Linux and Android).
int? perfThreadCount() {
  if (!Platform.isLinux && !Platform.isAndroid) return null;
  try {
    final stat = File('/proc/self/stat').readAsStringSync();
    final fields = stat.substring(stat.lastIndexOf(')') + 2).split(' ');
    return int.parse(fields[17]);
  } on Object {
    return null;
  }
}

/// Writes [text] to [path], creating its directory.
Future<void> perfWriteFile(String path, String text) async {
  final file = File(path);
  await file.parent.create(recursive: true);
  await file.writeAsString(text);
}

/// Where a trace is written when no path was given.
String? perfDefaultDir() {
  final env = Platform.environment;
  final xdg = env['XDG_CACHE_HOME'];
  final home = env['HOME'];
  final root = xdg != null && xdg.startsWith('/')
      ? '$xdg/darxen'
      : home != null
      ? '$home/.cache/darxen'
      : null;
  return root == null ? null : '$root/perf';
}

/// Ends the process (after `DARXEN_PROFILE_EXIT_AFTER`).
Never perfExit() => exit(0);

/// Natively the trace is written to a file instead (Ctrl+Shift+P).
void perfExpose(String Function() export) {}
