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
"""Unit and regression tests for check-msgid-changes.py."""

import importlib.util
import os
import pathlib
import subprocess
import sys
import tempfile
import unittest
from unittest import mock

SCRIPT_PATH = (pathlib.Path(__file__).resolve().parent /
               "check-msgid-changes.py")


def load_module():
    spec = importlib.util.spec_from_file_location(
        "check_msgid_changes",
        SCRIPT_PATH,
    )
    module = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(module)
    return module


class CheckMsgidChangesTests(unittest.TestCase):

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

    def run_script(self, cwd):
        return subprocess.run(
            [sys.executable, str(SCRIPT_PATH)],
            cwd=cwd,
            shell=False,
            capture_output=True,
            text=True,
        )

    def test_invokes_subprocess_run_with_shell_false_and_list_args(self):
        module = load_module()
        with tempfile.TemporaryDirectory() as tmp:
            po_path = pathlib.Path(tmp) / "po.po"
            po_path.write_text('msgid "hi"\nmsgstr "bye"\n', encoding="utf-8")
            calls = []

            def fake_run(cmd, **kwargs):
                calls.append((cmd, kwargs))
                if "--name-only" in cmd:
                    return subprocess.CompletedProcess(
                        cmd,
                        0,
                        stdout=os.fsencode(str(po_path) + "\0"),
                    )
                if "--unified=0" in cmd:
                    return subprocess.CompletedProcess(cmd, 0, stdout="")
                return subprocess.CompletedProcess(
                    cmd,
                    0,
                    stdout='11111111 (Test 1) msgid "hi"\n'
                    '00000000 (Not Committed Yet 2) msgstr "bye"\n',
                )

            with mock.patch.object(module.subprocess, "run",
                                   side_effect=fake_run):
                self.assertEqual(module.main(), 0)

            self.assertEqual(len(calls), 3)
            for cmd, kwargs in calls:
                self.assertIsInstance(cmd, list)
                self.assertIs(kwargs.get("shell"), False)

    def test_rejects_msgid_change_without_executing_shell_metacharacters(self):
        with tempfile.TemporaryDirectory() as tmp:
            tmp_path = pathlib.Path(tmp)
            self.init_repo(tmp)
            (tmp_path / "po").mkdir()

            marker = tmp_path / "injected"
            evil_rel = "po/$(touch injected);`touch injected`.po"
            evil_file = tmp_path / evil_rel
            evil_file.write_text(
                'msgid "hello"\nmsgstr "world"\n',
                encoding="utf-8",
            )
            self.run_git(tmp, "add", "--", evil_rel)
            self.run_git(tmp, "commit", "-m", "initial")

            evil_file.write_text(
                'msgid "hello"\nmsgstr "updated"\n',
                encoding="utf-8",
            )
            ok_res = self.run_script(tmp)
            self.assertEqual(ok_res.returncode, 0)
            self.assertFalse(marker.exists())

            evil_file.write_text(
                'msgid "hello_changed"\nmsgstr "updated"\n',
                encoding="utf-8",
            )
            fail_res = self.run_script(tmp)
            self.assertEqual(fail_res.returncode, 1)
            self.assertIn("Changed msgid in file", fail_res.stdout)
            self.assertFalse(marker.exists())

    def test_skips_msgid_check_when_pot_creation_date_changes(self):
        with tempfile.TemporaryDirectory() as tmp:
            tmp_path = pathlib.Path(tmp)
            self.init_repo(tmp)
            po_file = tmp_path / "ko.po"
            po_file.write_text(
                '"POT-Creation-Date: 2026-01-01\\n"\n'
                'msgid "old"\nmsgstr "val"\n',
                encoding="utf-8",
            )
            self.run_git(tmp, "add", "--", "ko.po")
            self.run_git(tmp, "commit", "-m", "initial")

            po_file.write_text(
                '"POT-Creation-Date: 2026-02-01\\n"\n'
                'msgid "new"\nmsgstr "val"\n',
                encoding="utf-8",
            )
            res = self.run_script(tmp)
            self.assertEqual(res.returncode, 0)
            self.assertIn("skipping msgid check", res.stdout)

    def test_handles_leading_dash_and_deleted_po_files(self):
        with tempfile.TemporaryDirectory() as tmp:
            tmp_path = pathlib.Path(tmp)
            self.init_repo(tmp)
            dash_file = tmp_path / "-dash.po"
            dash_file.write_text(
                'msgid "hello"\nmsgstr "world"\n',
                encoding="utf-8",
            )
            self.run_git(tmp, "add", "--", "-dash.po")
            self.run_git(tmp, "commit", "-m", "initial")

            dash_file.write_text(
                'msgid "hello"\nmsgstr "world2"\n',
                encoding="utf-8",
            )
            self.assertEqual(self.run_script(tmp).returncode, 0)

            dash_file.unlink()
            deleted_res = self.run_script(tmp)
            self.assertEqual(deleted_res.returncode, 0, deleted_res.stderr)

    def test_preserves_line_numbers_with_separators_and_raw_bytes(self):
        with tempfile.TemporaryDirectory() as tmp:
            tmp_path = pathlib.Path(tmp)
            self.init_repo(tmp)

            sep_file = tmp_path / "sep.po"
            sep_file.write_text(
                'msgid "first"\nmsgstr "a\u2028b"\n'
                'msgid "second"\nmsgstr "orig"\n',
                encoding="utf-8",
            )
            raw_file = tmp_path / "raw.po"
            raw_file.write_bytes(
                b'# raw \xff\nmsgid "ok"\nmsgstr "v1"\n',
            )
            self.run_git(tmp, "add", "--", "sep.po", "raw.po")
            self.run_git(tmp, "commit", "-m", "initial")

            raw_file.write_bytes(
                b'# raw \xff\nmsgid "ok"\nmsgstr "v2"\n',
            )
            self.assertEqual(self.run_script(tmp).returncode, 0)

            sep_file.write_text(
                'msgid "first"\nmsgstr "a\u2028b"\n'
                'msgid "second_changed"\nmsgstr "orig"\n',
                encoding="utf-8",
            )
            res = self.run_script(tmp)
            self.assertEqual(res.returncode, 1)
            self.assertIn("sep.po:3", res.stdout)


if __name__ == "__main__":
    unittest.main()
