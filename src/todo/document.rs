use crate::markdown::todotxt::parse_todotxt_line;
use crate::operation::{ErrorCode, OperationError};
use crate::storage::Storage;
use crate::storage::documents::{DocumentSnapshot, SavedDataWriter};
use anyhow::{Result, ensure};
use std::ops::Range;

pub(crate) const PATH: &str = "todo.txt";

pub(crate) struct TaskDocument {
    pub baseline: DocumentSnapshot,
}

pub(crate) struct TaskLine<'a> {
    pub number: usize,
    pub text: &'a str,
    content: Range<usize>,
    full: Range<usize>,
}

pub(crate) enum TaskChange {
    Update(String),
    Complete(chrono::NaiveDate),
    Reopen,
    Delete,
}

pub(crate) fn task_input(input: &str) -> Result<&str> {
    let line = input
        .strip_suffix('\n')
        .map_or(input, |line| line.strip_suffix('\r').unwrap_or(line));
    ensure!(
        !line.trim().is_empty() && !line.contains(['\n', '\r', '\0']),
        OperationError::new(
            ErrorCode::InvalidInput,
            "Provide one nonempty todo.txt task line."
        )
    );
    Ok(line)
}

impl TaskDocument {
    pub fn load(storage: &Storage) -> Result<Self> {
        storage.move_path(PATH)?;
        let baseline = match storage.load_document(PATH) {
            Ok(snapshot) => snapshot,
            Err(error)
                if error
                    .downcast_ref::<std::io::Error>()
                    .is_some_and(|error| error.kind() == std::io::ErrorKind::NotFound) =>
            {
                DocumentSnapshot::new(PATH.into())
            }
            Err(error) => return Err(error),
        };
        Ok(Self { baseline })
    }

