fn main() {
    // Icon in die .exe einbetten (nur Windows).
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        winresource::WindowsResource::new().set_icon("icon.ico").compile().expect("Icon");
    }
}
