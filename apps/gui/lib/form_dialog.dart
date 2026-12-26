import 'package:design_system/design_system.dart';
import 'package:flutter/services.dart';
import 'package:material_ui/material_ui.dart';

class FieldSpec {
  const FieldSpec(
    this.label,
    this.text, {
    this.lines = 1,
    this.autofocus = false,
  });

  final String label;
  final TextEditingController text;
  final int lines;
  final bool autofocus;
}

class FormDialog extends StatelessWidget {
  const FormDialog({
    super.key,
    required this.title,
    required this.action,
    required this.fields,
    this.intro,
  });

  final String title;
  final String action;
  final List<FieldSpec> fields;
  final String? intro;

  @override
  Widget build(BuildContext context) {
    final colors = PlumageTheme.of(context);
    void done() => Navigator.of(context).pop(true);
    return CallbackShortcuts(
      bindings: {
        const SingleActivator(LogicalKeyboardKey.enter, control: true): done,
        const SingleActivator(LogicalKeyboardKey.enter, meta: true): done,
      },
      child: AlertDialog(
        backgroundColor: colors.panel,
        title: Text(title, style: TextStyle(color: colors.text, fontSize: 18)),
        content: SizedBox(
          width: 520,
          child: SingleChildScrollView(
            child: Column(
              mainAxisSize: MainAxisSize.min,
              crossAxisAlignment: CrossAxisAlignment.stretch,
              children: [
                if (intro case final intro?) ...[
                  Text(intro, style: TextStyle(color: colors.text2)),
                  const SizedBox(height: 12),
                ],
                for (final field in fields)
                  Padding(
                    padding: const EdgeInsets.only(bottom: 12),
                    child: TextField(
                      controller: field.text,
                      autofocus: field.autofocus,
                      minLines: field.lines,
                      maxLines: field.lines == 1 ? 1 : field.lines + 4,
                      style: TextStyle(color: colors.text, fontSize: 14),
                      decoration: InputDecoration(
                        labelText: field.label,
                        labelStyle: TextStyle(color: colors.textMuted),
                        filled: true,
                        fillColor: colors.raised,
                        border: const OutlineInputBorder(),
                      ),
                    ),
                  ),
                Text(
                  'Ctrl+Enter keeps it. What you typed stays here if you cancel.',
                  style: TextStyle(color: colors.textMuted, fontSize: 12),
                ),
              ],
            ),
          ),
        ),
        actions: [
          TextButton(
            onPressed: () => Navigator.of(context).pop(false),
            child: const Text('Cancel'),
          ),
          FilledButton(onPressed: done, child: Text(action)),
        ],
      ),
    );
  }
}
