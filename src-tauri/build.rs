fn main() {
    let layer_shell = pkg_config::Config::new()
        .atleast_version("0.6")
        .probe("gtk-layer-shell-0")
        .expect("GTK Layer Shell 0.6+");
    let mut build = cc::Build::new();
    build.file("src/overlay.c").warnings(false);
    let version: Vec<_> = layer_shell
        .version
        .split('.')
        .map(|part| part.parse::<u32>().unwrap_or(0))
        .collect();
    if version.as_slice() >= [0, 10].as_slice() {
        build.define("TANUKI_LAYER_RESPECT_CLOSE", None);
    }
    for path in layer_shell.include_paths {
        build.include(path);
    }
    build.compile("tanuki_overlay");
    println!("cargo:rerun-if-changed=src/overlay.c");
    println!("cargo:rerun-if-changed=src/sprite_bounds.h");
    tauri_build::build()
}
