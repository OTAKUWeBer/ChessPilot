import 'dart:async';
import 'dart:isolate';
import 'dart:io';
import 'package:flutter/foundation.dart';
import 'android_platform.dart';
import 'native_client.dart';

/// The snapshot is presentation data; Rust owns all settings and session state.
class PilotController extends ChangeNotifier {
  final AndroidPlatform? android;
  PilotController({AndroidPlatform? android})
    : android = android ?? (Platform.isAndroid ? AndroidPlatform() : null);
  bool get isAndroid => android != null;
  Map<String, dynamic>? platformState;
  Map<String, dynamic> _resources = {};

  /// Extra paths sent with every initialize command, for tests that run outside the
  /// packaged app (for example ONNX Runtime's `runtime_path`).
  @visibleForTesting
  void addResources(Map<String, dynamic> values) => _resources.addAll(values);
  bool _connecting = false;
  bool _refreshingPlatform = false;
  bool _captureAttempted = false;
  NativeClient? _client;
  int? _session;
  Timer? _timer;
  Map<String, dynamic>? state;
  String? error;
  bool setupAttempted = false;
  bool _disposed = false;
  Future<void>? _closing;

  /// Maia download progress from 0 to 1 while it runs, otherwise null.
  double? humanProgress;
  String? humanError;
  bool _downloadingHuman = false;
  // initialize_human was sent and has not finished yet.
  bool _humanPending = false;
  // A fresh download is waiting for initialize_human to verify and install it.
  bool _humanDownloaded = false;

  void initialize({bool initializeEngine = true, NativeClient? client}) {
    if (_disposed || _session != null || _connecting || _closing != null) {
      return;
    }
    if (android != null) {
      unawaited(_initializeAndroid(initializeEngine, client));
      return;
    }
    try {
      _client = client ?? NativeClient.discover();
      final result = _client!.request({'command': 'open'});
      _session = result['session'] as int;
      state = result['state'] as Map<String, dynamic>;
      if (initializeEngine) command('initialize');
    } catch (e) {
      error = '$e';
    }
    notifyListeners();
  }

  Future<void> _initializeAndroid(
    bool initializeEngine,
    NativeClient? client,
  ) async {
    _connecting = true;
    try {
      final connected = await android!.connect();
      if (_disposed) return;
      _client = client ?? NativeClient.discover();
      _session = connected['session'] as int;
      state = connected['state'] as Map<String, dynamic>;
      _resources = connected['resources'] as Map<String, dynamic>;
      platformState = connected['platform'] as Map<String, dynamic>;
      if (initializeEngine &&
          state!['engine_ready'] != true &&
          state!['busy'] != true) {
        command('initialize_engine');
      }
      _timer ??= Timer.periodic(const Duration(milliseconds: 500), (_) {
        command('status');
        unawaited(refreshPlatform());
      });
    } catch (e) {
      if (!_disposed) error = '$e';
    } finally {
      _connecting = false;
      if (!_disposed) notifyListeners();
    }
  }

  Future<void> refreshPlatform() async {
    if (_disposed || android == null || _refreshingPlatform) return;
    _refreshingPlatform = true;
    try {
      final next = await android!.status();
      if (_disposed) return;
      platformState = next;
      if (next['capture'] != true) _captureAttempted = false;
      if (next['capture'] == true &&
          next['touch'] == true &&
          !_captureAttempted &&
          state?['engine_ready'] == true &&
          state?['capture_ready'] != true &&
          state?['busy'] != true) {
        _captureAttempted = true;
        command('initialize_capture');
      }
    } catch (e) {
      if (!_disposed) error = '$e';
    } finally {
      _refreshingPlatform = false;
      if (!_disposed) notifyListeners();
    }
  }

  Future<void> platformAction(String name) async {
    try {
      if (name == 'exit') command('stop');
      await android!.action(name);
      if (name == 'exit') {
        _timer?.cancel();
        _timer = null;
      } else if (!_disposed) {
        await refreshPlatform();
      }
    } catch (e) {
      if (!_disposed) {
        error = '$e';
        notifyListeners();
      }
    }
  }

  void configure(Map<String, dynamic> values) => command('configure', values);

  /// Retry Maia setup after a failed download, check or stopped setup.
  void retryHuman() {
    humanError = null;
    _humanPending = false;
    _humanDownloaded = false;
    _syncHuman();
    notifyListeners();
  }

