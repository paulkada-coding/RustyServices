//! Understands a question about events, in XML, well enough to know which logs it is about. The conditions are left to Windows.

use roxmltree::{Document, Node};

/// Whether it has the form that a task needs. Windows can still refuse it.
pub fn is_question(text: &str) -> bool {
    logs(text).is_some()
}

/// The logs whose events it finds, each once. `None`: it is not a question, or it is about a file, which never changes.
pub(crate) fn logs(text: &str) -> Option<Vec<String>> {
    let document = Document::parse(text).ok()?;
    let list = document.root_element();
    if !is(list, "QueryList") {
        return None;
    }
    let mut logs: Vec<String> = Vec::new();
    for query in list.children().filter(Node::is_element) {
        if !is(query, "Query") {
            return None;
        }
        for part in query.children().filter(Node::is_element) {
            let is_select = is(part, "Select");
            if !is_select && !is(part, "Suppress") {
                return None;
            }
            let log = part.attribute("Path").or(query.attribute("Path"))?.trim();
            // Windows does not accept these in the name of a log: it is a file, or a place on another PC.
            if log.is_empty() || log.contains([':', '\\', '<', '>', '&', '"', '|', '?', '*']) {
                return None;
            }
            // What is only taken away starts nothing.
            if is_select && !logs.iter().any(|other| other.eq_ignore_ascii_case(log)) {
                logs.push(log.into());
            }
        }
    }
    (!logs.is_empty()).then_some(logs)
}

fn is(node: Node, name: &str) -> bool {
    node.tag_name().name() == name && node.tag_name().namespace().is_none()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_logs_of_a_question() {
        let found = logs(
            r#"
            <!-- of others -->
            <QueryList>
              <Query Id="0" Path="System">
                <Select>*[System[(EventID=1)]]</Select>
                <Select Path="Application">*</Select>
                <Suppress Path="Security">*</Suppress>
              </Query>
              <Query Id="1"><Select Path="SYSTEM">*</Select><Select Path=" A-B/Admin ">*</Select></Query>
            </QueryList>"#,
        );
        assert_eq!(found.unwrap(), ["System", "Application", "A-B/Admin"]);
    }

    #[test]
    fn what_is_not_a_question() {
        let one =
            |path: &str| format!("<QueryList><Query><Select Path='{path}'>*</Select></Query></QueryList>");
        assert!(is_question(&one("System")));
        for path in ["", r"C:\a.evtx", "file://C:/a.evtx", r"\\server\share\a.evtx", "Sys*"] {
            assert!(!is_question(&one(path)), "{path}");
        }
        for text in [
            "",
            "*",
            "*[System[EventID=1]]",
            "<QueryList>",
            "<QueryList/>",
            "<QueryList><Query Path='System'/></QueryList>",
            "<QueryList><Query Path='System'><Suppress>*</Suppress></Query></QueryList>",
            "<QueryList><Query><Select>*</Select></Query></QueryList>",
            "<QueryList><Other/></QueryList>",
            "<QueryList><Query Path='System'><Select>*</Select><Other/></Query></QueryList>",
            "<Other><Query Path='System'><Select>*</Select></Query></Other>",
            "<!DOCTYPE a [<!ENTITY b 'c'>]><QueryList><Query Path='System'><Select>*</Select></Query></QueryList>",
        ] {
            assert!(!is_question(text), "{text}");
        }
    }
}
