import 'package:design_system/design_system.dart';
import 'package:material_ui/material_ui.dart';

enum Section {
  atlas('Atlas', RailGlyph.atlas),
  design('Design', RailGlyph.design),
  board('Board', RailGlyph.board),
  brain('Brains', RailGlyph.brain),
  settings('Settings', RailGlyph.settings);

  const Section(this.label, this.glyph);

  final String label;
  final RailGlyph glyph;
}

String waitingWords(int count) => switch (count) {
  0 => '',
  1 => ', 1 waits for your answer',
  _ => ', $count wait for your answer',
};

class Rail extends StatelessWidget {
  const Rail({
    super.key,
    required this.selected,
    required this.designQuestions,
    required this.onSelect,
  });

  final Section selected;
  final int designQuestions;
  final ValueChanged<Section> onSelect;

  @override
  Widget build(BuildContext context) {
    final colors = PlumageTheme.of(context);
    return Container(
      width: 76,
      padding: const EdgeInsets.symmetric(horizontal: 6, vertical: 14),
      decoration: BoxDecoration(
        color: colors.panel,
        border: Border(right: BorderSide(color: colors.line)),
      ),
      child: Column(
        children: [
          const PlumageLogo(),
          const SizedBox(height: 14),
          for (final section in Section.values)
            if (section != Section.settings) ...[
              RailLink(
                section: section,
                isSelected: section == selected,
                waiting: section == Section.design ? designQuestions : 0,
                onTap: () => onSelect(section),
              ),
              const SizedBox(height: 6),
            ],
          const Spacer(),
          RailLink(
            section: Section.settings,
            isSelected: selected == Section.settings,
            waiting: 0,
            onTap: () => onSelect(Section.settings),
          ),
        ],
      ),
    );
  }
}

class RailLink extends StatelessWidget {
  const RailLink({
    super.key,
    required this.section,
    required this.isSelected,
    required this.waiting,
    required this.onTap,
  });

  final Section section;
  final bool isSelected;
  final int waiting;
  final VoidCallback onTap;

  @override
  Widget build(BuildContext context) {
    final colors = PlumageTheme.of(context);
    final color = isSelected ? colors.text : colors.textMuted;
    return Semantics(
      button: true,
      selected: isSelected,
      label: '${section.label}${waitingWords(waiting)}',
      excludeSemantics: true,
      onTap: onTap,
      child: Material(
        color: isSelected ? colors.raised : Colors.transparent,
        borderRadius: BorderRadius.circular(12),
        child: InkWell(
          borderRadius: BorderRadius.circular(12),
          focusColor: colors.accent.withValues(alpha: 0.3),
          onTap: onTap,
          child: Stack(
            children: [
              Padding(
                padding: const EdgeInsets.symmetric(vertical: 10),
                child: Column(
                  children: [
                    Center(
                      child: RailIcon(glyph: section.glyph, color: color),
                    ),
                    const SizedBox(height: 5),
                    Text(
                      section.label,
                      maxLines: 1,
                      style: TextStyle(
                        color: color,
                        fontSize: 11,
                        fontWeight: FontWeight.w500,
                      ),
                    ),
                  ],
                ),
              ),
              if (waiting > 0)
                Positioned(
                  top: 4,
                  right: 8,
                  child: Container(
                    key: Key('${section.name}-wait'),
                    constraints: const BoxConstraints(minWidth: 18),
                    height: 18,
                    padding: const EdgeInsets.symmetric(horizontal: 4),
                    alignment: Alignment.center,
                    decoration: BoxDecoration(
                      color: colors.attention,
                      borderRadius: BorderRadius.circular(9),
                      border: Border.all(color: colors.panel, width: 2),
                    ),
                    child: Text(
                      waiting > 99 ? '99+' : '$waiting',
                      style: TextStyle(
                        color: colors.panel,
                        fontSize: 10,
                        fontWeight: FontWeight.w700,
                      ),
                    ),
                  ),
                ),
            ],
          ),
        ),
      ),
    );
  }
}
