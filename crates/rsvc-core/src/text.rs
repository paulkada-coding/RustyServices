//! Comparison of texts as a person would do it.

use unicode_normalization::{UnicodeNormalization as _, char::is_combining_mark};

/// Lower case and without accents: "Società" becomes "societa".
pub fn fold(text: &str) -> String {
    if text.is_ascii() {
        return text.to_ascii_lowercase();
    }
    text.nfd().filter(|c| !is_combining_mark(*c)).flat_map(char::to_lowercase).collect()
}

/// Formats an integer with comma separators: `100,000`.
pub fn number(value: u64) -> String {
    let digits = value.to_string();
    let mut out = String::with_capacity(digits.len() + digits.len() / 3);
    for (ix, ch) in digits.chars().enumerate() {
        if ix > 0 && (digits.len() - ix).is_multiple_of(3) {
            out.push(',');
        }
        out.push(ch);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::fold;

    #[test]
    fn case_and_accents_are_ignored() {
        assert_eq!(fold("Windows Update"), "windows update");
        assert_eq!(fold("Attività PIANIFICATE"), "attivita pianificate");
        assert_eq!(fold("Größe Ñandú"), "große nandu");
        assert_eq!(fold("è"), fold("e\u{300}"));
    }
}
