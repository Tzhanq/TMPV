use std::path::{Path, PathBuf};

fn main() {
    // libmpv 动态链接：Linux/macOS 为 mpv，Windows 为 libmpv-2（mpv-dev 包）。
    // 许可与分发构建在打包阶段单独核对，原型只链接系统/随包动态库。
    let target_os = std::env::var("CARGO_CFG_TARGET_OS").unwrap_or_default();
    let lib_dir = std::env::var("MPV_LIB_DIR").ok().map(PathBuf::from);

    if target_os == "windows" {
        println!("cargo:rustc-link-lib=libmpv-2");
        if let Some(dir) = &lib_dir {
            prepare_windows_import_lib(dir);
            deploy_windows_runtime_dll(dir);
        }
    } else {
        println!("cargo:rustc-link-lib=mpv");
        if let Some(dir) = &lib_dir {
            println!("cargo:rustc-link-search=native={}", dir.display());
        }
    }
    println!("cargo:rerun-if-env-changed=MPV_LIB_DIR");
}

/// Windows MSVC 链接器需要 libmpv-2.lib，但 shinchiro mpv-dev 包只带
/// mingw 导入库 libmpv.dll.a（内部导入描述符指向 libmpv-2.dll）。
/// 两者同为 COFF 导入库格式：把 dll.a 复制改名为 libmpv-2.lib 放到
/// OUT_DIR 并加入链接搜索路径即可，不往仓库提交二进制文件。
fn prepare_windows_import_lib(dir: &Path) {
    let msvc_lib = dir.join("libmpv-2.lib");
    if msvc_lib.is_file() {
        println!("cargo:rustc-link-search=native={}", dir.display());
        println!("cargo:rerun-if-changed={}", msvc_lib.display());
        return;
    }

    let mingw_lib = dir.join("libmpv.dll.a");
    if mingw_lib.is_file() {
        let out_dir = PathBuf::from(std::env::var("OUT_DIR").expect("OUT_DIR 未设置"));
        let copied = out_dir.join("libmpv-2.lib");
        std::fs::copy(&mingw_lib, &copied).unwrap_or_else(|e| {
            panic!(
                "复制 {} 到 {} 失败：{e}",
                mingw_lib.display(),
                copied.display()
            )
        });
        println!("cargo:rustc-link-search=native={}", out_dir.display());
        println!("cargo:rerun-if-changed={}", mingw_lib.display());
        return;
    }

    // 两种导入库都没有：仍把目录加入搜索路径，让链接器报出明确的缺失文件。
    println!("cargo:rustc-link-search=native={}", dir.display());
    println!(
        "cargo:warning=MPV_LIB_DIR={} 下没有 libmpv-2.lib 也没有 libmpv.dll.a，链接将失败",
        dir.display()
    );
}

/// Windows 运行时依赖定位：链接导入库只解决编译期，进程启动时
/// 系统按 exe 所在目录找 libmpv-2.dll。产物位置不止一处：
/// 主程序在 profile 目录，旧版 cargo test 的测试 exe 在
/// profile/deps，新版 Cargo 把测试 exe 放在
/// target/<profile>/build/<pkg>/<hash>/out（即 OUT_DIR 本身）。
/// CI #13 实证：只复制到 profile 与 deps 时，测试 exe 仍
/// STATUS_DLL_NOT_FOUND。根源是部署位置没覆盖实际产物位置，
/// 所以三处都放一份随包 DLL，构建产物自带依赖，
/// 不靠 PATH、不靠 workflow 额外步骤。
/// profile 目录不按固定层级推导（Cargo 目录结构变过）：
/// 从 OUT_DIR 向上找名为 build 的目录，其父目录即 profile。
fn deploy_windows_runtime_dll(dir: &Path) {
    let dll = dir.join("libmpv-2.dll");
    if !dll.is_file() {
        println!(
            "cargo:warning=MPV_LIB_DIR={} 下没有 libmpv-2.dll，Windows 产物运行时将找不到依赖",
            dir.display()
        );
        return;
    }
    println!("cargo:rerun-if-changed={}", dll.display());

    let out_dir = PathBuf::from(std::env::var("OUT_DIR").expect("OUT_DIR 未设置"));
    let Some(profile_dir) = out_dir
        .ancestors()
        .find(|p| p.file_name().is_some_and(|n| n == "build"))
        .and_then(|build_dir| build_dir.parent())
        .map(Path::to_path_buf)
    else {
        panic!("无法从 OUT_DIR={} 推导 profile 目录", out_dir.display());
    };
    for dest_dir in [
        out_dir.clone(),
        profile_dir.clone(),
        profile_dir.join("deps"),
    ] {
        std::fs::create_dir_all(&dest_dir)
            .unwrap_or_else(|e| panic!("创建 {} 失败：{e}", dest_dir.display()));
        let dest = dest_dir.join("libmpv-2.dll");
        std::fs::copy(&dll, &dest)
            .unwrap_or_else(|e| panic!("复制 {} 到 {} 失败：{e}", dll.display(), dest.display()));
    }
}
