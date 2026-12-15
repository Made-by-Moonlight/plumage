use std::error::Error;

use plumage_kernel::Fault;

/// An error with everything that caused it, in one line for a person.
pub fn full_reason(error: &dyn Error) -> String {
    let mut text = error.to_string();
    let mut source = error.source();
    while let Some(cause) = source {
        if !cause.is::<Fault>() {
            text.push_str(": ");
            text.push_str(&cause.to_string());
        }
        source = cause.source();
    }
    text
}

#[cfg(test)]
mod tests {
    use plumage_kernel::Fault;

    use super::full_reason;
    use crate::LoadBoardError;

    #[test]
    fn names_every_cause_but_not_the_wrapper_around_them() {
        let refused = std::io::Error::other("connection refused");
        let error = LoadBoardError::ServerUnreachable(Fault::new(refused));
        assert_eq!(
            full_reason(&error),
            "could not reach the server: connection refused"
        );
    }
}
