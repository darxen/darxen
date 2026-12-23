#!/usr/bin/env python3
"""Summarises a Darxen profile, or compares two (docs/performance.md).

    tools/perf_compare.py RUN.json            # one run
    tools/perf_compare.py BASE.json NEW.json  # side by side, with the change

A run is a trace written by the app (`{"traceEvents": ..., "summary": ...}`,
from tools/perf.sh, Ctrl+Shift+P or DARXEN_PROFILE_EXIT_AFTER) or the
driver's report (`{"summary": ...}`).
"""

import json
import sys


def load(path):
    with open(path) as f:
        data = json.load(f)
    return data.get("summary", data)


def get(d, *keys):
    for k in keys:
        if not isinstance(d, dict) or k not in d:
            return None
        d = d[k]
    return d


def fmt(v):
    if v is None:
        return "-"
    if isinstance(v, float):
        return f"{v:.1f}" if abs(v) < 1000 else f"{v:.0f}"
    return str(v)


def rows(s):
    """(section, name, value) for everything worth comparing."""
    out = []
    for name, ms in (s.get("milestones_ms") or {}).items():
        out.append(("startup milestone (ms after main)", name, ms))
    for p in s.get("phases") or []:
        n = p["name"]
        f = p.get("frames") or {}
        for key, val in [
            ("ms", p.get("ms")),
            ("ready_ms", p.get("ready_ms")),
            ("loop_ready_ms", p.get("loop_ready_ms")),
            ("frames", f.get("count")),
            ("frame total p50", get(f, "total_ms", "p50")),
            ("frame total p90", get(f, "total_ms", "p90")),
            ("frame total max", get(f, "total_ms", "max")),
            ("slower thread p50", get(f, "slower_thread_ms", "p50")),
            ("slower thread p90", get(f, "slower_thread_ms", "p90")),
            ("build p90", get(f, "build_ms", "p90")),
            ("raster p90", get(f, "raster_ms", "p90")),
            ("frames >16.7ms", f.get("over_16ms")),
            ("frames >33ms", f.get("over_33ms")),
            ("cpu % avg", get(p, "samples", "cpu_pct_avg")),
            ("rss MB max", get(p, "samples", "rss_mb_max")),
            ("requests", get(p, "net", "requests")),
            ("kB fetched", (get(p, "net", "bytes") or 0) // 1024),
            ("parallel decodes", p.get("max_parallel_decodes")),
            ("error", p.get("error")),
        ]:
            if val is not None and val != 0 or key in ("ms", "frames"):
                out.append((f"phase {n}", key, val))
    for name, st in (s.get("spans") or {}).items():
        out.append(("spans (ms): count / p50 / p90 / max", name, f"{st.get('count')} / {fmt(st.get('p50'))} / {fmt(st.get('p90'))} / {fmt(st.get('max'))}"))
    net = s.get("net") or {}
    out.append(("network", "requests", net.get("requests")))
    out.append(("network", "kB", (net.get("bytes") or 0) // 1024))
    out.append(("network", "max in flight", net.get("max_in_flight")))
    out.append(("network", "errors", net.get("errors")))
    for kind, n in (net.get("by_kind") or {}).items():
        out.append(("network", kind, n))
    for r in net.get("repeated") or []:
        out.append(("network: same request repeated", r["request"][-70:], f"{r['count']}x, min gap {r['min_gap_s']} s"))
    out.append(("overall", "max parallel decodes", s.get("max_parallel_decodes")))
    out.append(("overall", "max parallel syncs", s.get("max_parallel_syncs")))
    out.append(("overall", "cpu % avg", get(s, "samples", "cpu_pct_avg")))
    out.append(("overall", "rss MB max", get(s, "samples", "rss_mb_max")))
    out.append(("overall", "threads max", get(s, "samples", "threads_max")))
    out.append(("overall", "events / dropped", f"{s.get('events')} / {s.get('dropped')}"))
    return out


def main(argv):
    if len(argv) not in (2, 3):
        print(__doc__)
        return 2
    runs = [load(p) for p in argv[1:]]
    tables = [{(sec, name): val for sec, name, val in rows(s)} for s in runs]
    order = []
    for t in tables:
        for k in t:
            if k not in order:
                order.append(k)
    labels = [s.get("label") or p for s, p in zip(runs, argv[1:])]
    print("  |  ".join(labels))
    section = None
    for sec, name in order:
        if sec != section:
            section = sec
            print(f"\n## {sec}")
        vals = [t.get((sec, name)) for t in tables]
        line = f"  {name:<44}" + "".join(f"{fmt(v):>22}" for v in vals)
        if len(vals) == 2 and all(isinstance(v, (int, float)) for v in vals) and vals[0]:
            line += f"   {100 * (vals[1] - vals[0]) / vals[0]:+.0f}%"
        print(line)
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv))
