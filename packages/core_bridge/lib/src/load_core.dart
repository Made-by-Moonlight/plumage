import 'dart:io';

import 'package:flutter_rust_bridge/flutter_rust_bridge_for_generated.dart';

import 'generated/frb_generated.dart';

const _macosFramework = 'core_bridge.framework/core_bridge';

Future<void> loadCore() => RustLib.init(
  externalLibrary: Platform.isMacOS
      ? ExternalLibrary.open(_macosFramework)
      : null,
);
