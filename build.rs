/// Links the icon and the manifest. `assets/app.res` is made from `assets/app.rc`:
/// `cd assets && rc /nologo /fo app.res app.rc`
fn main() {
    println!("cargo:rerun-if-changed=assets/app.res");
    println!("cargo:rustc-link-arg-bins={}/assets/app.res", std::env::var("CARGO_MANIFEST_DIR").unwrap());
}
