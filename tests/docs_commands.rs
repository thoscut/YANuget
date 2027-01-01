//! The quick starts promise commands that run unchanged in Bash and in Windows
//! PowerShell 5.1 (`CONTRIBUTING.md`). PowerShell knows neither `&&` (before
//! 7) nor `\` at the end of a line: it passes the `\` on as an argument and
//! runs the next line as a command of its own (`L2-1`, `L3-2`). Only the
//! quick-start sections are held to this; other pages keep their Bash.

/// The section of `doc` from the heading `from` up to the next heading of the
/// same level.
fn section<'a>(doc: &'a str, from: &str) -> &'a str {
    let start = doc
        .find(&format!("\n{from}\n"))
        .unwrap_or_else(|| panic!("no heading {from:?}"))
        + 1;
    let level = from.split(' ').next().unwrap();
    let rest = &doc[start + from.len()..];
    let end = rest
        .find(&format!("\n{level} "))
        .map_or(doc.len(), |i| start + from.len() + i);
    &doc[start..end]
}

/// The lines inside the fenced code blocks of `text`, indented ones included.
fn code_lines(text: &str) -> Vec<&str> {
    let mut inside = false;
    let mut lines = Vec::new();
    for line in text.lines() {
        if line.trim_start().starts_with("```") {
            inside = !inside;
        } else if inside {
            lines.push(line);
        }
    }
    assert!(!inside, "an unclosed code block");
    lines
}

fn assert_runs_in_powershell(name: &str, section: &str) {
    let lines = code_lines(section);
    assert!(!lines.is_empty(), "{name}: no commands found");
    for line in lines {
        assert!(
            !line.trim_end().ends_with('\\'),
            "{name}: a line continued with `\\`, which PowerShell runs as two commands: {line:?}"
        );
        assert!(
            !line.contains("&&"),
            "{name}: `&&`, which Windows PowerShell 5.1 cannot parse: {line:?}"
        );
    }
}

#[test]
fn the_quick_starts_have_one_command_a_line() {
    let readme = include_str!("../README.md");
    let index = include_str!("../docs/index.md");
    let clients = include_str!("../docs/clients.md");
    assert_runs_in_powershell("README.md", section(readme, "## Quick start"));
    assert_runs_in_powershell("docs/index.md", section(index, "## Quick start"));
    assert_runs_in_powershell(
        "docs/clients.md",
        section(clients, "## Plain HTTP for a local try-out"),
    );
}

/// The check itself: a continued `docker run` is what it must catch, and
/// only inside the section.
#[test]
fn a_continued_line_in_a_quick_start_is_caught() {
    let doc = "\n## Quick start\n\n```bash\ndocker run \\\n  image\n```\n\n## Later\n\n```bash\na \\\n  b && c\n```\n";
    let quick = section(doc, "## Quick start");
    assert!(!quick.contains("## Later"), "{quick}");
    let caught = std::panic::catch_unwind(|| assert_runs_in_powershell("t", quick));
    assert!(caught.is_err());
    let later = section(doc, "## Later");
    assert!(std::panic::catch_unwind(|| assert_runs_in_powershell("t", later)).is_err());
}
