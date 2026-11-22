#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]

/// `permo openapi` prints the server's OpenAPI document without a database
/// or a running server (the web client's types are generated from it).
#[test]
fn openapi_prints_the_server_document() {
    let out = std::process::Command::new(env!("CARGO_BIN_EXE_permo"))
        .arg("openapi")
        .env_remove("PERMO_DATABASE_URL")
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let doc: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(doc["openapi"], "3.1.0");
    assert!(doc["paths"]["/api/auth/token"]["post"].is_object());
    assert!(doc["paths"]["/api/sites/{site}"]["get"].is_object());
    let served = permo_server::openapi::document_json().unwrap();
    let served: serde_json::Value = serde_json::from_str(&served).unwrap();
    assert_eq!(doc, served);
}
