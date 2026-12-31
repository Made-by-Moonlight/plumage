use crate::{DesignVersion, SignOff};

/// The latest version of each named design that no person has signed off since it was drawn: it
/// has no sign-off, or a newer version was drawn after the last one. A sign-off stays on the
/// version it picked.
pub fn awaiting_sign_off(versions: &[DesignVersion], sign_offs: &[SignOff]) -> Vec<DesignVersion> {
    let mut latest: Vec<&DesignVersion> = Vec::new();
    for version in versions {
        match latest.iter_mut().find(|held| held.name == version.name) {
            Some(held) if held.version < version.version => *held = version,
            Some(_older) => {}
            None => latest.push(version),
        }
    }
    latest
        .into_iter()
        .filter(|newest| {
            sign_offs
                .iter()
                .find(|signed| signed.name == newest.name)
                .is_none_or(|signed| signed.version != newest.version && signed.at < newest.at)
        })
        .cloned()
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Line, PlumeName, UnixMillis};

    fn version(name: &str, version: u32, at: i64) -> DesignVersion {
        DesignVersion {
            name: Line::parse(name).unwrap(),
            version,
            by: PlumeName::parse("designer-for-tawny").unwrap(),
            at: UnixMillis::new(at),
        }
    }

    fn signed(name: &str, version: u32, at: i64) -> SignOff {
        SignOff {
            name: Line::parse(name).unwrap(),
            version,
            by: PlumeName::parse("tawny").unwrap(),
            at: UnixMillis::new(at),
        }
    }

    #[test]
    fn a_design_nobody_signed_off_awaits_with_its_latest_version() {
        let versions = [version("login", 1, 10), version("login", 2, 20)];
        assert_eq!(
            awaiting_sign_off(&versions, &[]),
            vec![version("login", 2, 20)]
        );
    }

    #[test]
    fn signing_off_the_latest_version_clears_it() {
        let versions = [version("login", 1, 10), version("login", 2, 20)];
        assert_eq!(
            awaiting_sign_off(&versions, &[signed("login", 2, 30)]),
            vec![]
        );
    }

    #[test]
    fn picking_an_earlier_version_after_the_latest_was_drawn_clears_it() {
        let versions = [version("login", 1, 10), version("login", 2, 20)];
        assert_eq!(
            awaiting_sign_off(&versions, &[signed("login", 1, 30)]),
            vec![]
        );
    }

    #[test]
    fn a_version_drawn_after_the_sign_off_awaits_again() {
        let versions = [version("login", 1, 10), version("login", 2, 40)];
        assert_eq!(
            awaiting_sign_off(&versions, &[signed("login", 1, 30)]),
            vec![version("login", 2, 40)]
        );
    }

    #[test]
    fn each_design_is_judged_apart() {
        let versions = [version("login", 1, 10), version("board", 1, 15)];
        assert_eq!(
            awaiting_sign_off(&versions, &[signed("login", 1, 30)]),
            vec![version("board", 1, 15)]
        );
    }
}
