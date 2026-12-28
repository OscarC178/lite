//! Builds src/bigpic.c, the small library src/stills.rs puts in WebKit's page processes.
//! With no C compiler or picture headers it is left empty, and lite runs without it.
fn main() {
    println!("cargo:rerun-if-changed=src/bigpic.c");
    let out = format!("{}/bigpic.so", std::env::var("OUT_DIR").unwrap());
    let linux = std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("linux");
    let cc = std::env::var("CC").unwrap_or_else(|_| "cc".into());
    let ok = linux && std::process::Command::new(cc)
        .args(["-shared", "-fPIC", "-O2", "-s", "-Wall", "-Wl,-z,lazy", "-o", &out, "src/bigpic.c", "-ldl"])
        .status().map(|s| s.success()).unwrap_or(false);
    if !ok {
        std::fs::write(&out, b"").unwrap();
        if linux { println!("cargo:warning=src/bigpic.c not built: large animated PNG and AVIF pictures are not held back"); }
    }
}