  /// When Maia is selected: load it, or download it once and then load it.
  /// Runs after every state update, and only starts work while nothing else runs.
  void _syncHuman() {
    final current = state;
    if (current == null || _disposed) return;
    final human = current['human'] as Map? ?? const {};
    if (human['ready'] == true) {
      _humanPending = false;
      _humanDownloaded = false;
      return;
    }
    if (current['engine'] != 'maia') {
      _humanPending = false;
      return;
    }
    if (current['busy'] == true || _downloadingHuman || humanError != null) {
      return;
    }
    final missing = human['missing'] == true;
    if (_humanPending) {
      // The setup that was sent has finished without loading Maia.
      _humanPending = false;
      final failure = current['error'];
      if (failure != null) {
        humanError = 'Maia could not start: $failure';
        return;
      }
      if (!missing) {
        humanError = 'Maia setup was stopped.';
        return;
      }
      if (_humanDownloaded) {
        _humanDownloaded = false;
        humanError = 'The Maia download did not pass its check.';
        return;
      }
    }
    if (missing && !_humanDownloaded) {
      unawaited(_downloadHuman(human));
      return;
    }
    _humanPending = true;
    command('initialize_human');
  }

  Future<void> _downloadHuman(Map human) async {
    final path = human['path'] as String?;
    final url = human['url'] as String?;
    final size = (human['size'] as num?)?.toInt() ?? 0;
    if (path == null || url == null || size <= 0) return;
    _downloadingHuman = true;
    humanProgress = 0;
    notifyListeners();
    final part = File('$path.part');
    final client = HttpClient()
      ..connectionTimeout = const Duration(seconds: 15)
      ..userAgent = 'ChessPilot';
    var ok = false;
    try {
      if (await part.exists()) await part.delete();
      final request = await client.getUrl(Uri.parse(url));
      final response = await request.close().timeout(
        const Duration(seconds: 30),
      );
      if (response.statusCode != HttpStatus.ok) {
        throw HttpException('server answered ${response.statusCode}');
      }
      final sink = part.openWrite();
      // close() below still reports a write failure; this only stops it surfacing
      // early as an uncaught error.
      unawaited(sink.done.catchError((Object _) {}));
      var received = 0;
      var shown = 0.0;
      try {
        await for (final chunk in response.timeout(
          const Duration(seconds: 30),
        )) {
          received += chunk.length;
          if (received > size) throw const HttpException('file is too large');
          sink.add(chunk);
          final progress = received / size;
          if (progress - shown >= 0.01) {
            shown = progress;
            humanProgress = progress;
            if (!_disposed) notifyListeners();
          }
        }
      } finally {
        await sink.close();
      }
      if (received != size) throw const HttpException('download ended early');
      ok = true;
    } catch (e) {
      humanError = 'Maia download failed. Check your connection.';
      try {
        if (await part.exists()) await part.delete();
      } catch (_) {}
      debugPrint('Maia download failed: $e');
    } finally {
      client.close(force: true);
      _downloadingHuman = false;
      humanProgress = null;
    }
    if (_disposed) return;
    // Install through the normal path, which waits until no other operation runs.
    _humanDownloaded = ok;
    _syncHuman();
    notifyListeners();
  }

  Future<Map<String, dynamic>> diagnostics() async {
    final path = _client?.path ?? NativeClient.discover().path;
    return Isolate.run(
      () => NativeClient(
        path,
      ).request({'command': 'diagnostics', 'include_tail': true}),
    );
  }

  /// How this copy was installed, the phone's CPU type, and where to download updates.
  Future<({String kind, String abi, Directory folder})> updateTarget() async {
    if (android != null) {
      final device = await android!.updateDevice();
      return (
        kind: 'android',
        abi: device['abi'] as String,
        folder: Directory(device['dir'] as String),
      );
    }
    final path = _client?.path ?? NativeClient.discover().path;
    final reply = await Isolate.run(
      () => NativeClient(path).request({'command': 'update_kind'}),
    );
    return (
      kind: reply['kind'] as String,
      abi: '',
      folder: desktopUpdateFolder(),
    );
  }

  /// Linux's temporary folder is shared by every account, so updates go to the user's own
  /// cache there. Windows and macOS temporary folders are already per-user.
  static Directory desktopUpdateFolder() {
    final env = Platform.environment;
    final separator = Platform.pathSeparator;
    if (Platform.isLinux) {
      final cache = env['XDG_CACHE_HOME']?.startsWith('/') == true
          ? env['XDG_CACHE_HOME']!
          : '${env['HOME']}/.cache';
      return Directory('$cache/chesspilot/updates');
    }
    return Directory(
      '${Directory.systemTemp.path}${separator}chesspilot-updates',
    );
  }

