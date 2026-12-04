//! Package versions: `major.minor.build`, decimal, limits 255.255.65535, no sign, suffix or
//! leading zeros (`0` itself is fine). Compared as a numeric triple.

use std::fmt;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Version(pub u8, pub u8, pub u16);

impl Version {
    pub fn parse(s: &str) -> Option<Version> {
        let mut parts = s.split('.');
        let a = field(parts.next()?, 255)?;
        let b = field(parts.next()?, 255)?;
        let c = field(parts.next()?, 65535)?;
        if parts.next().is_some() {
            return None;
        }
        Some(Version(u8::try_from(a).ok()?, u8::try_from(b).ok()?, u16::try_from(c).ok()?))
    }

    /// The numeric part of a Cargo version (`0.15.9-rc.1` → `0.15.9`), for builds that aren't
    /// installed by an MSI.
    pub fn from_cargo(s: &str) -> Option<Version> {
        let core = s.split(['-', '+']).next()?;
        Version::parse(core)
    }
}

fn field(s: &str, max: u32) -> Option<u32> {
    if s.is_empty() || s.len() > 5 || !s.bytes().all(|b| b.is_ascii_digit()) || (s.len() > 1 && s.starts_with('0')) {
        return None;
    }
    let v: u32 = s.parse().ok()?;
    (v <= max).then_some(v)
}

impl fmt::Display for Version {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}.{}.{}", self.0, self.1, self.2)
    }
}

#[cfg(test)]
mod tests {
    use super::Version;

    #[test]
    fn parses_only_the_strict_form() {
        assert_eq!(Version::parse("1.8.3"), Some(Version(1, 8, 3)));
        assert_eq!(Version::parse("0.0.0"), Some(Version(0, 0, 0)));
        assert_eq!(Version::parse("255.255.65535"), Some(Version(255, 255, 65535)));
        for bad in ["256.0.0", "1.256.0", "1.0.65536", "01.0.0", "1.00.0", "1.0", "1.0.0.0", "+1.0.0", "1.0.0-rc", " 1.0.0", "1..0", ""] {
            assert_eq!(Version::parse(bad), None, "{bad}");
        }
    }

    #[test]
    fn compares_numerically() {
        assert!(Version::parse("1.10.0") > Version::parse("1.9.9"));
        assert!(Version::parse("2.0.0") > Version::parse("1.255.65535"));
        assert_eq!(Version::from_cargo("0.15.9-rc.1"), Some(Version(0, 15, 9)));
    }
}
