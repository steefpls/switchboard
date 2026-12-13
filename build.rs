fn main() {
    // Exe icon + manifest (per-monitor DPI v2, common controls 6, Windows 10/11).
    embed_resource::compile("res/app.rc", embed_resource::NONE).manifest_optional().unwrap();
}
