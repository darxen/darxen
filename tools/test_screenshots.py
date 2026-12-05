"""Unit tests for tools/screenshots.py: `python3 -m unittest tools/test_screenshots.py`."""

import sys
import tempfile
import unittest
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
from screenshots import choose_device, needed_files, parse_time  # noqa: E402

HEADER = "List of devices attached\n"


class ChooseDevice(unittest.TestCase):
    def test_none(self):
        with self.assertRaises(SystemExit) as caught:
            choose_device(None, HEADER + "\n")
        self.assertIn("no Android device", str(caught.exception))

    def test_none_ready(self):
        with self.assertRaises(SystemExit) as caught:
            choose_device(None, HEADER + "ABC123\tunauthorized\n")
        self.assertIn("ABC123 (unauthorized)", str(caught.exception))

    def test_one(self):
        self.assertEqual(choose_device(None, HEADER + "4A241FDKD000QX\tdevice\n\n"), "4A241FDKD000QX")

    def test_one_ready_of_two(self):
        self.assertEqual(choose_device(None, HEADER + "A\toffline\nB\tdevice\n"), "B")

    def test_two(self):
        with self.assertRaises(SystemExit) as caught:
            choose_device(None, HEADER + "A\tdevice\nemulator-5554\tdevice\n")
        self.assertIn("more than one", str(caught.exception))
        self.assertIn("emulator-5554", str(caught.exception))

    def test_named_wins(self):
        self.assertEqual(choose_device("emulator-5554", HEADER + "A\tdevice\nB\tdevice\n"), "emulator-5554")


class NeededFiles(unittest.TestCase):
    def test_the_frames_before_each_time_and_just_after(self):
        with tempfile.TemporaryDirectory() as tmp:
            event = Path(tmp) / "moore-2013"
            scans = event / "KTLX" / "N0Q"
            scans.mkdir(parents=True)
            (event / "event.json").write_text("{}")
            # One scan every 5 minutes, 18:00 to 21:55.
            for i in range(48):
                (scans / f"KTLX_N0Q_20130520_{18 + i // 12:02d}{i % 12 * 5:02d}00.l3").write_bytes(b"x")
            names = lambda times: [p.name for p in needed_files(event, [parse_time(t) for t in times])]

            one = names(["2013-05-20T20:20Z"])
            self.assertEqual(one[0], "KTLX_N0Q_20130520_191500.l3", "14 at or before 20:20")
            self.assertEqual(one[-2:], ["KTLX_N0Q_20130520_203000.l3", "event.json"], "and up to 20:30")
            self.assertEqual(len(one), 14 + 2 + 1)

            two = names(["2013-05-20T20:20Z", "2013-05-20T18:10Z"])
            self.assertEqual(len(two), len(one) + 3 + 2, "18:00–18:10, then 18:15 and 18:20")


if __name__ == "__main__":
    unittest.main()
