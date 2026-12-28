pub const MAX_JAVA_NAME_LEN: usize = 16;
pub const MAX_PREFIX_LEN: usize = 6;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum IdentityError {
    BadXuid(String),
    BadPrefix(String),
}

impl std::fmt::Display for IdentityError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            IdentityError::BadXuid(x) => write!(f, "not a valid xuid: {x:?}"),
            IdentityError::BadPrefix(p) => write!(f, "not a usable name prefix: {p:?}"),
        }
    }
}

impl std::error::Error for IdentityError {}

pub fn xuid_to_uuid_bits(xuid: &str) -> Result<u128, IdentityError> {
    let value: i64 = xuid
        .parse()
        .map_err(|_| IdentityError::BadXuid(xuid.to_string()))?;
    Ok(u128::from(value as u64))
}

pub fn format_uuid(bits: u128) -> String {
    let h = format!("{bits:032x}");
    format!(
        "{}-{}-{}-{}-{}",
        &h[0..8],
        &h[8..12],
        &h[12..16],
        &h[16..20],
        &h[20..32]
    )
}

pub fn xuid_to_uuid(xuid: &str) -> Result<String, IdentityError> {
    xuid_to_uuid_bits(xuid).map(format_uuid)
}

pub fn is_floodgate_uuid(bits: u128) -> bool {
    bits >> 64 == 0
}

pub fn check_prefix(prefix: &str) -> Result<(), IdentityError> {
    let ok = prefix.len() <= MAX_PREFIX_LEN && prefix.bytes().all(|b| (33..127).contains(&b));
    if ok {
        Ok(())
    } else {
        Err(IdentityError::BadPrefix(prefix.to_string()))
    }
}

pub fn sanitize_for_java(name: &str) -> String {
    name.chars()
        .map(|c| if ('!'..='~').contains(&c) { c } else { '_' })
        .collect()
}

pub fn java_username(bedrock_name: &str, prefix: &str) -> Result<String, IdentityError> {
    check_prefix(prefix)?;
    let room = MAX_JAVA_NAME_LEN - prefix.len();
    let body: String = sanitize_for_java(bedrock_name).chars().take(room).collect();
    Ok(format!("{prefix}{body}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn uuid_puts_the_xuid_in_the_low_64_bits() {
        assert_eq!(
            xuid_to_uuid("2535428693106128").unwrap(),
            "00000000-0000-0000-0009-01f57e9b1dd0"
        );
        assert_eq!(
            xuid_to_uuid("1").unwrap(),
            "00000000-0000-0000-0000-000000000001"
        );
        assert_eq!(
            xuid_to_uuid("255").unwrap(),
            "00000000-0000-0000-0000-0000000000ff"
        );
    }

    #[test]
    fn uuid_is_stable_and_marks_floodgate_players() {
        let a = xuid_to_uuid_bits("2535428693106128").unwrap();
        assert_eq!(a, xuid_to_uuid_bits("2535428693106128").unwrap());
        assert!(is_floodgate_uuid(a));
        assert!(!is_floodgate_uuid(0x1234_u128 << 64));
    }

    #[test]
    fn negative_xuid_keeps_twos_complement_like_java_long() {
        assert_eq!(
            xuid_to_uuid("-1").unwrap(),
            "00000000-0000-0000-ffff-ffffffffffff"
        );
    }

    #[test]
    fn bad_xuids_are_rejected() {
        for bad in ["", "abc", "12 3", "9223372036854775808", "0x10"] {
            assert!(xuid_to_uuid(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn username_follows_the_floodgate_formula() {
        assert_eq!(java_username("Steve Jobs", ".").unwrap(), ".Steve_Jobs");
        assert_eq!(
            java_username("ABCDEFGHIJKLMNOPQRSTUV", ".").unwrap(),
            ".ABCDEFGHIJKLMNO"
        );
        assert_eq!(
            java_username("ABCDEFGHIJKLMNOPQRSTUV", "BE_").unwrap(),
            "BE_ABCDEFGHIJKLM"
        );
        assert_eq!(java_username("Al", "").unwrap(), "Al");
    }

    #[test]
    fn username_is_cleaned_beyond_floodgate() {
        assert_eq!(java_username("Zo\u{eb}\tX", ".").unwrap(), ".Zo__X");
        assert_eq!(sanitize_for_java("a b"), "a_b");
    }

    #[test]
    fn prefix_is_checked() {
        assert!(java_username("x", "a b").is_err());
        assert!(java_username("x", "1234567").is_err());
        assert!(java_username("x", "\u{e9}").is_err());
    }
}
