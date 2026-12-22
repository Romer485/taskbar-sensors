fn main() {
    println!("cargo:rerun-if-changed=assets");
    let mut resource = winresource::WindowsResource::new();
    resource
        .set_icon("assets/icon.ico")
        .set("ProductName", "Taskbar Sensors")
        .set("FileDescription", "Taskbar Sensors")
        .set("LegalCopyright", "Licencia MIT");
    resource.compile().expect("no se pudieron incluir los recursos");
}
