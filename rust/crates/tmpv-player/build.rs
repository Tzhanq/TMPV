fn main() {
    // libmpv 动态链接：Linux/macOS 为 mpv，Windows 为 libmpv-2（mpv-dev 包）。
    // 许可与分发构建在打包阶段单独核对，原型只链接系统/随包动态库。
    #[cfg(windows)]
    println!("cargo:rustc-link-lib=libmpv-2");
    #[cfg(not(windows))]
    println!("cargo:rustc-link-lib=mpv");
    if let Ok(dir) = std::env::var("MPV_LIB_DIR") {
        println!("cargo:rustc-link-search=native={dir}");
    }
    println!("cargo:rerun-if-env-changed=MPV_LIB_DIR");
}
