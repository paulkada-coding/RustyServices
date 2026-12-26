//! The text of an event. It comes from other programs: what makes no sense is left out, never guessed.

use roxmltree::{Document, Node};
use rsvc_core::{events::Event, time::LocalTime};

/// `None` if it is not an event with a number and a time.
pub fn event(text: &str, in_local_time: impl Fn(LocalTime) -> LocalTime) -> Option<Event> {
    let document = Document::parse(text).ok()?;
    let root = document.root_element();
    let system = child(root, "System")?;
    let (utc, millis) = time(child(system, "TimeCreated")?.attribute("SystemTime")?)?;
    let data = child(root, "EventData");
    let values =
        data.into_iter().flat_map(|data| data.children()).filter(|node| node.has_tag_name_like("Data"));
    let values = values.map(|node| (node.attribute("Name").unwrap_or_default().into(), content(node)));
    Some(Event {
        id: content(child(system, "EventID")?).trim().parse().ok()?,
        millis,
        time: in_local_time(utc),
        values: values.collect(),
        binary: data.and_then(|data| child(data, "Binary")).and_then(|node| binary(&content(node))),
        sentence: None,
    })
}

trait Named {
    fn has_tag_name_like(&self, name: &str) -> bool;
}

impl Named for Node<'_, '_> {
    /// Whatever its namespace is.
    fn has_tag_name_like(&self, name: &str) -> bool {
        self.is_element() && self.tag_name().name() == name
    }
}

fn child<'a, 'b>(node: Node<'a, 'b>, name: &str) -> Option<Node<'a, 'b>> {
    node.children().find(|child| child.has_tag_name_like(name))
}

fn content(node: Node) -> String {
    node.text().unwrap_or_default().into()
}

/// `2026-12-26T11:38:28.1234567Z`: always in UTC. Also as milliseconds from 1970.
fn time(text: &str) -> Option<(LocalTime, i64)> {
    let (time, zone) = LocalTime::parse(text)?;
    let seconds: i64 = text.trim().get(17..19)?.parse().ok().filter(|seconds| (0..=60).contains(seconds))?;
    let fraction = text.trim().get(19..).and_then(|rest| rest.strip_prefix('.')).unwrap_or_default();
    let fraction = fraction.chars().map_while(|c| c.to_digit(10)).chain([0, 0, 0]).take(3);
    let millis = fraction.fold(0, |sum, digit| sum * 10 + i64::from(digit));
    (zone == Some(0)).then(|| (time, (time.minutes_from_1970() * 60 + seconds) * 1000 + millis))
}

/// The opposite of [`time`], from the seconds.
pub fn written(seconds: i64) -> String {
    const FROM_1601_TO_1970: i64 = 11_644_473_600;
    let time = u64::try_from((seconds + FROM_1601_TO_1970) * 10_000_000).ok();
    let time = time.and_then(LocalTime::from_file_time);
    // Before 2000 there is no event to look for.
    let Some(LocalTime { year, month, day, hour, minute }) = time else {
        return "2000-01-01T00:00:00Z".into();
    };
    format!("{year:04}-{month:02}-{day:02}T{hour:02}:{minute:02}:{:02}Z", seconds.rem_euclid(60))
}

/// The service manager writes a name here, as UTF-16 in hexadecimal. Others write anything: it is not a text, and does not count.
fn binary(text: &str) -> Option<String> {
    let digits: Vec<u32> = text.trim().chars().map(|c| c.to_digit(16)).collect::<Option<_>>()?;
    if !digits.len().is_multiple_of(4) {
        return None;
    }
    let letters = digits.chunks(4).map(|d| (d[2] << 12 | d[3] << 8 | d[0] << 4 | d[1]) as u16);
    let text = String::from_utf16(&letters.collect::<Vec<_>>()).ok()?;
    let text = text.trim_end_matches('\0');
    (!text.is_empty() && !text.chars().any(char::is_control)).then(|| text.into())
}

#[cfg(test)]
mod tests {
    use super::*;

    const SPACE: &str = "http://schemas.microsoft.com/win/2004/08/events/event";

    fn written_event(system: &str, data: &str) -> String {
        format!("<Event xmlns='{SPACE}'><System>{system}</System>{data}</Event>")
    }

    fn parse(system: &str, data: &str) -> Option<Event> {
        event(&written_event(system, data), |utc| utc.plus_minutes(60))
    }

    const SYSTEM: &str = "<Provider Name='Service Control Manager'/><EventID Qualifiers='49152'>7034</EventID>\
        <Level>2</Level><TimeCreated SystemTime='2026-12-26T11:38:28.1234567Z'/>";

    #[test]
    fn an_event_as_windows_writes_it() {
        let data = "<EventData><Data Name='param1'>Example &amp; Co</Data><Data Name='param2'>2</Data><Data/>\
            <Binary>4500780041000000</Binary></EventData>";
        let event = parse(SYSTEM, data).unwrap();
        assert_eq!((event.id, event.millis), (7034, 1_798_285_108_123));
        assert_eq!(event.time.to_string(), "2026-12-26 12:38");
        assert_eq!(event.values[0], ("param1".into(), "Example & Co".into()));
        assert_eq!((event.values.len(), &*event.values[2].1), (3, ""));
        assert_eq!(event.binary.as_deref(), Some("ExA"));
    }

    #[test]
    fn events_with_little_or_nothing_inside() {
        let event = parse(SYSTEM, "").unwrap();
        assert_eq!((event.values, event.binary), (Vec::new(), None));
        assert!(parse(&SYSTEM.replace("7034", "many"), "").is_none());
        assert!(parse(&SYSTEM.replace("2026-12-26T11:38:28.1234567Z", "yesterday"), "").is_none());
        assert!(parse("<EventID>1</EventID>", "").is_none());
        for broken in ["", "<Event>", "<Event/>", "<!DOCTYPE a [<!ENTITY b 'c'>]><Event>&b;</Event>"] {
            assert!(super::event(broken, |utc| utc).is_none(), "{broken}");
        }
    }

    #[test]
    fn what_is_not_a_name_is_not_a_text() {
        assert_eq!(binary("4c003100"), Some("L1".into()));
        for other in ["", "0000", "4c", "zz00", "02000000", "00d8", "4c000000 "] {
            assert_eq!(binary(other).as_deref(), (other == "4c000000 ").then_some("L"), "{other}");
        }
    }

    #[test]
    fn times_go_and_come_back() {
        for text in ["2026-12-26T11:38:28Z", "2024-02-29T23:59:59Z", "2000-01-01T00:00:00Z"] {
            assert_eq!(written(time(text).unwrap().1 / 1000), text);
        }
        let millis = |fraction: &str| time(&format!("1970-01-01T00:00:01{fraction}Z")).unwrap().1;
        assert_eq!([".5", ".0419999", "."].map(millis), [1500, 1041, 1000]);
        assert_eq!(written(i64::from(i32::MIN)), "2000-01-01T00:00:00Z");
        for wrong in ["2026-12-26T11:38:28+01:00", "2026-12-26T11:38", "2026-12-26T11:38:xxZ", ""] {
            assert_eq!(time(wrong), None, "{wrong}");
        }
    }
}
