import 'package:flutter/material.dart';
import 'package:flutter/services.dart';
import 'dart:ui' show AppExitResponse;
import 'dart:async';
import 'dart:io' show Platform, ProcessSignal;
import 'pilot_controller.dart';
import 'diagnostics.dart';
import 'desktop_platform.dart';
import 'update_check.dart';
import 'update_dialog.dart';

void main() {
  WidgetsFlutterBinding.ensureInitialized();
  installErrorReporting();
  runApp(const ChessPilotApp());
}

class ChessPilotApp extends StatelessWidget {
  final PilotController? controller;
  const ChessPilotApp({super.key, this.controller});
  @override
  Widget build(BuildContext context) => MaterialApp(
    title: 'ChessPilot',
    debugShowCheckedModeBanner: false,
    theme: ThemeData(
      brightness: Brightness.dark,
      scaffoldBackgroundColor: const Color(0xff2d2d2d),
      colorScheme: ColorScheme.fromSeed(
        seedColor: const Color(0xff4caf50),
        brightness: Brightness.dark,
        primary: const Color(0xff4caf50),
      ),
      cardTheme: const CardThemeData(
        color: Color(0xff373737),
        margin: EdgeInsets.zero,
        shape: RoundedRectangleBorder(
          borderRadius: BorderRadius.all(Radius.circular(8)),
        ),
      ),
      filledButtonTheme: FilledButtonThemeData(
        style: FilledButton.styleFrom(
          minimumSize: const Size(0, 42),
          padding: const EdgeInsets.symmetric(horizontal: 12, vertical: 10),
          shape: RoundedRectangleBorder(borderRadius: BorderRadius.circular(6)),
          textStyle: const TextStyle(fontSize: 15, fontWeight: FontWeight.w600),
        ),
      ),
      outlinedButtonTheme: OutlinedButtonThemeData(
        style: OutlinedButton.styleFrom(
          minimumSize: const Size(0, 36),
          shape: RoundedRectangleBorder(borderRadius: BorderRadius.circular(6)),
        ),
      ),
      sliderTheme: SliderThemeData(
        trackHeight: 4,
        trackGap: 0,
        inactiveTrackColor: const Color(0xff5a5a5a),
        tickMarkShape: SliderTickMarkShape.noTickMark,
        thumbShape: const RoundSliderThumbShape(enabledThumbRadius: 8),
        overlayShape: const RoundSliderOverlayShape(overlayRadius: 16),
      ),
      dividerTheme: const DividerThemeData(
        color: Color(0xff505050),
        thickness: 1,
      ),
    ),
    home: PilotControls(controller: controller),
  );
}

class PilotControls extends StatefulWidget {
  final PilotController? controller;
  const PilotControls({super.key, this.controller});
  @override
  State<PilotControls> createState() => _PilotControlsState();
}

class _PilotControlsState extends State<PilotControls> {
  late final PilotController controller;
  late final AppLifecycleListener lifecycle;
  final playKey = GlobalKey();
  bool requestingPlay = false;
  bool? setupWindow;
  int? setupHeight;
  final setupKey = GlobalKey();
  UpdateInfo? update;
  bool updateDismissed = false;

  /// Why the last update didn't install, shown in the next update pop-up.
  String? updateFailure;

  /// "Later" closes the pop-up; the small notice stays so the update is one tap away.
  void showUpdate(UpdateInfo info) => showDialog<void>(
    context: context,
    barrierDismissible: false,
    builder: (_) => UpdateDialog(
      controller: controller,
      update: info,
      previousFailure: updateFailure,
    ),
  );

  Widget _updateNotice(UpdateInfo info) => Container(
    padding: const EdgeInsets.fromLTRB(12, 8, 4, 8),
    decoration: BoxDecoration(
      color: const Color(0xff81c784).withValues(alpha: 0.08),
      border: Border.all(color: const Color(0xff81c784).withValues(alpha: 0.3)),
      borderRadius: BorderRadius.circular(6),
    ),
    child: Row(
      children: [
        Expanded(
          child: Text(
            'A new version of ChessPilot is ready.',
            style: const TextStyle(fontSize: 13),
          ),
        ),
        TextButton(
          onPressed: () => showUpdate(info),
          child: const Text('Update'),
        ),
        IconButton(
          tooltip: 'Not now',
          iconSize: 18,
          onPressed: () => setState(() => updateDismissed = true),
          icon: const Icon(Icons.close),
        ),
      ],
    ),
  );

  /// [returnPointer] puts the mouse back on the Play button after the move; a global shortcut
  /// leaves it on the board, where the player is.
  Future<void> play({bool returnPointer = true}) async {
    if (!canPlay || requestingPlay) return;
    requestingPlay = true;
    final generation = controller.state!['generation'];
    Map<String, dynamic>? target;
    try {
      final box = playKey.currentContext?.findRenderObject();
      if (returnPointer &&
          !controller.isAndroid &&
          box is RenderBox &&
          box.hasSize) {
        try {
          target = await DesktopPlatform.returnTarget(
            box.localToGlobal(box.size.center(Offset.zero)),
          );
        } catch (error, stack) {
          FlutterError.reportError(
            FlutterErrorDetails(
              exception: error,
              stack: stack,
              context: ErrorDescription('reading the pointer return target'),
            ),
          );
        }
      }
      if (Platform.isMacOS) await DesktopPlatform.focusBoard();
      if (mounted && canPlay && generation == controller.state!['generation']) {
        controller.command('play', {'return_target': ?target});
      }
    } finally {
      requestingPlay = false;
    }
  }

