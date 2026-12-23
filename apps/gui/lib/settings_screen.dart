import 'dart:async';

import 'package:core_bridge/core_bridge.dart';
import 'package:design_system/design_system.dart';
import 'package:material_ui/material_ui.dart';

typedef PriceTable = ({List<PriceDto>? prices, PriceFailure? failure});
typedef PriceSet = ({PriceDto? price, PriceFailure? failure});

abstract interface class PricesDesk {
  Future<PriceTable> prices();

  Future<PriceSet> setPrice(PriceInput input);
}

String priceWords(PriceDto price) {
  final cache = [
    if (price.cacheRead != null) 'cache read \$${price.cacheRead}',
    if (price.cacheWrite != null) 'cache write \$${price.cacheWrite}',
  ];
  return ['in \$${price.input}', 'out \$${price.output}', ...cache].join(' · ');
}

String? tableDate(List<PriceDto> prices) {
  if (prices.isEmpty) {
    return null;
  }
  return prices
      .map((price) => price.setOn)
      .reduce((latest, one) => one.compareTo(latest) > 0 ? one : latest);
}

class SettingsScreen extends StatefulWidget {
  const SettingsScreen({
    super.key,
    required this.desk,
    required this.onOpenPlumes,
  });

  final PricesDesk desk;
  final VoidCallback onOpenPlumes;

  @override
  State<SettingsScreen> createState() => _SettingsScreenState();
}

class _SettingsScreenState extends State<SettingsScreen> {
  List<PriceDto>? prices;
  PriceFailure? failure;

  @override
  void initState() {
    super.initState();
    unawaited(load());
  }

  Future<void> load() async {
    final table = await widget.desk.prices();
    if (!mounted) {
      return;
    }
    setState(() {
      prices = table.prices ?? prices;
      failure = table.failure;
    });
  }

  Future<void> edit(PriceDto? price) async {
    final saved = await showDialog<bool>(
      context: context,
      builder: (context) => PriceDialog(desk: widget.desk, price: price),
    );
    if (saved == true) {
      await load();
    }
  }

  @override
  Widget build(BuildContext context) {
    final colors = PlumageTheme.of(context);
    final shown = prices;
    final updated = shown == null ? null : tableDate(shown);
    return SingleChildScrollView(
      padding: const EdgeInsets.symmetric(horizontal: 28, vertical: 24),
      child: Align(
        alignment: Alignment.topLeft,
        child: ConstrainedBox(
          constraints: const BoxConstraints(maxWidth: 720),
          child: Container(
            padding: const EdgeInsets.symmetric(horizontal: 18, vertical: 16),
            decoration: BoxDecoration(
              color: colors.panel,
              borderRadius: BorderRadius.circular(14),
              border: Border.all(color: colors.line),
            ),
            child: Column(
              crossAxisAlignment: CrossAxisAlignment.start,
              children: [
                Align(
                  alignment: Alignment.centerLeft,
                  child: TextButton(
                    onPressed: widget.onOpenPlumes,
                    child: const Text('Plumes on this computer'),
                  ),
                ),
                const SizedBox(height: 12),
                Semantics(
                  header: true,
                  child: Text(
                    'Prices',
                    style: TextStyle(
                      color: colors.textMuted,
                      fontSize: 13,
                      fontWeight: FontWeight.w600,
                    ),
                  ),
                ),
                const SizedBox(height: 6),
                Text(
                  'What a million tokens of each model cost. Item costs '
                  'recompute when you change it.',
                  style: TextStyle(color: colors.textMuted, fontSize: 12),
                ),
                if (updated != null) ...[
                  const SizedBox(height: 4),
                  Text(
                    'Price table updated $updated',
                    key: const Key('price-table-date'),
                    style: TextStyle(color: colors.text2, fontSize: 12),
                  ),
                ],
                const SizedBox(height: 12),
                if (failure != null)
                  Text(
                    failure!.reason,
                    key: const Key('prices-failure'),
                    style: TextStyle(color: colors.attention, fontSize: 13),
                  )
                else if (shown == null)
                  Text(
                    'Loading prices…',
                    style: TextStyle(color: colors.textMuted, fontSize: 13),
                  )
                else if (shown.isEmpty)
                  Text(
                    'No model has a price yet.',
                    style: TextStyle(color: colors.text2, fontSize: 14),
                  ),
                for (final price in shown ?? const <PriceDto>[])
                  Padding(
                    padding: const EdgeInsets.symmetric(vertical: 6),
                    child: Row(
                      children: [
                        Expanded(
                          child: Column(
                            crossAxisAlignment: CrossAxisAlignment.start,
                            children: [
                              Text(
                                price.model,
                                style: TextStyle(
                                  color: colors.text,
                                  fontSize: 14,
                                  fontWeight: FontWeight.w600,
                                ),
                              ),
                              Text(
                                '${priceWords(price)} per million tokens',
                                style: TextStyle(
                                  color: colors.text2,
                                  fontSize: 12,
                                ),
                              ),
                              Text(
                                'set ${price.setOn}',
                                style: TextStyle(
                                  color: colors.textMuted,
                                  fontSize: 12,
                                ),
                              ),
                            ],
                          ),
                        ),
                        TextButton(
                          key: Key('edit-price-${price.model}'),
                          onPressed: () => unawaited(edit(price)),
                          child: Text('Edit ${price.model}'),
                        ),
                      ],
                    ),
                  ),
                const SizedBox(height: 8),
                OutlinedButton(
                  key: const Key('add-price'),
                  onPressed: () => unawaited(edit(null)),
                  child: const Text('Add a model'),
                ),
              ],
            ),
          ),
        ),
      ),
    );
  }
}

