//! New versions of the app: what a release says about itself, and when it is accepted. The app follows these rules to
//! decide what to offer, and the program with administrator rights follows them again before installing.

use crate::{
    protocol::{receive, send},
    source::Problem,
};
use serde::{Deserialize, Serialize};
use std::{
    fmt,
    io::{self, Read, Write},
    str::FromStr,
};

/// Three numbers, such as 0.1.0.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub struct Version([u16; 3]);

impl FromStr for Version {
    type Err = &'static str;

    /// Only the usual form: one version must not have two names.
    fn from_str(text: &str) -> Result<Self, Self::Err> {
        const WRONG: &str = "not a version";
        let mut numbers = [0; 3];
        let mut parts = text.split('.');
        for number in &mut numbers {
            *number = parts.next().and_then(|part| part.parse().ok()).ok_or(WRONG)?;
        }
        let version = Self(numbers);
        if parts.next().is_none() && version.to_string() == text { Ok(version) } else { Err(WRONG) }
    }
}

impl TryFrom<String> for Version {
    type Error = &'static str;

    fn try_from(text: String) -> Result<Self, Self::Error> {
        text.parse()
    }
}

impl From<Version> for String {
    fn from(version: Version) -> Self {
        version.to_string()
    }
}

impl fmt::Display for Version {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let [major, minor, patch] = self.0;
        write!(f, "{major}.{minor}.{patch}")
    }
}

/// What only Windows can do here. The tests have an invented one.
pub trait Seal {
    /// Whether the signature of this text was made with the key of the project.
    fn is_ours(&self, text: &[u8], signature: &[u8]) -> bool;
    fn sha256(&self, bytes: &[u8]) -> Option<[u8; 32]>;
}

const APP: &str = "RustyWinAdmin";
/// The text that describes a release is shorter than this.
pub const MAX_TEXT: usize = 4 * 1024;
/// Two numbers of 256 bits.
pub const SIGNATURE_LENGTH: usize = 64;
/// More than ten times the present size. A larger file is refused before reading it.
pub const MAX_SETUP: usize = 100 * 1024 * 1024;

/// The signed text published with each release. What it does not know is ignored, so that a later version can say more.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
pub struct Release {
    /// The same key could one day sign something else.
    app: String,
    pub version: Version,
    pub size: usize,
    sha256: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Refusal {
    /// The signature is not of this project, or the text was changed.
    NotOurs,
    /// Signed, but it makes no sense.
    Unreadable,
    /// This version is the installed one, or comes before it.
    NotNewer(Version),
    /// The file is not the one that the signed text describes.
    Damaged,
}

impl fmt::Display for Refusal {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NotOurs => f.write_str("the signature is not the one of RustyWinAdmin"),
            Self::Unreadable => f.write_str("the description of the new version makes no sense"),
            Self::NotNewer(version) => write!(f, "version {version} is not newer than the installed one"),
            Self::Damaged => f.write_str("the downloaded file is damaged or was changed"),
        }
    }
}

impl Release {
    /// The signature comes first: nothing else is read of a text that is not ours.
    pub fn read(
        seal: &impl Seal,
        text: &[u8],
        signature: &[u8],
        installed: Version,
    ) -> Result<Self, Refusal> {
        if text.len() > MAX_TEXT || signature.len() != SIGNATURE_LENGTH || !seal.is_ours(text, signature) {
            return Err(Refusal::NotOurs);
        }
        let release: Self = serde_json::from_slice(text).map_err(|_| Refusal::Unreadable)?;
        if release.app != APP || release.size == 0 || release.size > MAX_SETUP {
            return Err(Refusal::Unreadable);
        }
        if release.version <= installed {
            return Err(Refusal::NotNewer(release.version));
        }
        Ok(release)
    }

    pub fn check(&self, seal: &impl Seal, setup: &[u8]) -> Result<(), Refusal> {
        let is_it =
            setup.len() == self.size && seal.sha256(setup).is_some_and(|hash| hex(&hash) == self.sha256);
        if is_it { Ok(()) } else { Err(Refusal::Damaged) }
    }

    /// Where the installer is, after the address of the releases.
    pub fn setup_address(&self) -> String {
        format!("download/v{0}/{APP}-{0}-setup.exe", self.version)
    }
}

pub fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

