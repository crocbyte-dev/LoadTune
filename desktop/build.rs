// Loadtune. Copyright (C) 2026 Crocbyte. SPDX-License-Identifier: GPL-3.0-only
// Additional terms under section 7 apply, including credit: see NOTICE.md.

//! Gives the Windows .exe its icon and version details. Does nothing for Linux.
fn main() {
    println!("cargo:rerun-if-changed=assets/icon.ico");
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        let mut res = winresource::WindowsResource::new();
        res.set_icon("assets/icon.ico")
            .set("ProductName", "Loadtune")
            .set("FileDescription", "Loadtune")
            .set("CompanyName", "Crocbyte");
        if let Err(e) = res.compile() {
            println!("cargo:warning=building without the .exe icon: {e}");
        }
    }
}
