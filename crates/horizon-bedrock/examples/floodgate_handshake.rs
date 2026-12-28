use horizon_bedrock::floodgate::{BedrockData, FloodgateKey, encode};
use std::env;
use std::fs;

fn main() {
    let args: Vec<String> = env::args().collect();
    if args.len() < 5 {
        eprintln!("usage: floodgate_handshake KEY_FILE XUID NAME IP");
        std::process::exit(2);
    }
    let raw = fs::read(&args[1]).expect("key file");
    let key = FloodgateKey::from_bytes(&raw).expect("16-byte key");
    let data = BedrockData {
        version: "2.12.1".into(),
        username: args[3].clone(),
        xuid: args[2].clone(),
        device_os: 7,
        language_code: "en_US".into(),
        ui_profile: 0,
        input_mode: 2,
        ip: args[4].clone(),
        linked_player: None,
        from_proxy: false,
        subscribe_id: 0,
        verify_code: "x".into(),
    };
    let mut iv = [0u8; 12];
    getrandom::fill(&mut iv).expect("random");
    let host = encode(&key, &iv, &data).expect("encode");
    print!("localhost\0{host}");
}