/// `None`: it is not made of pairs of digits.
pub fn from_hex(text: &str) -> Option<Vec<u8>> {
    if !text.bytes().all(|digit| digit.is_ascii_hexdigit()) || !text.len().is_multiple_of(2) {
        return None;
    }
    (0..text.len()).step_by(2).map(|at| u8::from_str_radix(&text[at..at + 2], 16).ok()).collect()
}

/// A release as it was published. Its parts are checked again wherever they arrive.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Package {
    pub text: Vec<u8>,
    pub signature: Vec<u8>,
    pub setup: Vec<u8>,
}

/// The first message to the program with administrator rights. The installer follows, after `Reply::Continue`.
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Offer {
    text: String,
    signature: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Reply {
    /// The release is good: now the installer.
    Continue,
    Installed,
    Refused(Refusal),
    /// Another user has the app open, or a change is being made.
    InUse,
    /// The programs of before are in their place.
    Failed(Problem),
}

/// What installs, on the side with administrator rights.
pub trait Installer {
    fn is_in_use(&mut self) -> bool;
    /// If it fails it puts back what was there.
    fn install(&mut self, setup: &[u8]) -> Result<(), Problem>;
}

/// For the app.
pub fn offer(stream: &mut (impl Read + Write), package: &Package) -> io::Result<Reply> {
    let text = String::from_utf8(package.text.clone()).map_err(io::Error::other)?;
    send(stream, &Offer { text, signature: hex(&package.signature) })?;
    match receive(stream)? {
        Reply::Continue => {
            stream.write_all(&package.setup)?;
            stream.flush()?;
            receive(stream)
        }
        reply => Ok(reply),
    }
}

/// For the program with administrator rights. The installer is checked in memory, where nobody can change it any more.
pub fn accept(
    stream: &mut (impl Read + Write),
    seal: &impl Seal,
    installed: Version,
    installer: &mut impl Installer,
) -> io::Result<Reply> {
    let offer: Offer = receive(stream)?;
    let signature = from_hex(&offer.signature).unwrap_or_default();
    let reply = match Release::read(seal, offer.text.as_bytes(), &signature, installed) {
        Err(refusal) => Reply::Refused(refusal),
        Ok(_) if installer.is_in_use() => Reply::InUse,
        Ok(release) => {
            send(stream, &Reply::Continue)?;
            let mut setup = vec![0; release.size];
            stream.read_exact(&mut setup)?;
            match release.check(seal, &setup) {
                Err(refusal) => Reply::Refused(refusal),
                Ok(()) => installer.install(&setup).map_or_else(Reply::Failed, |()| Reply::Installed),
            }
        }
    };
    // The app may have been closed in the meantime: what was done stays done.
    let _ = send(stream, &reply);
    Ok(reply)
}

/// Invented signatures, for the tests of every crate.
#[doc(hidden)]
pub mod invented {
    use super::{Package, SIGNATURE_LENGTH, Seal, hex};

    /// It signs with a number instead of a key.
    pub struct InventedSeal(pub u8);

    impl InventedSeal {
        pub fn sign(&self, text: &[u8]) -> Vec<u8> {
            let hash = self.sha256(text).unwrap();
            hash.iter().map(|byte| byte ^ self.0).chain(hash).collect()
        }

        pub fn text(&self, version: &str, setup: &[u8]) -> Vec<u8> {
            let hash = hex(&self.sha256(setup).unwrap());
            format!(
                r#"{{"app":"RustyWinAdmin","version":"{version}","size":{},"sha256":"{hash}"}}"#,
                setup.len()
            )
            .into_bytes()
        }

        pub fn package(&self, version: &str, setup: &[u8]) -> Package {
            let text = self.text(version, setup);
            Package { signature: self.sign(&text), text, setup: setup.to_vec() }
        }
    }

    impl Seal for InventedSeal {
        fn is_ours(&self, text: &[u8], signature: &[u8]) -> bool {
            signature.len() == SIGNATURE_LENGTH && signature == self.sign(text)
        }

        /// Not the real one: it only has to change with every byte.
        fn sha256(&self, bytes: &[u8]) -> Option<[u8; 32]> {
            let mut hash = [0; 32];
            let mut state = 0xcbf2_9ce4_8422_2325_u64;
            for (ix, byte) in bytes.iter().copied().chain(0..32).enumerate() {
                state = (state ^ u64::from(byte)).wrapping_mul(0x0100_0000_01b3);
                hash[ix % 32] = (state >> 32) as u8;
            }
            Some(hash)
        }
    }
}

#[cfg(test)]
#[path = "update_tests.rs"]
mod tests;
