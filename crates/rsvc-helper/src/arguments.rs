use rsvc_platform::{helper::UNTIL_LOCKED, replacement::Consoles};

/// What this program was started for.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Purpose {
    /// Only to choose in place of which consoles the app opens.
    Replace(Consoles),
    /// To make the changes that the app asks through this pipe.
    Serve { pipe: String, until_locked: bool },
}

/// `None`: it is not something that the app would ask.
pub fn purpose(arguments: impl IntoIterator<Item = String>) -> Option<Purpose> {
    let mut arguments = arguments.into_iter();
    let (first, second, None) = (arguments.next()?, arguments.next(), arguments.next()) else { return None };
    let consoles = Consoles::from_argument(first.as_ref());
    match (consoles, second.as_deref()) {
        (Some(consoles), None) => Some(Purpose::Replace(consoles)),
        (None, None) => Some(Purpose::Serve { pipe: first, until_locked: false }),
        (None, Some(UNTIL_LOCKED)) => Some(Purpose::Serve { pipe: first, until_locked: true }),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_what_the_app_asks() {
        let purpose = |arguments: &[&str]| purpose(arguments.iter().map(|argument| argument.to_string()));
        let serve = |until_locked| Some(Purpose::Serve { pipe: "rsvc-1".into(), until_locked });
        assert_eq!(purpose(&["rsvc-1"]), serve(false));
        assert_eq!(purpose(&["rsvc-1", UNTIL_LOCKED]), serve(true));
        assert!(matches!(purpose(&["--consoles=both"]), Some(Purpose::Replace(_))));
        for wrong in [
            &[][..],
            &["rsvc-1", "--until-lock"],
            &["rsvc-1", UNTIL_LOCKED, UNTIL_LOCKED],
            &["--consoles=both", UNTIL_LOCKED],
        ] {
            assert_eq!(purpose(wrong), None, "{wrong:?}");
        }
    }
}
