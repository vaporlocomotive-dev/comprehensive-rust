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
"""Ensure all deleted files have a redirect entry.

First, the code finds all deleted ".md" files under the "src/" directory between
the current working copy and the specificed commit/branch.

Next, for each deleted ".md" file it searches for a corresponding entry in
"book.toml" under the "[output.html.redirect]" section. The ".md" extension
should be swapped with a ".html" extension and a "src/" prefix add to it.
Any deleted ".md" file that is not found is printed to stdout.

If any deleted ".md" files are missing a redirect entry, the script exits with
a value of 1. Otherwise, it exits with a value of 0.

Usage:
check-redirects.py <root directory of the repository> <commit to compare (e.g. origin/main)>
"""

import os
import stat
import subprocess
import sys

# NOTE: Update INVALID_FILE_EXTENSION_ERROR if ALLOWED_REDIRECT_EXTENSIONS is modified
ALLOWED_REDIRECT_EXTENSIONS = [".html", ""]
INVALID_FILE_EXTENSION_ERROR = f'Invalid file extension. Path must be a directory or a file ending in ".html".'
MAX_BOOK_TOML_BYTES = 4 * 1024 * 1024


class InvalidRedirectEntry:

    def __init__(self, line, error):
        self.line = line
        self.error = error

    def __str__(self):
        return f"{self.line} ({self.error})"


def is_safe_relative_redirect(path):
    if (
        not path
        or "\0" in path
        or "\\" in path
        or ":" in path
        or "?" in path
        or "#" in path
        or any(ord(ch) < 0x20 or ord(ch) == 0x7F or ch.isspace() for ch in path)
    ):
        return False
    if os.path.isabs(path) or path.startswith("/"):
        return False
    return True


def is_within_directory(path, root):
    root_real = os.path.realpath(root)
    path_real = os.path.realpath(path)
    return path_real == root_real or path_real.startswith(root_real + os.sep)


def has_symlink_component(path, root):
    root_real = os.path.realpath(root)
    if os.path.islink(root):
        return True
    rel = os.path.relpath(path, root)
    if rel == ".":
        return False
    current = root_real
    for part in rel.split(os.sep):
        if part in ("", "."):
            continue
        if part == "..":
            return True
        current = os.path.join(current, part)
        if os.path.islink(current):
            return True
    return False


def replace_suffix(value, old_suffix, new_suffix):
    if value.endswith(old_suffix):
        return value[:-len(old_suffix)] + new_suffix
    return value


def md_to_html_redirect_source(md_file):
    rel = md_file[len("src/"):] if md_file.startswith("src/") else md_file
    return replace_suffix(rel, ".md", ".html")


def html_redirect_target_to_md(redirect_source, redirect_target):
    if not (
        is_safe_relative_redirect(redirect_source)
        and is_safe_relative_redirect(redirect_target)
    ):
        return None
    if os.path.islink("src"):
        return None

    source_parts = redirect_source.split("/")
    if any(part in ("", ".", "..") for part in source_parts):
        return None

    redirect_target_md_file = replace_suffix(redirect_target, ".html", ".md")
    target_stripped = (
        redirect_target_md_file[:-1]
        if redirect_target_md_file.endswith("/")
        else redirect_target_md_file
    )
    if not target_stripped:
        return None
    target_parts = target_stripped.split("/")
    if any(part == "" for part in target_parts):
        return None

    resolved_parts = list(source_parts[:-1])
    for part in target_parts:
        if part == ".":
            continue
        if part == "..":
            if not resolved_parts:
                return None
            resolved_parts.pop()
        else:
            resolved_parts.append(part)

    candidate = (
        os.path.join("src", *resolved_parts) if resolved_parts else "src"
    )
    if not is_within_directory(candidate, "src"):
        return None
    if has_symlink_component(candidate, "src"):
        return None
    return candidate


def read_book_toml_lines(book_toml_path, max_bytes=MAX_BOOK_TOML_BYTES):
    if os.path.islink(book_toml_path):
        raise ValueError(f"Refusing to follow symlinked {book_toml_path}")
    st = os.lstat(book_toml_path)
    if not stat.S_ISREG(st.st_mode):
        raise ValueError(f"{book_toml_path} is not a regular file")
    if st.st_size > max_bytes:
        raise ValueError(
            f"{book_toml_path} exceeds maximum size of {max_bytes} bytes"
        )
    lines = []
    total_bytes = 0
    with open(book_toml_path, "r", encoding="utf-8") as f:
        for line in f:
            total_bytes += len(line.encode("utf-8"))
            if total_bytes > max_bytes:
                raise ValueError(
                    f"{book_toml_path} exceeds maximum size of {max_bytes} bytes"
                )
            lines.append(line)
    return lines


