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
use matter::matter;
use mdbook_preprocessor::book::Chapter;
use serde::Deserialize;

const MAX_FRONTMATTER_BYTES: usize = 4 * 1024;
const MAX_FRONTMATTER_LINES: usize = 64;
const MAX_YAML_FLOW_DEPTH: usize = 4;
const MAX_YAML_FLOW_TOKENS: usize = 16;
const MAX_YAML_INDENT: usize = 16;

#[derive(Deserialize, Debug, Default, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Frontmatter {
    pub minutes: Option<u64>,
    pub target_minutes: Option<u64>,
    pub course: Option<String>,
    pub session: Option<String>,
}

fn is_yaml_indicator_boundary(prev: Option<char>) -> bool {
    match prev {
        None => true,
        Some(c) => {
            c.is_whitespace() || matches!(c, ':' | ',' | '[' | '{' | '-' | '?')
        }
    }
}

/// Reject oversized, deeply nested, or alias/anchor/merge/tag-bearing YAML
/// frontmatter before handing it to `serde_yaml`.
pub fn validate_frontmatter_yaml(raw: &str) -> anyhow::Result<()> {
    ensure!(
        raw.len() <= MAX_FRONTMATTER_BYTES,
        "frontmatter exceeds maximum size of {MAX_FRONTMATTER_BYTES} bytes"
    );
    ensure!(!raw.contains('\0'), "frontmatter contains NUL byte");

    let mut line_count = 0usize;
    let mut flow_depth = 0usize;
    let mut flow_tokens = 0usize;

    for line in raw.lines() {
        line_count += 1;
        ensure!(
            line_count <= MAX_FRONTMATTER_LINES,
            "frontmatter exceeds maximum of {MAX_FRONTMATTER_LINES} lines"
        );

        let trimmed = line.trim();
        ensure!(
            trimmed != "---" && trimmed != "...",
            "frontmatter must not contain YAML document markers"
        );

        let indent = line.chars().take_while(|c| *c == ' ' || *c == '\t').count();
        ensure!(
            indent <= MAX_YAML_INDENT,
            "frontmatter indentation exceeds maximum of {MAX_YAML_INDENT} characters"
        );

        let mut in_single = false;
        let mut in_double = false;
        let mut escaped = false;
        let mut prev: Option<char> = None;
        let mut chars = line.chars().peekable();

        while let Some(ch) = chars.next() {
            if in_single {
                if ch == '\'' {
                    if chars.peek() == Some(&'\'') {
                        chars.next();
                    } else {
                        in_single = false;
                    }
                }
                prev = Some(ch);
                continue;
            }
            if in_double {
                if escaped {
                    escaped = false;
                } else if ch == '\\' {
                    escaped = true;
                } else if ch == '"' {
                    in_double = false;
                }
                prev = Some(ch);
                continue;
            }

            match ch {
                '\'' => in_single = true,
                '"' => in_double = true,
                '#' if prev.is_none_or(char::is_whitespace) => break,
                '&' | '*' if is_yaml_indicator_boundary(prev) => {
                    anyhow::bail!(
                        "YAML anchors and aliases are not allowed in frontmatter"
                    );
                }
                '!' if is_yaml_indicator_boundary(prev) => {
                    anyhow::bail!("YAML tags are not allowed in frontmatter");
                }
                '<' if is_yaml_indicator_boundary(prev)
                    && chars.peek() == Some(&'<') =>
                {
                    anyhow::bail!("YAML merge keys are not allowed in frontmatter");
                }
                '[' | '{' => {
                    flow_depth += 1;
                    flow_tokens += 1;
                    ensure!(
                        flow_depth <= MAX_YAML_FLOW_DEPTH,
                        "frontmatter YAML nesting exceeds maximum depth of {MAX_YAML_FLOW_DEPTH}"
                    );
                    ensure!(
                        flow_tokens <= MAX_YAML_FLOW_TOKENS,
                        "frontmatter exceeds maximum YAML flow collection count"
                    );
                }
                ']' | '}' => {
                    flow_depth = flow_depth.saturating_sub(1);
                }
                _ => {}
            }
            prev = Some(ch);
        }
    }

    Ok(())
}

fn validate_frontmatter_field(name: &str, value: &str) -> anyhow::Result<()> {
    ensure!(
        !value
            .chars()
            .any(|c| c.is_control() || matches!(c, '\u{2028}' | '\u{2029}')),
        "frontmatter field '{name}' must not contain control characters"
    );
    Ok(())
}

