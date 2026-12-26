fn main() {
    println!("cargo:rerun-if-changed=../../assets/icon-app.ico");
    #[cfg(target_os = "windows")]
    {
        let icon = std::path::PathBuf::from(std::env::var("CARGO_MANIFEST_DIR").unwrap())
            .join("../../assets/icon-app.ico");
        let mut res = winresource::WindowsResource::new();
        res.set_icon(icon.to_str().unwrap());
        if let Err(error) = res.compile() {
            println!("cargo:warning=无法嵌入 exe 图标: {error}");
        }
    }
}