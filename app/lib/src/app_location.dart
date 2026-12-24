/// The app's pages: the radar (or the national map), About, and the
/// licenses above it.
enum AppPage { radar, about, licenses }

/// Where in the app an address points: `/KTLX/N0Q`, `/about`.
///
/// Says only what the address does. Whether there is such a radar, and
/// whether it has the product, is `StartupController`'s to check.
class AppLocation {
  /// The radar [site], at [product] or (with none) at the remembered one.
  const AppLocation.radar(String this.site, [this.product])
    : page = AppPage.radar;

  const AppLocation._page(this.page) : site = null, product = null;

  /// `/`: at launch the remembered radar, if there is one.
  static const national = AppLocation._page(AppPage.radar);
  static const about = AppLocation._page(AppPage.about);
  static const licenses = AppLocation._page(AppPage.licenses);

  /// The web app, whose addresses Copy link gives on every platform.
  static final webApp = Uri.parse('https://app.darxen.org');

  /// Upper case: `KTLX`. `null` on [national] and the other pages.
  final String? site;

  /// The standard product's name (`N0Q`), upper case, as the app writes it;
  /// from [parse], whatever the address says (`N0B`).
  final String? product;
  final AppPage page;

  static final _site = RegExp(r'^[A-Za-z0-9]{3,8}$');
  static final _product = RegExp(r'^[A-Za-z0-9]{2,8}$');

  /// Reads an address of any case. Parts after the product are ignored, and
  /// anything unreadable is [national].
  static AppLocation parse(Uri uri) {
    final List<String> parts;
    try {
      parts = uri.pathSegments.where((p) => p.isNotEmpty).toList();
    } catch (_) {
      return national; // a malformed escape: `/%FF`
    }
    if (parts.isEmpty) return national;
    if (parts.first.toLowerCase() == 'about') {
      return parts.length > 1 && parts[1].toLowerCase() == 'licenses'
          ? licenses
          : about;
    }
    if (!_site.hasMatch(parts.first)) return national;
    final product = parts.length > 1 && _product.hasMatch(parts[1])
        ? parts[1].toUpperCase()
        : null;
    return AppLocation.radar(parts.first.toUpperCase(), product);
  }

  /// The address's path: `/KTLX/N0Q`.
  Uri toUri() => Uri(
    path: switch (page) {
      AppPage.about => '/about',
      AppPage.licenses => '/about/licenses',
      AppPage.radar => '/${[?site, ?product].join('/')}',
    },
  );

  /// The full address on [webApp], to copy.
  Uri toLink() => webApp.resolveUri(toUri());

  @override
  bool operator ==(Object other) =>
      other is AppLocation &&
      other.site == site &&
      other.product == product &&
      other.page == page;

  @override
  int get hashCode => Object.hash(site, product, page);

  @override
  String toString() => 'AppLocation(${toUri()})';
}
