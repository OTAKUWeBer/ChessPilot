import 'dart:convert';
import 'package:flutter/services.dart';

class AndroidPlatform {
  static const channel = MethodChannel('chesspilot/android');
  Future<Map<String, dynamic>> connect() async =>
      jsonDecode((await channel.invokeMethod<String>('connect'))!)
          as Map<String, dynamic>;
  Future<Map<String, dynamic>> status() async => Map<String, dynamic>.from(
    (await channel.invokeMapMethod<String, dynamic>('status'))!,
  );
  Future<void> action(String name) => channel.invokeMethod<void>(name);
  Future<void> openUrl(String url) =>
      channel.invokeMethod<void>('openUrl', url);
  Future<Map<String, dynamic>> updateDevice() async =>
      Map<String, dynamic>.from(
        (await channel.invokeMapMethod<String, dynamic>('updateDevice'))!,
      );

  /// Checks the APK and opens Android's installer. Returns `permission` when the user
  /// must first allow ChessPilot to install updates.
  Future<String> installApk(String path, String sha256) async => (await channel
      .invokeMethod<String>('installApk', {'path': path, 'sha256': sha256}))!;
}
