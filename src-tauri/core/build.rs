fn main() {
    // `option_env!` is not tracked by cargo; without this a rebuild with a new
    // base would keep the old one.
    println!("cargo:rerun-if-env-changed=TEKWORKS_API_BASE");
}
