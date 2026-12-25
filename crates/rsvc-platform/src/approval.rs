//! What only the user can allow: the windows shown by the program with administrator rights. The programs of the user
//! cannot press their buttons, because Windows keeps them apart from programs with more rights.

use crate::account::{Sid, find_user};
use windows::{
    Win32::{
        Foundation::{
            CloseHandle, ERROR_CANCELLED, ERROR_INVALID_PARAMETER, ERROR_LOGON_FAILURE, HANDLE, NTSTATUS,
            STATUS_OBJECT_NAME_NOT_FOUND, WIN32_ERROR,
        },
        Security::{
            Authentication::Identity::*, Credentials::*, LOGON32_LOGON_SERVICE, LOGON32_PROVIDER_DEFAULT,
            LogonUserW,
        },
        System::Com::CoTaskMemFree,
        UI::WindowsAndMessaging::{
            ASFW_ANY, AllowSetForegroundWindow, IDYES, MB_DEFBUTTON2, MB_ICONWARNING, MB_SETFOREGROUND,
            MB_TOPMOST, MB_YESNO, MessageBoxW,
        },
    },
    core::{Error, HSTRING, PCWSTR, PWSTR},
};

pub const TITLE: &str = "RustyServices";
const LOGON_AS_SERVICE: &str = "SeServiceLogonRight";
/// The longest that Windows accepts.
const MAX_PASSWORD: usize = 256;
/// How many times a wrong password can be corrected.
const ATTEMPTS: usize = 3;

/// For the app, just before a request that opens one of these windows, and when it is in front again while the request is not
/// over: otherwise the window could stay behind the others.
pub fn let_others_come_forward() {
    // SAFETY: no pointers. If the app is not the one in front, there is nothing to allow.
    let _ = unsafe { AllowSetForegroundWindow(ASFW_ANY) };
}

/// A question with "No" as the usual answer. One that is too long becomes several windows, and each needs a yes: Windows cuts
/// what does not fit on the screen without saying it, and whoever wrote the texts could hide something there.
pub fn confirm(question: &str) -> bool {
    let style = MB_YESNO | MB_DEFBUTTON2 | MB_ICONWARNING | MB_SETFOREGROUND | MB_TOPMOST;
    let pages = pages(question);
    pages.iter().enumerate().all(|(ix, page)| {
        let title = if pages.len() == 1 {
            TITLE.to_owned()
        } else {
            format!("{TITLE} - part {} of {}", ix + 1, pages.len())
        };
        let more = if ix + 1 < pages.len() { "\n\nThere is more to read. Go on?" } else { "" };
        // SAFETY: the texts live until the end of the call.
        unsafe {
            MessageBoxW(None, &HSTRING::from(format!("{page}{more}")), &HSTRING::from(title), style) == IDYES
        }
    })
}

/// How much certainly fits on a small screen, also with large text.
const MAX_LINES: usize = 24;
/// The window is wider than this, but not all the letters are equally wide.
const LINE_LENGTH: usize = 50;

/// Divides at the lines, or inside one that is too long by itself. Nothing is left out.
fn pages(question: &str) -> Vec<String> {
    let mut pages = vec![String::new()];
    let mut used = 0;
    for line in question.split('\n') {
        let letters: Vec<char> = line.chars().collect();
        let mut pieces: Vec<&[char]> = letters.chunks(LINE_LENGTH * MAX_LINES).collect();
        if pieces.is_empty() {
            pieces.push(&[]);
        }
        for piece in pieces {
            let height = piece.len().div_ceil(LINE_LENGTH).max(1);
            if used > 0 && used + height > MAX_LINES {
                pages.push(String::new());
                used = 0;
            }
            let page = pages.last_mut().expect("never empty");
            if used > 0 {
                page.push('\n');
            }
            page.extend(piece);
            used += height;
        }
    }
    pages
}

/// Text ending with a zero, wiped when it is not needed any more.
pub struct Secret(Vec<u16>);

