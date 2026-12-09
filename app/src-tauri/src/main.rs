// Release builds are GUI-subsystem apps on Windows (no console window).
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

fn main() {
    let args: Vec<String> = std::env::args().collect();
    if args.iter().any(|a| a == "--self-test") {
        std::process::exit(resona_app_lib::self_test(&args));
    }
    resona_app_lib::run();
}