  /// White, Black, Auto (found from the board on Play) or null before choosing.
  String? get color => switch (controller.state?['color']) {
    'w' => 'White',
    'b' => 'Black',
    _ => controller.state?['auto_color'] == true ? 'Auto' : null,
  };
  String get mode => controller.state!['mode'] as String;
  int get depth => controller.state!['depth'] as int;
  double get delay => (controller.state!['delay'] as num).toDouble();
  bool get kingside => controller.state!['kingside'] as bool;
  bool get queenside => controller.state!['queenside'] as bool;
  bool get canPlay =>
      color != null &&
      controller.state!['game_result'] == null &&
      controller.state!['auto_mode'] != true &&
      controller.state!['busy'] != true &&
      controller.state!['engine_ready'] == true &&
      controller.state!['automation_ready'] == true;
  bool get autoMode => controller.state!['auto_mode'] == true;
  bool get canStartAuto =>
      canPlay && controller.state!['auto_available'] == true;
  Timer? hotkeys;
  List<StreamSubscription<ProcessSignal>> signals = const [];
  void toggleAuto() => setAuto(!autoMode);
  Future<void> setAuto(bool enabled) async {
    if (enabled ? !canStartAuto : !autoMode) return;
    if (enabled && Platform.isMacOS) await DesktopPlatform.focusBoard();
    if (!mounted) return;
    controller.command('set_auto', {'enabled': enabled});
  }

  void selectColor(String value) => controller.configure({
    'color': switch (value) {
      'White' => 'w',
      'Black' => 'b',
      _ => 'auto',
    },
  });
  void changeColor() {
    controller.command('stop');
    controller.configure({'color': null});
  }

  /// With Auto, a new game finds the color again instead of going back to the picker.
  void newGame() {
    if (controller.state?['auto_color'] != true) return changeColor();
    controller.command('stop');
    controller.configure({'color': 'auto'});
  }

  void refresh() {
    if (!mounted) return;
    setState(() {});
    WidgetsBinding.instance.addPostFrameCallback((_) => _syncSetupWindow());
  }

  void _syncSetupWindow() {
    if (!mounted || controller.isAndroid || controller.state == null) return;
    final enabled = _compactSetup;
    final box = setupKey.currentContext?.findRenderObject();
    final height = enabled && box is RenderBox && box.hasSize
        ? box.size.height.ceil().clamp(160, 600)
        : 160;
    if (setupWindow == enabled && setupHeight == height) return;
    setupWindow = enabled;
    setupHeight = height;
    DesktopPlatform.setupWindow(enabled, height: height).catchError((
      Object error,
      StackTrace stack,
    ) {
      setupWindow = null;
      FlutterError.reportError(
        FlutterErrorDetails(
          exception: error,
          stack: stack,
          context: ErrorDescription('switching the Stockfish setup window'),
        ),
      );
    });
  }

  @override
  void initState() {
    super.initState();
    controller = widget.controller ?? PilotController();
    controller.addListener(refresh);
    controller.initialize();
    // Tests never reach the network.
    if (widget.controller == null &&
        !Platform.environment.containsKey('FLUTTER_TEST')) {
      // Wait a moment so the check never slows down startup.
      Future.delayed(const Duration(seconds: 5), () async {
        updateFailure = await controller.lastUpdateFailure();
        await controller.clearOldUpdates();
        return checkForUpdate();
      }).then((found) {
        if (mounted && found != null) {
          setState(() => update = found);
          // Never interrupt a move or Auto; the small notice is enough then.
          final idle =
              controller.state?['busy'] != true &&
              controller.state?['auto_mode'] != true;
          if (idle) showUpdate(found);
        }
      });
    }
    // Tests never take keys away from the machine they run on.
    if (!controller.isAndroid &&
        !Platform.environment.containsKey('FLUTTER_TEST')) {
      // Alt+Shift+P / A / S work while another window has the keyboard (native/runtime hotkeys.rs).
      hotkeys = Timer.periodic(const Duration(milliseconds: 100), (_) {
        if (!mounted || controller.state == null) return;
        // Stop always works. Play and Auto wait while a dialog is open (an update, the logs),
        // as the single keys do.
        final open = ModalRoute.of(context)?.isCurrent ?? true;
        for (final key in controller.takeHotkeys()) {
          switch (key) {
            case 'play':
              if (open) play(returnPointer: false);
            case 'auto':
              if (open || autoMode) toggleAuto();
            case 'stop':
              controller.command('stop');
          }
        }
      });
      // Wayland hides other windows' keys from apps, so a compositor key binding sends these.
      if (Platform.isLinux) {
        signals = [
          ProcessSignal.sigusr1.watch().listen((_) {
            if (mounted && controller.state != null) {
              play(returnPointer: false);
            }
          }),
          ProcessSignal.sigusr2.watch().listen((_) {
            if (mounted && controller.state != null) toggleAuto();
          }),
        ];
      }
    }
    lifecycle = AppLifecycleListener(
      onExitRequested: () async {
        if (controller.isAndroid) return AppExitResponse.exit;
        controller.command('stop');
        try {
          await controller.close();
          return AppExitResponse.exit;
        } catch (error, stack) {
          controller.error = 'Cannot close ChessPilot: $error';
          refresh();
          FlutterError.reportError(
            FlutterErrorDetails(
              exception: error,
              stack: stack,
              context: ErrorDescription('waiting for native shutdown'),
            ),
          );
          return AppExitResponse.cancel;
        }
      },
    );
  }

