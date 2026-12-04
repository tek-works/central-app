fn main() {
    // Both are read with `option_env!`, which cargo does not otherwise track.
    println!("cargo:rerun-if-env-changed=TEKWORKS_UPDATER_PUBKEY");
    println!("cargo:rerun-if-env-changed=TEKWORKS_UPDATER_ENDPOINT");
    println!("cargo:rerun-if-changed=updater.pub");

    // `updater.pub` is the public half of the release key, so every build can
    // verify updates. The environment variable wins, for another key pair.
    let from_env = std::env::var("TEKWORKS_UPDATER_PUBKEY").is_ok_and(|key| !key.trim().is_empty());

    if !from_env
        && let Ok(key) = std::fs::read_to_string("updater.pub")
        && !key.trim().is_empty()
    {
        println!("cargo:rustc-env=TEKWORKS_UPDATER_PUBKEY={}", key.trim());
    }

    tauri_build::build()
}
