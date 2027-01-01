fn main() {
    #[cfg(windows)]
    {
        println!("cargo:rerun-if-changed=assets/noterust.ico");
        // GPUI loads the window icon from resource 1.
        tauri_winres::WindowsResource::new()
            .set_icon_with_id("assets/noterust.ico", "1")
            .set("ProductName", "NoteRust")
            .set("FileDescription", "NoteRust")
            .compile()
            .expect("Failed to embed the NoteRust icon");
    }
}
