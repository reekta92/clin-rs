use super::output::{Output, error_code};
use crate::operation::{ErrorCode, OperationError};
use anyhow::Result;
use serde_json::{Value, json};

fn failure(error: &anyhow::Error) -> Result<Value> {
    if let Some(operation) = error.downcast_ref::<OperationError>() {
        Ok(serde_json::to_value(operation)?)
    } else {
        Ok(serde_json::to_value(OperationError::new(
            error_code(error),
            format!("{error:#}"),
        ))?)
    }
}

/// Callers hold the appropriate writer lease across preflight and execution.
pub(super) fn run(
    mut paths: Vec<String>,
    mut preflight: impl FnMut(&str) -> Result<()>,
    mut apply: impl FnMut(&str) -> Result<()>,
) -> Result<Output> {
    paths.sort();
    let unique: std::collections::HashSet<_> = paths.iter().map(String::as_str).collect();
    if paths.is_empty()
        || unique.len() != paths.len()
        || paths.iter().any(|path| {
            path.is_empty()
                || path
                    .match_indices('/')
                    .any(|(index, _)| unique.contains(&path[..index]))
        })
    {
        return Err(OperationError::new(
            ErrorCode::InvalidInput,
            "Batch targets must be nonempty, unique, and must not overlap.",
        )
        .into());
    }
    for path in &paths {
        if let Err(error) = preflight(path) {
            let mut rejected = OperationError::new(
                error_code(&error),
                format!("Preflight failed for {path}: {error:#}"),
            );
            rejected.details = json!({"phase": "preflight", "completed": [],
                "failed": {"path": path, "error": failure(&error)?},
                "unattempted": paths.iter().filter(|other| *other != path).collect::<Vec<_>>()});
            return Err(rejected.into());
        }
    }
    let mut completed = Vec::new();
    let mut text = String::new();
    for (index, path) in paths.iter().enumerate() {
        if let Err(error) = apply(path) {
            let mut output = Output::new(
                json!({"complete": false, "completed": completed,
                "failed": {"path": path, "error": failure(&error)?},
                "unattempted": &paths[index + 1..]}),
                text,
            )?;
            output.warnings.push(format!("{path}: {error:#}"));
            output.partial = true;
            return Ok(output);
        }
        completed.push(json!({"path": path, "changed": true, "persisted": true}));
        text.push_str("Trashed ");
        text.push_str(path);
        text.push('\n');
    }
    if completed.len() == 1 {
        Output::new(completed.remove(0), text)
    } else {
        Output::new(
            json!({"complete": true, "completed": completed,
            "failed": null, "unattempted": []}),
            text,
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::RefCell;

    #[test]
    fn preflight_failure_does_not_apply_any_target() {
        let applied = RefCell::new(Vec::new());
        let error = run(
            vec!["b".into(), "a".into()],
            |path| {
                if path == "b" {
                    anyhow::bail!(OperationError::new(ErrorCode::NotFound, "missing"));
                }
                Ok(())
            },
            |path| {
                applied.borrow_mut().push(path.to_owned());
                Ok(())
            },
        )
        .err()
        .unwrap();
        assert!(applied.borrow().is_empty());
        let error = error.downcast_ref::<OperationError>().unwrap();
        assert_eq!(error.code, ErrorCode::NotFound);
        assert_eq!(error.details["failed"]["path"], "b");
        assert_eq!(error.details["unattempted"], json!(["a"]));
    }

    #[test]
    fn execution_stops_in_sorted_order_and_preserves_publication_details() {
        let visits = RefCell::new(Vec::new());
        let output = run(
            vec!["c".into(), "b".into(), "a".into()],
            |_| Ok(()),
            |path| {
                visits.borrow_mut().push(path.to_owned());
                if path == "b" {
                    let mut error =
                        OperationError::new(ErrorCode::PartialCompletion, "finalization failed");
                    error.details = json!({"published": true});
                    return Err(error.into());
                }
                Ok(())
            },
        )
        .unwrap();
        assert_eq!(*visits.borrow(), ["a", "b"]);
        assert!(output.partial);
        assert_eq!(output.data["completed"][0]["path"], "a");
        assert_eq!(output.data["failed"]["path"], "b");
        assert_eq!(output.data["failed"]["error"]["details"]["published"], true);
        assert_eq!(output.data["unattempted"], json!(["c"]));
    }

    #[test]
    fn duplicate_and_overlapping_targets_are_rejected_and_success_reports_every_item() {
        for paths in [
            vec!["a".into(), "a".into()],
            vec!["a".into(), "a/b".into()],
            vec!["a".into(), "a-b".into(), "a/b".into()],
        ] {
            assert!(
                run(
                    paths,
                    |_| panic!("invalid batch cannot preflight"),
                    |_| panic!("invalid batch cannot apply")
                )
                .is_err()
            );
        }
        let output = run(vec!["b".into(), "a".into()], |_| Ok(()), |_| Ok(())).unwrap();
        assert_eq!(output.data["complete"], true);
        assert_eq!(output.data["completed"].as_array().unwrap().len(), 2);
        assert_eq!(output.data["failed"], Value::Null);
    }
}
