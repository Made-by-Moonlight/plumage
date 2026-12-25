import 'package:core_bridge/core_bridge.dart';
import 'package:file_selector/file_selector.dart';
import 'package:pasteboard/pasteboard.dart';

abstract interface class ImageSources {
  Future<List<ImageDto>> pick();
  Future<List<ImageDto>> paste();
}

class SystemImageSources implements ImageSources {
  const SystemImageSources();

  static const pictures = XTypeGroup(
    label: 'Pictures',
    extensions: ['png', 'jpg', 'jpeg', 'gif', 'webp'],
    uniformTypeIdentifiers: ['public.image'],
  );
  static const anything = XTypeGroup(label: 'All files');

  @override
  Future<List<ImageDto>> pick() async {
    final files = await openFiles(acceptedTypeGroups: [pictures, anything]);
    return [
      for (final file in files)
        ImageDto(name: file.name, bytes: await file.readAsBytes()),
    ];
  }

  @override
  Future<List<ImageDto>> paste() async {
    final copied = await Pasteboard.files();
    if (copied.isNotEmpty) {
      return [
        for (final path in copied)
          ImageDto(
            name: XFile(path).name,
            bytes: await XFile(path).readAsBytes(),
          ),
      ];
    }
    final image = await Pasteboard.image;
    return image == null
        ? const []
        : [ImageDto(name: 'pasted.png', bytes: image)];
  }
}