    pub fn lines(&self) -> impl Iterator<Item = TaskLine<'_>> {
        let source = self.baseline.source();
        let mut offset = 0;
        source
            .split_inclusive('\n')
            .enumerate()
            .filter_map(move |(index, full)| {
                let start = offset;
                offset += full.len();
                let without_newline = full
                    .strip_suffix('\n')
                    .map_or(full, |line| line.strip_suffix('\r').unwrap_or(line));
                let text = if index == 0 {
                    without_newline
                        .strip_prefix('\u{feff}')
                        .unwrap_or(without_newline)
                } else {
                    without_newline
                };
                let content_start = start + without_newline.len() - text.len();
                (!text.trim().is_empty()).then_some(TaskLine {
                    number: index + 1,
                    text,
                    content: content_start..start + without_newline.len(),
                    full: content_start..offset,
                })
            })
    }

    pub fn append(&self, input: &str) -> Result<(String, usize)> {
        let line = task_input(input)?;
        let source = self.baseline.source();
        let text = source.strip_prefix('\u{feff}').unwrap_or(source);
        let newline = source.find('\n').map_or("\n", |index| {
            if source[..index].ends_with('\r') {
                "\r\n"
            } else {
                "\n"
            }
        });
        let mut updated = source.to_owned();
        if !text.is_empty() && !source.ends_with('\n') {
            updated.push_str(newline);
        }
        updated.push_str(line);
        updated.push_str(newline);
        Ok((updated, text.split_inclusive('\n').count() + 1))
    }

    pub fn edit(&self, number: usize, change: TaskChange) -> Result<String> {
        let task = self
            .lines()
            .find(|task| task.number == number)
            .ok_or_else(|| {
                OperationError::new(
                    ErrorCode::NotFound,
                    "No task exists at the supplied line number.",
                )
            })?;
        let mut source = self.baseline.source().to_owned();
        match change {
            TaskChange::Update(input) => source.replace_range(task.content, task_input(&input)?),
            TaskChange::Delete => {
                source.replace_range(task.full, "");
            }
            TaskChange::Complete(date) => {
                let parsed = parse_todotxt_line(task.text);
                if !parsed.completed {
                    let indent = task.text.len() - task.text.trim_start().len();
                    let date_offset = indent + if parsed.priority.is_some() { 4 } else { 0 };
                    let updated = format!(
                        "{}x {}{} {}",
                        &task.text[..indent],
                        &task.text[indent..date_offset],
                        date.format("%Y-%m-%d"),
                        &task.text[date_offset..]
                    );
                    source.replace_range(task.content, &updated);
                }
            }
            TaskChange::Reopen => {
                let parsed = parse_todotxt_line(task.text);
                if parsed.completed {
                    let mut updated = task.text.to_owned();
                    if let Some(date) = parsed.completion_date {
                        // The parser borrows this exact date from the task's original source.
                        let start = date.as_ptr() as usize - task.text.as_ptr() as usize;
                        let end = start + date.len();
                        let separator = updated[end..]
                            .chars()
                            .next()
                            .filter(|ch| ch.is_whitespace())
                            .map_or(0, char::len_utf8);
                        updated.replace_range(start..end + separator, "");
                    }
                    let indent = task.text.len() - task.text.trim_start().len();
                    updated.replace_range(indent..indent + 2, "");
                    source.replace_range(task.content, &updated);
                }
            }
        }
        Ok(source)
    }

    pub fn publish(&self, writer: &SavedDataWriter<'_>, source: &str) -> Result<()> {
        if self.baseline.exists() {
            writer.save_document(&self.baseline, source)?;
        } else {
            writer.create_document(PATH, source)?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn document(source: &str) -> TaskDocument {
        TaskDocument {
            baseline: DocumentSnapshot::loaded(PATH.into(), source.into()),
        }
    }

    #[test]
    fn task_edits_preserve_bom_crlf_duplicates_and_unrelated_syntax() {
        let source = "\u{feff}(A) 2024-05-01 家  +项目 @iş due:yarın\r\n\r\nplain duplicate\nplain duplicate";
        let doc = document(source);
        let date = chrono::NaiveDate::from_ymd_opt(2026, 11, 2).unwrap();
        let completed = doc.edit(1, TaskChange::Complete(date)).unwrap();
        assert_eq!(
            completed,
            "\u{feff}x (A) 2026-11-02 2024-05-01 家  +项目 @iş due:yarın\r\n\r\nplain duplicate\nplain duplicate"
        );
        assert_eq!(
            document(&completed)
                .edit(1, TaskChange::Complete(date))
                .unwrap(),
            completed
        );
        assert_eq!(
            document(&completed).edit(1, TaskChange::Reopen).unwrap(),
            source
        );
        assert_eq!(
            doc.edit(4, TaskChange::Update("changed\n".into())).unwrap(),
            "\u{feff}(A) 2024-05-01 家  +项目 @iş due:yarın\r\n\r\nplain duplicate\nchanged"
        );
        assert_eq!(
            doc.edit(1, TaskChange::Delete).unwrap(),
            "\u{feff}\r\nplain duplicate\nplain duplicate"
        );
        assert!(doc.edit(2, TaskChange::Delete).is_err());
        assert_eq!(
            doc.lines().map(|task| task.number).collect::<Vec<_>>(),
            [1, 3, 4]
        );
    }

    #[test]
    fn task_input_and_appending_keep_line_boundaries() {
        for input in ["", " \n", "one\ntwo", "one\r", "one\0two", "one\n\n"] {
            assert!(task_input(input).is_err());
        }
        assert_eq!(task_input(" 家  +项目\r\n").unwrap(), " 家  +项目");
        assert_eq!(
            document("\u{feff}").append("first").unwrap(),
            ("\u{feff}first\n".into(), 1)
        );
        assert_eq!(
            document("a\r\nb").append("c").unwrap(),
            ("a\r\nb\r\nc\r\n".into(), 3)
        );
        assert_eq!(document("a\n").append("c").unwrap(), ("a\nc\n".into(), 2));
    }
}
