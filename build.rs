fn main() {
    #[cfg(windows)]
    {
        println!("cargo:rerun-if-changed=assets/noterust.ico");
        // dx embeds the icon from Dioxus.toml when linking hot patches.
        if cfg!(feature = "hot-reload") && std::env::var_os("CARGO_CFG_DEBUG_ASSERTIONS").is_some()
        {
            return;
        }
        // GPUI already embeds RT_MANIFEST 1 (PerMonitorV2). Only add the icon and version.
        tauri_winres::WindowsResource::new()
            .set_icon_with_id("assets/noterust.ico", "1")
            .set("ProductName", "NoteRust")
            .set("FileDescription", "NoteRust")
            .compile()
            .expect("Failed to embed the NoteRust icon");
    }
}
