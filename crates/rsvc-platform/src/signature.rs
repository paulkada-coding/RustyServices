//! Who signed a file. It never uses the network: certificates that are not on the PC are not looked for.

use rsvc_core::model::Origin;
use std::{ffi::c_void, fs::File, os::windows::io::AsRawHandle, path::Path};
use windows::{
    Win32::{
        Foundation::{HANDLE, HWND, INVALID_HANDLE_VALUE, WIN32_ERROR},
        Security::{
            Cryptography::{Catalog::*, *},
            WinTrust::*,
        },
    },
    core::{Error, HSTRING, PCWSTR, w},
};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Signer {
    /// The organization that Windows found in the certificate.
    pub name: String,
    /// The certificate comes from Microsoft's own root, not from a public authority.
    pub microsoft_root: bool,
    /// What the certificate can be used for.
    pub usages: Vec<String>,
}

/// Signs the parts of Windows.
const WINDOWS_COMPONENT: &str = "1.3.6.1.4.1.311.10.3.6";
/// Drivers and services made by others, which Microsoft tested and signed.
const HARDWARE: &str = "1.3.6.1.4.1.311.10.3.5";

impl Signer {
    /// `protected`: the file is where only administrators can write.
    pub fn origin(&self, protected: bool) -> Origin {
        let used_for = |usage: &str| {
            self.usages.iter().any(|other| other == usage || other.starts_with(&format!("{usage}.")))
        };
        if !self.microsoft_root {
            Origin::ThirdParty(self.name.as_str().into())
        } else if used_for(HARDWARE) {
            Origin::ThirdParty("Hardware maker, certified by Microsoft".into())
        } else if used_for(WINDOWS_COMPONENT) && protected {
            Origin::Windows
        } else if self.name == "Microsoft Corporation" {
            Origin::Microsoft
        } else {
            Origin::ThirdParty(self.name.as_str().into())
        }
    }
}

/// Checks files one after the other.
pub struct Verifier {
    catalogs: isize,
}

impl Drop for Verifier {
    fn drop(&mut self) {
        // SAFETY: opened in `new`, and nobody else closes it.
        let _ = unsafe { CryptCATAdminReleaseContext(self.catalogs, 0) };
    }
}

impl Verifier {
    pub fn new() -> Result<Self, Error> {
        let mut catalogs = 0;
        // SAFETY: the result is written in a local variable.
        unsafe { CryptCATAdminAcquireContext2(&mut catalogs, None, w!("SHA256"), None, None)? };
        Ok(Self { catalogs })
    }

    /// `None`: there is no signature, or it is not valid.
    pub fn signer(&self, path: &Path) -> Result<Option<Signer>, Error> {
        let file = File::open(path).map_err(|error| {
            Error::from_hresult(WIN32_ERROR(error.raw_os_error().unwrap_or(0) as u32).to_hresult())
        })?;
        let handle = HANDLE(file.as_raw_handle());
        let path = HSTRING::from(path);
        let mut info = WINTRUST_FILE_INFO {
            cbStruct: size_of::<WINTRUST_FILE_INFO>() as u32,
            pcwszFilePath: PCWSTR(path.as_ptr()),
            hFile: handle,
            ..Default::default()
        };
        let choice = WINTRUST_DATA_0 { pFile: &mut info };
        // SAFETY: `info` and what it points to live until the end of the call.
        if let Some(signer) = unsafe { verify(WTD_CHOICE_FILE, choice) } {
            return Ok(Some(signer));
        }
        self.signer_in_catalogs(handle, &path)
    }

