import 'dart:convert';
import 'dart:io';
import 'dart:ui' as ui;

import 'package:design_system/design_system.dart';
import 'package:flutter/rendering.dart';
import 'package:flutter/services.dart';
import 'package:flutter/widgets.dart';
import 'package:flutter_test/flutter_test.dart';

const keptFolder = 'test/pictures';
const textRobotoFile = 'test/fonts/Geologica-Text.ttf';
const otherThemesFolder = 'build/pictures';
const drawVariable = 'PLUMAGE_DRAW';
const onlyVariable = 'PLUMAGE_ONLY';
const channelTolerance = 16;
const changedShare = 0.0001;

final drawing = Platform.environment[drawVariable] == '1';

bool wanted(String name) {
  final only = Platform.environment[onlyVariable];
  return only == null || only.isEmpty || only == name;
}

String redrawWords(String name) => 'just gui screens $name';

class FontCoverage {
  final Map<String, Set<int>> _glyphs = {};

  void add(String family, Uint8List bytes) {
    _glyphs.putIfAbsent(family, () => {}).addAll(codepointsOf(bytes));
  }

  bool has(String family) => _glyphs.containsKey(family);

  bool covers(String family, int rune) =>
      _glyphs[family]?.contains(rune) ?? false;
}

Set<int> codepointsOf(Uint8List bytes) {
  final data = ByteData.sublistView(bytes);
  final tables = data.getUint16(4);
  int? cmap;
  for (var at = 0; at < tables; at++) {
    final entry = 12 + at * 16;
    if (ascii.decode(bytes.sublist(entry, entry + 4)) == 'cmap') {
      cmap = data.getUint32(entry + 8);
    }
  }
  final found = <int>{};
  if (cmap == null) {
    return found;
  }
  final subtables = data.getUint16(cmap + 2);
  for (var at = 0; at < subtables; at++) {
    final start = cmap + data.getUint32(cmap + 4 + at * 8 + 4);
    final format = data.getUint16(start);
    if (format == 4) {
      _formatFour(data, start, found);
    } else if (format == 12) {
      _formatTwelve(data, start, found);
    }
  }
  return found;
}

void _formatFour(ByteData data, int start, Set<int> found) {
  final segments = data.getUint16(start + 6) ~/ 2;
  final ends = start + 14;
  final starts = ends + segments * 2 + 2;
  final deltas = starts + segments * 2;
  final offsets = deltas + segments * 2;
  for (var at = 0; at < segments; at++) {
    final end = data.getUint16(ends + at * 2);
    final first = data.getUint16(starts + at * 2);
    final delta = data.getInt16(deltas + at * 2);
    final offset = data.getUint16(offsets + at * 2);
    for (var code = first; code <= end && code < 0xFFFF; code++) {
      if (offset == 0) {
        if ((code + delta) & 0xFFFF != 0) {
          found.add(code);
        }
        continue;
      }
      final glyph = offsets + at * 2 + offset + (code - first) * 2;
      if (glyph + 2 <= data.lengthInBytes && data.getUint16(glyph) != 0) {
        found.add(code);
      }
    }
  }
}

void _formatTwelve(ByteData data, int start, Set<int> found) {
  final groups = data.getUint32(start + 12);
  for (var at = 0; at < groups; at++) {
    final group = start + 16 + at * 12;
    final first = data.getUint32(group);
    final end = data.getUint32(group + 4);
    for (var code = first; code <= end; code++) {
      found.add(code);
    }
  }
}

final coverage = FontCoverage();
bool _fontsLoaded = false;

Future<void> loadFonts() => loadFontsWith('test/fonts/Geologica.ttf');

Future<void> loadFontsWith(String robotoFile) async {
  if (_fontsLoaded) {
    return;
  }
  _fontsLoaded = true;
  final text = await rootBundle.loadString('FontManifest.json');
  final manifest = jsonDecode(text) as List<dynamic>;
  for (final entry in manifest) {
    final family = (entry as Map<String, dynamic>)['family'] as String;
    final loader = FontLoader(family);
    for (final font in entry['fonts'] as List<dynamic>) {
      final asset = (font as Map<String, dynamic>)['asset'] as String;
      final data = await rootBundle.load(asset);
      loader.addFont(Future.value(data));
      coverage.add(
        family,
        data.buffer.asUint8List(data.offsetInBytes, data.lengthInBytes),
      );
    }
    await loader.load();
  }
  final geologica = await File(robotoFile).readAsBytes();
  for (final family in ['Roboto', 'monospace']) {
    final loader = FontLoader(family)
      ..addFont(Future.value(ByteData.sublistView(geologica)));
    await loader.load();
    coverage.add(family, geologica);
  }
}

class MissingLetters implements Exception {
  MissingLetters(this.missing);

  final Set<String> missing;

  @override
  String toString() =>
      'The picture would have missing letters or blocks: '
      '${(missing.toList()..sort()).join(', ')}';
}

