use std::env;
use std::path::PathBuf;
use std::process::Command;

fn main() {
    let manifest_dir = PathBuf::from(env::var("CARGO_MANIFEST_DIR").expect("CARGO_MANIFEST_DIR"));
    let unix_dir = manifest_dir.join("../../agent/PhoneBox.Agent/Unix");
    let pasteboard_m = unix_dir.join("MacPasteboard.m");
    let media_m = unix_dir.join("MacMedia.m");
    let menubar_m = manifest_dir.join("src/MacMenuBar.m");

    println!("cargo:rerun-if-changed={}", pasteboard_m.display());
    println!("cargo:rerun-if-changed={}", media_m.display());
    println!("cargo:rerun-if-changed={}", menubar_m.display());

    // 1. Compile MacPasteboard.m statically into pb-mac (MRC + Obj-C @try/@catch exception boundary).
    cc::Build::new()
        .file(&pasteboard_m)
        .flag("-fobjc-exceptions")
        .flag("-O2")
        .compile("phonebox_pasteboard");

    // 1b. Compile MacMenuBar.m statically into pb-mac (ARC, AppKit NSStatusItem + NSMenuDelegate).
    cc::Build::new()
        .file(&menubar_m)
        .flag("-fobjc-arc")
        .flag("-fobjc-exceptions")
        .flag("-O2")
        .compile("phonebox_menubar");

    // 2. Compile MacMedia.m as a standalone Foundation-only dynamic library (NO AppKit/WindowServer)
    //    loaded into Apple-signed /usr/bin/perl via DynaLoader on macOS 15.4+.
    let out_dir = PathBuf::from(env::var("OUT_DIR").expect("OUT_DIR"));
    let dylib_path = out_dir.join("libPhoneBoxMedia.dylib");
    let status = Command::new("/usr/bin/clang")
        .args([
            "-dynamiclib",
            "-O2",
            "-fobjc-arc",
            "-fobjc-exceptions",
            "-fblocks",
            "-framework",
            "Foundation",
            "-o",
        ])
        .arg(&dylib_path)
        .arg(&media_m)
        .status()
        .expect("invoke /usr/bin/clang for MacMedia.m");
    assert!(status.success(), "clang failed compiling MacMedia.m");

    // Ad-hoc sign the Mach-O dylib so Apple Silicon accepts dlopen inside /usr/bin/perl.
    let sign_status = Command::new("/usr/bin/codesign")
        .args(["-f", "-s", "-"])
        .arg(&dylib_path)
        .status()
        .expect("invoke /usr/bin/codesign for libPhoneBoxMedia.dylib");
    assert!(
        sign_status.success(),
        "codesign failed on libPhoneBoxMedia.dylib"
    );

    // 3. Link macOS native frameworks used by pb-mac.
    for fw in [
        "CoreAudio",
        "CoreMediaIO",
        "CoreFoundation",
        "CoreGraphics",
        "ImageIO",
        "ApplicationServices",
        "AppKit",
        "Foundation",
    ] {
        println!("cargo:rustc-link-lib=framework={fw}");
    }
    println!("cargo:rustc-link-lib=objc");
}