/// Split a chapter's contents into frontmatter and the remaining contents.
pub fn split_frontmatter(
    chapter: &Chapter,
) -> anyhow::Result<(Frontmatter, String)> {
    if let Some((frontmatter, content)) = matter(&chapter.content) {
        validate_frontmatter_yaml(&frontmatter).with_context(|| {
            format!("invalid frontmatter in {:?}", chapter.source_path)
        })?;
        let frontmatter: Frontmatter = serde_yaml::from_str(&frontmatter)
            .with_context(|| {
                format!("error parsing frontmatter in {:?}", chapter.source_path)
            })?;
        if let Some(course) = &frontmatter.course {
            validate_frontmatter_field("course", course).with_context(|| {
                format!("invalid frontmatter in {:?}", chapter.source_path)
            })?;
        }
        if let Some(session) = &frontmatter.session {
            validate_frontmatter_field("session", session).with_context(|| {
                format!("invalid frontmatter in {:?}", chapter.source_path)
            })?;
        }

        Ok((frontmatter, content))
    } else {
        Ok((Frontmatter::default(), chapter.content.clone()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn chapter_with(content: &str) -> Chapter {
        Chapter::new("test", content.to_string(), "test.md", vec![])
    }

    #[test]
    fn parses_valid_frontmatter_including_quoted_ampersands() {
        let chapter = chapter_with(
            "---\ncourse: \"Rust & Safety\"\nsession: 'Types * Values'\nminutes: 10\ntarget_minutes: 30\n# &anchor *alias in comment\n---\n# Slide\n",
        );
        let (fm, content) = split_frontmatter(&chapter).unwrap();
        assert_eq!(
            fm,
            Frontmatter {
                minutes: Some(10),
                target_minutes: Some(30),
                course: Some("Rust & Safety".into()),
                session: Some("Types * Values".into()),
            }
        );
        assert_eq!(content.trim(), "# Slide");
    }

    #[test]
    fn rejects_yaml_anchor_and_alias_bomb() {
        let bomb = "---\na: &a [\"x\", \"x\", \"x\"]\nb: &b [*a, *a, *a]\ncourse: *b\n---\n# Slide\n";
        let err = split_frontmatter(&chapter_with(bomb)).unwrap_err();
        assert!(format!("{err:#}").contains("anchors and aliases"));
    }

    #[test]
    fn rejects_yaml_merge_keys_and_tags() {
        let merge = "---\n<<: { minutes: 5 }\n---\n# Slide\n";
        assert!(split_frontmatter(&chapter_with(merge)).is_err());

        let tag = "---\ncourse: !!str foo\n---\n# Slide\n";
        assert!(split_frontmatter(&chapter_with(tag)).is_err());
    }

    #[test]
    fn rejects_oversized_or_deeply_nested_frontmatter() {
        let huge = format!("---\ncourse: {}\n---\n# Slide\n", "a".repeat(5000));
        assert!(split_frontmatter(&chapter_with(&huge)).is_err());

        let nested = "---\ncourse: [[[[[1]]]]]\n---\n# Slide\n";
        assert!(split_frontmatter(&chapter_with(nested)).is_err());

        let too_many_lines = format!("---\n{}---\n# Slide\n", "# c\n".repeat(70));
        assert!(split_frontmatter(&chapter_with(&too_many_lines)).is_err());
    }

    #[test]
    fn rejects_unknown_frontmatter_fields() {
        let unknown = "---\nminutes: 5\nextra_field: 1\n---\n# Slide\n";
        assert!(split_frontmatter(&chapter_with(unknown)).is_err());
    }

    #[test]
    fn rejects_control_characters_in_parsed_frontmatter_strings() {
        for bad in [
            "---\ncourse: \"Rust\\n<script>alert(1)</script>\"\n---\n# Slide\n",
            "---\nsession: \"Day 1\\r\\nInjected\"\n---\n# Slide\n",
            "---\ncourse: \"Rust\\u0000\"\n---\n# Slide\n",
            "---\nsession: \"Day 1\\x1b[31m\"\n---\n# Slide\n",
            "---\ncourse: \"Rust\\u2028Line\"\n---\n# Slide\n",
        ] {
            assert!(
                split_frontmatter(&chapter_with(bad)).is_err(),
                "expected {bad:?} to be rejected"
            );
        }
    }
}