impl Secret {
    fn empty(length: usize) -> Self {
        Self(vec![0; length])
    }

    pub fn as_ptr(&self) -> PCWSTR {
        PCWSTR(self.0.as_ptr())
    }
}

impl Drop for Secret {
    fn drop(&mut self) {
        wipe(&mut self.0);
    }
}

fn wipe<T: Default>(memory: &mut [T]) {
    for place in memory {
        // SAFETY: the reference is valid. Unlike an assignment, this is done even if nobody reads it afterwards.
        unsafe { std::ptr::write_volatile(place, T::default()) };
    }
}

/// A user who can run services, with a password that was checked.
#[derive(Default)]
pub struct ServiceUser {
    /// `None` for the accounts whose password is managed by a domain.
    pub password: Option<Secret>,
    /// If the right to run services was given now.
    new_right: Option<Sid>,
}

impl ServiceUser {
    /// For when the change was not made after all.
    pub fn take_back(self) {
        if let Some(sid) = &self.new_right {
            let _ = Policy::open().and_then(|policy| policy.remove_right(sid));
        }
    }
}

/// Gives a user the right to run services, after asking for the password in a window of Windows. `None`: the user closed
/// the window, and nothing was changed.
pub fn service_user(account: &str, has_password: bool, message: &str) -> Result<Option<ServiceUser>, Error> {
    let sid = find_user(account)?;
    if !has_password {
        if !confirm(message) {
            return Ok(None);
        }
        let new_right = Policy::open()?.add_right(&sid)?.then_some(sid);
        return Ok(Some(ServiceUser { password: None, new_right }));
    }
    let mut problem = WIN32_ERROR(0);
    for attempt in 1.. {
        let Some((name, password)) = ask_password(account, message, problem)? else { return Ok(None) };
        // The window lets the user write another name, but it is this one that was accepted in the preview.
        if find_user(&name).ok().as_ref() != Some(&sid) {
            return Err(Error::new(
                ERROR_INVALID_PARAMETER.to_hresult(),
                format!("The password has to be the one of {account}."),
            ));
        }
        // The check itself needs the right.
        let new_right = Policy::open()?.add_right(&sid)?.then(|| sid.clone());
        let user = ServiceUser { password: Some(password), new_right };
        match user.password.as_ref().map_or(Ok(()), |password| check_password(account, password)) {
            Ok(()) => return Ok(Some(user)),
            Err(error) => {
                user.take_back();
                if error.code() != ERROR_LOGON_FAILURE.to_hresult() || attempt == ATTEMPTS {
                    return Err(error);
                }
                problem = ERROR_LOGON_FAILURE;
            }
        }
    }
    unreachable!("the attempts end inside")
}

/// The name and the password written in the window.
fn ask_password(
    account: &str,
    message: &str,
    problem: WIN32_ERROR,
) -> Result<Option<(String, Secret)>, Error> {
    let filled = pack(account)?;
    let (message, title) = (HSTRING::from(message), HSTRING::from(TITLE));
    let info = CREDUI_INFOW {
        cbSize: size_of::<CREDUI_INFOW>() as u32,
        pszMessageText: PCWSTR(message.as_ptr()),
        pszCaptionText: PCWSTR(title.as_ptr()),
        ..Default::default()
    };
    let (mut package, mut answer, mut length) = (0, std::ptr::null_mut(), 0);
    // SAFETY: the structures and the buffer live until the end of the call, with the declared lengths.
    let result = unsafe {
        CredUIPromptForWindowsCredentialsW(
            Some(&info),
            problem.0,
            &mut package,
            Some(filled.as_ptr().cast()),
            filled.len() as u32,
            &mut answer,
            &mut length,
            None,
            CREDUIWIN_GENERIC,
        )
    };
    match WIN32_ERROR(result) {
        ERROR_CANCELLED => return Ok(None),
        other => other.ok()?,
    }
    // SAFETY: Windows allocated `length` bytes, which nobody else uses. They are wiped and freed once.
    unsafe {
        let found = unpack(answer, length);
        wipe(std::slice::from_raw_parts_mut(answer.cast::<u8>(), length as usize));
        CoTaskMemFree(Some(answer));
        found.map(Some)
    }
}

