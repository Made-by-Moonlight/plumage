use std::error::Error;
use std::fmt;

/// An infrastructure failure that callers cannot act on, kept only so it can be logged and traced.
///
/// Port error enums carry it in an `Unavailable(Fault)`-style variant. Only adapters construct
/// one; anything a caller could branch on must be its own variant instead.
#[derive(Debug)]
pub struct Fault(Box<dyn Error + Send + Sync + 'static>);

impl Fault {
    pub fn new<E>(source: E) -> Self
    where
        E: Error + Send + Sync + 'static,
    {
        Self(Box::new(source))
    }
}

impl fmt::Display for Fault {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("infrastructure fault")
    }
}

impl Error for Fault {
    fn source(&self) -> Option<&(dyn Error + 'static)> {
        Some(self.0.as_ref())
    }
}

#[cfg(test)]
mod tests {
    use super::Fault;
    use std::error::Error;
    use std::io;

    #[test]
    fn keeps_the_source_for_tracing_but_hides_it_from_display() {
        let fault = Fault::new(io::Error::new(io::ErrorKind::ConnectionRefused, "db down"));

        assert_eq!(fault.to_string(), "infrastructure fault");
        assert_eq!(
            fault.source().map(ToString::to_string).as_deref(),
            Some("db down")
        );
    }
}
