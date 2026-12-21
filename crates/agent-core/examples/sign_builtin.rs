//! Development helper: sign built-in manifests with an offline seed.
//! Usage: cargo run -p harnessos-agent-core --example sign_builtin -- <seed-hex>
use harnessos_agent_core::{
    app_manager_manifest_unsigned, assistant_manifest_unsigned, worker_coder_manifest_unsigned,
};

fn main() {
    let seed_hex = std::env::args().nth(1).expect("seed hex (32 bytes)");
    let seed_bytes = hex(&seed_hex);
    assert_eq!(seed_bytes.len(), 32, "seed must be 32 bytes");
    let mut seed = [0u8; 32];
    seed.copy_from_slice(&seed_bytes);
    let key = ed25519_compact::KeyPair::from_seed(ed25519_compact::Seed::new(seed));
    println!("public {}", hex_lower(key.pk.as_ref()));

    let worker = worker_coder_manifest_unsigned().expect("worker manifest");
    let mut signed_worker = worker.clone();
    signed_worker.sign_with_seed(&seed).expect("sign worker");
    println!("worker_digest {}", signed_worker.metadata.digest);
    println!(
        "worker_signature {}",
        signed_worker.signature.as_deref().unwrap_or("")
    );

    let mut manager = app_manager_manifest_unsigned(&signed_worker).expect("app-manager manifest");
    manager.sign_with_seed(&seed).expect("sign app-manager");
    println!("app_manager_digest {}", manager.metadata.digest);
    println!(
        "app_manager_signature {}",
        manager.signature.as_deref().unwrap_or("")
    );

    let mut assistant = assistant_manifest_unsigned(&signed_worker).expect("assistant manifest");
    assistant.sign_with_seed(&seed).expect("sign assistant");
    println!("assistant_digest {}", assistant.metadata.digest);
    println!(
        "assistant_signature {}",
        assistant.signature.as_deref().unwrap_or("")
    );
}

fn hex(text: &str) -> Vec<u8> {
    let text = text.trim();
    assert!(text.len() % 2 == 0);
    (0..text.len())
        .step_by(2)
        .map(|index| u8::from_str_radix(&text[index..index + 2], 16).expect("hex"))
        .collect()
}

fn hex_lower(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}
