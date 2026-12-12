fn main() {
    println!("cargo:rerun-if-changed=assets/flagpost.ico");
    println!("cargo:rerun-if-changed=build.rs");

    #[cfg(windows)]
    {
        let mut res = winresource::WindowsResource::new();
        res.set_icon("assets/flagpost.ico")
            .set("ProductName", "FlagPost")
            .set("FileDescription", "FlagPost – E-Mail-Benachrichtigung")
            .set("CompanyName", "Dr.ZeroTrace")
            .set("LegalCopyright", "© 2026 Dr.ZeroTrace")
            .set("OriginalFilename", "FlagPost.exe")
            .set("InternalName", "FlagPost");
        if let Err(e) = res.compile() {
            println!("cargo:warning=Programmsymbol/Versionsinfo konnten nicht eingebettet werden: {e}");
        }
    }
}
