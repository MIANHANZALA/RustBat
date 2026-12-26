fn main() {
    #[cfg(windows)]
    {
        let icon = std::path::Path::new("../../assets/branding/RustBat-Infinity.ico");
        if icon.exists() {
            let mut res = winresource::WindowsResource::new();
            res.set_icon(icon.to_str().unwrap_or_default());
            res.set("ProductName", "RustBat");
            res.set("FileDescription", "RustBat PDF Workspace");
            res.set("CompanyName", "RustBat Open Source");
            res.set("FileVersion", "1.0.0.0");
            res.set("ProductVersion", "1.0.0-rc.1");
            let _ = res.compile();
        }
    }
}
