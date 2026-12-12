use std::fs;

fn main() {
    const PROJECT: &str = "../../agent/PhoneBox.Agent/PhoneBox.Agent.csproj";
    println!("cargo:rerun-if-changed={PROJECT}");
    let source = fs::read_to_string(PROJECT).expect("read PhoneBox release version");
    let version = source
        .split_once("<Version>")
        .and_then(|(_, rest)| rest.split_once("</Version>"))
        .map(|(value, _)| value.trim())
        .expect("missing PhoneBox release version");
    assert!(
        version.split('.').count() == 3
            && version
                .split('.')
                .all(|part| !part.is_empty() && part.bytes().all(|b| b.is_ascii_digit())),
        "expected a numeric major.minor.patch release"
    );
    println!("cargo:rustc-env=PHONEBOX_RELEASE_VERSION={version}");
}
