import 'dart:io';

import 'package:flutter/material.dart';

import 'pilot_controller.dart';
import 'update_check.dart';

/// The "update available" pop-up: shows what changed, downloads the right file for this
/// device, checks it, and installs it after the user agrees.
class UpdateDialog extends StatefulWidget {
  const UpdateDialog({
    super.key,
    required this.controller,
    required this.update,
  });
  final PilotController controller;
  final UpdateInfo update;

  @override
  State<UpdateDialog> createState() => _UpdateDialogState();
}

enum _Stage { ready, downloading, installing, permission, failed }

class _UpdateDialogState extends State<UpdateDialog> {
  _Stage stage = _Stage.ready;
  double progress = 0;
  String? problem;
  bool cancelled = false;
  File? downloaded;
  UpdateAsset? asset;

  UpdateInfo get update => widget.update;

  Future<void> start() async {
    setState(() {
      stage = _Stage.downloading;
      progress = 0;
      problem = null;
      cancelled = false;
    });
    try {
      final target = await widget.controller.updateTarget();
      asset = assetFor(update, target.kind, abi: target.abi);
      if (asset == null) {
        // This kind of install cannot update itself (for example the one-file Linux app).
        await widget.controller.openReleasePage(update.url);
        if (mounted) Navigator.of(context).pop();
        return;
      }
      final file = downloaded != null && await downloaded!.exists()
          ? downloaded!
          : await downloadUpdate(
              asset!,
              target.folder,
              cancelled: () => cancelled,
              onProgress: (value) {
                if (mounted) setState(() => progress = value);
              },
            );
      downloaded = file;
      if (!mounted) return;
      setState(() => stage = _Stage.installing);
      final result = await widget.controller.installUpdate(file, asset!.sha256);
      if (!mounted) return;
      if (result == 'permission') {
        setState(() => stage = _Stage.permission);
      } else if (result == 'installer') {
        // Android shows its own install screen from here.
        Navigator.of(context).pop();
      } else {
        // The installer waits for ChessPilot to close, then reopens the new version.
        // Never wait forever: the installer is already waiting for ChessPilot to exit.
        await widget.controller
            .close()
            .timeout(const Duration(seconds: 5))
            .catchError((Object _) {});
        exit(0);
      }
    } on UpdateCancelled {
      if (mounted) setState(() => stage = _Stage.ready);
    } catch (error) {
      downloaded = null;
      if (mounted) {
        setState(() {
          stage = _Stage.failed;
          problem = '$error'
              .replaceFirst('Bad state: ', '')
              .replaceFirst('HttpException: ', '');
        });
      }
    }
  }

  @override
  Widget build(BuildContext context) {
    final busy = stage == _Stage.downloading || stage == _Stage.installing;
    return PopScope(
      canPop: !busy,
      child: AlertDialog(
        title: Text('ChessPilot ${update.version} is available'),
        content: SizedBox(
          width: 340,
          child: Column(
            mainAxisSize: MainAxisSize.min,
            crossAxisAlignment: CrossAxisAlignment.start,
            children: [
              Text(
                update.kind,
                style: const TextStyle(
                  color: Color(0xff81c784),
                  fontWeight: FontWeight.w600,
                ),
              ),
              if (update.summary.isNotEmpty) ...[
                const SizedBox(height: 8),
                Text(update.summary, style: const TextStyle(fontSize: 13)),
              ],
              const SizedBox(height: 12),
              ...switch (stage) {
                _Stage.ready => [
                  Text(
                    widget.controller.isAndroid
                        ? 'The update is downloaded and checked, then Android asks you to confirm the install.'
                        : Platform.isMacOS
                        // An ad-hoc signed app is a new app to macOS after each update.
                        ? 'The update is downloaded and checked, then ChessPilot closes, updates and opens again.\n\nmacOS then asks again for Screen Recording and Accessibility. If ChessPilot is already listed there, remove it with the minus button and add it again.'
                        : 'The update is downloaded and checked, then ChessPilot closes, updates and opens again.',
                    style: const TextStyle(fontSize: 12, color: Colors.white70),
                  ),
                ],
                _Stage.downloading => [
                  LinearProgressIndicator(value: progress),
                  const SizedBox(height: 6),
                  Text(
                    'Downloading… ${(progress * 100).round()}%'
                    '${asset == null ? '' : ' of ${(asset!.size / 1048576).toStringAsFixed(0)} MB'}',
                    style: const TextStyle(fontSize: 12),
                  ),
                ],
                _Stage.installing => [
                  const LinearProgressIndicator(),
                  const SizedBox(height: 6),
                  const Text(
                    'Checking the download and starting the update…',
                    style: TextStyle(fontSize: 12),
                  ),
                ],
                _Stage.permission => [
                  const Text(
                    'Android needs your OK once: turn on "Allow from this source" for ChessPilot, come back, and tap Install.',
                    style: TextStyle(fontSize: 12),
                  ),
                ],
                _Stage.failed => [
                  Text(
                    'The update could not be installed: $problem\n\nNothing was changed. You can try again or download it yourself.',
                    style: TextStyle(
                      fontSize: 12,
                      color: Theme.of(context).colorScheme.error,
                    ),
                  ),
                ],
              },
            ],
          ),
        ),
        actions: switch (stage) {
          _Stage.downloading => [
            TextButton(
              onPressed: () => cancelled = true,
              child: const Text('Cancel'),
            ),
          ],
          _Stage.installing => const [],
          _Stage.failed => [
            TextButton(
              onPressed: () {
                widget.controller
                    .openReleasePage(update.url)
                    .catchError((Object _) {});
                Navigator.of(context).pop();
              },
              child: const Text('Open download page'),
            ),
            FilledButton(onPressed: start, child: const Text('Try again')),
          ],
          _ => [
            TextButton(
              onPressed: () => Navigator.of(context).pop(),
              child: const Text('Later'),
            ),
            FilledButton(
              onPressed: start,
              child: Text(
                stage == _Stage.permission ? 'Install' : 'Update now',
              ),
            ),
          ],
        },
      ),
    );
  }
}
