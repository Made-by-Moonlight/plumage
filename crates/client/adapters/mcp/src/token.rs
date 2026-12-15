use sha2::{Digest as _, Sha256};

const TOKEN_BYTES: usize = 32;

pub(crate) struct Token(String);

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub(crate) struct Fingerprint([u8; TOKEN_BYTES]);

impl Token {
    pub(crate) fn random() -> Result<Self, getrandom::Error> {
        let mut bytes = [0; TOKEN_BYTES];
        getrandom::fill(&mut bytes)?;
        let hex = bytes
            .iter()
            .flat_map(|byte| [byte >> 4, byte & 15])
            .filter_map(|digit| char::from_digit(digit.into(), 16))
            .collect();
        Ok(Self(hex))
    }

    pub(crate) fn fingerprint(&self) -> Fingerprint {
        Fingerprint::of(&self.0)
    }

    pub(crate) fn reveal(self) -> String {
        self.0
    }
}

impl Fingerprint {
    pub(crate) fn of(token: &str) -> Self {
        Self(Sha256::digest(token.as_bytes()).into())
    }
}

#[cfg(test)]
mod tests {
    use super::Token;

    #[test]
    fn every_token_is_long_and_different() {
        let (one, other) = (Token::random().unwrap(), Token::random().unwrap());
        assert_ne!(one.fingerprint(), other.fingerprint());
        let revealed = one.reveal();
        assert_eq!(revealed.len(), 64);
        assert!(revealed.chars().all(|digit| digit.is_ascii_hexdigit()));
    }
}
