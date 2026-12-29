#![forbid(unsafe_code)]

use horizon_platform::bedrock::{Addresses, set_addresses};

static GAME_IDENTITY: [u8; horizon_game::GAME_IDENTITY.len()] = horizon_game::GAME_IDENTITY;

fn main() {
    horizon_game::run_main(|| {
        std::hint::black_box(&GAME_IDENTITY);
        set_addresses(Addresses {
            geyser_versions: horizon_addresses::GEYSER_VERSIONS,
            geyser_skins: horizon_addresses::GEYSER_SKINS,
        });
        horizon_game::main();
    });
}
