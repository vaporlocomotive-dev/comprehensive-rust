// Copyright 2023 Google LLC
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

use log::{info, trace};
use pulldown_cmark::{Event, Parser, Tag, TagEnd};
use std::fs::{File, create_dir_all};
use std::io::Write;
use std::path::{Component, Path};

const FILENAME_START: &str = "<!-- File ";
const FILENAME_END: &str = " -->";

pub fn process(output_directory: &Path, input_contents: &str) -> anyhow::Result<()> {
    let parser = Parser::new(input_contents);

    // Find a specially-formatted comment followed by a code block, and then call
    // `write_output` with the contents of the code block, to write to a file
    // named by the comment. Code blocks without matching comments will be
    // ignored, as will comments which are not followed by a code block.
    let mut next_filename: Option<String> = None;
    let mut current_file: Option<File> = None;
    for event in parser {
        trace!("{:?}", event);
        match event {
            Event::Html(html) => {
                let html = html.trim();
                if let Some(filename) = html
                    .strip_prefix(FILENAME_START)
                    .and_then(|s| s.strip_suffix(FILENAME_END))
                {
                    next_filename = Some(filename.to_string());
                    info!("Next file: {:?}:", next_filename);
                }
            }
            Event::Start(Tag::CodeBlock(x)) => {
                info!("Start {:?}", x);
                if let Some(filename) = &next_filename {
                    anyhow::ensure!(
                        !filename.is_empty()
                            && !filename.contains('\0')
                            && !filename.contains('\\')
                            && !filename.contains(':')
                            && !filename.ends_with('/')
                            && Path::new(filename)
                                .components()
                                .all(|c| matches!(c, Component::Normal(_))),
                        "Invalid output filename: {filename:?}"
                    );
                    anyhow::ensure!(
                        !output_directory.is_symlink(),
                        "Output directory is a symlink"
                    );
                    create_dir_all(output_directory)?;
                    let root = output_directory.canonicalize()?;
                    let full_filename = root.join(filename);
                    info!("Opening {:?}", full_filename);
                    if let Some(directory) = Path::new(filename).parent() {
                        let mut current = root.clone();
                        for component in directory.components() {
                            current.push(component.as_os_str());
                            anyhow::ensure!(
                                !current.is_symlink(),
                                "Output directory is a symlink"
                            );
                            create_dir_all(&current)?;
                        }
                        anyhow::ensure!(
                            current.canonicalize()?.starts_with(&root),
                            "Output directory escapes root"
                        );
                    }
                    anyhow::ensure!(
                        !full_filename.is_symlink(),
                        "Output file is a symlink"
                    );
                    current_file = Some(File::create(full_filename)?);
                    next_filename = None;
                }
            }
            Event::Text(text) => {
                info!("Text: {:?}", text);
                if let Some(output_file) = &mut current_file {
                    output_file.write_all(text.as_bytes())?;
                }
            }
            Event::End(TagEnd::CodeBlock) => {
                info!("End");
                current_file = None;
            }
            _ => {}
        }
    }

    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rejects_paths_outside_output_directory() {
        let root = std::env::temp_dir()
            .join(format!("mdbook-exerciser-{}", std::process::id()));
        for filename in [
            "../outside",
            "/tmp/outside",
            "dir/",
            "dir\\",
            r"..\outside.rs",
            r"dir\..\outside.rs",
            "C:outside.rs",
            "nested/file.rs:stream",
        ] {
            let input = format!("<!-- File {filename} -->\n\n```text\nhello\n```\n");
            assert!(process(&root, &input).is_err());
        }
    }

    #[test]
    fn writes_nested_output() {
        let root = std::env::temp_dir()
            .join(format!("mdbook-exerciser-valid-{}", std::process::id()));
        process(&root, "<!-- File nested/example.rs -->\n\n```rust\nhello\n```\n")
            .unwrap();
        assert_eq!(
            std::fs::read_to_string(root.join("nested/example.rs")).unwrap(),
            "hello\n"
        );
        std::fs::remove_file(root.join("nested/example.rs")).unwrap();
        std::fs::remove_dir(root.join("nested")).unwrap();
        std::fs::remove_dir(root).unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn rejects_symlinked_output_directory() {
        use std::os::unix::fs::symlink;
        let parent = std::env::temp_dir()
            .join(format!("mdbook-exerciser-root-{}", std::process::id()));
        let target = parent.join("target");
        std::fs::create_dir_all(&target).unwrap();
        let root = parent.join("chapter");
        symlink(&target, &root).unwrap();
        assert!(
            process(&root, "<!-- File test -->\n\n```text\nhello\n```\n").is_err()
        );
        std::fs::remove_file(root).unwrap();
        std::fs::remove_dir(target).unwrap();
        std::fs::remove_dir(parent).unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn rejects_symlinked_output_file() {
        use std::os::unix::fs::symlink;
        let root = std::env::temp_dir()
            .join(format!("mdbook-exerciser-link-{}", std::process::id()));
        std::fs::create_dir_all(&root).unwrap();
        let target = root.join("target");
        std::fs::write(&target, "original").unwrap();
        symlink(&target, root.join("link")).unwrap();
        assert!(
            process(&root, "<!-- File link -->\n\n```text\nchanged\n```\n").is_err()
        );
        assert_eq!(std::fs::read_to_string(&target).unwrap(), "original");
        std::fs::remove_file(root.join("link")).unwrap();
        std::fs::remove_file(target).unwrap();
        std::fs::remove_dir(root).unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn rejects_nested_symlinked_directory() {
        use std::os::unix::fs::symlink;
        let parent = std::env::temp_dir()
            .join(format!("mdbook-exerciser-nested-link-{}", std::process::id()));
        let outside = parent.join("outside");
        let root = parent.join("root");
        std::fs::create_dir_all(&outside).unwrap();
        std::fs::create_dir_all(&root).unwrap();
        symlink(&outside, root.join("nested")).unwrap();
        assert!(
            process(&root, "<!-- File nested/escape.rs -->\n\n```rust\nhi\n```\n")
                .is_err()
        );
        assert!(!outside.join("escape.rs").exists());
        std::fs::remove_file(root.join("nested")).unwrap();
        std::fs::remove_dir(root).unwrap();
        std::fs::remove_dir(outside).unwrap();
        std::fs::remove_dir(parent).unwrap();
    }
}
