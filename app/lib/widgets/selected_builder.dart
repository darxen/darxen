import 'package:flutter/foundation.dart';
import 'package:flutter/widgets.dart';

/// A `ListenableBuilder` that rebuilds only when what it shows changes:
/// [select] returns that (a record, say), compared with `==`.
///
/// For parts of the UI that listen to something busier than themselves: a
/// playing loop notifies on every step, and most of its controls look the
/// same after it. [builder] may read more than [select] returns only in
/// callbacks.
class SelectedBuilder<T> extends StatefulWidget {
  const SelectedBuilder({
    super.key,
    required this.listenable,
    required this.select,
    required this.builder,
  });

  final Listenable listenable;
  final ValueGetter<T> select;
  final WidgetBuilder builder;

  @override
  State<SelectedBuilder<T>> createState() => _SelectedBuilderState<T>();
}

class _SelectedBuilderState<T> extends State<SelectedBuilder<T>> {
  late T _shown;

  @override
  void initState() {
    super.initState();
    widget.listenable.addListener(_onChange);
  }

  @override
  void didUpdateWidget(SelectedBuilder<T> oldWidget) {
    super.didUpdateWidget(oldWidget);
    if (identical(oldWidget.listenable, widget.listenable)) return;
    oldWidget.listenable.removeListener(_onChange);
    widget.listenable.addListener(_onChange);
  }

  @override
  void dispose() {
    widget.listenable.removeListener(_onChange);
    super.dispose();
  }

  void _onChange() {
    if (widget.select() != _shown) setState(() {});
  }

  @override
  Widget build(BuildContext context) {
    _shown = widget.select();
    return widget.builder(context);
  }
}
