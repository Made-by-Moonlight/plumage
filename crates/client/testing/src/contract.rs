use std::fmt::Debug;

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("contract `{check}` broken: {detail}")]
pub struct Breach {
    pub check: &'static str,
    pub detail: String,
}

pub fn ensure(holds: bool, check: &'static str, detail: impl Debug) -> Result<(), Breach> {
    if holds {
        Ok(())
    } else {
        Err(Breach {
            check,
            detail: format!("{detail:?}"),
        })
    }
}

pub fn must<T, E: Debug>(result: Result<T, E>, check: &'static str) -> Result<T, Breach> {
    result.map_err(|error| Breach {
        check,
        detail: format!("{error:?}"),
    })
}
