"""Unit tests for tools/screenshots.py: `python3 -m unittest tools/test_screenshots.py`."""

import sys
import unittest
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
from screenshots import choose_device  # noqa: E402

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


if __name__ == "__main__":
    unittest.main()
