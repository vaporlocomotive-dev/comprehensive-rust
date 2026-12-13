// Copyright 2024 Google LLC
// SPDX-License-Identifier: Apache-2.0
//
// Licensed under the Apache License, Version 2.0 (the "License");
// you may not use this file except in compliance with the License.
// You may obtain a copy of the License at
//
//      http://www.apache.org/licenses/LICENSE-2.0
//
// Unless required by applicable law or agreed to in writing, software
// distributed under the License is distributed on an "AS IS" BASIS,
// WITHOUT WARRANTIES OR CONDITIONS OF ANY KIND, either express or implied.
// See the License for the specific language governing permissions and
// limitations under the License.

use anyhow::{Context, ensure};
use mdbook_course::course::Courses;
use mdbook_driver::MDBook;
use std::fs;
use std::path::{Component, Path, PathBuf};

fn resolve_source_path(src_root: &Path, path: &Path) -> anyhow::Result<PathBuf> {
    ensure!(
        !path.as_os_str().is_empty()
            && path.components().all(|c| matches!(c, Component::Normal(_))),
        "Invalid slide source path: {:?}",
        path
    );
    let candidate = src_root.join(path).canonicalize().with_context(|| {
        format!("Unable to resolve slide source path {:?}", path)
    })?;
    ensure!(
        candidate.starts_with(src_root),
        "Slide source path escapes src/: {:?}",
        path
    );
    Ok(candidate)
}

fn main() {
    pretty_env_logger::init();
    let root_dir = ".";
    let mdbook = MDBook::load(root_dir).expect("Unable to load the book");
    let (courses, _) = Courses::extract_structure(mdbook.book)
        .expect("Unable to extract course structure");

    let src_dir = Path::new("src")
        .canonicalize()
        .expect("Unable to canonicalize src directory");
    for course in &courses {
        println!("# COURSE: {}", course.name);
        for session in course {
            println!("# SESSION: {}", session.name);
            for segment in session {
                println!("# SEGMENT: {}", segment.name);
                for slide in segment {
                    println!("# SLIDE: {}", slide.name);
                    for path in &slide.source_paths {
                        let resolved = resolve_source_path(&src_dir, path)
                            .expect("Invalid slide source path");
                        let content = fs::read_to_string(resolved).unwrap();
                        println!("{}", content);
                    }
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rejects_escaping_slide_source_paths() {
        let base = std::env::temp_dir()
            .join(format!("mdbook-course-src-{}", std::process::id()));
        let src = base.join("src");
        fs::create_dir_all(&src).unwrap();
        fs::write(src.join("ok.md"), "# ok").unwrap();
        fs::write(base.join("secret.md"), "# secret").unwrap();
        let src_canon = src.canonicalize().unwrap();

        assert_eq!(
            resolve_source_path(&src_canon, Path::new("ok.md")).unwrap(),
            src_canon.join("ok.md")
        );
        assert!(resolve_source_path(&src_canon, Path::new("../secret.md")).is_err());
        assert!(resolve_source_path(&src_canon, Path::new("/etc/hosts")).is_err());

        fs::remove_file(src.join("ok.md")).unwrap();
        fs::remove_file(base.join("secret.md")).unwrap();
        fs::remove_dir(src).unwrap();
        fs::remove_dir(base).unwrap();
    }
}