  @override
  void dispose() {
    hotkeys?.cancel();
    for (final signal in signals) {
      signal.cancel();
    }
    lifecycle.dispose();
    controller.removeListener(refresh);
    if (widget.controller == null) controller.dispose();
    super.dispose();
  }

  bool get busy => controller.state!['busy'] == true;
  bool get _showSetup {
    if (controller.isAndroid) {
      return controller.setupAttempted &&
          controller.state!['engine_ready'] != true;
    }
    return controller.state!['download'] != null ||
        busy && _setupOperation ||
        controller.setupAttempted &&
            (controller.state!['engine_ready'] != true ||
                !controller.isAndroid &&
                    controller.state!['capture_ready'] != true) ||
        controller.error != null && controller.state!['capture_ready'] != true;
  }

  bool get _compactSetup =>
      !controller.isAndroid &&
      _showSetup &&
      (controller.state!['engine_ready'] != true || busy && _setupOperation);

  /// Engine and capture setup take over the window; the Maia check does not.
  bool get _setupOperation {
    final operation = controller.state!['operation'] as String? ?? '';
    return operation.startsWith('initialize') &&
        operation != 'initialize_human';
  }

  Widget _header() => SizedBox(
    height: controller.isAndroid ? 48 : 40,
    child: Row(
      children: [
        SizedBox(
          width: controller.isAndroid ? 48 : 40,
          child: color == null
              ? null
              : IconButton(
                  tooltip: 'Back to the color screen (Esc)',
                  onPressed: changeColor,
                  icon: const Icon(Icons.arrow_back, size: 20),
                  padding: EdgeInsets.zero,
                ),
        ),
        const Expanded(
          child: FittedBox(
            fit: BoxFit.scaleDown,
            child: Text(
              'ChessPilot',
              style: TextStyle(
                color: Color(0xff4caf50),
                fontSize: 26,
                fontWeight: FontWeight.bold,
              ),
            ),
          ),
        ),
        SizedBox(
          width: controller.isAndroid ? 48 : 40,
          child: IconButton(
            tooltip: controller.isAndroid ? 'Help and logs' : 'Shortcuts',
            icon: Icon(
              controller.isAndroid
                  ? Icons.help_outline
                  : Icons.keyboard_outlined,
              size: 22,
            ),
            padding: EdgeInsets.zero,
            onPressed: () => showDialog<void>(
              context: context,
              builder: (_) => AlertDialog(
                scrollable: true,
                title: Text(
                  controller.isAndroid
                      ? 'Phone controls'
                      : 'Keyboard shortcuts',
                ),
                content: Text(
                  controller.isAndroid
                      ? 'Choose your color (Auto finds it from the board), enable touch control, then share your entire display.\n\nSwitch to the board and tap the floating bubble for Play, Auto and Stop. The small W / B / Auto button in the panel switches your color between moves. Drag the bubble or panel header to move it away from the board.\n\nStart Play or Auto on your turn. Tap Stop to pause; opening this dashboard also pauses moves.'
                      : 'Color screen\nF — find my color from the board (Auto)\nW / B — White / Black\nD / C — drag / click moves\n↑ / ↓ — screenshot delay\n\nWhile playing\nP — play next move\nA — Auto play on / off (start on your turn)\nK / Q — kingside / queenside castling\nEsc — stop and go back to the color screen\n\nAnywhere\n← / → — depth (Stockfish) or rating (Maia)\n\nWithout clicking ChessPilot first\n${Platform.isMacOS ? '⌥⇧P / ⌥⇧A / ⌥⇧S' : 'Alt+Shift+P / A / S'} — play next move / Auto on or off / stop${controller.hotkeyProblem == null ? '' : '\n\n${controller.hotkeyProblem}'}',
                ),
                actions: [
                  TextButton(
                    onPressed: () => showDialog<void>(
                      context: context,
                      builder: (_) => DiagnosticsDialog(controller: controller),
                    ),
                    child: const Text('Diagnostics / logs'),
                  ),
                  TextButton(
                    onPressed: () => Navigator.of(context).pop(),
                    child: const Text('Close'),
                  ),
                ],
              ),
            ),
          ),
        ),
        if (controller.isAndroid)
          IconButton(
            tooltip: 'Stop sharing and exit',
            onPressed: () => controller.platformAction('exit'),
            icon: const Icon(Icons.close, size: 22),
          ),
      ],
    ),
  );

