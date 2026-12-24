pub use clin_core::templates::*;
#[cfg(test)]
mod folder_ui_tests;
#[cfg(test)]
mod variables_tests;
#[cfg(test)]
mod tests {
    use super::*;

    fn test_storage(dir: &std::path::Path) -> crate::storage::Storage {
        crate::storage::Storage {
            data_dir: dir.to_path_buf(),
            config_dir: dir.to_path_buf(),
            notes_dir: dir.to_path_buf(),
            templates_dir: dir.to_path_buf(),
            skip_dir_patterns: Vec::new(),
            frontmatter_policy: crate::frontmatter::WritePolicy::default(),
        }
    }

    #[test]
    fn template_with_embedded_yaml_frontmatter_does_not_duplicate_on_save() {
        let dir = tempfile::tempdir().unwrap();
        let storage = test_storage(dir.path());
        let mut app = crate::app::App::new(storage).unwrap();
        let toml_src = r#"
name = "Frontmatter Test"

[title]
template = "Test - {date}"

[content]
template = """
---
tags: [daily, task]
goals: []
book-of-today: ""
---

# Daily Routine

- [ ] Example task
"""
"#;
        let template: Template = toml::from_str(toml_src).unwrap();
        app.start_note_from_template(&template, String::new());

        let body = app.editor.body.snapshot();
        assert!(
            !body.contains("---"),
            "editor body should not contain raw frontmatter: {body:?}"
        );
        assert!(body.contains("# Daily Routine"));

        let prepared = app.prepare_editor_note_source().unwrap();
        assert_eq!(
            prepared.matches("\n---\n").count() + usize::from(prepared.starts_with("---\n")),
            2,
            "saved source should have exactly one YAML frontmatter block:\n{prepared}"
        );
        let parsed = crate::frontmatter::properties::PropertyDocument::parse(&prepared).unwrap();
        assert_eq!(
            parsed.properties.get("tags"),
            Some(&serde_yaml_ng::Value::Sequence(vec![
                serde_yaml_ng::Value::String("daily".into()),
                serde_yaml_ng::Value::String("task".into()),
            ]))
        );
        assert_eq!(
            parsed.properties.get("goals"),
            Some(&serde_yaml_ng::Value::Sequence(vec![]))
        );
        assert_eq!(
            parsed.properties.get("book-of-today"),
            Some(&serde_yaml_ng::Value::String(String::new()))
        );
        assert!(!parsed.body.contains("---"));
    }

    #[test]
    fn template_native_frontmatter_section_renders_variables_and_saves_cleanly() {
        let dir = tempfile::tempdir().unwrap();
        let storage = test_storage(dir.path());
        let mut app = crate::app::App::new(storage).unwrap();
        let toml_src = r#"
name = "Native Frontmatter"

[title]
template = "Daily - {date}"

[frontmatter]
tags = ["daily", "task"]
goals = []
book-of-today = ""
created = "{date}"

[content]
template = """
# Daily Routine

- [ ] Example task
"""
"#;
        let template: Template = toml::from_str(toml_src).unwrap();
        app.start_note_from_template(&template, String::new());

        let body = app.editor.body.snapshot();
        assert!(!body.contains("---"));
        assert!(body.contains("# Daily Routine"));

        let prepared = app.prepare_editor_note_source().unwrap();
        let parsed = crate::frontmatter::properties::PropertyDocument::parse(&prepared).unwrap();
        assert_eq!(
            parsed.properties.get("tags"),
            Some(&serde_yaml_ng::Value::Sequence(vec![
                serde_yaml_ng::Value::String("daily".into()),
                serde_yaml_ng::Value::String("task".into()),
            ]))
        );
        assert_eq!(
            parsed.properties.get("goals"),
            Some(&serde_yaml_ng::Value::Sequence(vec![]))
        );
        assert_eq!(
            parsed.properties.get("book-of-today"),
            Some(&serde_yaml_ng::Value::String(String::new()))
        );
        let created = parsed
            .properties
            .get("created")
            .and_then(serde_yaml_ng::Value::as_str)
            .unwrap();
        assert!(!created.contains("{date}"));
        assert!(!parsed.body.contains("---"));
    }
}
