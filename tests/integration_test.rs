// SPDX-License-Identifier: GPL-3.0-or-later
//! Integration tests for sigmaos-automate (AAA pattern).

use sigmaos_automate::{Action, AutomateEngine, AutomateError, AutomationRule, Trigger};
use std::path::PathBuf;

fn tmp_path(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("sigmaos-automate-test-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    dir.join(name)
}

#[test]
fn non_matching_trigger_executes_nothing() {
    // Arrange
    let mut engine = AutomateEngine::new();
    engine
        .register_rule(AutomationRule::new("on-start", Trigger::Startup).unwrap())
        .unwrap();

    // Act
    let executed = engine.trigger_event(&Trigger::PeriodicIntervalSec(60));

    // Assert
    assert!(executed.is_empty());
    assert!(engine.history().is_empty());
}

#[test]
fn equal_priority_rules_both_execute() {
    // Arrange
    let mut engine = AutomateEngine::new();
    engine
        .register_rule(AutomationRule::new("r1", Trigger::Startup).unwrap())
        .unwrap();
    engine
        .register_rule(AutomationRule::new("r2", Trigger::Startup).unwrap())
        .unwrap();

    // Act
    let executed = engine.trigger_event(&Trigger::Startup);

    // Assert
    assert_eq!(executed.len(), 2);
    assert!(executed.contains(&"r1".to_string()));
    assert!(executed.contains(&"r2".to_string()));
}

#[test]
fn history_records_rule_name_and_action_count() {
    // Arrange
    let mut engine = AutomateEngine::new();
    let mut rule = AutomationRule::new("notify-me", Trigger::CustomEvent("login".into())).unwrap();
    rule.add_action(Action::DesktopNotification {
        title: "Hi".into(),
        body: "Welcome".into(),
    });
    rule.add_action(Action::SetEnvironment {
        key: "SIGMAOS_GREETING".into(),
        value: "hello".into(),
    });
    engine.register_rule(rule).unwrap();

    // Act
    engine.trigger_event(&Trigger::CustomEvent("login".into()));

    // Assert
    assert_eq!(engine.history().len(), 1);
    assert!(engine.history()[0].contains("notify-me"));
    assert!(engine.history()[0].contains('2'));
}

#[test]
fn save_and_load_roundtrip_preserves_rules() {
    // Arrange
    let mut engine = AutomateEngine::new();
    let mut rule = AutomationRule::new("persisted", Trigger::FileModified("/tmp/x".into()))
        .unwrap()
        .with_priority(42)
        .unwrap();
    rule.add_action(Action::RunCommand {
        command: "notify-send".into(),
        args: vec!["done".into()],
    });
    engine.register_rule(rule).unwrap();
    let path = tmp_path("engine.json");

    // Act
    engine.save_to(&path).unwrap();
    let loaded = AutomateEngine::load_from(&path).unwrap();

    // Assert
    assert_eq!(loaded.rules().count(), 1);
    let r = loaded.rules().next().unwrap();
    assert_eq!(r.name, "persisted");
    assert_eq!(r.priority, 42);
    assert_eq!(r.actions.len(), 1);
}

#[test]
fn load_from_missing_file_is_io_error() {
    // Arrange
    let path = tmp_path("does-not-exist.json");
    let _ = std::fs::remove_file(&path);

    // Act
    let err = AutomateEngine::load_from(&path).unwrap_err();

    // Assert
    assert!(matches!(err, AutomateError::Io(_)));
}

#[test]
fn load_from_corrupt_json_is_io_error() {
    // Arrange
    let path = tmp_path("corrupt.json");
    std::fs::write(&path, "{not json").unwrap();

    // Act
    let err = AutomateEngine::load_from(&path).unwrap_err();

    // Assert
    assert!(matches!(err, AutomateError::Io(_)));
}

#[test]
fn rule_name_is_trimmed() {
    // Arrange & Act
    let rule = AutomationRule::new("  spaced-name  ", Trigger::Startup).unwrap();

    // Assert
    assert_eq!(rule.name, "spaced-name");
}

#[test]
fn negative_priority_boundary_is_accepted() {
    // Arrange & Act
    let rule = AutomationRule::new("low", Trigger::Startup)
        .unwrap()
        .with_priority(-100)
        .unwrap();

    // Assert
    assert_eq!(rule.priority, -100);
}