    /// Most files of Windows are not signed one by one: their fingerprints are in signed lists.
    fn signer_in_catalogs(&self, file: HANDLE, path: &HSTRING) -> Result<Option<Signer>, Error> {
        let mut hash = [0u8; 64];
        let mut size = hash.len() as u32;
        // SAFETY: the buffer has the declared size.
        unsafe {
            CryptCATAdminCalcHashFromFileHandle2(
                self.catalogs,
                file,
                &mut size,
                Some(hash.as_mut_ptr()),
                None,
            )?
        };
        let hash = &mut hash[..size as usize];
        let tag: String = hash.iter().map(|byte| format!("{byte:02X}")).collect();
        let tag = HSTRING::from(tag);
        let mut catalog = 0;
        loop {
            let mut previous = catalog;
            // SAFETY: the call releases `previous`, which is not used again.
            catalog =
                unsafe { CryptCATAdminEnumCatalogFromHash(self.catalogs, hash, None, Some(&mut previous)) };
            if catalog == 0 {
                return Ok(None);
            }
            let mut place = CATALOG_INFO { cbStruct: size_of::<CATALOG_INFO>() as u32, ..Default::default() };
            // SAFETY: the catalog is open, and all that `info` points to lives until the end of the call.
            let signer = unsafe {
                CryptCATCatalogInfoFromContext(catalog, &mut place, 0).ok().and_then(|()| {
                    let mut info = WINTRUST_CATALOG_INFO {
                        cbStruct: size_of::<WINTRUST_CATALOG_INFO>() as u32,
                        pcwszCatalogFilePath: PCWSTR(place.wszCatalogFile.as_ptr()),
                        pcwszMemberTag: PCWSTR(tag.as_ptr()),
                        pcwszMemberFilePath: PCWSTR(path.as_ptr()),
                        hMemberFile: file,
                        pbCalculatedFileHash: hash.as_mut_ptr(),
                        cbCalculatedFileHash: size,
                        hCatAdmin: self.catalogs,
                        ..Default::default()
                    };
                    verify(WTD_CHOICE_CATALOG, WINTRUST_DATA_0 { pCatalog: &mut info })
                })
            };
            if signer.is_some() {
                // SAFETY: the catalog is open and not used again.
                let _ = unsafe { CryptCATAdminReleaseCatalogContext(self.catalogs, catalog, 0) };
                return Ok(signer);
            }
        }
    }
}

/// # Safety
/// `subject` must hold the pointer that `choice` announces, valid until the end of the call.
unsafe fn verify(choice: WINTRUST_DATA_UNION_CHOICE, subject: WINTRUST_DATA_0) -> Option<Signer> {
    let mut data = WINTRUST_DATA {
        cbStruct: size_of::<WINTRUST_DATA>() as u32,
        dwUIChoice: WTD_UI_NONE,
        fdwRevocationChecks: WTD_REVOKE_NONE,
        dwUnionChoice: choice,
        Anonymous: subject,
        dwStateAction: WTD_STATEACTION_VERIFY,
        dwProvFlags: WTD_CACHE_ONLY_URL_RETRIEVAL | WTD_REVOCATION_CHECK_NONE,
        ..Default::default()
    };
    let mut action = WINTRUST_ACTION_GENERIC_VERIFY_V2;
    let window = HWND(INVALID_HANDLE_VALUE.0); // no window: nobody can be asked anything
    // SAFETY: the caller guarantees the subject. The state is closed after its last use.
    unsafe {
        let result = WinVerifyTrust(window, &mut action, (&raw mut data).cast());
        let signer = if result == 0 { read_signer(data.hWVTStateData) } else { None };
        data.dwStateAction = WTD_STATEACTION_CLOSE;
        WinVerifyTrust(window, &mut action, (&raw mut data).cast());
        signer
    }
}

/// # Safety
/// `state` must be the state of a verification that has not been closed.
unsafe fn read_signer(state: HANDLE) -> Option<Signer> {
    // SAFETY: each pointer comes from the state and is checked before its use.
    unsafe {
        let provider = WTHelperProvDataFromStateData(state);
        if provider.is_null() {
            return None;
        }
        let signer = WTHelperGetProvSignerFromChain(provider, 0, false, 0).as_ref()?;
        let certificate = WTHelperGetProvCertFromChain((&raw const *signer).cast_mut(), 0).as_ref()?.pCert;
        if certificate.is_null() || signer.pChainContext.is_null() {
            return None;
        }
        let organization = szOID_ORGANIZATION_NAME.0.cast::<c_void>();
        let name = name(certificate, CERT_NAME_ATTR_TYPE, Some(organization))
            .or_else(|| name(certificate, CERT_NAME_SIMPLE_DISPLAY_TYPE, None))?;
        Some(Signer {
            name,
            microsoft_root: is_microsoft_root(signer.pChainContext),
            usages: usages(certificate),
        })
    }
}

/// # Safety
/// `certificate` must be valid, and `detail` what `kind` requires.
unsafe fn name(certificate: *const CERT_CONTEXT, kind: u32, detail: Option<*const c_void>) -> Option<String> {
    let mut buffer = [0u16; 256];
    // SAFETY: guaranteed by the caller.
    let length = unsafe { CertGetNameStringW(certificate, kind, 0, detail, Some(&mut buffer)) };
    let name = String::from_utf16_lossy(&buffer[..(length as usize).saturating_sub(1)]);
    Some(name.trim().to_owned()).filter(|name| !name.is_empty())
}