  Widget _setup() {
    WidgetsBinding.instance.addPostFrameCallback((_) => _syncSetupWindow());
    final download = controller.state!['download'] as Map?;
    final engineReady = controller.state!['engine_ready'] == true;
    return Card(
      key: setupKey,
      child: Padding(
        padding: const EdgeInsets.all(16),
        child: Column(
          crossAxisAlignment: CrossAxisAlignment.stretch,
          children: [
            Text(
              controller.error != null
                  ? 'Setup needs attention'
                  : engineReady
                  ? 'Preparing screen capture'
                  : 'Preparing Stockfish',
              style: const TextStyle(fontSize: 16, fontWeight: FontWeight.w600),
            ),
            const SizedBox(height: 8),
            Text(
              controller.error ??
                  download?['stage'] as String? ??
                  controller.state!['status'] as String,
              style: const TextStyle(color: Colors.white70, fontSize: 13),
            ),
            if (download != null) ...[
              if (download['cpu'] != null)
                Padding(
                  padding: const EdgeInsets.only(top: 8),
                  child: Text(
                    download['cpu'] as String,
                    style: const TextStyle(fontSize: 12, color: Colors.white70),
                  ),
                ),
              const SizedBox(height: 12),
              LinearProgressIndicator(
                value:
                    download['total'] is num && (download['total'] as num) > 0
                    ? ((download['downloaded'] as num? ?? 0) /
                              (download['total'] as num))
                          .clamp(0, 1)
                          .toDouble()
                    : null,
              ),
              const SizedBox(height: 8),
              Wrap(
                alignment: WrapAlignment.spaceBetween,
                spacing: 12,
                children: [
                  if (download['total'] != null)
                    Text(
                      '${((download['downloaded'] as num? ?? 0) / 1048576).toStringAsFixed(1)} / ${((download['total'] as num) / 1048576).toStringAsFixed(1)} MB',
                      style: const TextStyle(fontSize: 12),
                    ),
                  if (download['bytes_per_second'] case final num speed)
                    Text(
                      '${(speed / 1048576).toStringAsFixed(1)} MB/s',
                      style: const TextStyle(fontSize: 12),
                    ),
                  if (download['total'] is num &&
                      (download['total'] as num) > 0)
                    Text(
                      '${(((download['downloaded'] as num? ?? 0) / (download['total'] as num)) * 100).clamp(0, 100).round()}%',
                      style: const TextStyle(fontSize: 12),
                    ),
                ],
              ),
            ] else if (busy) ...[
              const SizedBox(height: 12),
              const LinearProgressIndicator(),
            ],
            const SizedBox(height: 12),
            Align(
              alignment: Alignment.centerRight,
              child: OutlinedButton(
                onPressed: busy
                    ? () => controller.command('stop')
                    : () => controller.command(
                        engineReady ? 'initialize_capture' : 'initialize',
                      ),
                child: Text(busy ? 'Cancel' : 'Try again'),
              ),
            ),
          ],
        ),
      ),
    );
  }

  Future<void> _enablePhoneTouch() async {
    final allowed = await showDialog<bool>(
      context: context,
      builder: (dialogContext) => AlertDialog(
        title: const Text('Touch control for chess moves'),
        content: const SingleChildScrollView(
          child: Text(
            'ChessPilot uses Android Accessibility to tap and drag chess pieces when you start Play or Auto. '
            'The touch service does not read accessibility window text.\n\n'
            'Screen sharing is a separate permission. Captured images are processed on your device. '
            'Stop pauses moves; Exit also ends screen sharing.\n\n'
            'Continue to Android settings, then choose ChessPilot touch control. You can disable it there at any time.',
          ),
        ),
        actions: [
          TextButton(
            onPressed: () => Navigator.pop(dialogContext, false),
            child: const Text('Cancel'),
          ),
          FilledButton(
            onPressed: () => Navigator.pop(dialogContext, true),
            child: const Text('Continue'),
          ),
        ],
      ),
    );
    if (allowed == true && mounted) {
      await controller.platformAction('enableTouch');
    }
  }

