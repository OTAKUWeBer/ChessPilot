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
    this.previousFailure,
  });
  final PilotController controller;
  final UpdateInfo update;

  /// Why the last attempt didn't install, if it failed.
  final String? previousFailure;

  @override
  State<UpdateDialog> createState() => _UpdateDialogState();
}

enum _Stage { ready, downloading, installing, failed }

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
      if (widget.controller.isAndroid) {
        // The browser downloads the APK over HTTPS from GitHub; tapping it installs the
        // update over this app. See MainActivity for why ChessPilot doesn't install it.
        await widget.controller.openReleasePage(asset!.url);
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
      // Cancel pressed while the last bytes were being saved.
      if (cancelled) {
        setState(() => stage = _Stage.ready);
        return;
      }
      setState(() => stage = _Stage.installing);
      await widget.controller.installUpdate(file, asset!.sha256);
      // The installer waits for ChessPilot to close, then reopens the new version.
      // Never wait forever: the installer is already waiting for ChessPilot to exit.
      await widget.controller
          .close()
          .timeout(const Duration(seconds: 5))
          .catchError((Object _) {});
      exit(0);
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

  String get readyText => widget.controller.isAndroid
      ? 'Your browser downloads the update for this phone. Tap the finished download to install it over ChessPilot; your settings stay.'
      : Platform.isMacOS
      // An ad-hoc signed app is a new app to macOS after each update.
      ? 'The update is downloaded and checked, then ChessPilot closes, updates and opens again. macOS then asks again for Screen Recording and Accessibility. If ChessPilot is already listed there, remove it with the minus button and add it again.'
      : 'The update is downloaded and checked, then ChessPilot closes, updates and opens again.';

  Widget note(UpdateNote note) => switch (note.style) {
    NoteStyle.heading => Padding(
      padding: const EdgeInsets.only(top: 10, bottom: 4),
      child: Text(
        note.text,
        style: const TextStyle(fontSize: 14, fontWeight: FontWeight.w600),
      ),
    ),
    NoteStyle.bullet => Padding(
      padding: const EdgeInsets.only(bottom: 4),
      child: Row(
        crossAxisAlignment: CrossAxisAlignment.start,
        children: [
          const Padding(
            padding: EdgeInsets.only(left: 2, right: 8),
            child: Text('•', style: TextStyle(color: Color(0xff81c784))),
          ),
          Expanded(
            child: Text(note.text, style: const TextStyle(fontSize: 13)),
          ),
        ],
      ),
    ),
    NoteStyle.text => Padding(
      padding: const EdgeInsets.only(bottom: 4),
      child: Text(
        note.text,
        style: const TextStyle(fontSize: 13, color: Colors.white70),
      ),
    ),
  };

  @override
  Widget build(BuildContext context) {
    final busy = stage == _Stage.downloading || stage == _Stage.installing;
    final theme = Theme.of(context);
    final small = TextStyle(fontSize: 12, color: Colors.white70);
    final buttons = switch (stage) {
      _Stage.downloading => [
        TextButton(
          onPressed: () => cancelled = true,
          child: const Text('Cancel'),
        ),
      ],
      _Stage.installing => <Widget>[],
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
        FilledButton(onPressed: start, child: const Text('Update now')),
      ],
    };
    return PopScope(
      canPop: !busy,
      child: Dialog(
        insetPadding: const EdgeInsets.symmetric(horizontal: 16, vertical: 24),
        child: ConstrainedBox(
          constraints: const BoxConstraints(maxWidth: 420),
          child: Padding(
            padding: const EdgeInsets.fromLTRB(20, 20, 20, 12),
            child: Column(
              mainAxisSize: MainAxisSize.min,
              crossAxisAlignment: CrossAxisAlignment.stretch,
              children: [
                // Header: always visible.
                Text(
                  'ChessPilot ${update.version} is available',
                  style: theme.textTheme.titleLarge?.copyWith(
                    fontSize: 20,
                    fontWeight: FontWeight.w600,
                  ),
                ),
                const SizedBox(height: 4),
                Text(
                  update.kind,
                  style: const TextStyle(
                    color: Color(0xff81c784),
                    fontWeight: FontWeight.w600,
                  ),
                ),
                const SizedBox(height: 8),
                // Body: scrolls when the window or phone is small or text is large.
                Flexible(
                  child: Scrollbar(
                    child: SingleChildScrollView(
                      key: const Key('update-notes'),
                      child: Column(
                        crossAxisAlignment: CrossAxisAlignment.start,
                        children: [
                          if (stage == _Stage.ready &&
                              widget.previousFailure != null)
                            Padding(
                              padding: const EdgeInsets.only(bottom: 8),
                              child: Text(
                                'The last update didn\'t install: ${widget.previousFailure}\n\nYou can try again, or download it from the release notes page.',
                                style: TextStyle(
                                  fontSize: 12,
                                  color: theme.colorScheme.error,
                                ),
                              ),
                            ),
                          if (stage == _Stage.failed)
                            Padding(
                              padding: const EdgeInsets.only(bottom: 8),
                              child: Text(
                                'The update could not be installed: $problem\n\nNothing was changed. You can try again or download it yourself.',
                                style: TextStyle(
                                  fontSize: 12,
                                  color: theme.colorScheme.error,
                                ),
                              ),
                            ),
                          ...update.notes.map(note),
                          Align(
                            alignment: Alignment.centerLeft,
                            child: TextButton(
                              style: TextButton.styleFrom(
                                padding: EdgeInsets.zero,
                                minimumSize: const Size(0, 36),
                              ),
                              onPressed: () => widget.controller
                                  .openReleasePage(update.url)
                                  .catchError((Object _) {}),
                              child: const Text('Read the full release notes'),
                            ),
                          ),
                          if (stage == _Stage.ready) ...[
                            const SizedBox(height: 4),
                            Text(readyText, style: small),
                          ],
                        ],
                      ),
                    ),
                  ),
                ),
                // Footer: progress and buttons never scroll away.
                if (stage == _Stage.downloading) ...[
                  const SizedBox(height: 12),
                  LinearProgressIndicator(value: progress),
                  const SizedBox(height: 6),
                  Text(
                    'Downloading… ${(progress * 100).round()}%'
                    '${asset == null ? '' : ' of ${(asset!.size / 1048576).toStringAsFixed(0)} MB'}',
                    style: small,
                  ),
                ],
                if (stage == _Stage.installing) ...[
                  const SizedBox(height: 12),
                  const LinearProgressIndicator(),
                  const SizedBox(height: 6),
                  Text(
                    'Checking the download and starting the update…',
                    style: small,
                  ),
                ],
                if (buttons.isNotEmpty) ...[
                  const SizedBox(height: 12),
                  Wrap(
                    alignment: WrapAlignment.end,
                    spacing: 8,
                    runSpacing: 8,
                    children: buttons,
                  ),
                ],
              ],
            ),
          ),
        ),
      ),
    );
  }
}
