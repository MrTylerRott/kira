fn main() {
    // Библиотеки речи лежат внутри программы: Kira.app/Contents/Frameworks.
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("macos") {
        println!("cargo:rustc-link-arg=-Wl,-rpath,@executable_path/../Frameworks");
    }
    // Рядом с программой — при разработке; ../lib/Kira — место пакета .deb.
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("linux") {
        println!("cargo:rustc-link-arg=-Wl,-rpath,$ORIGIN:$ORIGIN/../lib/Kira");
    }
    tauri_build::build()
}
