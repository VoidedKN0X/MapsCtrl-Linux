fn main() {
    glib_build_tools::compile_resources(&["data"], "data/resources.gresource.xml", "mapsctrl.gresource");
    // mimalloc replaces malloc for the whole app, GTK and libshumate included (they draw the map tiles on
    // several threads, and musl's malloc serialises them): the dynamic linker binds the libraries' malloc
    // calls to these.
    let syms = ["malloc", "calloc", "realloc", "reallocarray", "free", "aligned_alloc", "posix_memalign", "memalign", "valloc", "malloc_usable_size", "strdup", "strndup"];
    let args: Vec<String> = syms.iter().map(|s| format!("--export-dynamic-symbol={s}")).collect();
    println!("cargo:rustc-link-arg-bins=-Wl,{}", args.join(","));
}