/// # Safety
/// `chain` must be valid.
unsafe fn is_microsoft_root(chain: *const CERT_CHAIN_CONTEXT) -> bool {
    let flags = [CERT_CHAIN_POLICY_FLAGS(0), MICROSOFT_ROOT_CERT_CHAIN_POLICY_CHECK_APPLICATION_ROOT_FLAG];
    flags.into_iter().any(|flags| {
        let options = CERT_CHAIN_POLICY_PARA {
            cbSize: size_of::<CERT_CHAIN_POLICY_PARA>() as u32,
            dwFlags: flags,
            ..Default::default()
        };
        let mut status = CERT_CHAIN_POLICY_STATUS {
            cbSize: size_of::<CERT_CHAIN_POLICY_STATUS>() as u32,
            ..Default::default()
        };
        // SAFETY: guaranteed by the caller; the structures are local.
        let checked = unsafe {
            CertVerifyCertificateChainPolicy(CERT_CHAIN_POLICY_MICROSOFT_ROOT, chain, &options, &mut status)
        };
        checked.as_bool() && status.dwError == 0
    })
}

/// # Safety
/// `certificate` must be valid.
unsafe fn usages(certificate: *const CERT_CONTEXT) -> Vec<String> {
    let mut buffer = [0u64; 512];
    let mut size = size_of_val(&buffer) as u32;
    let usage = buffer.as_mut_ptr().cast::<CTL_USAGE>();
    // SAFETY: the buffer is large enough for the structure, and its size is declared. The texts are inside it.
    unsafe {
        let flags = CERT_FIND_EXT_ONLY_ENHKEY_USAGE_FLAG.0;
        if CertGetEnhancedKeyUsage(certificate, flags, Some(usage), &mut size).is_err() {
            return Vec::new();
        }
        let usage = &*usage;
        if usage.cUsageIdentifier == 0 || usage.rgpszUsageIdentifier.is_null() {
            return Vec::new();
        }
        std::slice::from_raw_parts(usage.rgpszUsageIdentifier, usage.cUsageIdentifier as usize)
            .iter()
            .filter_map(|text| text.to_string().ok())
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn signer(name: &str, microsoft_root: bool, usages: &[&str]) -> Signer {
        Signer {
            name: name.into(),
            microsoft_root,
            usages: usages.iter().map(|&usage| usage.into()).collect(),
        }
    }

    #[test]
    fn only_parts_of_windows_are_windows() {
        let microsoft = "Microsoft Corporation";
        assert_eq!(signer(microsoft, true, &[WINDOWS_COMPONENT]).origin(true), Origin::Windows);
        assert_eq!(signer(microsoft, true, &[WINDOWS_COMPONENT]).origin(false), Origin::Microsoft);
        assert_eq!(signer(microsoft, true, &[]).origin(true), Origin::Microsoft);
        // Anybody can get a certificate with a similar name, or sign with a homemade one.
        let fake = signer(microsoft, false, &[WINDOWS_COMPONENT]).origin(true);
        assert_eq!(fake, Origin::ThirdParty(microsoft.into()));
        for hardware in ["1.3.6.1.4.1.311.10.3.5", "1.3.6.1.4.1.311.10.3.5.1"] {
            let origin = signer(microsoft, true, &[WINDOWS_COMPONENT, hardware]).origin(true);
            assert!(matches!(origin, Origin::ThirdParty(_)), "{origin:?}");
        }
    }

    #[test]
    fn files_of_windows() {
        let verifier = Verifier::new().unwrap();
        let folder = std::env::var("SystemRoot").unwrap();
        for file in [r"System32\svchost.exe", r"System32\schedsvc.dll", r"System32\cmd.exe"] {
            let signer = verifier.signer(&Path::new(&folder).join(file)).unwrap().expect(file);
            assert_eq!(signer.origin(true), Origin::Windows, "{file}: {signer:?}");
        }
    }

    #[test]
    fn files_that_are_not_signed_or_were_changed() {
        let verifier = Verifier::new().unwrap();
        assert_eq!(verifier.signer(&std::env::current_exe().unwrap()).unwrap(), None);
        let missing = verifier.signer(Path::new(r"C:\rsvc-no-such-file.exe")).unwrap_err();
        assert_eq!(crate::error::source_error(missing), rsvc_core::source::SourceError::NotFound);
        // One byte changed in a signed file.
        let folder = std::env::var("SystemRoot").unwrap();
        let mut bytes = std::fs::read(Path::new(&folder).join(r"System32\svchost.exe")).unwrap();
        let middle = bytes.len() / 2;
        bytes[middle] ^= 1;
        let copy = std::env::temp_dir().join(format!("rsvc-changed-{}.exe", std::process::id()));
        std::fs::write(&copy, bytes).unwrap();
        let result = verifier.signer(&copy);
        std::fs::remove_file(&copy).unwrap();
        assert_eq!(result.unwrap(), None);
    }
}
