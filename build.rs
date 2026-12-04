fn main() {
    // 前端资源在编译期嵌进二进制，改动 ui/ 后必须让 build script 重跑，否则界面还是旧的。
    println!("cargo:rerun-if-changed=ui");
    println!("cargo:rerun-if-changed=tauri.conf.json");
    println!("cargo:rerun-if-changed=tauri.android.conf.json");
    tauri_build::build()
}
