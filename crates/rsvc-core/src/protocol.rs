//! What the app and the program with administrator rights say to each other. Each message is its length, in 4 bytes,
//! followed by that many bytes of JSON.

use crate::{
    change::{Command, Refusal},
    log_change::{LogCopy, ToRead},
    source::Problem,
};
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use std::io::{self, Read, Write};

/// To be increased whenever a message changes. The two programs are installed together, so there is no need to
/// understand other versions: only to notice them.
pub const VERSION: u32 = 6;

/// Longer messages are refused before reading them.
const MAX_LENGTH: usize = 64 * 1024;

/// The first message in both directions.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Hello {
    pub version: u32,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub enum Order {
    /// The commands of one change, all for the same entry.
    Change { commands: Vec<Command> },
    /// A copy, only for the user of the app, of a log that only administrators can read.
    Read(ToRead),
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Answer {
    /// Executed, and confirmed by reading the state back.
    Done,
    /// The same, and this is the copy that was made.
    Copied(LogCopy),
    /// Nothing was changed.
    Refused(Refusal),
    /// The first `done` commands were executed, the next one was not.
    Failed { done: usize, problem: Problem },
    /// Windows accepted it, but a service is still starting or stopping.
    Unfinished,
}

pub fn send(to: &mut impl Write, message: &impl Serialize) -> io::Result<()> {
    let text = serde_json::to_vec(message)?;
    if text.len() > MAX_LENGTH {
        return Err(io::Error::new(io::ErrorKind::InvalidData, "the message is too long"));
    }
    let mut bytes = (text.len() as u32).to_le_bytes().to_vec();
    bytes.extend(text);
    to.write_all(&bytes)?;
    to.flush()
}

/// `UnexpectedEof` or `BrokenPipe`: the other end is gone. `InvalidData`: it does not speak our language.
pub fn receive<T: DeserializeOwned>(from: &mut impl Read) -> io::Result<T> {
    let mut length = [0; 4];
    from.read_exact(&mut length)?;
    let length = u32::from_le_bytes(length) as usize;
    if length > MAX_LENGTH {
        return Err(io::Error::new(io::ErrorKind::InvalidData, "the message is too long"));
    }
    let mut text = vec![0; length];
    from.read_exact(&mut text)?;
    Ok(serde_json::from_slice(&text)?)
}

/// Says hello and checks the answer. Both ends start with this.
pub fn greet(stream: &mut (impl Read + Write)) -> io::Result<()> {
    send(stream, &Hello { version: VERSION })?;
    match receive::<Hello>(stream)?.version {
        VERSION => Ok(()),
        other => Err(io::Error::new(
            io::ErrorKind::InvalidData,
            format!("the two programs are of different versions ({VERSION} and {other})"),
        )),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::ServiceName;

    fn order() -> Order {
        let name = ServiceName("Società".into());
        Order::Change { commands: vec![Command::StopService { name, dependents: Vec::new() }] }
    }

    fn refused(bytes: &[u8]) -> io::ErrorKind {
        receive::<Order>(&mut &bytes[..]).unwrap_err().kind()
    }

    fn framed(text: &str) -> Vec<u8> {
        [&(text.len() as u32).to_le_bytes(), text.as_bytes()].concat()
    }

    #[test]
    fn messages_arrive_as_they_were_sent() {
        let mut bytes = Vec::new();
        send(&mut bytes, &order()).unwrap();
        send(&mut bytes, &Answer::Refused(Refusal::Essential)).unwrap();
        let mut bytes = &bytes[..];
        assert_eq!(receive::<Order>(&mut bytes).unwrap(), order());
        assert_eq!(receive::<Answer>(&mut bytes).unwrap(), Answer::Refused(Refusal::Essential));
        assert_eq!(receive::<Answer>(&mut bytes).unwrap_err().kind(), io::ErrorKind::UnexpectedEof);
    }

    #[test]
    fn hostile_messages_are_refused() {
        use io::ErrorKind::{InvalidData, UnexpectedEof};
        assert_eq!(refused(&u32::MAX.to_le_bytes()), InvalidData, "without reserving the memory");
        assert_eq!(refused(&[10, 0, 0, 0, b'{']), UnexpectedEof);
        let good = serde_json::to_string(&order()).unwrap();
        assert!(receive::<Order>(&mut &framed(&good)[..]).is_ok());
        for bad in [
            "".into(),
            "null".into(),
            "[".repeat(5000),
            good.replace("StopService", "RunProgram"),
            good.replace("dependents", "command"),
            good.replace("{\"commands\"", "{\"force\":true,\"commands\""),
            good.replace("Change", "Run"),
            r#"{"Read":{"File":"C:\\a.evtx"}}"#.into(),
            format!("{good} {good}"),
        ] {
            assert!(matches!(refused(&framed(&bad)), InvalidData | UnexpectedEof), "{bad:.60}");
        }
        assert!(send(&mut Vec::new(), &"x".repeat(MAX_LENGTH)).is_err());
    }
}