  Widget _phoneSetup() {
    final touch = controller.platformState?['touch'] == true;
    final sharing = controller.platformState?['capture'] == true;
    final ready = sharing && controller.state!['capture_ready'] == true;
    final preparing =
        busy && controller.state!['operation'] == 'initialize_capture';
    final failure =
        controller.platformState?['error'] as String? ?? controller.error;
    return Card(
      child: Padding(
        padding: const EdgeInsets.all(16),
        child: Column(
          crossAxisAlignment: CrossAxisAlignment.stretch,
          children: [
            Text(
              !touch
                  ? 'Enable touch control'
                  : ready
                  ? 'Ready for your board'
                  : preparing
                  ? 'Preparing screen capture'
                  : sharing
                  ? 'Restart screen sharing'
                  : 'Share your board',
              style: const TextStyle(fontWeight: FontWeight.w600),
            ),
            const SizedBox(height: 6),
            Text(
              !touch
                  ? 'Allow ChessPilot to tap and drag chess pieces. Turn on ChessPilot touch control in Android Accessibility.'
                  : ready
                  ? 'Switch to your board. Use the movable bubble for Play, Auto and Stop.'
                  : preparing
                  ? 'Checking the shared display and board detector…'
                  : sharing
                  ? failure ??
                        'Capture is not ready. Restart sharing to reconnect your display.'
                  : 'Share your entire display so ChessPilot can read the board. Allow notifications for visible Stop and Exit controls while sharing.',
              style: const TextStyle(fontSize: 13, color: Colors.white70),
            ),
            const SizedBox(height: 10),
            if (!touch) ...[
              OutlinedButton(
                onPressed: _enablePhoneTouch,
                child: const Text('Open accessibility settings'),
              ),
              ExpansionTile(
                tilePadding: EdgeInsets.zero,
                title: const Text(
                  "Can't enable touch control?",
                  style: TextStyle(fontSize: 13),
                ),
                children: [
                  const Text(
                    'If Android shows “Restricted setting”, open ChessPilot App info, tap the three-dot menu, '
                    'and choose Allow restricted settings if you trust this installation. '
                    'If the menu is missing, open Settings → Apps → App management (or See all apps) → ChessPilot yourself. '
                    'Some phones hide this menu when App info is opened from a shortcut. '
                    'Then return to Accessibility and enable ChessPilot touch control.\n\n'
                    'The option varies by phone and may be unavailable on managed devices. '
                    'ChessPilot cannot enable this permission for you.',
                    style: TextStyle(fontSize: 13, color: Colors.white70),
                  ),
                  TextButton.icon(
                    onPressed: () => controller.platformAction('appInfo'),
                    icon: const Icon(Icons.info_outline),
                    label: const Text('Open ChessPilot App info'),
                  ),
                ],
              ),
            ] else ...[
              const Text(
                'Touch control enabled',
                style: TextStyle(fontSize: 12, color: Color(0xff81c784)),
              ),
              const SizedBox(height: 6),
              OutlinedButton(
                onPressed: preparing
                    ? null
                    : () async {
                        if (sharing) {
                          await controller.platformAction('stopCapture');
                        }
                        if (!sharing || !ready) {
                          await controller.platformAction('startCapture');
                        }
                      },
                child: Text(
                  sharing
                      ? ready
                            ? 'Stop screen sharing'
                            : 'Restart screen sharing'
                      : 'Share entire display',
                ),
              ),
            ],
          ],
        ),
      ),
    );
  }

  Widget _checkbox(String label, bool value, ValueChanged<bool>? changed) =>
      CheckboxListTile(
        title: Text(label, style: const TextStyle(fontSize: 14)),
        value: value,
        onChanged: changed == null ? null : (value) => changed(value!),
        controlAffinity: ListTileControlAffinity.leading,
        contentPadding: EdgeInsets.zero,
        dense: true,
        visualDensity: controller.isAndroid
            ? VisualDensity.standard
            : const VisualDensity(horizontal: -4, vertical: -4),
        shape: RoundedRectangleBorder(borderRadius: BorderRadius.circular(5)),
      );

  bool get maia => controller.state!['engine'] == 'maia';
  int get rating => (controller.state!['rating'] as num?)?.toInt() ?? 1500;
  String _ratingLabel(int value) => switch (value) {
    <= 1000 => 'Under 1100',
    >= 2000 => '2000+',
    _ => '$value',
  };

  Widget _engineControl() => Column(
    crossAxisAlignment: CrossAxisAlignment.stretch,
    children: [
      SegmentedButton<String>(
        style: SegmentedButton.styleFrom(
          shape: RoundedRectangleBorder(borderRadius: BorderRadius.circular(5)),
          minimumSize: Size(0, controller.isAndroid ? 44 : 36),
        ),
        showSelectedIcon: false,
        segments: const [
          ButtonSegment(
            value: 'stockfish',
            label: Text('Stockfish'),
            tooltip: 'Plays the strongest move',
          ),
          ButtonSegment(
            value: 'maia',
            label: Text('Maia'),
            tooltip: 'Plays like a human at the chosen rating',
          ),
        ],
        selected: {maia ? 'maia' : 'stockfish'},
        onSelectionChanged: (value) =>
            controller.configure({'engine': value.single}),
      ),
      const SizedBox(height: 10),
      Text(
        maia ? 'Maia rating:' : 'Stockfish Depth:',
        style: const TextStyle(fontSize: 14, fontWeight: FontWeight.w500),
      ),
      SizedBox(
        height: controller.isAndroid ? 44 : 30,
        child: maia
            ? Slider(
                padding: const EdgeInsets.symmetric(horizontal: 8),
                min: 1000,
                max: 2000,
                divisions: 10,
                value: rating.toDouble(),
                semanticFormatterCallback: (value) =>
                    'Rating ${_ratingLabel(value.round())}',
                onChanged: (value) =>
                    controller.configure({'rating': value.round()}),
              )
            : Slider(
                padding: const EdgeInsets.symmetric(horizontal: 8),
                min: controller.isAndroid ? 8 : 10,
                max: 30,
                divisions: controller.isAndroid ? 22 : 20,
                value: depth.toDouble(),
                semanticFormatterCallback: (value) => 'Depth ${value.round()}',
                onChanged: (value) =>
                    controller.configure({'depth': value.round()}),
              ),
      ),
      Text(
        maia ? 'Plays like: ${_ratingLabel(rating)}' : 'Depth: $depth',
        textAlign: TextAlign.center,
        style: const TextStyle(fontSize: 12, color: Colors.white70),
      ),
      if (maia) _maiaStatus(),
    ],
  );

