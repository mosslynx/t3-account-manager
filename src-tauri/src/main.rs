#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]
mod accounts;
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
            network::undo_proxy,
            accounts::vault_list,
            accounts::vault_capture_existing,
            accounts::vault_update_account,
            accounts::vault_import_credential_file,
            accounts::vault_login_new,
            accounts::vault_switch_cli,
            accounts::vault_sync_to_t3,
            accounts::vault_remove_from_t3,
            accounts::vault_delete_account,
            accounts::vault_undo_t3,
            accounts::vault_pick_file,
            accounts::vault_export_bundle,
            accounts::vault_inspect_bundle,
            accounts::vault_import_bundle
        ])
        .run(tauri::generate_context!())
        .expect("desktop startup failed");
}
