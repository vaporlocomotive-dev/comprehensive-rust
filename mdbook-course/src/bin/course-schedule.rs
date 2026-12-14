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

use clap::Command;
use mdbook_course::course::Courses;
use mdbook_course::markdown::{duration, sanitize_inline_text};
use mdbook_driver::MDBook;
use std::fmt::Write as _;

fn main() {
    pretty_env_logger::init();
    let app = Command::new("mdbook-course")
        .about("mdbook preprocessor for Comprehensive Rust")
        .subcommand(Command::new("sessions").about("Show session summary (default)"))
        .subcommand(Command::new("segments").about("Show segment summary"))
        .subcommand(Command::new("pr").about("Show summary for a PR"));
    let matches = app.get_matches();

    let root_dir = ".";
    let mdbook = MDBook::load(root_dir).expect("Unable to load the book");
    let (courses, _) = Courses::extract_structure(mdbook.book)
        .expect("Unable to extract course structure");

    match matches.subcommand() {
        Some(("session", _)) | None => session_summary(&courses),
        Some(("pr", _)) => pr_summary(&courses),
        _ => unreachable!(),
    }
}

fn timediff(actual: u64, target: u64, slop: u64) -> String {
    if actual > target.saturating_add(slop) {
        format!(
            "{} (\u{23f0} *{} too long*)",
            duration(actual),
            duration(actual - target),
        )
    } else if actual.saturating_add(slop) < target {
        format!("{}: ({} short)", duration(actual), duration(target - actual),)
    } else {
        duration(actual).to_string()
    }
}

fn format_session_summary(courses: &Courses) -> String {
    let mut out = String::new();
    for course in courses {
        if course.target_minutes() == 0 {
            return out;
        }
        let course_name = sanitize_inline_text(&course.name);
        for session in course {
            let session_name = sanitize_inline_text(&session.name);
            let _ = writeln!(out, "### {} // {}", course_name, session_name);
            let _ = writeln!(
                out,
                "_{}_",
                timediff(session.minutes(), session.target_minutes(), 15)
            );
            out.push('\n');
            for segment in session {
                let _ = writeln!(
                    out,
                    "* {} - _{}_",
                    sanitize_inline_text(&segment.name),
                    duration(segment.minutes())
                );
            }
            out.push('\n');
        }
    }
    out
}

fn session_summary(courses: &Courses) {
    print!("{}", format_session_summary(courses));
}

fn format_pr_summary(courses: &Courses) -> String {
    let mut out = String::new();
    out.push_str("## Course Schedule\n");
    out.push_str(
        "With this pull request applied, the course schedule is as follows:\n",
    );
    for course in courses {
        if course.target_minutes() == 0 {
            return out;
        }
        let _ = writeln!(out, "### {}", sanitize_inline_text(&course.name));
        let _ = writeln!(
            out,
            "_{}_",
            timediff(course.minutes(), course.target_minutes(), 15)
        );

        for session in course {
            let _ = writeln!(
                out,
                "* {} - _{}_",
                sanitize_inline_text(&session.name),
                timediff(session.minutes(), session.target_minutes(), 5)
            );
        }
    }
    out
}

fn pr_summary(courses: &Courses) {
    print!("{}", format_pr_summary(courses));
}

#[cfg(test)]
mod tests {
    use super::*;
    use mdbook_course::course::{Course, Segment, Session, Slide};

    #[test]
    fn summaries_sanitize_control_characters_and_newlines() {
        let mut session = Session::default();
        session.name = "Morning\r\n\x1b[31m".into();
        session.segments = vec![Segment {
            name: "Intro\n* Injected\0".into(),
            slides: vec![Slide {
                name: "S1".into(),
                minutes: 10,
                source_paths: vec![],
            }],
        }];
        let courses = Courses {
            courses: vec![Course {
                name: "Rust\n## Fake".into(),
                sessions: vec![session],
            }],
        };

        let session_out = format_session_summary(&courses);
        assert!(session_out.contains("### Rust ## Fake // Morning [31m\n"));
        assert!(session_out.contains("* Intro * Injected - _10 minutes_\n"));
        assert!(!session_out.contains('\x1b'));
        assert!(!session_out.contains('\0'));

        let pr_out = format_pr_summary(&courses);
        assert!(pr_out.contains("### Rust ## Fake\n"));
        assert!(pr_out.contains("* Morning [31m - _10 minutes_\n"));
    }
}
