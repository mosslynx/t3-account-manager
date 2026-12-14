#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]
mod catalog;
mod diagnostic;
mod network;
mod routes;
mod usage;
fn main() {
    tauri::Builder::default()
        .invoke_handler(tauri::generate_handler![
            catalog::catalog,
            diagnostic::test_gpt,
            routes::static_routes,
            usage::read_usage,
            network::test_proxy,
            network::save_proxy,
            network::undo_proxy
        ])
        .run(tauri::generate_context!())
        .expect("desktop startup failed");
}