  /// Why the last update didn't install, if it failed: the Windows and Mac helpers
  /// leave the reason beside the download. Read it before [clearOldUpdates] removes the folder.
  Future<String?> lastUpdateFailure() async {
    if (android != null) return null;
    try {
      final file = File(
        '${desktopUpdateFolder().path}${Platform.pathSeparator}update-failed.txt',
      );
      if (!await file.exists()) return null;
      final reason = (await file.readAsString()).trim();
      return reason.isEmpty ? 'Unknown error' : reason;
    } catch (_) {
      return null;
    }
  }

  /// Removes downloads left by an earlier update; the installers do not clean up after
  /// themselves, and Android APKs are about 100 MB.
  Future<void> clearOldUpdates() async {
    try {
      final folder = (await updateTarget()).folder;
      if (await folder.exists()) await folder.delete(recursive: true);
    } catch (_) {
      // A file still in use (such as a setup that is finishing) is removed next time.
    }
  }

  /// Desktop only: checks the file's SHA-256 and starts installing it. ChessPilot must
  /// quit next so the installer can replace it.
  Future<void> installUpdate(File file, String sha256) async {
    final path = _client?.path ?? NativeClient.discover().path;
    await Isolate.run(
      () => NativeClient(path).request({
        'command': 'apply_update',
        'path': file.path,
        'sha256': sha256,
      }),
    );
  }

  Future<void> openReleasePage(String url) async {
    if (android != null) {
      await android!.openUrl(url);
      return;
    }
    final path = _client?.path ?? NativeClient.discover().path;
    await Isolate.run(
      () => NativeClient(
        path,
      ).request({'command': 'open_release_page', 'url': url}),
    );
  }

  Future<void> openLogs() async {
    if (android != null) {
      await android!.action('shareLogs');
      return;
    }
    final path = _client?.path ?? NativeClient.discover().path;
    await Isolate.run(
      () => NativeClient(path).request({'command': 'open_log_folder'}),
    );
  }

  /// Why a global shortcut is unavailable on this computer, or null when all three work.
  String? hotkeyProblem;

  /// The global shortcuts (play, auto, stop) pressed since the last call. Desktop only; the
  /// first call starts the native listener.
  List<String> takeHotkeys() {
    if (_disposed || isAndroid || _client == null || _closing != null) {
      return const [];
    }
    try {
      final result = _client!.request({'command': 'hotkeys'});
      hotkeyProblem = result['error'] as String?;
      return (result['keys'] as List).cast<String>();
    } catch (_) {
      return const [];
    }
  }

  void command(String name, [Map<String, dynamic> values = const {}]) {
    if (_disposed || _session == null || _closing != null) return;
    if (name == 'initialize' || name == 'initialize_engine') {
      setupAttempted = true;
    }
    try {
      final result = _client!.request({
        if (name.startsWith('initialize')) ..._resources,
        ...values,
        'command': name,
        'session': _session,
      });
      state = result['state'] as Map<String, dynamic>;
      error = state!['error'] as String?;
      _syncHuman();
      if (state!['busy'] == true && _timer == null) {
        _timer = Timer.periodic(Duration(milliseconds: isAndroid ? 500 : 100), (
          _,
        ) {
          command('status');
          if (isAndroid) unawaited(refreshPlatform());
        });
      } else if (state!['busy'] != true && android == null) {
        _timer?.cancel();
        _timer = null;
      }
    } catch (e) {
      error = '$e';
      if (!isAndroid) {
        _timer?.cancel();
        _timer = null;
      }
    }
    notifyListeners();
  }

  Future<void> close() => _closing ??= _closeNative();

  Future<void> _closeNative() async {
    _timer?.cancel();
    _timer = null;
    final session = _session;
    final path = _client?.path;
    // The Android service owns the session while the Activity is backgrounded/recreated.
    if (android != null) {
      _session = null;
      return;
    }
    try {
      if (session != null && path != null) {
        await Isolate.run(() {
          NativeClient(path).request({'command': 'close', 'session': session});
        });
      }
      _session = null;
    } catch (_) {
      _closing = null;
      rethrow;
    }
  }

  @override
  void dispose() {
    _disposed = true;
    unawaited(
      close().catchError((Object error, StackTrace stack) {
        FlutterError.reportError(
          FlutterErrorDetails(
            exception: error,
            stack: stack,
            context: ErrorDescription('closing the native session'),
          ),
        );
      }),
    );
    super.dispose();
  }
}