  /// Shown only while Maia is not ready: first-use download, checking, or a retry.
  Widget _maiaStatus() {
    final human = controller.state!['human'] as Map? ?? const {};
    if (human['ready'] == true) return const SizedBox.shrink();
    final progress = controller.humanProgress;
    final size = ((human['size'] as num?) ?? 0) / 1048576;
    final failed =
        controller.humanError ??
        (!busy && progress == null && controller.error != null
            ? 'Maia could not be set up.'
            : null);
    return Padding(
      padding: const EdgeInsets.only(top: 8),
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.stretch,
        children: [
          if (progress != null) ...[
            LinearProgressIndicator(value: progress),
            const SizedBox(height: 4),
          ],
          Row(
            children: [
              Expanded(
                child: Text(
                  failed ??
                      (progress != null
                          ? 'Downloading Maia: ${(progress * size).toStringAsFixed(1)} / ${size.toStringAsFixed(1)} MB'
                          : 'Preparing Maia (one-time ${size.round()} MB download)...'),
                  style: TextStyle(
                    fontSize: 12,
                    color: failed != null
                        ? Theme.of(context).colorScheme.error
                        : Colors.white70,
                  ),
                ),
              ),
              if (failed != null)
                TextButton(
                  onPressed: controller.retryHuman,
                  child: const Text('Try again'),
                ),
            ],
          ),
        ],
      ),
    );
  }

  Widget _delayControl() => Wrap(
    alignment: WrapAlignment.spaceBetween,
    crossAxisAlignment: WrapCrossAlignment.center,
    spacing: 12,
    runSpacing: 8,
    children: [
      const Text('Screenshot delay', style: TextStyle(fontSize: 14)),
      DecoratedBox(
        decoration: BoxDecoration(
          color: const Color(0xff4a4a4a),
          borderRadius: BorderRadius.circular(5),
        ),
        child: Row(
          mainAxisSize: MainAxisSize.min,
          children: [
            IconButton(
              tooltip: 'Decrease screenshot delay',
              icon: const Icon(Icons.remove, size: 16),
              visualDensity: controller.isAndroid
                  ? VisualDensity.standard
                  : VisualDensity.compact,
              onPressed: delay <= 0
                  ? null
                  : () => controller.configure({
                      'delay': ((delay * 10).round() - 1) / 10,
                    }),
            ),
            Text(
              '${delay.toStringAsFixed(1)} s',
              style: const TextStyle(fontSize: 13),
            ),
            IconButton(
              tooltip: 'Increase screenshot delay',
              icon: const Icon(Icons.add, size: 16),
              visualDensity: controller.isAndroid
                  ? VisualDensity.standard
                  : VisualDensity.compact,
              onPressed: delay >= 1
                  ? null
                  : () => controller.configure({
                      'delay': ((delay * 10).round() + 1) / 10,
                    }),
            ),
          ],
        ),
      ),
    ],
  );

  Widget _moveStatus() {
    final result = controller.state!['game_result'] as String?;
    final error = controller.error;
    final invalidPosition =
        error != null &&
        (error.contains('Unsupported position') ||
            error.contains('King can be captured') ||
            error.contains('Invalid FEN') ||
            error.contains('Expected one king'));
    final accent = error != null
        ? Theme.of(context).colorScheme.error
        : result != null
        ? const Color(0xff81c784)
        : Colors.white70;
    final title = error != null
        ? invalidPosition
              ? 'Check the board position'
              : 'Move could not be completed'
        : switch (result) {
            'checkmate' => 'Checkmate!',
            'stalemate' => 'Draw by stalemate',
            'game_over' => 'Game over',
            _ => controller.state!['status'] as String,
          };
    final move = (controller.state!['analysis'] as Map?)?['best_move'];
    return Container(
      padding: const EdgeInsets.all(12),
      decoration: BoxDecoration(
        color: accent.withValues(alpha: 0.07),
        border: Border.all(color: accent.withValues(alpha: 0.25)),
        borderRadius: BorderRadius.circular(6),
      ),
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.stretch,
        children: [
          Row(
            crossAxisAlignment: CrossAxisAlignment.start,
            children: [
              Icon(
                error != null
                    ? Icons.info_outline
                    : result == 'checkmate'
                    ? Icons.emoji_events_outlined
                    : result != null
                    ? Icons.flag_outlined
                    : Icons.play_circle_outline,
                color: accent,
                size: 20,
              ),
              const SizedBox(width: 8),
              Expanded(
                child: Text(
                  title,
                  style: TextStyle(
                    fontSize: result != null ? 16 : 13,
                    color: accent,
                    fontWeight: result != null || error != null
                        ? FontWeight.w600
                        : FontWeight.normal,
                  ),
                ),
              ),
            ],
          ),
          if (error != null || result != null) ...[
            const SizedBox(height: 8),
            Text(
              error != null
                  ? invalidPosition
                        ? 'Make sure the board is fully visible and your selected color is correct, then try Play again.'
                        : 'Check the board before trying Play again. Your settings are unchanged.'
                  : move != null
                  ? 'Move played: $move'
                  : 'This game has finished.',
              style: const TextStyle(fontSize: 12, color: Colors.white70),
            ),
            const SizedBox(height: 8),
            Align(
              alignment: Alignment.centerRight,
              child: error != null
                  ? TextButton(
                      onPressed: () => showDialog<void>(
                        context: context,
                        builder: (_) => AlertDialog(
                          title: const Text('Move details'),
                          scrollable: true,
                          content: SelectableText(error),
                          actions: [
                            TextButton(
                              onPressed: () => Navigator.of(context).pop(),
                              child: const Text('Close'),
                            ),
                          ],
                        ),
                      ),
                      child: const Text('Details'),
                    )
                  : OutlinedButton(
                      onPressed: newGame,
                      child: const Text('New game'),
                    ),
            ),
          ],
        ],
      ),
    );
  }

  Widget _controls() => Card(
    child: Padding(
      padding: const EdgeInsets.all(16),
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.stretch,
        children: [
          if (color == null) ...[
            const Text(
              'Select Your Color:',
              textAlign: TextAlign.center,
              style: TextStyle(fontSize: 15),
            ),
            const SizedBox(height: 10),
            Row(
              children: [
                Expanded(
                  child: Tooltip(
                    message:
                        'Find your color from the board when you press Play (F)',
                    child: FilledButton(
                      onPressed: () => selectColor('Auto'),
                      child: const FittedBox(child: Text('Auto')),
                    ),
                  ),
                ),
                const SizedBox(width: 8),
                Expanded(
                  child: Tooltip(
                    message: 'Play as White (W)',
                    child: FilledButton(
                      onPressed: () => selectColor('White'),
                      child: const FittedBox(child: Text('White')),
                    ),
                  ),
                ),
                const SizedBox(width: 8),
                Expanded(
                  child: Tooltip(
                    message: 'Play as Black (B)',
                    child: FilledButton(
                      onPressed: () => selectColor('Black'),
                      child: const FittedBox(child: Text('Black')),
                    ),
                  ),
                ),
              ],
            ),
            const SizedBox(height: 18),
            _engineControl(),
            const Divider(height: 26),
            _delayControl(),
            const SizedBox(height: 16),
            const Text('Move Mode:', style: TextStyle(fontSize: 14)),
            const SizedBox(height: 8),
            SegmentedButton<String>(
              style: SegmentedButton.styleFrom(
                shape: RoundedRectangleBorder(
                  borderRadius: BorderRadius.circular(5),
                ),
                minimumSize: const Size(0, 40),
              ),
              segments: const [
                ButtonSegment(value: 'drag', label: Text('Drag')),
                ButtonSegment(value: 'click', label: Text('Click')),
              ],
              selected: {mode},
              onSelectionChanged: (value) =>
                  controller.configure({'mode': value.single}),
            ),
          ] else ...[
            Row(
              children: [
                Expanded(
                  child: FilledButton(
                    key: playKey,
                    style: FilledButton.styleFrom(
                      minimumSize: Size(0, controller.isAndroid ? 48 : 45),
                    ),
                    onPressed: !canPlay
                        ? null
                        : controller.isAndroid
                        ? () => controller.platformAction('showControls')
                        : play,
                    child: Text(
                      controller.isAndroid
                          ? 'Show floating controls'
                          : 'Play Next Move',
                    ),
                  ),
                ),
                const SizedBox(width: 8),
                OutlinedButton(
                  style: OutlinedButton.styleFrom(
                    minimumSize: Size(68, controller.isAndroid ? 48 : 45),
                  ),
                  onPressed: busy || autoMode
                      ? () => controller.command('stop')
                      : null,
                  child: const Text('Stop'),
                ),
              ],
            ),
            const SizedBox(height: 16),
            const Text(
              'Castling Rights:',
              style: TextStyle(fontSize: 14, fontWeight: FontWeight.w500),
            ),
            const SizedBox(height: 4),
            Row(
              children: [
                Expanded(
                  child: _checkbox(
                    'Kingside',
                    kingside,
                    (value) => controller.configure({'kingside': value}),
                  ),
                ),
                const SizedBox(width: 8),
                Expanded(
                  child: _checkbox(
                    'Queenside',
                    queenside,
                    (value) => controller.configure({'queenside': value}),
                  ),
                ),
              ],
            ),
            const Divider(height: 18),
            if (!controller.isAndroid)
              Tooltip(
                message:
                    'Start on your turn. Auto plays the first move, then waits for the opponent.',
                child: _checkbox(
                  'Auto Next Moves',
                  autoMode,
                  autoMode || canStartAuto ? (value) => setAuto(value) : null,
                ),
              ),
            const SizedBox(height: 8),
            _moveStatus(),
            const Divider(height: 26),
            _engineControl(),
          ],
        ],
      ),
    ),
  );

  @override
  Widget build(BuildContext context) => controller.state == null
      ? Scaffold(
          body: Center(
            child: Text(controller.error ?? 'Starting ChessPilot...'),
          ),
        )
      : CallbackShortcuts(
          bindings: controller.isAndroid
              ? {}
              : {
                  const SingleActivator(LogicalKeyboardKey.escape): changeColor,
                  // Color keys only on the color screen: a stray key mid-game would
                  // switch sides and drop the tracked game. Esc goes back first.
                  const SingleActivator(LogicalKeyboardKey.keyF): () {
                    if (color == null) selectColor('Auto');
                  },
                  const SingleActivator(LogicalKeyboardKey.keyW): () {
                    if (color == null) selectColor('White');
                  },
                  const SingleActivator(LogicalKeyboardKey.keyB): () {
                    if (color == null) selectColor('Black');
                  },
                  const SingleActivator(LogicalKeyboardKey.arrowRight): () =>
                      controller.configure(
                        maia
                            ? {'rating': (rating + 100).clamp(1000, 2000)}
                            : {'depth': (depth + 1).clamp(10, 30)},
                      ),
                  const SingleActivator(LogicalKeyboardKey.arrowLeft): () =>
                      controller.configure(
                        maia
                            ? {'rating': (rating - 100).clamp(1000, 2000)}
                            : {'depth': (depth - 1).clamp(10, 30)},
                      ),
                  const SingleActivator(LogicalKeyboardKey.keyP): () {
                    play();
                  },
                  const SingleActivator(LogicalKeyboardKey.keyA): toggleAuto,
                  const SingleActivator(LogicalKeyboardKey.keyD): () {
                    if (color == null) controller.configure({'mode': 'drag'});
                  },
                  const SingleActivator(LogicalKeyboardKey.keyC): () {
                    if (color == null) controller.configure({'mode': 'click'});
                  },
                  const SingleActivator(LogicalKeyboardKey.arrowUp): () {
                    if (color == null) {
                      controller.configure({
                        'delay': ((delay * 10).round() + 1).clamp(0, 10) / 10,
                      });
                    }
                  },
                  const SingleActivator(LogicalKeyboardKey.arrowDown): () {
                    if (color == null) {
                      controller.configure({
                        'delay': ((delay * 10).round() - 1).clamp(0, 10) / 10,
                      });
                    }
                  },
                  const SingleActivator(LogicalKeyboardKey.keyK): () {
                    if (color != null) {
                      controller.configure({'kingside': !kingside});
                    }
                  },
                  const SingleActivator(LogicalKeyboardKey.keyQ): () {
                    if (color != null) {
                      controller.configure({'queenside': !queenside});
                    }
                  },
                },
          child: Focus(
            autofocus: true,
            child: Scaffold(
              backgroundColor: _compactSetup ? const Color(0xff373737) : null,
              appBar: controller.isAndroid
                  ? AppBar(
                      automaticallyImplyLeading: false,
                      title: _header(),
                      titleSpacing: 15,
                      toolbarHeight: 60,
                      backgroundColor: Theme.of(
                        context,
                      ).scaffoldBackgroundColor,
                      scrolledUnderElevation: 0,
                    )
                  : null,
              body: SafeArea(
                child: ListView(
                  padding: _compactSetup
                      ? EdgeInsets.zero
                      : const EdgeInsets.symmetric(
                          horizontal: 15,
                          vertical: 12,
                        ),
                  children: [
                    if (!_compactSetup && !controller.isAndroid) ...[
                      _header(),
                      const SizedBox(height: 12),
                    ],
                    if (update case final info?
                        when !updateDismissed && !_compactSetup) ...[
                      _updateNotice(info),
                      const SizedBox(height: 12),
                    ],
                    if (_showSetup) ...[_setup(), const SizedBox(height: 12)],
                    if (!_showSetup ||
                        controller.state!['engine_ready'] == true && !busy) ...[
                      if (controller.isAndroid) ...[
                        _phoneSetup(),
                        const SizedBox(height: 12),
                      ],
                      _controls(),
                    ],
                  ],
                ),
              ),
            ),
          ),
        );
}
