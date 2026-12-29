use std::sync::OnceLock;

pub const GEYSER_VERSIONS_VAR: &str = "HORIZON_GEYSER_VERSIONS";
pub const GEYSER_SKINS_VAR: &str = "HORIZON_GEYSER_SKINS";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Addresses {
    pub geyser_versions: &'static str,
    pub geyser_skins: &'static str,
}

static ADDRESSES: OnceLock<Addresses> = OnceLock::new();

pub fn set_addresses(addresses: Addresses) {
    let _ = ADDRESSES.set(addresses);
}

pub fn addresses() -> Option<&'static Addresses> {
    if ADDRESSES.get().is_none()
        && let Some(given) = from_vars(|name| std::env::var(name).ok())
    {
        set_addresses(given);
    }
    ADDRESSES.get()
}

fn from_vars(var: impl Fn(&str) -> Option<String>) -> Option<Addresses> {
    let (versions, skins) = (var(GEYSER_VERSIONS_VAR)?, var(GEYSER_SKINS_VAR)?);
    Some(Addresses {
        geyser_versions: versions.leak(),
        geyser_skins: skins.leak(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_supervisor_gives_both_addresses_or_none() {
        let given = from_vars(|name| Some(format!("https://geyser.test/{name}"))).unwrap();
        assert_eq!(
            given.geyser_versions,
            "https://geyser.test/HORIZON_GEYSER_VERSIONS"
        );
        assert_eq!(
            given.geyser_skins,
            "https://geyser.test/HORIZON_GEYSER_SKINS"
        );
        assert!(from_vars(|name| (name == GEYSER_SKINS_VAR).then(String::new)).is_none());
    }
}
