//! Reads the XML that describes a task.

use roxmltree::{Document, Node};
use rsvc_core::{
    model::{TaskDefinition, Trigger, TriggerKind},
    source::{Problem, SourceError},
};

/// `resolve` replaces the texts that are only a reference to a library, such as `$(@%SystemRoot%\\a.dll,-1)`.
pub fn parse(xml: &str, resolve: impl Fn(&str) -> String) -> Result<TaskDefinition, SourceError> {
    let document = Document::parse(xml).map_err(|error| {
        SourceError::Failed(Problem {
            code: 13, // "the data is invalid"
            message: format!("The definition cannot be understood: {error}").into(),
        })
    })?;
    let task = document.root_element();
    let information = child(task, "RegistrationInfo");
    let text = |name| information.and_then(|node| child_text(node, name)).map_or_else(String::new, &resolve);
    let settings = child(task, "Settings");
    let mut triggers: Vec<Trigger> = child(task, "Triggers")
        .into_iter()
        .flat_map(|node| node.children().filter(Node::is_element))
        .map(|node| Trigger { kind: kind(node), enabled: child_text(node, "Enabled") != Some("false") })
        .collect();
    // Windows runs these tasks during its maintenance, usually at night: a start that is not among the triggers.
    if settings.and_then(|node| child(node, "MaintenanceSettings")).is_some() {
        triggers.push(Trigger { kind: TriggerKind::Maintenance, enabled: true });
    }
    Ok(TaskDefinition {
        description: text("Description"),
        author: text("Author"),
        hidden: settings.and_then(|node| child_text(node, "Hidden")) == Some("true"),
        triggers,
    })
}

fn kind(trigger: Node) -> TriggerKind {
    match trigger.tag_name().name() {
        "TimeTrigger" => TriggerKind::Once,
        "CalendarTrigger" => {
            let has = |name| child(trigger, name).is_some();
            if has("ScheduleByDay") {
                TriggerKind::Daily
            } else if has("ScheduleByWeek") {
                TriggerKind::Weekly
            } else {
                TriggerKind::Monthly
            }
        }
        "LogonTrigger" => TriggerKind::SignIn,
        "BootTrigger" => TriggerKind::Startup,
        "IdleTrigger" => TriggerKind::Idle,
        "EventTrigger" => TriggerKind::Event,
        "SessionStateChangeTrigger" => TriggerKind::Session,
        "RegistrationTrigger" => TriggerKind::Registration,
        _ => TriggerKind::Other,
    }
}

fn child<'a, 'b>(node: Node<'a, 'b>, name: &str) -> Option<Node<'a, 'b>> {
    node.children().find(|child| child.is_element() && child.tag_name().name() == name)
}

fn child_text<'a>(node: Node<'a, '_>, name: &str) -> Option<&'a str> {
    child(node, name)?.text().map(str::trim)
}

#[cfg(test)]
mod tests {
    use super::*;

    const XML: &str = r#"<?xml version="1.0" encoding="UTF-16"?>
<Task version="1.4" xmlns="http://schemas.microsoft.com/windows/2004/02/mit/task">
  <RegistrationInfo><Author>Contoso</Author><Description>$(@a.dll,-1)</Description></RegistrationInfo>
  <Triggers>
    <LogonTrigger><Enabled>true</Enabled></LogonTrigger>
    <CalendarTrigger><StartBoundary>2026-01-01T02:00:00</StartBoundary>
      <ScheduleByWeek><WeeksInterval>1</WeeksInterval></ScheduleByWeek></CalendarTrigger>
    <TimeTrigger><Enabled>false</Enabled></TimeTrigger>
    <WnfStateChangeTrigger/>
  </Triggers>
  <Settings><Hidden>true</Hidden><MaintenanceSettings><Period>P1D</Period></MaintenanceSettings></Settings>
</Task>"#;

    #[test]
    fn a_complete_definition() {
        let task = parse(XML, |text| text.replace("$(@a.dll,-1)", "Resolved")).unwrap();
        assert_eq!((task.author.as_str(), task.description.as_str()), ("Contoso", "Resolved"));
        assert!(task.hidden);
        let triggers: Vec<_> = task.triggers.iter().map(|trigger| (trigger.kind, trigger.enabled)).collect();
        assert_eq!(
            triggers,
            [
                (TriggerKind::SignIn, true),
                (TriggerKind::Weekly, true),
                (TriggerKind::Once, false),
                (TriggerKind::Other, true),
                (TriggerKind::Maintenance, true),
            ]
        );
    }

    #[test]
    fn an_almost_empty_definition() {
        let task = parse("<Task><Actions/></Task>", str::to_owned).unwrap();
        assert!(!task.hidden && task.triggers.is_empty() && task.description.is_empty());
    }

    #[test]
    fn a_broken_definition_is_an_error() {
        assert!(matches!(parse("<Task>", str::to_owned), Err(SourceError::Failed(_))));
    }
}
