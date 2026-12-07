fn main() {
    println!("cargo:rerun-if-changed=assets/tunely.ico");
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        winresource::WindowsResource::new()
            .set_icon("assets/tunely.ico")
            .set("ProductName", "Tunely")
            .set("FileDescription", "Tunely")
            .compile()
            .expect("nie udało się dodać ikony do exe");
    }
}
