# Copyright 2026 Google LLC
# SPDX-License-Identifier: Apache-2.0
#
# Licensed under the Apache License, Version 2.0 (the "License");
# you may not use this file except in compliance with the License.
# You may obtain a copy of the License at
#
#      http://www.apache.org/licenses/LICENSE-2.0
#
# Unless required by applicable law or agreed to in writing, software
# distributed under the License is distributed on an "AS IS" BASIS,
# WITHOUT WARRANTIES OR CONDITIONS OF ANY KIND, either express or implied.
# See the License for the specific language governing permissions and
# limitations under the License.
"""Unit and regression tests for check-redirects.py."""

import pathlib
import subprocess
import sys
import tempfile
import unittest

SCRIPT_PATH = (pathlib.Path(__file__).resolve().parent / "check-redirects.py")


class CheckRedirectsTests(unittest.TestCase):

    def run_git(self, cwd, *args):
        subprocess.run(
            ["git", *args],
            cwd=cwd,
            shell=False,
            check=True,
            stdout=subprocess.DEVNULL,
            stderr=subprocess.DEVNULL,
        )

    def init_repo(self, cwd):
        self.run_git(cwd, "init")
        self.run_git(cwd, "config", "user.email", "test@example.com")
        self.run_git(cwd, "config", "user.name", "Test")

    def run_script(self, cwd, commit="HEAD"):
        return subprocess.run(
            [sys.executable, str(SCRIPT_PATH), str(cwd), commit],
            cwd=cwd,
            shell=False,
            capture_output=True,
            text=True,
        )

    def test_accepts_valid_relative_redirect(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = pathlib.Path(tmp)
            self.init_repo(root)
            (root / "src" / "sub").mkdir(parents=True)
            (root / "src" / "sub" / "old.md").write_text("# Old\n")
            (root / "src" / "new.md").write_text("# New\n")
            (root / "book.toml").write_text("[output.html.redirect]\n")
            self.run_git(root, "add", ".")
            self.run_git(root, "commit", "-m", "initial")

            (root / "src" / "sub" / "old.md").unlink()
            (root / "book.toml").write_text(
                '[output.html.redirect]\n"sub/old.html" = "../new.html"\n')

            res = self.run_script(root, "HEAD")
            self.assertEqual(res.returncode, 0, res.stdout + res.stderr)

    def test_rejects_redirect_escaping_src_and_absolute_targets(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = pathlib.Path(tmp)
            self.init_repo(root)
            (root / "src").mkdir()
            (root / "src" / "page.md").write_text("# Page\n")
            (root / "LICENSE").write_text("license\n")
            (root / "book.toml").write_text(
                "[output.html.redirect]\n"
                '"a.html" = "../LICENSE"\n'
                '"b.html" = "/etc/hosts"\n'
                '"c.html" = "https://evil.example/page.html"\n')
            self.run_git(root, "add", ".")
            self.run_git(root, "commit", "-m", "initial")

            res = self.run_script(root, "HEAD")
            self.assertEqual(res.returncode, 1)
            self.assertIn("redirect escapes src/", res.stdout)
            self.assertIn('"a.html"', res.stdout)
            self.assertIn('"b.html"', res.stdout)
            self.assertIn('"c.html"', res.stdout)

    def test_rejects_leading_dash_commit_option_injection(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = pathlib.Path(tmp)
            self.init_repo(root)
            (root / "src").mkdir()
            (root / "src" / "page.md").write_text("# Page\n")
            (root / "book.toml").write_text("[output.html.redirect]\n")
            self.run_git(root, "add", ".")
            self.run_git(root, "commit", "-m", "initial")

            res = self.run_script(root, "--output=pwned")
            self.assertEqual(res.returncode, 1)
            self.assertIn("invalid commit ref", res.stdout)
            self.assertFalse((root / "pwned").exists())


if __name__ == "__main__":
    unittest.main()
