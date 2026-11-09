# darxen app

Flutter radar viewer (`org.darxen.darxen`). Rust code is bridged with
flutter_rust_bridge v2: `rust/` is the `darxen_bridge` crate (a member of the
repository's Cargo workspace), `lib/src/rust/` is generated.

```bash
# Regenerate bindings after changing rust/src/api/
flutter_rust_bridge_codegen generate

# Run on the Linux desktop with a real product (defaults to a synthetic frame)
flutter run -d linux --dart-define=RADAR_FILE=$PWD/../crates/darxen_core/tests/fixtures/p94r0-sample.sn

# GPU render tests (exact pixel checks + real P94 product)
flutter test integration_test/radar_render_test.dart -d linux
```
