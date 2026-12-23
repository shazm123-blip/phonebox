"""Exercise the Unix installer with isolated command boundaries; safe on Linux and macOS."""
import argparse
import pathlib
import subprocess
import sys
import unittest

parser = argparse.ArgumentParser()
parser.add_argument('--bash', default='/bin/bash')
args = parser.parse_args()
SETUP = pathlib.Path(__file__).resolve().parents[1] / 'setup.sh'


class SetupOptionTests(unittest.TestCase):
    def test_an_option_cannot_be_used_as_a_missing_serial_or_version(self):
        for option in ('--serial', '--version'):
            with self.subTest(option=option):
                result = subprocess.run([args.bash, str(SETUP), option, '--dry-run', '--help'],
                                        capture_output=True, text=True, timeout=5)
                self.assertNotEqual(result.returncode, 0)
                self.assertIn(f'{option} needs a value', result.stderr)

    def test_valid_serial_and_version_are_accepted(self):
        result = subprocess.run([args.bash, str(SETUP), '--serial', 'fixture-device', '--version', '0.9.10', '--help'],
                                capture_output=True, text=True, timeout=5)
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertIn('Options:', result.stdout)


if __name__ == '__main__':
    unittest.main(argv=[sys.argv[0]], verbosity=2)
