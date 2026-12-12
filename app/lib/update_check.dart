import 'dart:async';
import 'dart:convert';
import 'dart:io';

/// This build's version. A test keeps it equal to pubspec.yaml.
const appVersion = '3.3.0';

/// Only the latest published release is read; drafts and prereleases are skipped by GitHub.
const releasesApi =
    'https://api.github.com/repos/OTAKUWeBer/ChessPilot/releases/latest';

/// The only pages ChessPilot opens, and the only place it downloads updates from.
const releasePagePrefix = 'https://github.com/OTAKUWeBer/ChessPilot/releases/';
const downloadPrefix = '${releasePagePrefix}download/';

class UpdateAsset {
  const UpdateAsset(this.name, this.url, this.size, this.sha256);
  final String name;
  final String url;
  final int size;

  /// GitHub's published digest, such as `sha256:…`.
  final String sha256;
}

class UpdateInfo {
  const UpdateInfo(
    this.version,
    this.url,
    this.kind,
    this.summary,
    this.assets,
  );
  final String version;
  final String url;

  /// "Bug fixes", "New features" or "Major update".
  final String kind;

  /// The first lines of the release notes, as plain text.
  final String summary;
  final List<UpdateAsset> assets;
}

/// `3.2.1` or `v3.2.1` to [3, 2, 1]; anything else (such as `3.3.0-beta`) is ignored.
List<int>? parseVersion(String text) {
  final match = RegExp(r'^v?(\d{1,4})\.(\d{1,4})\.(\d{1,4})$').firstMatch(text);
  return match == null
      ? null
      : [for (var i = 1; i <= 3; i++) int.parse(match.group(i)!)];
}

bool isNewer(String candidate, String current) {
  final a = parseVersion(candidate), b = parseVersion(current);
  if (a == null || b == null) return false;
  for (var i = 0; i < 3; i++) {
    if (a[i] != b[i]) return a[i] > b[i];
  }
  return false;
}

String updateKind(String candidate, String current) {
  final a = parseVersion(candidate)!, b = parseVersion(current)!;
  if (a[0] != b[0]) return 'Major update';
  if (a[1] != b[1]) return 'New features';
  return 'Bug fixes';
}

/// Release notes are Markdown; keep a few readable lines for the pop-up.
String summarize(String notes) {
  final lines = <String>[];
  for (var line in const LineSplitter().convert(notes)) {
    line = line
        .replaceAll(RegExp(r'!\[[^\]]*\]\([^)]*\)'), '')
        .replaceAllMapped(RegExp(r'\[([^\]]*)\]\([^)]*\)'), (m) => m[1]!)
        .replaceAll(RegExp(r'[*_`>#]'), '')
        .replaceFirst(RegExp(r'^\s*[-+]\s+'), '• ')
        .trim();
    if (line.isEmpty || line.startsWith('|') || line.startsWith('<')) continue;
    lines.add(line);
    if (lines.length == 6) break;
  }
  final text = lines.join('\n');
  return text.length > 600 ? '${text.substring(0, 600)}…' : text;
}

/// Reads GitHub's answer. Returns an update only for a newer, normal release whose page
/// and files are on this project's own release list.
UpdateInfo? updateFrom(Object? json, String current) {
  if (json is! Map) return null;
  final tag = json['tag_name'], url = json['html_url'];
  if (tag is! String || url is! String) return null;
  if (json['draft'] == true || json['prerelease'] == true) return null;
  if (!_isOwn(url, releasePagePrefix)) return null;
  if (!isNewer(tag, current)) return null;
  final version = tag.startsWith('v') ? tag.substring(1) : tag;
  final assets = <UpdateAsset>[];
  for (final asset in json['assets'] is List ? json['assets'] as List : []) {
    if (asset is! Map) continue;
    final name = asset['name'], link = asset['browser_download_url'];
    final size = asset['size'], digest = asset['digest'];
    if (name is String &&
        link is String &&
        size is int &&
        digest is String &&
        RegExp(r'^sha256:[0-9a-f]{64}$').hasMatch(digest) &&
        _isOwn(link, downloadPrefix)) {
      assets.add(UpdateAsset(name, link, size, digest));
    }
  }
  final notes = json['body'];
  return UpdateInfo(
    version,
    url,
    updateKind(tag, current),
    notes is String ? summarize(notes) : '',
    assets,
  );
}

bool _isOwn(String url, String prefix) {
  final page = Uri.tryParse(url);
  return page != null &&
      page.scheme == 'https' &&
      page.host == 'github.com' &&
      url.startsWith(prefix);
}

