import 'package:darxen/src/app_location.dart';
import 'package:flutter_test/flutter_test.dart';

AppLocation at(String address) => AppLocation.parse(Uri.parse(address));

void main() {
  test('every location reads back from its own address', () {
    for (final (location, path) in const [
      (AppLocation.national, '/'),
      (AppLocation.radar('KTLX'), '/KTLX'),
      (AppLocation.radar('KTLX', 'N0Q'), '/KTLX/N0Q'),
      (AppLocation.about, '/about'),
      (AppLocation.licenses, '/about/licenses'),
    ]) {
      expect('${location.toUri()}', path);
      expect(at(path), location);
    }
  });

  test('lower case reads as upper, and is written as upper', () {
    expect(at('/ktlx/n0q'), const AppLocation.radar('KTLX', 'N0Q'));
    expect('${at('/ktlx/n0q').toUri()}', '/KTLX/N0Q');
    expect(at('/About/LICENSES'), AppLocation.licenses);
  });

  test('an HD name is kept, for whoever knows the catalogue', () {
    expect(at('/KTLX/N0B').product, 'N0B');
  });

  test('extra parts, slashes and queries are ignored', () {
    expect(at('/KTLX/N0Q/more/parts'), const AppLocation.radar('KTLX', 'N0Q'));
    expect(at('/KTLX//N0Q/'), const AppLocation.radar('KTLX', 'N0Q'));
    expect(at('/KTLX/N0Q?x=1#y'), const AppLocation.radar('KTLX', 'N0Q'));
    expect(at('/about/else'), AppLocation.about);
  });

  test('junk is the home address', () {
    for (final junk in ['', '/', '/index.html', '/a', '/..', '/%FF', '/K TLX'])
      expect(at(junk), AppLocation.national, reason: junk);
    expect(at('/KTLX/%20%20'), const AppLocation.radar('KTLX'));
  });

  test('a link is on the web app', () {
    expect(
      '${const AppLocation.radar('KTLX', 'N0Q').toLink()}',
      'https://app.darxen.org/KTLX/N0Q',
    );
    expect('${AppLocation.national.toLink()}', 'https://app.darxen.org/');
  });
}