/// The name already written in the window.
fn pack(account: &str) -> Result<Vec<u8>, Error> {
    let (name, password) = (HSTRING::from(account), HSTRING::new());
    let mut length = 0;
    // SAFETY: the texts live until the end of the calls, and the second one gets a buffer as long as the first one said.
    unsafe {
        let _ =
            CredPackAuthenticationBufferW(CRED_PACK_GENERIC_CREDENTIALS, &name, &password, None, &mut length);
        let mut buffer = vec![0u8; length as usize];
        CredPackAuthenticationBufferW(
            CRED_PACK_GENERIC_CREDENTIALS,
            &name,
            &password,
            Some(buffer.as_mut_ptr()),
            &mut length,
        )?;
        Ok(buffer)
    }
}

/// # Safety
/// `buffer` must have `length` bytes.
unsafe fn unpack(buffer: *const core::ffi::c_void, length: u32) -> Result<(String, Secret), Error> {
    let mut name = [0u16; CREDUI_MAX_USERNAME_LENGTH as usize + 1];
    let mut password = Secret::empty(MAX_PASSWORD + 1);
    let (mut name_length, mut password_length) = (name.len() as u32, password.0.len() as u32);
    // SAFETY: the caller answers for the first buffer; the others have the declared lengths.
    unsafe {
        CredUnPackAuthenticationBufferW(
            CRED_PACK_FLAGS(0),
            buffer,
            length,
            Some(PWSTR(name.as_mut_ptr())),
            &mut name_length,
            None,
            None,
            Some(PWSTR(password.0.as_mut_ptr())),
            &mut password_length,
        )?;
    }
    let end = name.iter().position(|&letter| letter == 0).unwrap_or(name.len());
    Ok((String::from_utf16_lossy(&name[..end]), password))
}

fn check_password(account: &str, password: &Secret) -> Result<(), Error> {
    // With an address (`name@domain`) there is no separate domain.
    let (domain, name) = match account.split_once('\\') {
        Some((domain, name)) => (Some(HSTRING::from(domain)), HSTRING::from(name)),
        None => (None, HSTRING::from(account)),
    };
    let domain = domain.as_ref().map_or(PCWSTR::null(), |domain| PCWSTR(domain.as_ptr()));
    let mut token = HANDLE::default();
    // SAFETY: the texts end with a zero and live until the end of the call. The token is closed once.
    unsafe {
        LogonUserW(
            &name,
            domain,
            password.as_ptr(),
            LOGON32_LOGON_SERVICE,
            LOGON32_PROVIDER_DEFAULT,
            &mut token,
        )?;
        let _ = CloseHandle(token);
    }
    Ok(())
}

/// The rights of the users of this PC.
struct Policy(LSA_HANDLE);

impl Drop for Policy {
    fn drop(&mut self) {
        // SAFETY: the handle is ours and is closed once.
        let _ = unsafe { LsaClose(self.0) };
    }
}

fn outcome(status: NTSTATUS) -> Result<(), Error> {
    // SAFETY: no pointers.
    if status.is_ok() { Ok(()) } else { WIN32_ERROR(unsafe { LsaNtStatusToWinError(status) }).ok() }
}

impl Policy {
    fn open() -> Result<Self, Error> {
        let mut handle = LSA_HANDLE::default();
        let access = (POLICY_LOOKUP_NAMES | POLICY_CREATE_ACCOUNT) as u32;
        // SAFETY: the structure, which Windows does not use but wants, lives until the end of the call.
        outcome(unsafe { LsaOpenPolicy(None, &LSA_OBJECT_ATTRIBUTES::default(), access, &mut handle) })?;
        Ok(Self(handle))
    }

