//! リリースの決まり：`Cargo.toml` と `package.json` のバージョンをそろえる（CLAUDE.md「リリース」）。
//! ずれたまま main に入ると、窓に出るバージョンとリリースの札が食い違うので、ここで止める。

use std::path::Path;

fn repo_root() -> &'static Path {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .unwrap()
        .parent()
        .unwrap()
}

#[test]
fn package_json_has_the_same_version() {
    let path = repo_root().join("package.json");
    let text = std::fs::read_to_string(&path).expect("package.json を読めない");
    let json: serde_json::Value = serde_json::from_str(&text).expect("package.json が JSON でない");
    assert_eq!(json["version"].as_str(), Some(livecarrier_core::VERSION));
}

#[test]
fn tauri_takes_the_version_from_cargo() {
    // tauri.conf.json に version を書くと Cargo.toml と別に持つことになる。書かずに Cargo.toml から取らせる。
    let path = repo_root().join("src-tauri").join("tauri.conf.json");
    let text = std::fs::read_to_string(&path).expect("tauri.conf.json を読めない");
    let json: serde_json::Value =
        serde_json::from_str(&text).expect("tauri.conf.json が JSON でない");
    assert!(
        json.get("version").is_none(),
        "tauri.conf.json に version を書かない"
    );
    assert_eq!(
        json["productName"].as_str(),
        Some(livecarrier_core::APP_NAME)
    );
}
