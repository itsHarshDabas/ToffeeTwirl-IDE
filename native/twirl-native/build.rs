// Windows: embed an application manifest. Without the Common Controls v6 dependency the
// loader can't resolve comctl32!TaskDialogIndirect (which GPUI imports) and the exe exits
// at start with 0xC0000139. Also per-monitor DPI awareness and UTF-8 as the code page.
fn main() {
    if std::env::var_os("CARGO_CFG_WINDOWS").is_some() {
        use embed_manifest::manifest::{ActiveCodePage, DpiAwareness};
        embed_manifest::embed_manifest(
            embed_manifest::new_manifest("ToffeeTwirl.Native")
                .dpi_awareness(DpiAwareness::PerMonitorV2)
                .active_code_page(ActiveCodePage::Utf8),
        )
        .expect("embed the Windows manifest");
    }
    println!("cargo:rerun-if-changed=build.rs");
}
