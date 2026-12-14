import 'package:material_ui/material_ui.dart';

void main() {
  runApp(const PlumageApp());
}

class PlumageApp extends StatelessWidget {
  const PlumageApp({super.key});

  @override
  Widget build(BuildContext context) {
    return const MaterialApp(
      title: 'Plumage',
      home: Scaffold(body: Center(child: Text('Plumage'))),
    );
  }
}
