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

use anyhow::{Context, ensure};
use log::trace;
use mdbook_exerciser::process;
use mdbook_renderer::RenderContext;
use mdbook_renderer::book::{Book, BookItem};
use serde::{Deserialize, Serialize};
use std::fs::{self, create_dir_all, remove_dir_all};
use std::io::{Read, stdin};
use std::path::{Component, Path, PathBuf};

const MAX_STDIN_JSON_BYTES: u64 = 64 * 1024 * 1024;

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(rename_all = "kebab-case")]
struct Config {
    output_directory: String,
}

fn resolve_output_directory(
    base_dir: &Path,
    configured: &str,
) -> anyhow::Result<PathBuf> {
    let rel = Path::new(configured);
    ensure!(
        !configured.is_empty()
            && !configured.contains('\0')
            && !configured.contains('\\')
            && !configured.contains(':')
            && !configured.ends_with('/')
            && rel.components().all(|c| matches!(c, Component::Normal(_))),
        "Invalid output directory: {:?}",
        configured
    );
    let base_canon = base_dir.canonicalize().with_context(|| {
        format!("Failed to canonicalize base directory {:?}", base_dir)
    })?;
    let mut current = base_canon.clone();
    for component in rel.components() {
        current.push(component.as_os_str());
        match fs::symlink_metadata(&current) {
            Ok(meta) => {
                ensure!(
                    !meta.file_type().is_symlink(),
                    "Output directory path traverses a symlink: {:?}",
                    current
                );
                ensure!(
                    meta.file_type().is_dir(),
                    "Output directory path component is not a directory: {:?}",
                    current
                );
            }
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => {}
            Err(err) => {
                return Err(err).with_context(|| {
                    format!("Failed to inspect output directory {:?}", current)
                });
            }
        }
    }
    ensure!(
        current.starts_with(&base_canon) && current != base_canon,
        "Output directory escapes base directory: {:?}",
        configured
    );
    Ok(current)
}

fn parse_render_context_bounded(
    reader: impl Read,
    max_bytes: u64,
) -> anyhow::Result<RenderContext> {
    let mut buf = Vec::new();
    reader
        .take(max_bytes.saturating_add(1))
        .read_to_end(&mut buf)
        .context("Reading stdin")?;
    ensure!(
        (buf.len() as u64) <= max_bytes,
        "Renderer stdin JSON exceeds maximum size of {max_bytes} bytes"
    );
    RenderContext::from_json(buf.as_slice()).context("Parsing stdin")
}

fn main() -> anyhow::Result<()> {
    pretty_env_logger::init();

    let context = parse_render_context_bounded(stdin(), MAX_STDIN_JSON_BYTES)?;

    let config: Config = context
        .config
        .get("output.exerciser")
        .context("Parsing configuration")?
        .context("Missing output.exerciser configuration")?;

    let cwd = std::env::current_dir().context("Determining current directory")?;
    let output_directory = resolve_output_directory(&cwd, &config.output_directory)?;

    if output_directory.exists() {
        remove_dir_all(&output_directory).with_context(|| {
            format!("Failed to clear output directory {:?}", output_directory)
        })?;
    }
    create_dir_all(&output_directory).with_context(|| {
        format!("Failed to create output directory {:?}", output_directory)
    })?;

    process_all(&context.book, &output_directory)?;

    Ok(())
}

fn chapter_output_dir(
    output_directory: &Path,
    chapter_path: &Path,
) -> anyhow::Result<PathBuf> {
    let stem = chapter_path
        .file_stem()
        .with_context(|| format!("Chapter {:?} has no file stem", chapter_path))?;
    let stem_str = stem.to_str().with_context(|| {
        format!("Chapter output directory name is not valid UTF-8: {:?}", stem)
    })?;
    let mut components = Path::new(stem_str).components();
    ensure!(
        !stem_str.contains('\0')
            && !stem_str.contains('\\')
            && !stem_str.contains('/')
            && !stem_str.contains(':')
            && matches!(
                (components.next(), components.next()),
                (Some(Component::Normal(_)), None)
            ),
        "Invalid chapter output directory name: {:?}",
        stem
    );
    Ok(output_directory.join(stem_str))
}

fn process_all(book: &Book, output_directory: &Path) -> anyhow::Result<()> {
    for item in book.iter() {
        if let BookItem::Chapter(chapter) = item {
            trace!("Chapter {:?} / {:?}", chapter.path, chapter.source_path);
            if let Some(chapter_path) = &chapter.path {
                // Put the exercises in a subdirectory named after the chapter file,
                // without its parent directories.
                let chapter_output_directory =
                    chapter_output_dir(output_directory, chapter_path)?;
                process(&chapter_output_directory, &chapter.content)?;
            }
        }
    }

    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resolves_normal_chapter_output_dir() {
        let root = Path::new("exercises");
        assert_eq!(
            chapter_output_dir(root, Path::new("day-1/exercise.md")).unwrap(),
            PathBuf::from("exercises/exercise")
        );
    }

    #[test]
    fn rejects_traversal_chapter_stems() {
        let root = Path::new("exercises");
        for bad in [
            "...md",
            "dir/...md",
            "..md",
            "..",
            ".",
            r"..\escape.md",
            r"dir/..\escape.md",
            "C:escape.md",
        ] {
            assert!(
                chapter_output_dir(root, Path::new(bad)).is_err(),
                "expected {bad:?} to be rejected"
            );
        }
    }

    #[test]
    fn validates_configured_output_directory() {
        let base = std::env::temp_dir()
            .join(format!("mdbook-exerciser-outdir-{}", std::process::id()));
        let _ = fs::remove_dir_all(&base);
        fs::create_dir_all(&base).unwrap();
        let base_canon = base.canonicalize().unwrap();

        assert_eq!(
            resolve_output_directory(&base, "comprehensive-rust-exercises").unwrap(),
            base_canon.join("comprehensive-rust-exercises")
        );
        for bad in [
            "",
            ".",
            "..",
            "../escape",
            "/tmp/evil",
            "sub/..",
            r"..\escape",
            r"sub\..\escape",
            "C:escape",
        ] {
            assert!(
                resolve_output_directory(&base, bad).is_err(),
                "expected {bad:?} to be rejected"
            );
        }

        fs::remove_dir_all(&base).unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn rejects_symlinked_configured_output_directory() {
        use std::os::unix::fs::symlink;
        let base = std::env::temp_dir()
            .join(format!("mdbook-exerciser-outlink-{}", std::process::id()));
        let _ = fs::remove_dir_all(&base);
        let outside = base.join("outside");
        let work = base.join("work");
        fs::create_dir_all(&outside).unwrap();
        fs::create_dir_all(&work).unwrap();
        symlink(&outside, work.join("linked")).unwrap();

        assert!(resolve_output_directory(&work, "linked").is_err());
        assert!(resolve_output_directory(&work, "linked/child").is_err());

        fs::remove_dir_all(&base).unwrap();
    }

    #[test]
    fn rejects_oversized_render_context_json() {
        let oversized = vec![b' '; 129];
        let err =
            parse_render_context_bounded(oversized.as_slice(), 128).unwrap_err();
        assert!(format!("{err:#}").contains("exceeds maximum size"));
    }

    #[test]
    fn parses_bounded_render_context_json() {
        let valid = r#"{"version":"0.5.3","root":".","book":{"items":[]},"config":{"book":{}},"destination":"book"}"#;
        let ctx = parse_render_context_bounded(valid.as_bytes(), valid.len() as u64)
            .unwrap();
        assert!(ctx.book.items.is_empty());
    }
}