Set<String> lettersMissing(RenderObject root, FontCoverage fonts) {
  final missing = <String>{};
  void span(InlineSpan one, TextStyle? inherited) {
    if (one is! TextSpan) {
      return;
    }
    final style = inherited == null ? one.style : inherited.merge(one.style);
    final text = one.text;
    if (text != null) {
      final families = [
        style?.fontFamily ?? 'Ahem',
        ...?style?.fontFamilyFallback,
      ];
      for (final rune in text.runes) {
        final shown = rune > 0x20 && !(rune >= 0x7F && rune <= 0xA0);
        if (shown && !families.any((family) => fonts.covers(family, rune))) {
          final code = rune.toRadixString(16).toUpperCase().padLeft(4, '0');
          missing.add(
            '${families.first}: ${String.fromCharCode(rune)} (U+$code)',
          );
        }
      }
    }
    for (final child in one.children ?? const <InlineSpan>[]) {
      span(child, style);
    }
  }

  void walk(RenderObject one) {
    if (one is RenderParagraph) {
      span(one.text, null);
    }
    one.visitChildren(walk);
  }

  walk(root);
  return missing;
}

Future<Uint8List> drawn(WidgetTester tester, {FontCoverage? fonts}) async {
  await tester.runAsync(() async {
    for (final one in find.byType(Image).evaluate()) {
      await precacheImage((one.widget as Image).image, one);
    }
  });
  await tester.pump();
  final view = tester.binding.renderViews.first;
  final missing = lettersMissing(view, fonts ?? coverage);
  if (missing.isNotEmpty) {
    throw MissingLetters(missing);
  }
  final bytes = await tester.runAsync(() async {
    final image = await (view.debugLayer! as OffsetLayer).toImage(
      Offset.zero & view.size,
    );
    final data = await image.toByteData(format: ui.ImageByteFormat.png);
    return data!.buffer.asUint8List();
  });
  return bytes!;
}

Future<({int width, int height, Uint8List rgba})> decoded(Uint8List png) async {
  final codec = await ui.instantiateImageCodec(png);
  final frame = await codec.getNextFrame();
  final data = await frame.image.toByteData();
  return (
    width: frame.image.width,
    height: frame.image.height,
    rgba: data!.buffer.asUint8List(),
  );
}

Future<String?> difference(Uint8List kept, Uint8List now) async {
  final before = await decoded(kept);
  final after = await decoded(now);
  if (before.width != after.width || before.height != after.height) {
    return 'was ${before.width}x${before.height}, now ${after.width}x${after.height}';
  }
  var changed = 0;
  for (var at = 0; at < before.rgba.length; at += 4) {
    for (var channel = 0; channel < 4; channel++) {
      if ((before.rgba[at + channel] - after.rgba[at + channel]).abs() >
          channelTolerance) {
        changed++;
        break;
      }
    }
  }
  final pixels = before.rgba.length ~/ 4;
  if (changed > pixels * changedShare) {
    return '$changed of $pixels pixels changed';
  }
  return null;
}

bool get comparesHere => Platform.isLinux;

Future<void> keepOrCompare(
  WidgetTester tester,
  String name,
  Uint8List now,
) async {
  final file = File('$keptFolder/$name.png');
  if (drawing) {
    file
      ..createSync(recursive: true)
      ..writeAsBytesSync(now);
    return;
  }
  if (!comparesHere) {
    return;
  }
  if (!file.existsSync()) {
    fail(
      'No kept picture of $name. Draw it with `${redrawWords(name)}` and '
      'commit it.',
    );
  }
  final changed = await tester.runAsync(
    () async => difference(file.readAsBytesSync(), now),
  );
  if (changed != null) {
    fail(
      'The screen $name changed: $changed. If the change is wanted, draw it '
      'again with `${redrawWords(name)}`, look at it, and commit it.',
    );
  }
}

void keepOtherThemes(String name, PlumagePalette palette, Uint8List now) {
  File('$otherThemesFolder/${palette.name}/$name.png')
    ..createSync(recursive: true)
    ..writeAsBytesSync(now);
}

typedef Show = Future<void> Function(WidgetTester tester, PlumageColors colors);

void screen(
  String name,
  Size size,
  Show show, {
  List<PlumagePalette> others = const [
    PlumagePalette.daylight,
    PlumagePalette.tawny,
    PlumagePalette.snowy,
    PlumagePalette.kingfisher,
  ],
  Future<void> Function() fonts = loadFonts,
}) {
  setUpAll(fonts);
  testWidgets('draws $name on Nightjar at ${size.width}x${size.height}', (
    tester,
  ) async {
    if (!wanted(name)) {
      return;
    }
    tester.view.physicalSize = size;
    tester.view.devicePixelRatio = 1;
    addTearDown(tester.view.reset);
    await show(tester, PlumageColors.night);
    await keepOrCompare(tester, name, await drawn(tester));
    if (!drawing) {
      return;
    }
    for (final palette in others) {
      await tester.pumpWidget(const SizedBox());
      await show(tester, palette.colors);
      keepOtherThemes(name, palette, await drawn(tester));
    }
  });
}
