use std::num::NonZeroU64;
use std::str::FromStr;

const MIB_IN_GIB: u64 = 1024;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Memory {
    pub mib: NonZeroU64,
}

#[derive(Debug, PartialEq, Eq, thiserror::Error)]
#[error("{0:?} is not an amount of memory; write it like 8G, 8GiB or 512M")]
pub struct NotMemory(String);

impl FromStr for Memory {
    type Err = NotMemory;

    fn from_str(text: &str) -> Result<Self, NotMemory> {
        let bad = || NotMemory(text.to_owned());
        let lower = text.trim().to_ascii_lowercase();
        let (digits, unit) = lower.split_at(
            lower
                .find(|c: char| !c.is_ascii_digit())
                .unwrap_or(lower.len()),
        );
        let each = match unit {
            "m" | "mb" | "mib" => 1,
            "g" | "gb" | "gib" => MIB_IN_GIB,
            _ => return Err(bad()),
        };
        let count: u64 = digits.parse().map_err(|_parse| bad())?;
        let mib = count
            .checked_mul(each)
            .and_then(NonZeroU64::new)
            .ok_or_else(bad)?;
        Ok(Self { mib })
    }
}

#[cfg(test)]
mod tests {
    use super::{Memory, NotMemory};

    #[test]
    fn reads_memory_in_mebibytes_and_gibibytes() {
        let mib = |text: &str| text.parse::<Memory>().map(|memory| memory.mib.get());
        assert_eq!(mib("8G"), Ok(8192));
        assert_eq!(mib("8GiB"), Ok(8192));
        assert_eq!(mib("512m"), Ok(512));
        for bad in ["8", "G", "0G", "8T", "-1G", "1.5G", ""] {
            assert_eq!(mib(bad), Err(NotMemory(bad.to_owned())), "{bad}");
        }
    }
}
