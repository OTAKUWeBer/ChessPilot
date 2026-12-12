import 'dart:async';

import 'package:flutter/services.dart';

class DesktopPlatform {
  static const channel = MethodChannel('chesspilot/desktop');
  static Future<void> setupWindow(bool enabled, {required int height}) async {
    try {
      await channel.invokeMethod<void>('setupWindow', {
        'enabled': enabled,
        'height': height,
      });
    } on MissingPluginException {
      // Non-desktop frontends keep their normal screen size.
    }
  }

  /// macOS: hands focus back to the app showing the board before ChessPilot clicks it.
  static Future<void> focusBoard() async {
    try {
      await channel
          .invokeMethod<bool>('focusBoard')
          .timeout(const Duration(milliseconds: 800));
    } on MissingPluginException {
      // Only macOS needs this.
    } on PlatformException {
      // Not fatal: the click may still activate the browser.
    } on TimeoutException {
      // Same as above.
    }
  }

  static Future<Map<String, dynamic>?> returnTarget(Offset point) async {
    try {
      final value = await channel
          .invokeMapMethod<String, dynamic>('returnTarget', {
            'x': point.dx,
            'y': point.dy,
          })
          .timeout(const Duration(milliseconds: 500), onTimeout: () => null);
      return value;
    } on MissingPluginException {
      return null;
    }
  }
}