/// The release file that matches how this copy was installed, or null to open the page.
UpdateAsset? assetFor(
  UpdateInfo update,
  String installKind, {
  String abi = '',
}) {
  final suffix = switch (installKind) {
    'windows-setup' => '-Windows-Setup.exe',
    'windows-portable' => '-Windows-Portable.zip',
    'macos' => '-macOS.dmg',
    'linux-appimage' => '-Linux.AppImage',
    'linux-deb' => '-Linux.deb',
    'linux-run' => '-Linux-Setup.run',
    'android' => switch (abi) {
      'arm64-v8a' => '-Android-arm64.apk',
      'armeabi-v7a' => '-Android-armv7.apk',
      'x86_64' => '-Android-x86_64.apk',
      _ => '-Android.apk',
    },
    _ => null,
  };
  if (suffix == null) return null;
  final name = 'ChessPilot-${update.version}$suffix';
  for (final asset in update.assets) {
    if (asset.name == name) return asset;
  }
  return null;
}

/// One read-only request. Sends no personal data and fails quietly: an offline computer,
/// GitHub's rate limit or any surprise just means no notice.
Future<UpdateInfo?> checkForUpdate({String current = appVersion}) async {
  final client = HttpClient()
    ..connectionTimeout = const Duration(seconds: 10)
    ..userAgent = 'ChessPilot-update-check';
  try {
    final request = await client.getUrl(Uri.parse(releasesApi));
    request.headers.set(
      HttpHeaders.acceptHeader,
      'application/vnd.github+json',
    );
    final response = await request.close().timeout(const Duration(seconds: 10));
    if (response.statusCode != 200) {
      await response.drain<void>();
      return null;
    }
    final bytes = <int>[];
    await for (final chunk in response.timeout(const Duration(seconds: 10))) {
      bytes.addAll(chunk);
      // The release description is a few KB; refuse anything unreasonable.
      if (bytes.length > 1024 * 1024) return null;
    }
    return updateFrom(jsonDecode(utf8.decode(bytes)), current);
  } catch (_) {
    return null;
  } finally {
    client.close(force: true);
  }
}

/// Downloads [asset] into [folder] and returns the finished file. Stops at the published
/// size; the native side checks the SHA-256 before anything is installed.
Future<File> downloadUpdate(
  UpdateAsset asset,
  Directory folder, {
  required void Function(double progress) onProgress,
  required bool Function() cancelled,
}) async {
  await folder.create(recursive: true);
  if (Platform.isLinux) {
    // Private whatever the umask: the installer refuses a folder others can change.
    final mode = await Process.run('chmod', ['700', folder.path]);
    if (mode.exitCode != 0) {
      throw const FileSystemException(
        'Could not make the update folder private',
      );
    }
  }
  final file = File('${folder.path}${Platform.pathSeparator}${asset.name}');
  final part = File('${file.path}.part');
  final client = HttpClient()
    ..connectionTimeout = const Duration(seconds: 20)
    ..userAgent = 'ChessPilot-update';
  IOSink? sink;
  // Cancel works even while the connection is stalled between chunks.
  final watch = Timer.periodic(const Duration(milliseconds: 250), (_) {
    if (cancelled()) client.close(force: true);
  });
  try {
    final request = await client.getUrl(Uri.parse(asset.url));
    final response = await request.close().timeout(const Duration(seconds: 30));
    if (response.statusCode != 200) {
      throw HttpException('Download failed (HTTP ${response.statusCode})');
    }
    sink = part.openWrite();
    var received = 0;
    await for (final chunk in response.timeout(const Duration(seconds: 60))) {
      if (cancelled()) throw const _Cancelled();
      received += chunk.length;
      if (received > asset.size) {
        throw const HttpException('Download too large');
      }
      sink.add(chunk);
      onProgress(received / asset.size);
    }
    await sink.flush();
    await sink.close();
    sink = null;
    if (received != asset.size) {
      throw const HttpException('Download incomplete');
    }
    if (cancelled()) throw const _Cancelled();
    if (await file.exists()) await file.delete();
    return await part.rename(file.path);
  } catch (error) {
    await sink?.close().catchError((Object _) {});
    if (await part.exists()) await part.delete().catchError((Object _) => part);
    if (error is _Cancelled || cancelled()) throw const UpdateCancelled();
    rethrow;
  } finally {
    watch.cancel();
    client.close(force: true);
  }
}

class _Cancelled implements Exception {
  const _Cancelled();
}

class UpdateCancelled implements Exception {
  const UpdateCancelled();
  @override
  String toString() => 'Update cancelled';
}