    /// `false`: the user already had it.
    fn add_right(&self, sid: &Sid) -> Result<bool, Error> {
        let (mut rights, mut count) = (std::ptr::null_mut(), 0);
        // SAFETY: Windows allocates the list, which is freed after its last use.
        let has_it = unsafe {
            match LsaEnumerateAccountRights(self.0, sid.as_ptr(), &mut rights, &mut count) {
                STATUS_OBJECT_NAME_NOT_FOUND => false,
                status => {
                    outcome(status)?;
                    let has_it = (0..count as usize).any(|index| {
                        let right = &*rights.add(index);
                        let text = std::slice::from_raw_parts(right.Buffer.0, right.Length as usize / 2);
                        String::from_utf16_lossy(text) == LOGON_AS_SERVICE
                    });
                    let _ = LsaFreeMemory(Some(rights.cast()));
                    has_it
                }
            }
        };
        if !has_it {
            // SAFETY: the identifier and the text live until the end of the call.
            with_right(|right| outcome(unsafe { LsaAddAccountRights(self.0, sid.as_ptr(), &[right]) }))?;
        }
        Ok(!has_it)
    }

    fn remove_right(&self, sid: &Sid) -> Result<(), Error> {
        // SAFETY: as above.
        with_right(|right| {
            outcome(unsafe { LsaRemoveAccountRights(self.0, sid.as_ptr(), 0, Some(&[right])) })
        })
    }
}

fn with_right<T>(then: impl FnOnce(LSA_UNICODE_STRING) -> T) -> T {
    let mut text: Vec<u16> = LOGON_AS_SERVICE.encode_utf16().collect();
    let length = size_of_val(text.as_slice()) as u16;
    then(LSA_UNICODE_STRING { Length: length, MaximumLength: length, Buffer: PWSTR(text.as_mut_ptr()) })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_long_question_is_divided_and_not_cut() {
        assert_eq!(pages("Program: a.exe\n\nMake it?"), ["Program: a.exe\n\nMake it?"]);
        let lines: Vec<String> = (0..60).map(|line| format!("line {line}")).collect();
        let question = format!("{}\n{}\nMake it?", lines.join("\n"), "x".repeat(3000));
        let pages = pages(&question);
        assert!(pages.len() > 3);
        for page in &pages {
            let height: usize =
                page.split('\n').map(|line| line.chars().count().div_ceil(LINE_LENGTH).max(1)).sum();
            assert!(height <= MAX_LINES, "{height}");
        }
        let all = |text: &str| text.replace('\n', "");
        assert_eq!(all(&pages.concat()), all(&question));
        assert!(pages.last().unwrap().ends_with("Make it?"));
    }

    /// No window is opened: what would be written in it comes back.
    #[test]
    fn a_name_goes_in_the_window_and_back() {
        for account in [r".\Ann", r"DOMAIN\Ann", "ann@example.com"] {
            let packed = pack(account).unwrap();
            // SAFETY: the length is the one of the buffer.
            let (name, password) = unsafe { unpack(packed.as_ptr().cast(), packed.len() as u32) }.unwrap();
            assert_eq!(name, account);
            assert!(password.0.iter().all(|&letter| letter == 0));
        }
    }

    /// By hand, to see the window: `cargo test -p rsvc-platform -- --ignored`. The password goes nowhere.
    #[test]
    #[ignore = "it opens a window and waits for an answer"]
    fn the_window_for_the_password() {
        let answer = ask_password(r".\Ann", "Service: Example\nWrite anything, or cancel.", WIN32_ERROR(0));
        println!("{:?}", answer.unwrap().map(|(name, _)| name));
    }

    #[test]
    fn a_user_that_does_not_exist() {
        assert!(service_user(r".\rsvc-no-such-user", true, "").is_err());
        assert!(service_user(r".\rsvc-no-such-user", false, "").is_err());
    }
}
