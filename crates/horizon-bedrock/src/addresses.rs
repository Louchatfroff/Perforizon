use std::sync::OnceLock;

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
    ADDRESSES.get()
}
