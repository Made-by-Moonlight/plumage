use plumage_kernel::Line;

const OPENINGS: [&str; 8] = [
    "i sign off on ",
    "i sign off ",
    "sign off on ",
    "sign off ",
    "signed off ",
    "i pick ",
    "i choose ",
    "pick ",
];

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SignOffWords {
    pub name: Line,
    pub version: Option<u32>,
}

pub fn sign_off_words(text: &str) -> Option<SignOffWords> {
    let said = text.trim().trim_end_matches(['.', '!']).trim();
    let lower = said.to_lowercase();
    let opening = OPENINGS
        .iter()
        .find(|opening| lower.starts_with(*opening))?;
    let rest = said.get(opening.len()..)?.trim();
    let (name, version) = match rest.rsplit_once(char::is_whitespace) {
        Some((name, last)) => match version_of(last) {
            Some(version) => (name.trim(), Some(version)),
            None => (rest, None),
        },
        None => (rest, None),
    };
    let name = name.strip_prefix("the ").unwrap_or(name);
    match Line::parse(name) {
        Ok(name) => Some(SignOffWords { name, version }),
        Err(_unusable) => None,
    }
}

fn version_of(word: &str) -> Option<u32> {
    let digits = word.strip_prefix(['v', 'V']).unwrap_or(word);
    if digits.is_empty() || !digits.chars().all(|c| c.is_ascii_digit()) {
        return None;
    }
    match digits.parse::<u32>() {
        Ok(version) if version > 0 => Some(version),
        Ok(_) | Err(_) => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn words(name: &str, version: Option<u32>) -> SignOffWords {
        SignOffWords {
            name: Line::parse(name).unwrap(),
            version,
        }
    }

    #[test]
    fn reads_a_name_with_and_without_a_version() {
        assert_eq!(
            sign_off_words("Sign off login v2."),
            Some(words("login", Some(2)))
        );
        assert_eq!(
            sign_off_words("I pick checkout 3!"),
            Some(words("checkout", Some(3)))
        );
        assert_eq!(
            sign_off_words("sign off on the login"),
            Some(words("login", None))
        );
        assert_eq!(
            sign_off_words("signed off sign in page"),
            Some(words("sign in page", None))
        );
    }

    #[test]
    fn leaves_other_talk_alone() {
        for text in [
            "looks good",
            "can you sign off on it later? thanks",
            "pick",
            "v2",
            "",
        ] {
            assert_eq!(sign_off_words(text), None, "{text}");
        }
        assert_eq!(sign_off_words("sign off v0"), Some(words("v0", None)));
    }
}
