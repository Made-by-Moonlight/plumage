import 'dart:async';

import 'package:design_system/design_system.dart';
import 'package:flutter_markdown_plus/flutter_markdown_plus.dart';
import 'package:material_ui/material_ui.dart';

typedef OpenLink = Future<void> Function(String url);

class LinkOpener extends InheritedWidget {
  const LinkOpener({super.key, required this.open, required super.child});

  final OpenLink open;

  static OpenLink? maybeOf(BuildContext context) =>
      context.dependOnInheritedWidgetOfExactType<LinkOpener>()?.open;

  @override
  bool updateShouldNotify(LinkOpener oldWidget) => open != oldWidget.open;
}

MarkdownStyleSheet plumageSheet(PlumageColors colors, TextStyle base) {
  final size = base.fontSize ?? 14;
  TextStyle heading(double grow, FontWeight weight) =>
      base.copyWith(fontSize: size + grow, fontWeight: weight, height: 1.3);
  final code = base.copyWith(
    fontFamily: 'monospace',
    fontSize: size * 0.9,
    color: colors.text,
    backgroundColor: colors.raised,
  );
  return MarkdownStyleSheet(
    p: base,
    a: base.copyWith(
      color: colors.accent,
      decoration: TextDecoration.underline,
      decorationColor: colors.accent,
    ),
    strong: base.copyWith(fontWeight: FontWeight.w700),
    em: base.copyWith(fontStyle: FontStyle.italic),
    del: base.copyWith(decoration: TextDecoration.lineThrough),
    code: code,
    h1: heading(5, FontWeight.w700),
    h2: heading(3, FontWeight.w700),
    h3: heading(1, FontWeight.w600),
    h4: heading(0, FontWeight.w600),
    h5: heading(0, FontWeight.w600),
    h6: heading(0, FontWeight.w600),
    listBullet: base,
    blockquote: base.copyWith(color: colors.text2),
    blockquotePadding: const EdgeInsets.only(left: 12, top: 2, bottom: 2),
    blockquoteDecoration: BoxDecoration(
      border: Border(left: BorderSide(color: colors.line, width: 3)),
    ),
    codeblockPadding: const EdgeInsets.all(10),
    codeblockDecoration: BoxDecoration(
      color: colors.raised,
      border: Border.all(color: colors.line),
      borderRadius: BorderRadius.circular(8),
    ),
    tableHead: base.copyWith(fontWeight: FontWeight.w600),
    tableBody: base,
    tableBorder: TableBorder.all(color: colors.line),
    tableHeadCellsDecoration: BoxDecoration(color: colors.raised),
    tableCellsPadding: const EdgeInsets.symmetric(horizontal: 10, vertical: 6),
    tableHeadCellsPadding: const EdgeInsets.symmetric(
      horizontal: 10,
      vertical: 6,
    ),
    tableColumnWidth: const IntrinsicColumnWidth(),
    horizontalRuleDecoration: BoxDecoration(
      border: Border(top: BorderSide(color: colors.line)),
    ),
  );
}

class MarkdownText extends StatelessWidget {
  const MarkdownText(this.text, {super.key, this.style});

  final String text;
  final TextStyle? style;

  @override
  Widget build(BuildContext context) {
    final colors = PlumageTheme.of(context);
    final base =
        style ?? TextStyle(color: colors.text, fontSize: 15, height: 1.5);
    final open = LinkOpener.maybeOf(context);
    return SelectionArea(
      child: MarkdownBody(
        data: text,
        fitContent: true,
        softLineBreak: true,
        styleSheet: plumageSheet(colors, base),
        imageBuilder: (uri, title, alt) => Text(
          alt == null || alt.isEmpty ? uri.toString() : alt,
          style: base.copyWith(color: colors.textMuted),
        ),
        onTapLink: (text, href, title) {
          if (href != null && open != null) {
            unawaited(open(href));
          }
        },
      ),
    );
  }
}
