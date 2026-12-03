fn main() {
    println!("cargo:rerun-if-changed=packaging/windows/relatangle.ico");
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        let mut res = winresource::WindowsResource::new();
        res.set_icon("packaging/windows/relatangle.ico")
            .set("ProductName", "Relatangle")
            .set("FileDescription", "Relatangle UML diagram editor");
        res.compile().expect("failed to embed Windows resources");
    }
}
