// Release builds are GUI-subsystem apps on Windows (no console window).
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

fn main() {
    let args: Vec<String> = std::env::args().collect();
    if args.iter().any(|a| a == "--self-test") {
        std::process::exit(resona_app_lib::self_test(&args));
    }
    if args.iter().any(|a| a == "--cable") {
        std::process::exit(resona_app_lib::cable_cli(&args));
    }
    if args.iter().any(|a| a == "--apply-update") {
        std::process::exit(resona_app_lib::apply_update_cli(&args));
    }
    // After a background update, the new exe waits for the old one to exit first.
    resona_app_lib::wait_for_previous(&args);
    resona_app_lib::run();
}
