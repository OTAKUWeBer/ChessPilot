import 'dart:io';

import 'package:chesspilot/update_check.dart';
import 'package:flutter_test/flutter_test.dart';

Map<String, Object?> release(String tag, {String? url, bool pre = false}) => {
  'tag_name': tag,
  'html_url': url ?? '${releasePagePrefix}tag/$tag',
  'draft': false,
  'prerelease': pre,
};

void main() {
  test('the built-in version matches pubspec.yaml', () {
    final pubspec = File('pubspec.yaml').readAsStringSync();
    // Everything before the +build number, prerelease suffix included.
    final version = RegExp(
      r'^version:\s*([^+\s]+)',
      multiLine: true,
    ).firstMatch(pubspec)!.group(1);
    expect(appVersion, version);
  });

  test('only a newer normal release is offered', () {
    expect(updateFrom(release('v3.2.1'), '3.2.0')?.version, '3.2.1');
    expect(updateFrom(release('v3.10.0'), '3.9.9')?.version, '3.10.0');
    expect(updateFrom(release('v4.0.0'), '3.2.0')?.version, '4.0.0');
    expect(updateFrom(release('v3.2.0'), '3.2.0'), isNull);
    expect(updateFrom(release('v3.1.9'), '3.2.0'), isNull);
    expect(updateFrom(release('v3.3.0', pre: true), '3.2.0'), isNull);
    expect(updateFrom(release('v3.3.0-beta'), '3.2.0'), isNull);
    expect(updateFrom(release('maia2-model-v1'), '3.2.0'), isNull);
  });

  test('the notice never points anywhere but this project', () {
    for (final url in [
      'https://evil.example/OTAKUWeBer/ChessPilot/releases/tag/v9.0.0',
      'http://github.com/OTAKUWeBer/ChessPilot/releases/tag/v9.0.0',
      'https://github.com/someone-else/ChessPilot/releases/tag/v9.0.0',
      'https://github.com.evil.example/OTAKUWeBer/ChessPilot/releases/',
    ]) {
      expect(
        updateFrom(release('v9.0.0', url: url), '3.2.0'),
        isNull,
        reason: url,
      );
    }
    expect(updateFrom('not json', '3.2.0'), isNull);
    expect(updateFrom({'tag_name': 3}, '3.2.0'), isNull);
  });

  test('each install gets its own release file, checked by GitHub digest', () {
    final names = [
      'Windows-Setup.exe',
      'Windows-Portable.zip',
      'macOS.dmg',
      'Linux.AppImage',
      'Linux.deb',
      'Linux-Setup.run',
      'Linux-Portable',
      'Android.apk',
      'Android-arm64.apk',
      'Android-armv7.apk',
      'Android-x86_64.apk',
    ];
    final json = {
      ...release('v3.2.1'),
      'body': '## What changed\n\n- Fixed **Mac** clicks\n- [Docs](https://x)',
      'assets': [
        for (final n in names)
          {
            'name': 'ChessPilot-3.2.1-$n',
            'browser_download_url':
                '${downloadPrefix}v3.2.1/ChessPilot-3.2.1-$n',
            'size': 10,
            'digest': 'sha256:${'a' * 64}',
          },
        {
          'name': 'ChessPilot-3.2.1-Windows-Setup.exe',
          'browser_download_url': 'https://evil.example/x.exe',
          'size': 10,
          'digest': 'sha256:${'b' * 64}',
        },
      ],
    };
    final update = updateFrom(json, '3.2.0')!;
    expect(update.kind, 'Bug fixes');
    expect(update.notes, const [
      UpdateNote(NoteStyle.heading, 'What changed'),
      UpdateNote(NoteStyle.bullet, 'Fixed Mac clicks'),
      UpdateNote(NoteStyle.bullet, 'Docs'),
    ]);
    String? pick(String kind, [String abi = '']) =>
        assetFor(update, kind, abi: abi)?.name.substring(17);
    expect(pick('windows-setup'), 'Windows-Setup.exe');
    expect(assetFor(update, 'windows-setup')!.url, startsWith(downloadPrefix));
    expect(pick('windows-portable'), 'Windows-Portable.zip');
    expect(pick('macos'), 'macOS.dmg');
    expect(pick('linux-appimage'), 'Linux.AppImage');
    expect(pick('linux-deb'), 'Linux.deb');
    expect(pick('linux-run'), 'Linux-Setup.run');
    expect(pick('linux-portable'), isNull);
    expect(pick('android', 'arm64-v8a'), 'Android-arm64.apk');
    expect(pick('android', 'armeabi-v7a'), 'Android-armv7.apk');
    expect(pick('android', 'x86_64'), 'Android-x86_64.apk');
    expect(pick('android', 'riscv64'), 'Android.apk');
    expect(updateFrom(release('v3.3.0'), '3.2.9')!.kind, 'New features');
    expect(updateFrom(release('v4.0.0'), '3.2.9')!.kind, 'Major update');
  });

  test(
    'downloads stop at the published size and leave nothing half-written',
    () async {
      final server = await HttpServer.bind(InternetAddress.loopbackIPv4, 0);
      server.listen((request) {
        final body = request.uri.path == '/big'
            ? List.filled(20, 1)
            : List.filled(10, 1);
        request.response
          ..add(body)
          ..close();
      });
      final folder = await Directory.systemTemp.createTemp(
        'chesspilot-update-test',
      );
      UpdateAsset asset(String path) => UpdateAsset(
        'ChessPilot-9.9.9-Linux.AppImage',
        'http://127.0.0.1:${server.port}$path',
        10,
        'sha256:${'a' * 64}',
      );
      try {
        final file = await downloadUpdate(
          asset('/ok'),
          folder,
          onProgress: (_) {},
          cancelled: () => false,
        );
        expect(await file.length(), 10);
        await file.delete();
        await expectLater(
          downloadUpdate(
            asset('/big'),
            folder,
            onProgress: (_) {},
            cancelled: () => false,
          ),
          throwsA(isA<HttpException>()),
        );
        await expectLater(
          downloadUpdate(
            asset('/ok'),
            folder,
            onProgress: (_) {},
            cancelled: () => true,
          ),
          throwsA(isA<UpdateCancelled>()),
        );
        expect(folder.listSync(), isEmpty);
      } finally {
        await server.close(force: true);
        await folder.delete(recursive: true);
      }
    },
  );

  test('the pop-up outline keeps what changed and skips download tables', () {
    final notes = summarize(
      File('../docs/releases/3.3.2.md').readAsStringSync(),
    );
    expect(notes.first.style, NoteStyle.text);
    expect(notes.first.text, startsWith('ChessPilot 3.3.2 keeps Auto going'));
    expect(
      notes,
      contains(
        const UpdateNote(
          NoteStyle.bullet,
          'Auto no longer stops on one odd frame.',
        ),
      ),
    );
    expect(
      notes,
      contains(
        const UpdateNote(NoteStyle.heading, 'macOS is no longer experimental'),
      ),
    );
    final text = notes.map((n) => n.text).join('\n');
    expect(text, isNot(contains('Choose your download')));
    expect(text, isNot(contains('.apk')));
    expect(text, isNot(contains('**')));
    expect(notes.length, lessThanOrEqualTo(8));
    // Every note is short: no mid-word cut, no wall of text.
    for (final note in notes) {
      expect(note.text.length, lessThan(220), reason: note.text);
    }
  });
}