def main():
    if len(sys.argv) != 3:
        print(
            "Usage: check-redirects.py <root directory of the repository> <commit to compare (e.g. origin/main)>"
        )
        sys.exit(1)

    repo_root = sys.argv[1]
    commit = sys.argv[2]

    if not os.path.isdir(repo_root):
        print(f"Error: {repo_root} is not a directory")
        sys.exit(1)

    if (
        not commit
        or commit.startswith("-")
        or any(ord(ch) < 0x20 or ord(ch) == 0x7F or ch.isspace() for ch in commit)
    ):
        print(f"Error: invalid commit ref {commit!r}")
        sys.exit(1)

    # Change to repo root to run git commands and find book.toml
    os.chdir(repo_root)

    # Get deleted .md files under src/
    try:
        diff_res = subprocess.run(
            ["git", "diff", "--diff-filter=D", "--name-only", "-z", commit, "--"],
            shell=False,
            check=True,
            stdout=subprocess.PIPE,
        )
    except subprocess.CalledProcessError as e:
        print(f"Error running git diff: {e}")
        sys.exit(1)

    deleted_files = [
        f
        for f in os.fsdecode(diff_res.stdout).split("\0")
        if f.startswith("src/") and f.endswith(".md")
    ]

    # Read book.toml and extract redirects
    book_toml_path = "book.toml"
    if not os.path.lexists(book_toml_path):
        print(f"Error: {book_toml_path} not found in {repo_root}")
        sys.exit(1)

    try:
        lines = read_book_toml_lines(book_toml_path)
    except (OSError, ValueError) as e:
        print(f"Error reading {book_toml_path}: {e}")
        sys.exit(1)

    invalid_redirect_entries = []
    redirects = {}
    in_redirect_section = False
    for line in lines:
        line = line.strip()
        if not line or line.startswith("#"):
            continue

        if line.startswith("[") and line.endswith("]"):
            if line == "[output.html.redirect]":
                in_redirect_section = True
            else:
                in_redirect_section = False
            continue

        if in_redirect_section:
            # Entry looks like "old.html" = "new.html" or "old.html" = "/new"
            parts = line.split("=")
            if len(parts) != 2:
                invalid_redirect_entries.append(
                    InvalidRedirectEntry(line, 'Only one "=" expected'))
                continue

            redirect_source = parts[0].strip().strip("\"'")
            redirect_target = parts[1].strip().strip("\"'")

            _, redirect_source_extension = os.path.splitext(redirect_source)
            _, redirect_target_extension = os.path.splitext(redirect_target)

            if (redirect_source_extension not in ALLOWED_REDIRECT_EXTENSIONS
                    or redirect_target_extension
                    not in ALLOWED_REDIRECT_EXTENSIONS):
                invalid_redirect_entries.append(
                    InvalidRedirectEntry(
                        line,
                        INVALID_FILE_EXTENSION_ERROR,
                    ))
                continue

            redirect_target_md = html_redirect_target_to_md(
                redirect_source, redirect_target)
            if redirect_target_md is None:
                invalid_redirect_entries.append(
                    InvalidRedirectEntry(
                        line,
                        f"{redirect_source} -> {redirect_target}: redirect escapes src/",
                    ))
                continue
            if not os.path.exists(redirect_target_md):
                invalid_redirect_entries.append(
                    InvalidRedirectEntry(
                        line,
                        f"{redirect_source} -> {redirect_target}: could not find {redirect_target_md}"
                    ))
                continue

            redirects[redirect_source] = redirect_target

    missing_redirects = []
    for md_file in deleted_files:
        # Swap .md with .html and remove src/ prefix if it's relative to site root
        # Usually redirects in book.toml for mdbook are relative to the output root.
        # If the file is src/foo/bar.md, it becomes foo/bar.html in the output.
        html_file = md_to_html_redirect_source(md_file)
        if html_file not in redirects:
            missing_redirects.append(md_file)

    if invalid_redirect_entries:
        print("The following redirect entries in book.toml are invalid:")

        for invalid_redirect_entry in invalid_redirect_entries:
            print(invalid_redirect_entry)

        print()

    if missing_redirects:
        print(
            "The following deleted files are missing a redirect entry in book.toml:"
        )
        for f in missing_redirects:
            print(f)

    ret = 1 if invalid_redirect_entries or missing_redirects else 0
    sys.exit(ret)


if __name__ == "__main__":
    main()
