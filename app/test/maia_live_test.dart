import 'dart:io';
import 'package:flutter_test/flutter_test.dart';
import 'package:chesspilot/pilot_controller.dart';

/// Real network, real native runtime: choosing Maia downloads the published model,
/// Rust checks its SHA-256 and loads it. CI sets CHESSPILOT_MAIA_LIVE=1.
void main() {
  final live = Platform.environment['CHESSPILOT_MAIA_LIVE'] == '1';
  test(
    'choosing Maia downloads, verifies and loads the model once',
    () async {
      final controller = PilotController()..initialize(initializeEngine: false);
      addTearDown(controller.close);
      controller.configure({'engine': 'maia', 'rating': 1300});
      final progress = <double>[];
      controller.addListener(() {
        if (controller.humanProgress case final double p) progress.add(p);
      });
      Future<Map> waitForReady() async {
        final deadline = DateTime.now().add(const Duration(minutes: 5));
        var retried = false;
        while (DateTime.now().isBefore(deadline)) {
          await Future<void>.delayed(const Duration(milliseconds: 200));
          controller.command('status');
          final human = controller.state!['human'] as Map;
          if (human['ready'] == true) return human;
          if (controller.humanError != null) fail(controller.humanError!);
          // The app finds ONNX Runtime beside its executable or reuses the one board
          // detection loaded; flutter_tester has neither, so pass the packaged one.
          if (!retried &&
              controller.state!['busy'] != true &&
              '${controller.state!['error']}'.contains('ONNX Runtime')) {
            retried = true;
            controller.command('initialize_human', {
              'runtime_path': Platform.environment['CHESSPILOT_ORT'],
            });
          }
        }
        fail('Maia was not ready in time: ${controller.state!['status']}');
      }

      final human = await waitForReady();
      expect(progress, isNotEmpty);
      final model = File(human['path'] as String);
      expect(model.lengthSync(), human['size']);
      expect(File('${model.parent.path}/Maia2-LICENSE.txt').existsSync(), true);
      // Switching away and back reuses the verified file without downloading again.
      progress.clear();
      controller.configure({'engine': 'stockfish'});
      controller.configure({'engine': 'maia'});
      await waitForReady();
      expect(progress, isEmpty);
    },
    skip: live
        ? false
        : 'Set CHESSPILOT_MAIA_LIVE=1 to download the real model',
    timeout: const Timeout(Duration(minutes: 12)),
  );
}
