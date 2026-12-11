//! Intègre l'icône (assets/medianame.ico) dans les exécutables Windows.

fn main() {
    println!("cargo:rerun-if-changed=assets/medianame.ico");
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        let mut res = winresource::WindowsResource::new();
        res.set_icon("assets/medianame.ico");
        res.set("ProductName", "medianame");
        res.set("FileDescription", "medianame — renomme films et séries");
        if let Err(e) = res.compile() {
            // pas de rc.exe (SDK Windows absent) : on compile quand même, sans icône
            println!("cargo:warning=icône non intégrée : {e}");
        }
    }
}
