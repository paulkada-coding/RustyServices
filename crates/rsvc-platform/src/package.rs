//! The packaged apps of the user, such as those of the Store. Only documented functions, which need no privilege.

use crate::error::source_error;
use rsvc_core::{model::Origin, source::SourceError};
use std::path::PathBuf;
use windows::{
    ApplicationModel::{Package, PackageSignatureKind},
    Management::Deployment::PackageManager,
    core::{HSTRING, Result as WindowsResult},
};

pub struct InstalledPackage(Package);

/// Those installed for the user of this process.
pub fn installed() -> Result<Vec<InstalledPackage>, SourceError> {
    // An empty identifier means the present user.
    let found = PackageManager::new().and_then(|all| all.FindPackagesByUserSecurityId(&HSTRING::new()));
    Ok(found.map_err(source_error)?.into_iter().map(InstalledPackage).collect())
}

impl InstalledPackage {
    /// Its name with version and architecture.
    pub fn full_name(&self) -> Result<String, SourceError> {
        text(self.0.Id().and_then(|id| id.FullName()))
    }

    /// Its name and its publisher: the same for every version.
    pub fn family(&self) -> Result<String, SourceError> {
        text(self.0.Id().and_then(|id| id.FamilyName()))
    }

    pub fn folder(&self) -> Result<PathBuf, SourceError> {
        text(self.0.InstalledPath()).map(PathBuf::from)
    }

    /// In the language of the user.
    pub fn display_name(&self) -> Result<String, SourceError> {
        text(self.0.DisplayName())
    }

    /// Windows checked the signature when it installed the package. The name of the publisher is what the package declares.
    pub fn origin(&self) -> Result<Origin, SourceError> {
        Ok(match self.0.SignatureKind().map_err(source_error)? {
            PackageSignatureKind::System => Origin::Windows,
            PackageSignatureKind::None => Origin::Unsigned,
            _ => Origin::ThirdParty(text(self.0.PublisherDisplayName())?.into()),
        })
    }
}

fn text(text: WindowsResult<HSTRING>) -> Result<String, SourceError> {
    text.map(|text| text.to_string_lossy()).map_err(source_error)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// It only reads. Not every Windows has packages, such as some servers, so there may be none.
    #[test]
    fn the_packages_say_who_they_are() {
        for package in installed().unwrap() {
            let (name, family) = (package.full_name().unwrap(), package.family().unwrap());
            let (start, publisher) = family.rsplit_once('_').unwrap();
            assert!(name.starts_with(start) && name.ends_with(publisher), "{name}, {family}");
            assert!(!family.contains('\\'), "it could not be told from what it starts");
        }
    }
}
