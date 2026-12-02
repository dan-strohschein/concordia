"""Tests of tools/disk/free_gb.sh (`python3 -I tools/disk/free_gb_test.py`): it prints the whole
GB free on the disk holding a path, on macOS and Linux alike."""

import os
import subprocess
import tempfile
import unittest

FREE_GB = os.path.join(os.path.dirname(os.path.abspath(__file__)), "free_gb.sh")


def run(*args):
    return subprocess.run(["bash", FREE_GB, *args], capture_output=True, text=True)


class FreeGb(unittest.TestCase):
    def test_prints_the_free_gb_the_os_reports(self):
        with tempfile.TemporaryDirectory() as path:
            result = run(path)
            self.assertEqual(result.returncode, 0, result.stderr)
            stats = os.statvfs(path)
            expected = stats.f_bavail * stats.f_frsize // 2**30
            # Other processes write meanwhile: allow a GB either way.
            self.assertLessEqual(abs(int(result.stdout) - expected), 1)

    def test_a_missing_path_fails_without_output(self):
        result = run("/no/such/path/for/free_gb")
        self.assertNotEqual(result.returncode, 0)
        self.assertEqual(result.stdout, "")

    def test_needs_exactly_one_path(self):
        self.assertEqual(run().returncode, 64)
        self.assertEqual(run("/", "/").returncode, 64)


if __name__ == "__main__":
    unittest.main()
