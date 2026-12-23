use std::fmt;

/// A count with its thousands set apart: `2,118`.
pub struct Count(pub u64);

impl fmt::Display for Count {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let digits = self.0.to_string();
        for (index, digit) in digits.chars().enumerate() {
            if index > 0 && (digits.len() - index).is_multiple_of(3) {
                f.write_str(",")?;
            }
            write!(f, "{digit}")?;
        }
        Ok(())
    }
}

/// `1 file`, `4 files`, `2,118 files`.
pub struct Files(pub u64);

impl fmt::Display for Files {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let noun = if self.0 == 1 { "file" } else { "files" };
        write!(f, "{} {noun}", Count(self.0))
    }
}

/// Bytes in decimal units: below 1000 as `461 B`, then `KB`, `MB` and `GB` to one decimal place.
pub struct Bytes(pub u64);

impl Bytes {
    fn tenths(&self, unit: u128) -> u128 {
        (u128::from(self.0) * 10 + unit / 2) / unit
    }
}

impl fmt::Display for Bytes {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if self.0 < 1000 {
            return write!(f, "{} B", self.0);
        }
        let kilo = self.tenths(1_000);
        if kilo < 10_000 {
            return write!(f, "{}.{} KB", kilo / 10, kilo % 10);
        }
        let mega = self.tenths(1_000_000);
        if mega < 10_000 {
            return write!(f, "{}.{} MB", mega / 10, mega % 10);
        }
        let giga = self.tenths(1_000_000_000);
        write!(f, "{}.{} GB", giga / 10, giga % 10)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn counts_set_their_thousands_apart() {
        assert_eq!(Count(0).to_string(), "0");
        assert_eq!(Count(999).to_string(), "999");
        assert_eq!(Count(2118).to_string(), "2,118");
        assert_eq!(Count(1_234_567).to_string(), "1,234,567");
        assert_eq!(Files(1).to_string(), "1 file");
        assert_eq!(Files(4).to_string(), "4 files");
    }

    #[test]
    fn sizes_are_decimal_with_one_place_above_a_thousand() {
        assert_eq!(Bytes(0).to_string(), "0 B");
        assert_eq!(Bytes(461).to_string(), "461 B");
        assert_eq!(Bytes(999).to_string(), "999 B");
        assert_eq!(Bytes(1000).to_string(), "1.0 KB");
        assert_eq!(Bytes(341_300).to_string(), "341.3 KB");
        assert_eq!(Bytes(999_960).to_string(), "1.0 MB");
        assert_eq!(Bytes(4_294_967_296).to_string(), "4.3 GB");
        assert_eq!(Bytes(u64::MAX).to_string(), "18446744073.7 GB");
    }
}
