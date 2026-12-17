pub fn load_env() {
    let package = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    let _ = dotenvy::from_path(package.join(".env"));
    let _ = dotenvy::dotenv();
    let _ = dotenvy::from_path(package.join("../../.env"));
}

