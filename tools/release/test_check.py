"""python -m unittest discover tools/release"""

import copy
import unittest

from check import can_publish, numbers, what_is_missing

KEY = "0123456789abcdef" * 8
MAIN = "refs/heads/main"
NAMES = [
    "version",
    "code / check",
    "build / build",
    "installer / installer",
    "installer / update",
    "changes / changes (windows-latest)",
    "changes / changes (windows-11-arm)",
    "windows / windows (reading,services,unlocking,consoles)",
    "windows / windows (tasks,restart,startup)",
    "windows / windows (commands,standard)",
]
GOOD = [{"name": name, "conclusion": "success"} for name in NAMES] + [{"name": "tested", "conclusion": None}]


class Publishing(unittest.TestCase):
    def test_a_version_that_can_be_published(self) -> None:
        self.assertIsNone(can_publish("0.1.0", [], MAIN, KEY, True))
        self.assertIsNone(can_publish("0.10.0", ["v0.9.0", "v0.2.0"], MAIN, KEY + "\n", True))

    def test_what_cannot(self) -> None:
        self.assertIn("main", can_publish("0.1.0", [], "refs/heads/other", KEY, True))
        self.assertIn("main", can_publish("0.1.0", [], "refs/tags/v0.1.0", KEY, True))
        self.assertIn("key", can_publish("0.1.0", [], MAIN, "", True))
        self.assertIn("after", can_publish("0.1.0", ["v0.1.0"], MAIN, KEY, True))
        self.assertIn("after", can_publish("0.9.0", ["v0.10.0"], MAIN, KEY, True))
        self.assertIn("missing", can_publish("0.1.0", [], MAIN, KEY, False))
        for wrong in "1.2", "1.2.3-beta", "01.2.3", "":
            with self.assertRaises(SystemExit):
                numbers(wrong)

    def test_every_test_is_needed(self) -> None:
        self.assertEqual(what_is_missing(GOOD), [])
        for at in range(len(GOOD)):
            if "/" not in GOOD[at]["name"] or GOOD[at]["name"].startswith("build"):
                continue
            self.assertTrue(what_is_missing(GOOD[:at] + GOOD[at + 1 :]), GOOD[at]["name"])
            for conclusion in "failure", "skipped", "cancelled", None:
                jobs = copy.deepcopy(GOOD)
                jobs[at]["conclusion"] = conclusion
                self.assertTrue(what_is_missing(jobs), GOOD[at]["name"])

    def test_a_part_of_windows_11_cannot_be_left_out(self) -> None:
        jobs = copy.deepcopy(GOOD)
        jobs[-2]["name"] = "windows / windows (commands)"
        self.assertEqual(what_is_missing(jobs), ["Windows 11 without the part standard"])


if __name__ == "__main__":
    unittest.main()