class PriceDialog extends StatefulWidget {
  const PriceDialog({super.key, required this.desk, required this.price});

  final PricesDesk desk;
  final PriceDto? price;

  @override
  State<PriceDialog> createState() => _PriceDialogState();
}

class _PriceDialogState extends State<PriceDialog> {
  late final TextEditingController model = TextEditingController(
    text: widget.price?.model ?? '',
  );
  late final TextEditingController input = TextEditingController(
    text: widget.price?.input ?? '',
  );
  late final TextEditingController output = TextEditingController(
    text: widget.price?.output ?? '',
  );
  late final TextEditingController cacheRead = TextEditingController(
    text: widget.price?.cacheRead ?? '',
  );
  late final TextEditingController cacheWrite = TextEditingController(
    text: widget.price?.cacheWrite ?? '',
  );
  PriceFailure? failure;
  bool isBusy = false;

  @override
  void dispose() {
    model.dispose();
    input.dispose();
    output.dispose();
    cacheRead.dispose();
    cacheWrite.dispose();
    super.dispose();
  }

  Future<void> save() async {
    setState(() {
      isBusy = true;
      failure = null;
    });
    final result = await widget.desk.setPrice(
      PriceInput(
        model: model.text,
        input: input.text,
        output: output.text,
        cacheRead: cacheRead.text,
        cacheWrite: cacheWrite.text,
      ),
    );
    if (!mounted) {
      return;
    }
    if (result.failure == null) {
      Navigator.of(context).pop(true);
      return;
    }
    setState(() {
      isBusy = false;
      failure = result.failure;
    });
  }

  Widget field(String label, String key, TextEditingController controller) =>
      Padding(
        padding: const EdgeInsets.only(bottom: 10),
        child: TextField(
          key: Key(key),
          controller: controller,
          enabled: !isBusy && (key != 'price-model' || widget.price == null),
          decoration: InputDecoration(labelText: label),
        ),
      );

  @override
  Widget build(BuildContext context) {
    final colors = PlumageTheme.of(context);
    final adding = widget.price == null;
    return AlertDialog(
      backgroundColor: colors.panel,
      title: Text(
        adding ? 'Add a model' : 'Price of ${widget.price!.model}',
        style: TextStyle(color: colors.text, fontSize: 18),
      ),
      content: SizedBox(
        width: 380,
        child: SingleChildScrollView(
          child: Column(
            mainAxisSize: MainAxisSize.min,
            crossAxisAlignment: CrossAxisAlignment.start,
            children: [
              field('Model', 'price-model', model),
              field('Input, dollars per million tokens', 'price-input', input),
              field(
                'Output, dollars per million tokens',
                'price-output',
                output,
              ),
              field(
                'Cache read, dollars per million (blank: no price)',
                'price-cache-read',
                cacheRead,
              ),
              field(
                'Cache write, dollars per million (blank: no price)',
                'price-cache-write',
                cacheWrite,
              ),
              if (failure != null)
                Text(
                  failure!.reason,
                  key: const Key('price-failure'),
                  style: TextStyle(color: colors.attention, fontSize: 13),
                ),
            ],
          ),
        ),
      ),
      actions: [
        TextButton(
          onPressed: isBusy ? null : () => Navigator.of(context).pop(false),
          child: const Text('Cancel'),
        ),
        FilledButton(
          key: const Key('save-price'),
          onPressed: isBusy ? null : () => unawaited(save()),
          child: const Text('Save price'),
        ),
      ],
    );
  }
}
