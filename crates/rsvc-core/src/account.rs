//! The accounts that a service can run as. Passwords never pass through here.

use crate::model::ServiceName;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AccountKind {
    /// Full control of the PC.
    System,
    LocalService,
    NetworkService,
    /// Made by Windows for this service only.
    Own,
    /// A user of the PC or of a domain.
    User,
}

impl AccountKind {
    pub const ALL: [Self; 5] =
        [Self::System, Self::LocalService, Self::NetworkService, Self::Own, Self::User];

    /// `None`: not something that can be written back, such as the account of another service.
    pub fn of(account: &str, service: &ServiceName) -> Option<Self> {
        let account = account.to_lowercase();
        match account.as_str() {
            "" | "localsystem" | r".\localsystem" | r"nt authority\system" => return Some(Self::System),
            r"nt authority\localservice" | r"nt authority\local service" => return Some(Self::LocalService),
            r"nt authority\networkservice" | r"nt authority\network service" => {
                return Some(Self::NetworkService);
            }
            _ => {}
        }
        if let Some(name) = account.strip_prefix(r"nt service\") {
            return (name == service.0.to_lowercase()).then_some(Self::Own);
        }
        is_user(&account).then_some(Self::User)
    }

    /// As Windows wants it. `None` for a user, whose name has to be given.
    pub fn account(self, service: &ServiceName) -> Option<String> {
        Some(match self {
            Self::System => "LocalSystem".into(),
            Self::LocalService => r"NT AUTHORITY\LocalService".into(),
            Self::NetworkService => r"NT AUTHORITY\NetworkService".into(),
            Self::Own => format!(r"NT SERVICE\{}", service.0),
            Self::User => return None,
        })
    }
}

/// `PC\name`, `.\name` or `name@domain`, without the characters that Windows does not accept in the names.
fn is_user(account: &str) -> bool {
    let is_part = |part: &str| {
        !part.trim().is_empty() && !part.chars().any(|c| c.is_control() || r#""/\[]:;|=,+*?<>"#.contains(c))
    };
    let is_name = match account.split_once('\\') {
        Some((place, name)) => place != "nt authority" && is_part(place) && is_part(name),
        None => account.split_once('@').is_some_and(|(name, domain)| is_part(name) && is_part(domain)),
    };
    is_name && account.len() <= 512
}

/// What the user typed. Without a place, the name is of this PC, which Windows writes as a dot.
pub fn from_text(text: &str, pc: &str) -> String {
    let text = text.trim();
    match text.split_once('\\') {
        Some((place, name)) if place.eq_ignore_ascii_case(pc) => format!(r".\{name}"),
        None if !text.is_empty() && !text.contains('@') => format!(r".\{text}"),
        _ => text.into(),
    }
}

pub fn is_same(a: &str, b: &str, service: &ServiceName) -> bool {
    match (AccountKind::of(a, service), AccountKind::of(b, service)) {
        (Some(AccountKind::User), Some(AccountKind::User)) => a.to_lowercase() == b.to_lowercase(),
        (a, b) => a.is_some() && a == b,
    }
}

/// Windows looks after the password of the others, and of those that a domain manages, whose name ends with a dollar.
pub fn needs_password(account: &str, service: &ServiceName) -> bool {
    AccountKind::of(account, service) == Some(AccountKind::User) && !account.ends_with('$')
}

#[cfg(test)]
mod tests {
    use super::*;
    use AccountKind::*;

    fn service() -> ServiceName {
        ServiceName("Example".into())
    }

    #[test]
    fn accounts_that_can_be_written() {
        let kind = |account| AccountKind::of(account, &service());
        for kind in AccountKind::ALL {
            let account = kind.account(&service());
            assert!(account.is_none_or(|account| AccountKind::of(&account, &service()) == Some(kind)));
        }
        assert_eq!(kind(r"NT Authority\LocalService"), Some(LocalService));
        assert_eq!(kind(r"NT SERVICE\EXAMPLE"), Some(Own));
        for user in [r".\Ann", r"PC\Ann", "ann@example.com", r"MicrosoftAccount\ann@example.com", r"D\app$"] {
            assert_eq!(kind(user), Some(User), "{user}");
        }
        for wrong in [
            "Ann",
            r"NT SERVICE\Other",
            r"NT AUTHORITY\Other",
            r"\Ann",
            r"PC\",
            r"PC\a\b",
            "a@",
            "PC\\a\nb",
            r"PC\a|b",
        ] {
            assert_eq!(kind(wrong), None, "{wrong:?}");
        }
        assert_eq!(kind(&format!(r"PC\{}", "a".repeat(600))), None);
    }

    #[test]
    fn the_same_account_written_in_two_ways() {
        let same = |a, b| is_same(a, b, &service());
        assert!(same("LocalSystem", "") && same(r"pc\ann", r"PC\Ann"));
        assert!(!same(r"PC\Ann", r"PC\Bob") && !same("LocalSystem", r"PC\Ann"));
        assert!(!same(r"NT SERVICE\Other", r"NT SERVICE\Other"), "it could not be written back");
    }

    #[test]
    fn who_has_a_password() {
        let needs = |account| needs_password(account, &service());
        assert!(needs(r".\Ann"));
        assert!(!needs("LocalSystem") && !needs(r"NT SERVICE\Example") && !needs(r"D\app$"));
    }

    #[test]
    fn typed_names() {
        for (text, account) in [
            (" Ann ", r".\Ann"),
            (r"pc\Ann", r".\Ann"),
            (r"DOMAIN\Ann", r"DOMAIN\Ann"),
            ("ann@example.com", "ann@example.com"),
            (" ", ""),
        ] {
            assert_eq!(from_text(text, "PC"), account);
        }
    }
}
