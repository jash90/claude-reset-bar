//! Link the native macOS panel and the Windows application icon.

fn main() {
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("macos") {
        let arch = match std::env::var("CARGO_CFG_TARGET_ARCH").unwrap().as_str() {
            "aarch64" => "arm64",
            "x86_64" => "x86_64",
            _ => panic!("unsupported macOS architecture"),
        };
        let out = std::env::var("OUT_DIR").unwrap();
        for name in ["panel", "billing", "accounts"] {
            println!("cargo:rerun-if-changed=macos/{name}.m");
            let object = format!("{out}/{name}.o");
            let status = std::process::Command::new("xcrun")
                .args([
                    "--sdk",
                    "macosx",
                    "clang",
                    "-arch",
                    arch,
                    "-mmacosx-version-min=13.0",
                    "-fobjc-arc",
                    "-fblocks",
                    "-O2",
                    "-c",
                    &format!("macos/{name}.m"),
                    "-o",
                    &object,
                ])
                .status()
                .expect("macOS panel requires the Xcode command line tools");
            assert!(status.success(), "could not compile {name}");
            println!("cargo:rustc-link-arg={object}");
        }
        for library in ["AppKit", "WebKit", "QuartzCore"] {
            println!("cargo:rustc-link-lib=framework={library}");
        }
    }
    println!("cargo:rerun-if-changed=windows/icon.o");
    let windows = std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows");
    let x64 = std::env::var("CARGO_CFG_TARGET_ARCH").as_deref() == Ok("x86_64");
    if windows && x64 {
        // A COFF object holding nothing but the icon resource (assets/icon.ico). The linker
        // merges its .rsrc section into the executable, which is where Explorer looks.
        let dir = std::env::var("CARGO_MANIFEST_DIR").unwrap();
        println!("cargo:rustc-link-arg-bins={dir}/windows/icon.o");
    }
}
